// Togle's connection to Studio's courier: one WebSocket, kept open while Reach is on and tried again after it drops.
// It says hello with this device's public keys and signs the courier's challenge
// with its key. An account-bound connection also proves account sign-in.
import { randomBytes } from 'node:crypto'
import { EventEmitter } from 'node:events'
import WebSocket from 'ws'
import { COURIER_VERSION, HELLO_PURPOSE, MAX_FRAME_BYTES, type Box, type DeviceKind, type DeviceSeen, type Down, type ErrorCode } from '@shared/courier-protocol'
import { reachTime, type ConnectionTiming } from '@shared/reach-timing'
import { RecoveryWaiting } from '@shared/reach-handoff'
import { CLOUDFLARE_RETRY_DELAYS, NETWORK_CHECK_TIMEOUT_MS, RELAY_HANDSHAKE_TIMEOUT_MS, RELAY_RETRY_DELAYS, RESUME_TIMEOUT_MS } from '@shared/reach-time'
import { signWith, type Identity } from './crypto'
import { proveRecovery, type RecoveryKey } from './recovery'
import { relayAgent } from './relay-http'

export type LinkState = 'off' | 'connecting' | 'guest' | 'member' | 'refused'
export type ConnectionResumeReason = 'wake' | 'network'

/** An error the courier answered with, or one of the connection's own ('later'). */
export class CourierError extends Error {
  readonly code: ErrorCode
  constructor(code: ErrorCode, message: string, readonly fromRelay = false) {
    super(message)
    this.code = code
  }
}

type Welcome = Extract<Down, { t: 'welcome' }>
type Refused = Extract<Down, { t: 'refused' }>
type Ok = Extract<Down, { t: 'ok' }>
type ReconnectAdmission = { token: string; reconnectUntil: number; canReuse(): boolean }
export type LinkAdmission = string | ReconnectAdmission

export interface LinkEvents {
  state: [LinkState]
  welcome: [Welcome]
  refused: [Refused]
  box: [Box, number, number?]
  online: [string, boolean]
  presence: [DeviceSeen[]]
  'room-peer': [string]
  'room-say': [string, string]
  'room-closed': [string, 'closed' | 'expired' | 'left']
  enrolled: []
  forgotten: []
}

export interface LinkOptions {
  url: string
  identity: Identity
  kind: DeviceKind
  accountToken?: () => Promise<string | undefined>
  /** Fetches a Cloudflare WebSocket credential before opening an early-handshake connection. */
  admission?: (signal: AbortSignal) => Promise<LinkAdmission>
  /** A paired link expects membership. Invitations use a separate guest link. */
  memberOnly?: boolean
  /** Opens a socket (a test can hand its own). */
  open?: (url: string, headers?: Record<string, string>) => WebSocket
  /** How long to wait before each try after a drop. */
  delays?: number[]
  /** Timing for checking the relay and reconciling missed presence updates. */
  presence?: { every: number; timeout: number }
  timing?: (sample: ConnectionTiming) => void
}

const PRESENCE = { every: 20_000, timeout: 12_000 }
const PONG_TIMEOUT_MS = 5_000
const PINGS_BETWEEN_ROSTER_CHECKS = 2
/** Refusals that another try would only repeat. */
const FINAL: Refused['code'][] = ['elsewhere', 'bad-hello', 'bad-proof', 'version', 'account', 'recovery']

type ConnectionAttempt = {
  started: number
  attempt: number
  retryWaitMs?: number
  admitted?: number
  opened?: number
  challenged?: number
  finished?: boolean
}

export class CourierLink extends EventEmitter<LinkEvents> {
  state: LinkState = 'off'
  welcome?: Welcome
  refusal?: Refused
  private readonly options: LinkOptions
  private socket?: WebSocket
  private pendingAdmission?: AbortController
  private reconnectAdmission?: { grant: ReconnectAdmission; accepted: boolean; reused?: true }
  private wanted = false
  private tries = 0
  private retry?: ReturnType<typeof setTimeout>
  private retryStarted?: number
  private lastNetworkRestartAt?: number
  private presenceTimer?: ReturnType<typeof setTimeout>
  private presenceRevision = 0
  private activityRevision = 0
  private probing?: { socket: WebSocket; deadline: number; activity: number }
  private pingsSinceRoster = 0
  private expectedPong?: Buffer
  private pongUnavailable = false
  private signIn?: { account: string; pairOnly?: boolean; recovery?: string; previous?: RecoveryKey }
  private ids = 0
  private readonly waiting = new Map<string, { resolve: (frame: Ok) => void; reject: (error: Error) => void; timer: ReturnType<typeof setTimeout>; accept?: (frame: Ok) => void }>()

  constructor(options: LinkOptions) {
    super()
    this.options = options
  }

  /** Connects, and keeps the connection until stop(). */
  start(): void {
    this.wanted = true
    if (!this.socket) this.connect()
  }

  /** Check an open socket after waking, or try now if a reconnect is waiting. */
  resumeConnection(reason: ConnectionResumeReason = 'wake'): void {
    if (!this.wanted) return
    if (reason === 'network' && this.options.admission && this.state === 'connecting') {
      this.restartAfterNetworkReturn()
      return
    }
    if (!this.socket) { this.connect(); return }
    const timeout = reason === 'network' ? NETWORK_CHECK_TIMEOUT_MS : RESUME_TIMEOUT_MS
    void this.checkPresence(this.socket, Math.min(timeout, (this.options.presence ?? PRESENCE).timeout))
  }

  /**
   * Connects using the account token and an optional explicit activation or recovery.
   */
  signInWith(account: string, purpose: { pairOnly?: boolean; recovery?: string; previous?: RecoveryKey } = {}): void {
    this.cancelAdmission()
    this.reconnectAdmission = undefined
    this.signIn = { account, ...purpose }
    this.wanted = true
    this.refusal = undefined
    const old = this.socket
    this.socket = undefined
    this.clearPresenceCheck()
    old?.removeAllListeners()
    old?.on('error', () => {})
    old?.close()
    this.failWaiting()
    this.connect()
  }

  stop(): void {
    this.cancelAdmission()
    this.reconnectAdmission = undefined
    this.signIn = undefined
    this.welcome = undefined
    this.wanted = false
    clearTimeout(this.retry)
    this.retryStarted = undefined
    this.lastNetworkRestartAt = undefined
    this.clearPresenceCheck()
    const old = this.socket
    this.socket = undefined
    old?.removeAllListeners()
    old?.on('error', () => {})
    old?.close()
    this.failWaiting()
    this.refusal = undefined
    this.set('off')
  }

  /** Asks the courier something and waits for its answer. */
  request(frame: Record<string, unknown>, ms = 15_000, accept?: (frame: Ok) => void): Promise<Ok> {
    const socket = this.socket
    if (!socket || socket.readyState !== WebSocket.OPEN || (this.state !== 'member' && this.state !== 'guest')) {
      return Promise.reject(new CourierError('later', 'The device connection is unavailable right now.'))
    }
    const id = `r${++this.ids}`
    return new Promise<Ok>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id)
        reject(new CourierError('later', 'The device connection timed out.'))
      }, ms)
      timer.unref?.()
      this.waiting.set(id, { resolve, reject, timer, accept })
      socket.send(JSON.stringify({ ...frame, id }))
    })
  }

  /** Says something that needs no answer (in a room). */
  say(frame: Record<string, unknown>): void {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(frame))
  }

  /** Check the sender's live relay membership. Older relays may answer with the whole directory. */
  async confirmPeerOnline(device: string, kind: DeviceKind): Promise<boolean> {
    const reply = await this.request({ t: 'devices', device }).catch(() => undefined)
    return Array.isArray(reply?.devices) && reply.devices.some(peer => peer?.device === device && peer.kind === kind && peer.online === true)
  }

  private connect(): void {
    clearTimeout(this.retry)
    if (!this.wanted || this.socket || this.pendingAdmission) return
    this.set('connecting')
    const admission = this.options.admission
    const timing: ConnectionAttempt | undefined = this.options.timing ? { started: performance.now(), attempt: this.tries + 1 } : undefined
    if (timing && this.retryStarted !== undefined) timing.retryWaitMs = Math.round(timing.started - this.retryStarted)
    this.retryStarted = undefined
    if (!admission) return this.openSocket(undefined, timing)
    const saved = this.reconnectAdmission
    this.reconnectAdmission = undefined
    if (saved?.accepted && saved.grant.reconnectUntil > Date.now()) {
      try {
        if (saved.grant.canReuse()) {
          this.reconnectAdmission = { grant: saved.grant, accepted: false, reused: true }
          this.openSocket(saved.grant.token, timing)
          return
        }
      } catch { this.reconnectAdmission = undefined }
    }
    const attempt = new AbortController()
    this.pendingAdmission = attempt
    void admission(attempt.signal).then(grant => {
      if (this.pendingAdmission !== attempt) return
      if (timing) timing.admitted = performance.now()
      if (typeof grant !== 'string') this.reconnectAdmission = { grant, accepted: false }
      this.openSocket(typeof grant === 'string' ? grant : grant.token, timing)
      this.pendingAdmission = undefined
    }).catch(error => {
      if (this.pendingAdmission !== attempt) return
      this.pendingAdmission = undefined
      this.reconnectAdmission = undefined
      this.finishTiming(timing, timing?.admitted === undefined ? 'admission-failed' : 'socket-closed')
      this.retryLater(false, error instanceof RecoveryWaiting ? error.retryAfter : undefined)
    })
  }

  private cancelAdmission(): void {
    const pending = this.pendingAdmission
    this.pendingAdmission = undefined
    pending?.abort()
  }

  private restartAfterNetworkReturn(): void {
    const now = performance.now()
    const previous = this.lastNetworkRestartAt
    if ((this.socket || this.pendingAdmission) && previous !== undefined && now - previous < NETWORK_CHECK_TIMEOUT_MS) return
    this.lastNetworkRestartAt = now
    this.cancelAdmission()
    const socket = this.socket
    this.socket = undefined
    this.clearPresenceCheck()
    socket?.terminate()
    this.failWaiting()
    this.tries = 0
    this.connect()
  }

  private openSocket(token?: string, timing?: ConnectionAttempt): void {
    const { identity, kind } = this.options
    let url = this.options.url
    const headers = token ? { Authorization: 'Bearer ' + token } : undefined
    if (token) {
      const early = new URL(url)
      early.searchParams.set('handshake', 'early')
      url = early.href
    }
    const socket = this.options.open?.(url, headers) ?? new WebSocket(url, {
      ...(headers ? { headers, agent: relayAgent(url) } : {}), maxPayload: MAX_FRAME_BYTES, perMessageDeflate: false,
      handshakeTimeout: RELAY_HANDSHAKE_TIMEOUT_MS
    })
    this.socket = socket
    const handshake = token ? setTimeout(() => {
      if (socket === this.socket) socket.terminate()
    }, RELAY_HANDSHAKE_TIMEOUT_MS) : undefined
    handshake?.unref?.()
    socket.on('open', () => {
      if (socket !== this.socket) return
      if (timing) timing.opened = performance.now()
      if (!token) socket.send(JSON.stringify({ t: 'hello', v: COURIER_VERSION, device: identity.device, sign: identity.sign, agree: identity.agree, kind }))
    })
    socket.on('message', (data, binary) => {
      if (binary || socket !== this.socket) return
      const receivedAt = this.options.timing && kind === 'computer' ? reachTime() : undefined
      let frame: Down
      try { frame = JSON.parse(String(data)) as Down } catch { return }
      if (frame.t === 'challenge' && timing) timing.challenged ??= performance.now()
      if (frame.t === 'welcome') {
        if (this.options.memberOnly && frame.member !== true) {
          this.reconnectAdmission = undefined
          socket.close(1008, 'Expected a paired connection.')
          return
        }
        clearTimeout(handshake)
        this.finishTiming(timing, 'welcome')
      }
      if (frame.t === 'refused') this.finishTiming(timing, 'refused')
      this.receive(socket, frame, receivedAt)
    })
    socket.on('pong', data => {
      if (socket !== this.socket || !this.expectedPong?.equals(data)) return
      this.pingsSinceRoster++
      this.checkPresenceLater(socket)
    })
    socket.on('close', () => {
      clearTimeout(handshake)
      this.finishTiming(timing, 'socket-closed')
      this.closed(socket)
    })
    socket.on('error', () => { /* close follows */ })
  }

  private async prove(socket: WebSocket, nonce: string): Promise<void> {
    if (this.options.admission) {
      if (socket === this.socket && socket.readyState === WebSocket.OPEN) {
        const signature = signWith(this.options.identity, HELLO_PURPOSE, { device: this.options.identity.device, nonce })
        socket.send(JSON.stringify({ t: 'prove', signature }))
      }
      return
    }
    const explicit = this.signIn
    const account = explicit ? undefined : await this.options.accountToken?.()
    if (socket !== this.socket || socket.readyState !== WebSocket.OPEN) return
    const signature = signWith(this.options.identity, HELLO_PURPOSE, { device: this.options.identity.device, nonce })
    const auth = explicit?.account ?? account
    const recovery = explicit?.recovery
    const previous = explicit?.previous
    const operation = recovery && (previous
      ? { recover: { owner: previous.owner, recovery, proof: proveRecovery(previous, nonce, this.options.identity.device, recovery) } }
      : { activate: { recovery } })
    socket.send(JSON.stringify({
      t: 'prove', signature, ...(auth ? { account: auth } : {}),
      ...(explicit?.pairOnly ? { pairOnly: true } : {}), ...(operation || {})
    }))
  }

  private receive(socket: WebSocket, frame: Down, receivedAt?: number): void {
    switch (frame.t) {
      case 'challenge': {
        void this.prove(socket, frame.nonce).catch(() => socket.close())
        return
      }
      case 'welcome':
        if (this.reconnectAdmission) this.reconnectAdmission.accepted = frame.member && frame.connection === 'on'
        this.signIn = undefined
        this.tries = 0
        this.lastNetworkRestartAt = undefined
        this.welcome = frame
        this.presenceRevision++
        this.probing = undefined
        this.pingsSinceRoster = 0
        this.pongUnavailable = false
        this.refusal = undefined
        this.set(frame.member ? 'member' : 'guest')
        this.emit('welcome', frame)
        this.checkPresenceLater(socket)
        return
      case 'refused':
        this.reconnectAdmission = undefined
        this.refusal = frame
        if (frame.code === 'account' || frame.code === 'recovery') this.signIn = undefined
        if (FINAL.includes(frame.code)) { this.wanted = false; this.set('refused') }
        this.emit('refused', frame)
        return
      case 'ok': {
        const waiter = this.waiting.get(frame.id)
        if (!waiter) return
        this.activityRevision++
        this.waiting.delete(frame.id)
        clearTimeout(waiter.timer)
        try { waiter.accept?.(frame); waiter.resolve(frame) }
        catch (error) { waiter.reject(error instanceof Error ? error : new Error('Invalid relay response.')) }
        return
      }
      case 'error': {
        const waiter = frame.id ? this.waiting.get(frame.id) : undefined
        if (!waiter || !frame.id) return
        this.activityRevision++
        this.waiting.delete(frame.id)
        clearTimeout(waiter.timer)
        waiter.reject(new CourierError(frame.code, frame.message, true))
        return
      }
      case 'box':
        if (frame.box?.to === this.options.identity.device && typeof frame.box.box === 'string') this.activityRevision++
        this.emit('box', frame.box, frame.at, receivedAt)
        return
      case 'online': this.presenceRevision++; this.emit('online', frame.device, frame.online); return
      case 'room-peer': this.emit('room-peer', frame.room); return
      case 'room-say': this.emit('room-say', frame.room, frame.data); return
      case 'room-closed': this.emit('room-closed', frame.room, frame.reason); return
      case 'enrolled': this.emit('enrolled'); return
      case 'forgotten': this.emit('forgotten'); return
    }
  }

  private closed(socket: WebSocket): void {
    if (socket !== this.socket) return
    this.socket = undefined
    this.clearPresenceCheck()
    this.failWaiting()
    const cached = this.reconnectAdmission
    if (!cached?.accepted) this.reconnectAdmission = undefined
    if (!this.wanted) { if (this.state !== 'refused') this.set('off'); return }
    if (cached?.reused && !cached.accepted) { this.connect(); return }
    this.retryLater(this.state === 'member' || this.state === 'guest')
  }

  private retryLater(wasConnected = false, recoveryDelay?: number): void {
    this.set('connecting')
    const delays = this.options.delays ?? (wasConnected && this.options.admission ? CLOUDFLARE_RETRY_DELAYS : RELAY_RETRY_DELAYS)
    const normalDelay = delays[Math.min(this.tries, delays.length - 1)]
    const next = this.options.delays ? normalDelay : recoveryDelay ?? normalDelay
    const delay = next * (0.8 + Math.random() * 0.4)
    this.tries++
    if (this.options.timing) this.retryStarted = performance.now()
    this.retry = setTimeout(() => { if (this.wanted && !this.socket) this.connect() }, delay)
    this.retry.unref?.()
  }

  private finishTiming(timing: ConnectionAttempt | undefined, outcome: ConnectionTiming['outcome']): void {
    if (!timing || timing.finished) return
    timing.finished = true
    const end = performance.now()
    const { started, admitted, opened, challenged, retryWaitMs, attempt } = timing
    this.options.timing?.({ kind: 'connection', device: this.options.kind, attempt, outcome, retryWaitMs,
      elapsedMs: Math.round(end - started),
      ...(admitted !== undefined || outcome === 'admission-failed' ? { admissionMs: Math.round((admitted ?? end) - started) } : {}),
      ...(opened !== undefined ? { upgradeMs: Math.round(opened - (admitted ?? started)) } : {}),
      ...(opened !== undefined && challenged !== undefined ? { challengeMs: Math.round(challenged - opened) } : {}),
      ...(challenged !== undefined ? { proofMs: Math.round(end - challenged) } : {}) })
  }

  private checkPresenceLater(socket: WebSocket): void {
    this.clearPresenceCheck()
    if (this.state !== 'member' || this.welcome?.connection !== 'on') return
    const { every, timeout } = this.options.presence ?? PRESENCE
    // Cloudflare answers protocol pings while the object is hibernating. Refresh the roster periodically as well.
    const canPing = this.options.admission && !this.pongUnavailable && this.pingsSinceRoster < PINGS_BETWEEN_ROSTER_CHECKS
    this.presenceTimer = setTimeout(() => {
      if (canPing && socket === this.socket && this.state === 'member' && socket.readyState === WebSocket.OPEN)
        this.ping(socket, timeout)
      else void this.checkPresence(socket, timeout)
    }, every)
    this.presenceTimer.unref?.()
  }

  private ping(socket: WebSocket, timeout: number): void {
    const nonce = randomBytes(8)
    this.expectedPong = nonce
    const pongTimeout = Math.min(PONG_TIMEOUT_MS, timeout / 2)
    const fallback = () => {
      if (socket !== this.socket || this.expectedPong !== nonce) return
      this.pongUnavailable = true
      void this.checkPresence(socket, timeout - pongTimeout)
    }
    this.presenceTimer = setTimeout(fallback, pongTimeout)
    this.presenceTimer.unref?.()
    socket.ping(nonce, true, error => { if (error) fallback() })
  }

  private clearPresenceCheck(): void {
    clearTimeout(this.presenceTimer)
    this.expectedPong = undefined
  }

  private async checkPresence(socket: WebSocket, timeout: number): Promise<void> {
    const welcome = this.welcome
    const current = () => this.wanted && socket === this.socket && welcome === this.welcome &&
      this.state === 'member' && welcome?.connection === 'on'
    if (!current()) return
    const deadline = Date.now() + timeout
    const pending = this.probing
    if (pending?.socket === socket) {
      if (deadline < pending.deadline) {
        pending.deadline = deadline
        pending.activity = this.activityRevision
        this.clearPresenceCheck()
        this.presenceTimer = setTimeout(() => {
          if (current() && this.probing === pending) this.presenceTimedOut(socket, pending.activity)
        }, timeout)
        this.presenceTimer.unref?.()
      }
      return
    }
    this.clearPresenceCheck()
    const check = { socket, deadline, activity: this.activityRevision }
    this.probing = check
    const before = this.presenceRevision
    try {
      const reply = await this.request({ t: 'devices' }, timeout)
      if (current() && before === this.presenceRevision && Array.isArray(reply.devices)) {
        this.pingsSinceRoster = 0
        this.emit('presence', reply.devices)
      }
    } catch (error) {
      if (current() && error instanceof CourierError && error.code === 'later' && !error.fromRelay) {
        this.presenceTimedOut(socket, check.activity)
      }
    } finally {
      if (this.probing === check) this.probing = undefined
      if (current()) this.checkPresenceLater(socket)
    }
  }

  private presenceTimedOut(socket: WebSocket, activity: number): void {
    if (socket.readyState !== WebSocket.OPEN || activity === this.activityRevision) socket.terminate()
    else this.pingsSinceRoster = PINGS_BETWEEN_ROSTER_CHECKS
  }

  private failWaiting(): void {
    for (const [id, waiter] of this.waiting) {
      clearTimeout(waiter.timer)
      waiter.reject(new CourierError('later', 'The device connection closed.'))
      this.waiting.delete(id)
    }
  }

  private set(state: LinkState): void {
    if (this.state === state) return
    this.state = state
    this.emit('state', state)
  }
}
