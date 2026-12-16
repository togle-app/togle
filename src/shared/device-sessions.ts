import { createHash, hkdfSync, randomBytes } from 'node:crypto'
import { isDeviceId, type Box } from './courier-protocol'
import {
  answerHybridNoise, answerNoise, initiateHybridNoise, initiateNoise, noiseDecrypt, noiseEncrypt, noiseIdentity, type NoiseKeys
} from './noise'

export const DEVICE_SESSION_PEERS_FILE = 'reach-session-peers'
const HELLO_SIGNATURE = 'togle-reach-noise-hello-v1'
const HYBRID_SIGNATURE = 'togle-reach-noise-hybrid-v1'
const RECORD_KEY = Buffer.from('togle-reach-record-key-v1')
const TOKEN = /^[A-Za-z0-9_-]{22}$/
const FLIGHT = /^[A-Za-z0-9_-]{64}$/
const HYBRID_OFFER = /^[A-Za-z0-9_-]{1664}$/
const HYBRID_ANSWER = /^[A-Za-z0-9_-]{1536}$/
const SIGNATURE = /^[A-Za-z0-9_-]{86}$/
const RETRIES = [800, 1600, 3200]
const WAIT_MS = 6500
const RECORD_LIMIT = 0x7fffffff
const RECORD_WINDOW = 512

type Device = { device: string; agree: string; sign: string }
type Identity = Device & { agreeKey: string; signKey: string }
type Scope = { identity: Identity; group: string }
/** `hybrid` signs the same hello once more: this device can add ML-KEM to the handshake. An older Togle does not read it. */
type Hello = { kind: 'noise-hello'; token: string; signature: string; hybrid?: string }
type Offer = { kind: 'noise-offer' | 'noise-hybrid-offer'; initiator: string; responder: string; message: string }
type Answer = { kind: 'noise-answer' | 'noise-hybrid-answer'; initiator: string; responder: string; offer: string; message: string }
type Confirm = { kind: 'noise-confirm' }
export type SessionNote = Hello | Offer | Answer | Confirm
const SESSION_NOTES = ['noise-hello', 'noise-offer', 'noise-answer', 'noise-hybrid-offer', 'noise-hybrid-answer', 'noise-confirm']
export function isSessionNote(note: { kind: string }): note is SessionNote {
  return SESSION_NOTES.includes(note.kind)
}

type Store = {
  read<T>(name: string): Promise<T | null>
  write(name: string, value: unknown): Promise<void>
}

type Options = {
  store: Store
  scope(): Scope | undefined
  trusted(device: string): Device | undefined
  sign(identity: Identity, domain: string, value: unknown): string
  verify(key: string, domain: string, value: unknown, signature: string): boolean
  send(device: string, note: SessionNote, channel?: DeviceChannel): Promise<void>
  ready(device: string): void
  upgradeChanged(device: string, required: boolean): void
}

type Peer = {
  device: string
  scope: Scope
  hello: Hello
  advertised?: true
  updateRequired?: true
  /** It used the hybrid handshake before, and its hello no longer offers it: it runs an older Togle. */
  outdated?: true
  /** Both devices can do the hybrid handshake, so they use no other. */
  hybrid?: true
  remote?: string
  offer?: { note: Offer; exchange: ReturnType<typeof initiateNoise> }
  answer?: { note: Answer; channel: DeviceChannel }
  active?: { remote: string; channel: DeviceChannel; hybrid?: true; answer?: Pick<Answer, 'offer' | 'message'> }
  retry?: ReturnType<typeof setTimeout>
  tries: number
  waiters: Set<(channel?: DeviceChannel) => void>
}

function helloBody(scope: Scope, from: string, to: string, token: string) {
  return [scope.group, from, to, token]
}

const isOffer = (note: Offer | Answer): note is Offer => note.kind === 'noise-offer' || note.kind === 'noise-hybrid-offer'

/** What an answer calls its offer. A hybrid offer is long, so its digest stands for it. */
function offerName(offer: Offer): string {
  return offer.kind === 'noise-offer' ? offer.message
    : Buffer.from(createHash('sha256').update(offer.message).digest()).toString('base64url')
}

function prologue(group: string, initiator: string, responder: string, first: string, second: string): Buffer {
  return Buffer.from(JSON.stringify(['togle-reach-noise-v1', group, initiator, responder, first, second]))
}

function nonceFor(sequence: number): Uint8Array {
  const nonce = new Uint8Array(12)
  nonce[8] = sequence >>> 24
  nonce[9] = sequence >>> 16
  nonce[10] = sequence >>> 8
  nonce[11] = sequence
  return nonce
}

function sequenceOf(nonce: Uint8Array): number {
  if (nonce.length !== 12 || nonce.subarray(0, 8).some(byte => byte !== 0)) return 0
  return nonce[8] * 0x1000000 + (nonce[9] << 16) + (nonce[10] << 8) + nonce[11]
}

/** An unordered record channel derived from Noise. The session id fits inside the relay's existing base64 box. */
export class DeviceChannel {
  readonly id: string
  private readonly sendKey: Uint8Array
  private readonly receiveKey: Uint8Array
  private readonly window = new Uint32Array(RECORD_WINDOW)
  private sequence = 0
  private latest = 0
  private closed = false

  constructor(keys: NoiseKeys, private readonly from: string, private readonly to: string) {
    this.id = Buffer.from(keys.hash.subarray(0, 12)).toString('base64url')
    this.sendKey = Buffer.from(hkdfSync('sha256', keys.send, keys.hash, RECORD_KEY, 32))
    this.receiveKey = Buffer.from(hkdfSync('sha256', keys.receive, keys.hash, RECORD_KEY, 32))
  }

  seal(plaintext: Uint8Array): Box {
    if (this.closed || this.sequence >= RECORD_LIMIT) throw new Error('The device encryption session has ended.')
    const nonce = nonceFor(++this.sequence)
    const ciphertext = noiseEncrypt(this.sendKey, nonce, this.aad(this.from, this.to), plaintext)
    return { from: this.from, to: this.to, nonce: Buffer.from(nonce).toString('base64url'), box: this.id + ciphertext.toString('base64url') }
  }

  opens(box: Box): boolean {
    return box.from === this.to && box.to === this.from && box.box.startsWith(this.id)
  }

  open(box: Box): Buffer {
    if (this.closed || !this.opens(box)) throw new Error('This box is for a different encryption session.')
    const nonce = Buffer.from(box.nonce, 'base64url')
    const sequence = sequenceOf(nonce)
    const slot = sequence % RECORD_WINDOW
    if (!sequence || sequence > RECORD_LIMIT || sequence <= this.latest - RECORD_WINDOW || this.window[slot] === sequence)
      throw new Error('This device message is outside the receive window or has already arrived.')
    const packet = Buffer.from(box.box.slice(this.id.length), 'base64url')
    const plaintext = noiseDecrypt(this.receiveKey, nonce, this.aad(this.to, this.from), packet)
    this.window[slot] = sequence
    this.latest = Math.max(this.latest, sequence)
    return plaintext
  }

  private aad(from: string, to: string): Uint8Array {
    return Buffer.from(['togle-reach-record-v1', this.id, from, to].join('|'))
  }

  close(): void {
    this.closed = true
    this.sendKey.fill(0)
    this.receiveKey.fill(0)
  }
}

/** Negotiate fresh keys on each connection and remember capable peers for future reconnects. */
export class DeviceSessions {
  private readonly peers = new Map<string, Peer>()
  private readonly modern = new Set<string>()
  /** Peers that had a hybrid session with this device. They get no other kind again. */
  private readonly hybrid = new Set<string>()
  private saved = new Set<string>()
  private savedHybrid = new Set<string>()
  private saving = Promise.resolve()

  constructor(private readonly options: Options) {}

  async load(identity: string): Promise<void> {
    const pins = await this.options.store.read<{ identity?: unknown; peers?: unknown; hybrid?: unknown }>(DEVICE_SESSION_PEERS_FILE)
    if (pins === null) return
    const { peers, hybrid = [] } = pins
    if (!isDeviceId(pins.identity) || !Array.isArray(peers) || !peers.every(isDeviceId) ||
        !Array.isArray(hybrid) || !hybrid.every(isDeviceId))
      throw new Error('Could not read the saved device encryption settings.')
    if (pins.identity !== identity) return
    this.saved = new Set(peers)
    this.savedHybrid = new Set(hybrid)
    for (const peer of this.saved) this.modern.add(peer)
    for (const peer of this.savedHybrid) this.hybrid.add(peer)
  }

  resetIdentity(): void {
    this.disconnect()
    this.saved.clear()
    this.savedHybrid.clear()
    this.modern.clear()
    this.hybrid.clear()
  }

  required(device: string): boolean {
    return this.modern.has(device) || this.peers.get(device)?.advertised === true
  }

  channel(device: string): DeviceChannel | undefined {
    const peer = this.peers.get(device)
    return peer && this.owns(peer) ? peer.active?.channel : undefined
  }

  updateRequired(device: string): boolean {
    return this.peers.get(device)?.updateRequired === true
  }

  /** The device is connected without ML-KEM: its Togle is older than the hybrid handshake. */
  olderEncryption(device: string): boolean {
    const peer = this.peers.get(device)
    return !!peer && this.owns(peer) && !!peer.active && !peer.active.hybrid
  }

  /** An authenticated roster message identifies an older peer that needs an update. */
  observeBook(device: string, supportsNoise: boolean): void {
    const peer = this.peer(device)
    if (!peer || peer.active || peer.outdated) return
    if (supportsNoise) {
      const previouslyRequired = peer.updateRequired
      peer.advertised = true
      peer.updateRequired = undefined
      this.greet(device)
      if (previouslyRequired) this.options.upgradeChanged(device, false)
    } else if (!peer.updateRequired && !this.required(device)) this.requireUpdate(peer)
  }

  private requireUpdate(peer: Peer): void {
    peer.updateRequired = true
    clearTimeout(peer.retry)
    peer.retry = undefined
    for (const finish of peer.waiters) finish()
    this.options.upgradeChanged(peer.device, true)
  }

  greet(device: string): void {
    const peer = this.peer(device)
    if (peer && !peer.updateRequired && !peer.retry && (!peer.active || peer.active.remote !== peer.remote)) this.restart(peer)
  }

  wait(device: string): Promise<DeviceChannel | undefined> {
    const peer = this.peer(device)
    if (!peer || peer.active || peer.updateRequired) return Promise.resolve(peer?.active?.channel)
    return new Promise(resolve => {
      const finish = (channel?: DeviceChannel) => {
        clearTimeout(timer)
        peer.waiters.delete(finish)
        resolve(channel)
      }
      const timer = setTimeout(finish, WAIT_MS)
      timer.unref?.()
      peer.waiters.add(finish)
      if (!peer.retry) this.restart(peer)
    })
  }

  async receive(device: string, note: SessionNote, encrypted: boolean): Promise<void> {
    if (note.kind === 'noise-confirm' || encrypted) return
    const peer = this.peer(device)
    const member = this.options.trusted(device)
    if (!peer || !member) return
    if (note.kind === 'noise-hello') {
      if (typeof note.token !== 'string' || !TOKEN.test(note.token)) return
      const body = helloBody(peer.scope, device, peer.scope.identity.device, note.token)
      const signed = (domain: string, signature: unknown) => typeof signature === 'string' && SIGNATURE.test(signature) &&
        this.options.verify(member.sign, domain, body, signature)
      if (!signed(HELLO_SIGNATURE, note.signature) || (note.hybrid !== undefined && !signed(HYBRID_SIGNATURE, note.hybrid))) return
      const hybrid = note.hybrid !== undefined
      if (!hybrid && this.hybrid.has(device)) {
        // An older Togle on a device is no reason to go back to the weaker handshake with it. While a session is open, such a
        // hello can only be an old one that was sent again.
        if (peer.outdated || peer.active) return
        peer.outdated = true
        this.dropNegotiation(peer)
        this.requireUpdate(peer)
        return
      }
      await this.remember(peer)
      if (!this.owns(peer) || peer.remote === note.token) return
      const previouslyRequired = peer.updateRequired
      peer.advertised = true
      peer.updateRequired = undefined
      peer.outdated = undefined
      peer.hybrid = hybrid || undefined
      peer.remote = note.token
      this.dropNegotiation(peer)
      if (peer.active?.remote !== note.token) this.restart(peer)
      if (previouslyRequired) this.options.upgradeChanged(device, false)
      return
    }
    const initiate = peer.scope.identity.device < device
    const first = initiate ? peer.hello.token : peer.remote
    const second = initiate ? peer.remote : peer.hello.token
    // The two hellos settle which handshake it is. The other kind gets no answer.
    const hybrid = note.kind === 'noise-hybrid-offer' || note.kind === 'noise-hybrid-answer'
    if (hybrid !== (peer.hybrid === true)) return
    const flight = !hybrid ? FLIGHT : isOffer(note) ? HYBRID_OFFER : HYBRID_ANSWER
    if (!first || !second || note.initiator !== first || note.responder !== second ||
        typeof note.message !== 'string' || !flight.test(note.message)) return
    const context = prologue(peer.scope.group, initiate ? peer.scope.identity.device : device,
      initiate ? device : peer.scope.identity.device, first, second)
    const message = Buffer.from(note.message, 'base64url')
    if (isOffer(note) && !initiate) {
      const offer = offerName(note)
      if (peer.answer?.note.offer === offer) {
        this.send(peer, peer.answer.note)
        return
      }
      if (peer.active?.remote === peer.remote) return
      const local = noiseIdentity(peer.scope.identity)
      const answer = (peer.hybrid ? answerHybridNoise : answerNoise)(local, Buffer.from(member.agree, 'base64url'), context, message)
      if (answer.payload.length) return
      peer.answer?.channel.close()
      peer.answer = {
        note: { kind: peer.hybrid ? 'noise-hybrid-answer' : 'noise-answer', initiator: first, responder: second, offer,
          message: Buffer.from(answer.message).toString('base64url') },
        channel: new DeviceChannel(answer.keys, peer.scope.identity.device, device)
      }
      this.send(peer, peer.answer.note)
    } else if (!isOffer(note) && initiate) {
      if (peer.active && peer.active.remote === peer.remote) {
        if (peer.active.answer?.offer === note.offer && peer.active.answer.message === note.message)
          this.send(peer, { kind: 'noise-confirm' }, peer.active.channel)
        return
      }
      if (!peer.offer || offerName(peer.offer.note) !== note.offer) return
      const answer = peer.offer.exchange.finish(message)
      if (answer.payload.length) return
      const channel = new DeviceChannel(answer.keys, peer.scope.identity.device, device)
      this.activate(peer, channel, { offer: note.offer, message: note.message })
    }
  }

  open(box: Box): Buffer | undefined {
    const peer = this.peers.get(box.from)
    if (!peer || !this.owns(peer)) return
    if (peer.active?.channel.opens(box)) return peer.active.channel.open(box)
    if (!peer.answer?.channel.opens(box)) return
    const channel = peer.answer.channel
    const plaintext = channel.open(box)
    // The responder switches only after a record proves the initiator has received its answer.
    peer.answer = undefined
    this.activate(peer, channel)
    return plaintext
  }

  disconnect(device?: string): void {
    for (const peer of device === undefined ? this.peers.values() : [this.peers.get(device)]) {
      if (!peer) continue
      this.dropNegotiation(peer)
      peer.active?.channel.close()
      for (const finish of peer.waiters) finish()
      this.peers.delete(peer.device)
    }
  }

  private peer(device: string): Peer | undefined {
    const scope = this.options.scope()
    if (!scope || device === scope.identity.device || !this.options.trusted(device)) return
    const existing = this.peers.get(device)
    if (existing?.scope.identity.device === scope.identity.device && existing.scope.group === scope.group) return existing
    if (existing) this.disconnect(device)
    const token = randomBytes(16).toString('base64url')
    const body = helloBody(scope, scope.identity.device, device, token)
    const hello: Hello = { kind: 'noise-hello', token, signature: this.options.sign(scope.identity, HELLO_SIGNATURE, body),
      hybrid: this.options.sign(scope.identity, HYBRID_SIGNATURE, body) }
    const peer: Peer = { scope, device, hello, tries: 0, waiters: new Set() }
    this.peers.set(device, peer)
    return peer
  }

  private owns(peer: Peer): boolean {
    const scope = this.options.scope()
    return this.peers.get(peer.device) === peer && scope?.identity.device === peer.scope.identity.device &&
      scope.group === peer.scope.group && !!this.options.trusted(peer.device)
  }

  private remember(peer: Peer): Promise<void> {
    this.modern.add(peer.device)
    const kept = () => this.saved.has(peer.device) && (!this.hybrid.has(peer.device) || this.savedHybrid.has(peer.device))
    if (kept()) return Promise.resolve()
    const saving = this.saving.catch(() => undefined).then(async () => {
      if (kept()) return
      const peers = [...this.modern], hybrid = [...this.hybrid]
      await this.options.store.write(DEVICE_SESSION_PEERS_FILE, { identity: peer.scope.identity.device, peers, hybrid })
      this.saved = new Set(peers)
      this.savedHybrid = new Set(hybrid)
    })
    this.saving = saving
    return saving
  }

  private restart(peer: Peer): void {
    clearTimeout(peer.retry)
    peer.tries = 0
    this.negotiate(peer)
  }

  private negotiate(peer: Peer): void {
    peer.retry = undefined
    if (!this.owns(peer) || (peer.active && peer.active.remote === peer.remote)) return
    this.send(peer, peer.hello)
    const remote = this.options.trusted(peer.device)
    if (peer.remote && remote && peer.scope.identity.device < peer.device) {
      if (!peer.offer) {
        const initiator = peer.hello.token, responder = peer.remote
        try {
          const exchange = (peer.hybrid ? initiateHybridNoise : initiateNoise)(noiseIdentity(peer.scope.identity),
            Buffer.from(remote.agree, 'base64url'), prologue(peer.scope.group, peer.scope.identity.device, peer.device, initiator, responder))
          peer.offer = { exchange, note: { kind: peer.hybrid ? 'noise-hybrid-offer' : 'noise-offer', initiator, responder,
            message: Buffer.from(exchange.message).toString('base64url') } }
        } catch { return }
      }
      this.send(peer, peer.offer.note)
    } else if (peer.answer) this.send(peer, peer.answer.note)
    const delay = RETRIES[peer.tries++]
    if (delay !== undefined && (peer.advertised || this.required(peer.device) || peer.tries === 1)) {
      peer.retry = setTimeout(() => this.negotiate(peer), delay)
      peer.retry.unref?.()
    }
  }

  private send(peer: Peer, note: SessionNote, channel?: DeviceChannel): void {
    void this.options.send(peer.device, note, channel).catch(() => undefined)
  }

  private activate(peer: Peer, channel: DeviceChannel, answer?: Pick<Answer, 'offer' | 'message'>): void {
    clearTimeout(peer.retry)
    peer.retry = undefined
    peer.active?.channel.close()
    peer.offer = undefined
    peer.active = { channel, remote: peer.remote!, ...(peer.hybrid ? { hybrid: true } : {}), answer }
    if (peer.hybrid) {
      this.hybrid.add(peer.device)
      void this.remember(peer).catch(() => undefined)
    }
    if (answer) this.send(peer, { kind: 'noise-confirm' }, channel)
    this.options.ready(peer.device)
    for (const finish of peer.waiters) finish(channel)
  }

  private dropNegotiation(peer: Peer): void {
    clearTimeout(peer.retry)
    peer.retry = undefined
    peer.offer = undefined
    peer.answer?.channel.close()
    peer.answer = undefined
  }
}
