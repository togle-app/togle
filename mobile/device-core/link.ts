// Togle's connection to Studio's courier: one WebSocket, kept open while Reach is on and retried after it drops.
// It says hello with this device's public keys and signs the courier's challenge
// with its key. An account-bound connection also proves account sign-in.
import { EventEmitter } from 'node:events'
import WebSocket from 'ws'
import { COURIER_KEEPALIVE, COURIER_VERSION, HELLO_PURPOSE, MAX_FRAME_BYTES, isDeviceId, type Box, type DeviceKind, type DeviceSeen, type Down, type ErrorCode } from '@shared/courier-protocol'
import { CLOUDFLARE_RETRY_DELAYS, NETWORK_CHECK_TIMEOUT_MS, RELAY_HANDSHAKE_TIMEOUT_MS, RELAY_RETRY_DELAYS, RESUME_TIMEOUT_MS } from '../../src/shared/reach-time'
import { RecoveryWaiting } from '../../src/shared/reach-handoff'
import { signWith, type Identity } from '../../src/main/reach/crypto'
import { watchConnection } from './connection-events.mjs'

export type LinkState = 'off' | 'connecting' | 'guest' | 'member' | 'refused'

/** An error the courier answered with, or one of the connection's own ('later'). */
export class CourierError extends Error {
  readonly code: ErrorCode
  constructor(code: ErrorCode, message: string) {
    super(message)
    this.code = code
  }
}

class RequestTimeout extends CourierError {
  constructor() { super('later', 'The device connection timed out.') }
}

type Welcome = Extract<Down, { t: 'welcome' }>
type Refused = Extract<Down, { t: 'refused' }>
type Ok = Extract<Down, { t: 'ok' }>

export interface LinkEvents {
  state: [LinkState]
  welcome: [Welcome]
  refused: [Refused]
  box: [Box, number]
  online: [string, boolean]
  presence: [DeviceSeen[]]
  'room-peer': [string]
  'room-say': [string, string]
  'room-closed': [string, 'closed' | 'expired' | 'left']
  enrolled: []
  forgotten: []
}

type ReconnectAdmission = { token: string; reconnectUntil: number; canReuse(): boolean }
export type LinkAdmission = string | ReconnectAdmission

export interface LinkOptions {
  url: string
  identity: Identity
  kind: DeviceKind
  /** Opens a socket (a test can hand its own). */
  open?: (url: string, headers?: Record<string, string>) => WebSocket
  admission?: (signal: AbortSignal) => Promise<LinkAdmission>
  /** A paired link expects membership. Invitations use a separate guest link. */
  memberOnly?: boolean
  /** How long to wait before each try after a drop. */
  delays?: number[]
  /** Timing for the liveness check. */
  liveness?: { every: number; timeout: number }
  /** The active mobile account. Include its token on every native phone connection. */
  accountToken?: () => Promise<string | undefined>
}

const LIVENESS = { every: 30_000, timeout: 10_000 }
const ADMISSION_TIMEOUT_MS = 15_000
const KEEPALIVE_REPLY_MS = 5_000
/** Refusals that another try would only repeat. */
const FINAL: Refused['code'][] = ['elsewhere', 'bad-hello', 'bad-proof', 'version']

export class CourierLink extends EventEmitter<LinkEvents> {
  state: LinkState = 'off'
  welcome?: Welcome
  refusal?: Refused
  private readonly options: LinkOptions
  private socket?: WebSocket
  private pendingAdmission?: { controller: AbortController; timeout: ReturnType<typeof setTimeout> }
  private reconnectAdmission?: { grant: ReconnectAdmission; accepted: boolean; reused?: true }
  private wanted = false
  private tries = 0
  private retry?: ReturnType<typeof setTimeout>
  private livenessTimer?: ReturnType<typeof setTimeout>
  private probing?: { wakeDeadline?: number; activity: number }
  private rosterDue = false
  private keepaliveUnavailable = false
  private presenceRevision = 0
  private activityRevision = 0
  private unwatch?: () => void
  private signIn?: { account: string; restart?: boolean }
  private ids = 0
  private readonly waiting = new Map<string, { resolve: (frame: Ok) => void; reject: (error: Error) => void; timer: ReturnType<typeof setTimeout> }>()

  constructor(options: LinkOptions) {
    super()
    this.options = options
  }

  /** Connects, and keeps the connection until stop(). */
  start(): void {
    this.wanted = true
    if (!this.socket) this.connect()
  }

  /**
   * Connects again, this time giving the account's access token: a computer signing in. `restart` starts the account's
   * devices again from this computer (the only computer was lost).
   */
  signInWith(account: string, restart = false): void {
    this.signIn = { account, ...(restart ? { restart: true } : {}) }
    this.wanted = true
    this.refusal = undefined
    this.reconnectAdmission = undefined
    this.resetSocket(true)
    this.connect()
  }

  stop(): void {
    this.signIn = undefined
    this.welcome = undefined
    this.reconnectAdmission = undefined
    this.wanted = false
    clearTimeout(this.retry)
    this.unwatch?.()
    this.unwatch = undefined
    this.resetSocket(true)
    if (this.state !== 'refused') this.set('off')
  }

  /** Asks the courier something and waits for its answer. */
  request(frame: Record<string, unknown>, ms = 15_000, accept?: (reply: Ok) => void): Promise<Ok> {
    return this.sendRequest(frame, `r${++this.ids}`, ms, accept)
  }

  private sendRequest(frame: Record<string, unknown>, id: string, ms: number, accept?: (reply: Ok) => void): Promise<Ok> {
    const socket = this.socket
    if (!socket || socket.readyState !== WebSocket.OPEN || (this.state !== 'member' && this.state !== 'guest')) {
      return Promise.reject(new CourierError('later', 'The device connection is unavailable right now.'))
    }
    return new Promise<Ok>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id)
        reject(new RequestTimeout())
      }, ms)
      timer.unref?.()
      this.waiting.set(id, {
        resolve: reply => {
          // Install the pairing state before any room message received after the reply.
          try { accept?.(reply); resolve(reply) } catch (error) { reject(error) }
        },
        reject, timer
      })
      try {
        socket.send(JSON.stringify({ ...frame, id }))
      } catch (error) {
        clearTimeout(timer)
        this.waiting.delete(id)
        reject(error)
      }
    })
  }

  /** Says something that needs no answer (in a room). */
  say(frame: Record<string, unknown>): void {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(frame))
  }

  private connect(): void {
    clearTimeout(this.retry)
    if (!this.wanted || this.socket || this.pendingAdmission) return
    this.set('connecting')
    if (!this.wanted) return
    if (this.options.kind === 'phone') this.unwatch ??= watchConnection(reason => this.wake(reason))
    if (!this.options.admission) { this.openSocket(); return }
    const saved = this.reconnectAdmission
    this.reconnectAdmission = undefined
    if (saved?.accepted && saved.grant.reconnectUntil > Date.now() && saved.grant.canReuse()) {
      this.reconnectAdmission = { grant: saved.grant, accepted: false, reused: true }
      try { this.openSocket(saved.grant.token); return }
      catch { this.reconnectAdmission = undefined }
    }
    const controller = new AbortController()
    const failed = (error?: unknown) => {
      if (this.pendingAdmission?.controller !== controller) return
      this.cancelAdmission()
      this.reconnectAdmission = undefined
      this.retryLater(false, error instanceof RecoveryWaiting ? error.retryAfter : undefined)
    }
    const timeout = setTimeout(failed, ADMISSION_TIMEOUT_MS)
    timeout.unref?.()
    this.pendingAdmission = { controller, timeout }
    void this.options.admission(controller.signal).then(grant => {
      if (this.pendingAdmission?.controller !== controller) return
      if (typeof grant !== 'string') this.reconnectAdmission = { grant, accepted: false }
      this.openSocket(typeof grant === 'string' ? grant : grant.token)
      clearTimeout(timeout)
      this.pendingAdmission = undefined
    }).catch(failed)
  }

  private cancelAdmission(): void {
    const pending = this.pendingAdmission
    this.pendingAdmission = undefined
    if (!pending) return
    clearTimeout(pending.timeout)
    pending.controller.abort()
  }

  private openSocket(token?: string): void {
    const { identity, kind } = this.options
    const url = token ? this.options.url + '?handshake=early' : this.options.url
    const headers = token ? { Authorization: 'Bearer ' + token } : undefined
    const socket = this.options.open?.(url, headers) ?? new WebSocket(url, {
      headers, maxPayload: MAX_FRAME_BYTES, perMessageDeflate: false, handshakeTimeout: RELAY_HANDSHAKE_TIMEOUT_MS
    })
    this.socket = socket
    this.waitForWelcome(socket, RELAY_HANDSHAKE_TIMEOUT_MS)
    socket.on('open', () => {
      if (token || socket !== this.socket) return
      this.waitForWelcome(socket, 20_000)
      socket.send(JSON.stringify({ t: 'hello', v: COURIER_VERSION, device: identity.device, sign: identity.sign, agree: identity.agree, kind }))
    })
    socket.on('message', (data, binary) => {
      if (binary || socket !== this.socket) return
      let frame: Down
      try { frame = JSON.parse(String(data)) as Down } catch { return }
      this.receive(socket, frame)
    })
    socket.on('close', () => this.closed(socket))
    socket.on('error', () => { /* close follows */ })
  }

  private waitForWelcome(socket: WebSocket, timeout: number): void {
    clearTimeout(this.livenessTimer)
    this.livenessTimer = setTimeout(() => this.closed(socket, true), timeout)
    this.livenessTimer.unref?.()
  }

  private async prove(socket: WebSocket, nonce: string): Promise<void> {
    const account = this.options.admission ? undefined : await this.options.accountToken?.()
    if (socket !== this.socket || socket.readyState !== WebSocket.OPEN) return
    if (!this.options.admission && this.options.accountToken && !account) throw new Error('Sign in to your Togle account again.')
    const signature = signWith(this.options.identity, HELLO_PURPOSE, { device: this.options.identity.device, nonce })
    socket.send(JSON.stringify({ t: 'prove', signature, ...(account ? { account } : this.signIn ?? {}) }))
  }

  private receive(socket: WebSocket, frame: Down): void {
    switch (frame.t) {
      case 'challenge': {
        void this.prove(socket, frame.nonce).catch(() => this.closed(socket, true))
        return
      }
      case 'welcome':
        if (this.options.memberOnly && frame.member !== true) {
          this.reconnectAdmission = undefined
          this.closed(socket, true)
          return
        }
        // The legacy sign-in token was only needed for the hello.
        this.signIn = undefined
        this.tries = 0
        this.welcome = frame
        if (this.reconnectAdmission) this.reconnectAdmission.accepted = frame.member && frame.connection === 'on'
        this.rosterDue = false
        this.keepaliveUnavailable = false
        this.refusal = undefined
        this.set(frame.member ? 'member' : 'guest')
        this.emit('welcome', frame)
        this.scheduleProbe(socket)
        return
      case 'refused':
        this.refusal = frame
        this.reconnectAdmission = undefined
        if (frame.code === 'account') this.signIn = undefined
        if (FINAL.includes(frame.code) || ((this.options.accountToken || this.options.admission) && frame.code === 'account')) {
          this.wanted = false
          this.unwatch?.()
          this.unwatch = undefined
          this.set('refused')
        }
        this.emit('refused', frame)
        return
      case 'ok': {
        const waiter = this.waiting.get(frame.id)
        if (!waiter) return
        this.activityRevision++
        this.waiting.delete(frame.id)
        clearTimeout(waiter.timer)
        waiter.resolve(frame)
        return
      }
      case 'error': {
        const waiter = frame.id ? this.waiting.get(frame.id) : undefined
        if (!waiter || !frame.id) return
        this.activityRevision++
        this.waiting.delete(frame.id)
        clearTimeout(waiter.timer)
        waiter.reject(new CourierError(frame.code, frame.message))
        return
      }
      case 'box':
        if (frame.box?.to === this.options.identity.device && typeof frame.box.box === 'string') this.activityRevision++
        this.emit('box', frame.box, frame.at)
        return
      case 'online': this.presenceRevision++; this.emit('online', frame.device, frame.online); return
      case 'room-peer': this.emit('room-peer', frame.room); return
      case 'room-say': this.emit('room-say', frame.room, frame.data); return
      case 'room-closed': this.emit('room-closed', frame.room, frame.reason); return
      case 'enrolled': this.emit('enrolled'); return
      case 'forgotten': this.emit('forgotten'); return
    }
  }

  private resetSocket(close: boolean): void {
    this.cancelAdmission()
    if (!this.reconnectAdmission?.accepted) this.reconnectAdmission = undefined
    const old = this.socket
    this.socket = undefined
    this.probing = undefined
    clearTimeout(this.livenessTimer)
    this.failWaiting()
    if (close && old) {
      old.removeAllListeners()
      old.on('error', () => {})
      old.close()
    }
  }

  private closed(socket: WebSocket, close = false): void {
    if (socket !== this.socket) return
    const wasConnected = this.state === 'member' || this.state === 'guest'
    const retryAdmission = this.reconnectAdmission?.reused && !this.reconnectAdmission.accepted
    this.resetSocket(close)
    if (!this.wanted) { if (this.state !== 'refused') this.set('off'); return }
    this.set('connecting')
    if (retryAdmission) this.connect()
    else this.retryLater(wasConnected)
  }

  private retryLater(wasConnected = false, recoveryDelay?: number): void {
    const delays = this.options.delays ?? (wasConnected && this.options.admission ? CLOUDFLARE_RETRY_DELAYS : RELAY_RETRY_DELAYS)
    const normalDelay = delays[Math.min(this.tries, delays.length - 1)]
    const next = this.options.delays ? normalDelay : recoveryDelay ?? normalDelay
    const delay = next * (0.8 + Math.random() * 0.4)
    this.tries++
    this.retry = setTimeout(() => { if (this.wanted && !this.socket) this.connect() }, delay)
    this.retry.unref?.()
  }

  private wake(reason: 'foreground' | 'network'): void {
    if (!this.wanted || (reason === 'foreground' && this.pendingAdmission)) return
    const socket = this.socket
    const connected = this.state === 'guest' || this.state === 'member'
    if (!socket || (reason === 'network' && (!connected || socket.readyState !== WebSocket.OPEN))) {
      this.resetSocket(true)
      this.tries = 0
      this.connect()
    } else if (connected) {
      void this.probe(socket, reason === 'network' ? NETWORK_CHECK_TIMEOUT_MS : RESUME_TIMEOUT_MS)
    }
  }

  private scheduleProbe(socket: WebSocket): void {
    if (!this.wanted || socket !== this.socket) return
    clearTimeout(this.livenessTimer)
    this.livenessTimer = setTimeout(() => void this.probe(socket), (this.options.liveness ?? LIVENESS).every)
    this.livenessTimer.unref?.()
  }

  private async probe(socket: WebSocket, wakeTimeout?: number): Promise<void> {
    if (!this.wanted || socket !== this.socket) return
    const welcome = this.welcome
    const current = () => this.wanted && socket === this.socket && this.welcome === welcome
    let timeout = (this.options.liveness ?? LIVENESS).timeout
    if (wakeTimeout !== undefined) timeout = Math.min(timeout, wakeTimeout)
    const wakeDeadline = wakeTimeout === undefined ? undefined : Date.now() + timeout
    const pending = this.probing
    if (pending) {
      if (wakeDeadline !== undefined && (pending.wakeDeadline === undefined || wakeDeadline < pending.wakeDeadline)) {
        pending.wakeDeadline = wakeDeadline
        pending.activity = this.activityRevision
        clearTimeout(this.livenessTimer)
        this.livenessTimer = setTimeout(() => {
          if (current() && this.probing === pending && (pending.activity === this.activityRevision || socket.readyState !== WebSocket.OPEN)) {
            this.closed(socket, true)
          }
        }, timeout)
        this.livenessTimer.unref?.()
      }
      return
    }
    clearTimeout(this.livenessTimer)
    const check = { wakeDeadline, activity: this.activityRevision }
    this.probing = check
    let revision = this.presenceRevision
    let devices: DeviceSeen[] | undefined
    try {
      if (check.wakeDeadline === undefined && !this.rosterDue && !this.keepaliveUnavailable && this.options.admission &&
        this.state === 'member' && welcome?.connection === 'on' && welcome.autoPong === true) {
        const pingTimeout = Math.min(KEEPALIVE_REPLY_MS, timeout / 2)
        try {
          await this.sendRequest(COURIER_KEEPALIVE, COURIER_KEEPALIVE.id, pingTimeout)
          if (!current()) return
          this.rosterDue = true
          if (check.wakeDeadline === undefined) return
        } catch {
          if (!current()) return
          // Use the remaining time to check the roster and ignore any late automatic reply.
          this.keepaliveUnavailable = true
          timeout -= pingTimeout
        }
      }
      revision = this.presenceRevision
      check.activity = this.activityRevision
      this.rosterDue = true
      const reply = await this.request({ t: 'devices' }, timeout)
      devices = reply.devices
    } catch (error) {
      const silent = error instanceof RequestTimeout && check.activity === this.activityRevision
      if (current() && (silent || !(error instanceof CourierError) || socket.readyState !== WebSocket.OPEN)) {
        this.closed(socket, true)
      }
    } finally {
      if (this.probing === check) this.probing = undefined
      this.scheduleProbe(socket)
    }
    if (current() && this.state === 'member' &&
      this.presenceRevision === revision && Array.isArray(devices) &&
      devices.every(device => isDeviceId(device?.device) && typeof device.online === 'boolean')) {
      this.rosterDue = false
      this.emit('presence', devices)
    }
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
