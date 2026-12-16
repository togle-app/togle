import {
  createCipheriv, createDecipheriv, createHash, createPrivateKey, createPublicKey, diffieHellman,
  generateKeyPairSync, hkdfSync, randomBytes, type KeyObject
} from 'node:crypto'
import { ml_kem768 } from '@noble/post-quantum/ml-kem.js'

const PROTOCOL = Buffer.from('Noise_KK_25519_AESGCM_SHA256')
// A second key agreement inside the same handshake, as the Noise authors' draft for hybrid forward secrecy adds one
// (noise_hfs, revision 1). The draft's rule puts e1 right after the first DH: e, es, e1, ss, then e, ee, ekem1, se. Its
// table has e1 one place earlier. With the rule's order every key still seals exactly one thing.
const HYBRID_PROTOCOL = Buffer.from('Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256')
const X25519_SPKI = Buffer.from('302a300506032b656e032100', 'hex')
const EMPTY = new Uint8Array(0)
const INITIAL_NONCE = new Uint8Array(12)
const TAG = 16
const KEM_KEY = 1184 + TAG
const KEM_ANSWER = 1088 + TAG

export type NoiseKeyPair = { publicKey: Uint8Array; privateKey: KeyObject }
export type NoiseKeys = { send: Uint8Array; receive: Uint8Array; hash: Uint8Array }

export function noiseIdentity(identity: { agree: string; agreeKey: string }): NoiseKeyPair {
  return {
    publicKey: Buffer.from(identity.agree, 'base64url'),
    privateKey: createPrivateKey({ key: Buffer.from(identity.agreeKey, 'base64url'), format: 'der', type: 'pkcs8' })
  }
}

function ephemeral(): NoiseKeyPair {
  const { publicKey, privateKey } = generateKeyPairSync('x25519')
  return { publicKey: publicKey.export({ format: 'der', type: 'spki' }).subarray(-32), privateKey }
}

function publicX25519(bytes: Uint8Array): KeyObject {
  if (bytes.length !== 32) throw new Error('Invalid Noise public key.')
  return createPublicKey({ key: Buffer.concat([X25519_SPKI, bytes]), format: 'der', type: 'spki' })
}

export function noiseEncrypt(key: Uint8Array, nonce: Uint8Array, aad: Uint8Array, plaintext: Uint8Array): Buffer {
  const cipher = createCipheriv('aes-256-gcm', key, nonce)
  cipher.setAAD(aad)
  return Buffer.concat([cipher.update(plaintext), cipher.final(), cipher.getAuthTag()])
}

export function noiseDecrypt(key: Uint8Array, nonce: Uint8Array, aad: Uint8Array, packet: Uint8Array): Buffer {
  if (packet.length < 16) throw new Error('Incomplete Noise message.')
  const cipher = createDecipheriv('aes-256-gcm', key, nonce)
  cipher.setAAD(aad)
  cipher.setAuthTag(packet.subarray(-16))
  return Buffer.concat([cipher.update(packet.subarray(0, -16)), cipher.final()])
}

/** The Noise symmetric state for the two-flight KK patterns. Each key is mixed for the one thing it seals. */
class SymmetricState {
  constructor(private hash: Uint8Array, private chaining = hash) {}

  mixHash(bytes: Uint8Array): void {
    this.hash = createHash('sha256').update(this.hash).update(bytes).digest()
  }

  /** Mixes in a secret that both devices have, and wipes it. */
  mixKey(secret: Uint8Array): Uint8Array {
    try {
      const material = Buffer.from(hkdfSync('sha256', secret, this.chaining, EMPTY, 64))
      this.chaining = material.subarray(0, 32)
      return material.subarray(32)
    } finally { secret.fill(0) }
  }

  mixDH(local: NoiseKeyPair, remote: Uint8Array): Uint8Array {
    const shared = diffieHellman({ privateKey: local.privateKey, publicKey: publicX25519(remote) })
    if (shared.every(byte => byte === 0)) throw new Error('Invalid Noise agreement.')
    return this.mixKey(shared)
  }

  encrypt(key: Uint8Array, payload: Uint8Array): Buffer {
    const packet = noiseEncrypt(key, INITIAL_NONCE, this.hash, payload)
    this.mixHash(packet)
    return packet
  }

  decrypt(key: Uint8Array, packet: Uint8Array): Buffer {
    const plaintext = noiseDecrypt(key, INITIAL_NONCE, this.hash, packet)
    this.mixHash(packet)
    return plaintext
  }

  fork(): SymmetricState {
    return new SymmetricState(this.hash, this.chaining)
  }

  split(initiator: boolean): NoiseKeys {
    const material = Buffer.from(hkdfSync('sha256', EMPTY, this.chaining, EMPTY, 64))
    const first = material.subarray(0, 32), second = material.subarray(32)
    return { send: initiator ? first : second, receive: initiator ? second : first, hash: this.hash }
  }
}

function initialState(protocol: Uint8Array, prologue: Uint8Array, initiator: Uint8Array, responder: Uint8Array): SymmetricState {
  // Noise pads a name that fits in 32 bytes and hashes a longer one.
  const name = protocol.length <= 32 ? new Uint8Array(32) : createHash('sha256').update(protocol).digest()
  if (protocol.length <= 32) name.set(protocol)
  const state = new SymmetricState(name)
  state.mixHash(prologue)
  state.mixHash(initiator)
  state.mixHash(responder)
  return state
}

/** A flight's temporary key, the sealed part of the second key agreement when it has one, and its sealed payload. */
function readFlight(message: Uint8Array, sealed = 0): [key: Uint8Array, second: Uint8Array, payload: Uint8Array] {
  if (message.length < 32 + sealed + TAG || message.length > 65_535) throw new Error('Invalid Noise handshake message.')
  return [message.subarray(0, 32), message.subarray(32, 32 + sealed), message.subarray(32 + sealed)]
}

type Handshake = {
  message: Uint8Array
  finish(message: Uint8Array): { keys: NoiseKeys; payload: Uint8Array }
  /** Wipes the secret of an offer that will not be finished. */
  close(): void
}
type Answer = { message: Uint8Array; keys: NoiseKeys; payload: Uint8Array }

function initiate(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array, payload: Uint8Array,
  temporary: NoiseKeyPair, kem?: { publicKey: Uint8Array; secretKey: Uint8Array }): Handshake {
  const state = initialState(kem ? HYBRID_PROTOCOL : PROTOCOL, prologue, local.publicKey, remote)
  state.mixHash(temporary.publicKey)
  const key = state.mixDH(temporary, remote) // es
  const offered = kem ? state.encrypt(key, kem.publicKey) : EMPTY // e1
  const first = state.encrypt(state.mixDH(local, remote), payload) // ss
  return {
    message: Buffer.concat([temporary.publicKey, offered, first]),
    finish(message) {
      const [other, answered, last] = readFlight(message, kem ? KEM_ANSWER : 0)
      const finishing = state.fork()
      finishing.mixHash(other)
      const key = finishing.mixDH(temporary, other) // ee
      if (kem) finishing.mixKey(ml_kem768.decapsulate(finishing.decrypt(key, answered), kem.secretKey)) // ekem1
      const payload = finishing.decrypt(finishing.mixDH(local, other), last) // se
      kem?.secretKey.fill(0)
      return { keys: finishing.split(true), payload }
    },
    close() {
      kem?.secretKey.fill(0)
    }
  }
}

function answer(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array, message: Uint8Array, payload: Uint8Array,
  temporary: NoiseKeyPair, random?: Uint8Array): Answer {
  const [other, offered, first] = readFlight(message, random ? KEM_KEY : 0)
  const state = initialState(random ? HYBRID_PROTOCOL : PROTOCOL, prologue, remote, local.publicKey)
  state.mixHash(other)
  const key = state.mixDH(local, other) // es
  const kem = random && state.decrypt(key, offered) // e1
  const read = state.decrypt(state.mixDH(local, remote), first) // ss
  state.mixHash(temporary.publicKey)
  const next = state.mixDH(temporary, other) // ee
  let answered: Uint8Array = EMPTY
  if (kem) {
    const { cipherText, sharedSecret } = ml_kem768.encapsulate(kem, random)
    random?.fill(0)
    answered = state.encrypt(next, cipherText) // ekem1
    state.mixKey(sharedSecret)
  }
  const second = state.encrypt(state.mixDH(temporary, remote), payload) // se
  return { message: Buffer.concat([temporary.publicKey, answered, second]), keys: state.split(false), payload: read }
}

/** Noise KK with pre-shared public identity keys. Application data starts after the handshake. */
export function initiateNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array,
  payload = EMPTY, temporary = ephemeral()): Handshake {
  return initiate(local, remote, prologue, payload, temporary)
}

export function answerNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array, message: Uint8Array,
  payload = EMPTY, temporary = ephemeral()): Answer {
  return answer(local, remote, prologue, message, payload, temporary)
}

/**
 * Noise KK with ML-KEM-768 inside it. Someone who recorded the traffic has to break both X25519 and ML-KEM to read it. The
 * devices still prove who they are with their X25519 keys alone. `seed` and `random` are 64 and 32 fresh random bytes, which
 * are wiped once used.
 */
export function initiateHybridNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array,
  payload = EMPTY, temporary = ephemeral(), seed: Uint8Array = randomBytes(64)): Handshake {
  try {
    return initiate(local, remote, prologue, payload, temporary, ml_kem768.keygen(seed))
  } finally { seed.fill(0) }
}

export function answerHybridNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array, message: Uint8Array,
  payload = EMPTY, temporary = ephemeral(), random: Uint8Array = randomBytes(32)): Answer {
  return answer(local, remote, prologue, message, payload, temporary, random)
}
