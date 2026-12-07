import {
  createCipheriv, createDecipheriv, createHash, createPrivateKey, createPublicKey, diffieHellman,
  generateKeyPairSync, hkdfSync, type KeyObject
} from 'node:crypto'

const PROTOCOL = Buffer.from('Noise_KK_25519_AESGCM_SHA256')
const X25519_SPKI = Buffer.from('302a300506032b656e032100', 'hex')
const EMPTY = new Uint8Array(0)
const INITIAL_NONCE = new Uint8Array(12)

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

/** The Noise symmetric state for the two-flight KK pattern. Each flight mixes a new key before its one payload. */
class SymmetricState {
  constructor(private hash: Uint8Array, private chaining = hash) {}

  mixHash(bytes: Uint8Array): void {
    this.hash = createHash('sha256').update(this.hash).update(bytes).digest()
  }

  mixDH(local: NoiseKeyPair, remote: Uint8Array): Uint8Array {
    const shared = diffieHellman({ privateKey: local.privateKey, publicKey: publicX25519(remote) })
    try {
      if (shared.every(byte => byte === 0)) throw new Error('Invalid Noise agreement.')
      const material = Buffer.from(hkdfSync('sha256', shared, this.chaining, EMPTY, 64))
      this.chaining = material.subarray(0, 32)
      return material.subarray(32)
    } finally { shared.fill(0) }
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

function initialState(prologue: Uint8Array, initiator: Uint8Array, responder: Uint8Array): SymmetricState {
  const name = new Uint8Array(32)
  name.set(PROTOCOL)
  const state = new SymmetricState(name)
  state.mixHash(prologue)
  state.mixHash(initiator)
  state.mixHash(responder)
  return state
}

function readFlight(message: Uint8Array): Uint8Array {
  if (message.length < 48 || message.length > 65_535) throw new Error('Invalid Noise handshake message.')
  return message.subarray(0, 32)
}

/** Noise KK with pre-shared public identity keys. Application data starts after the handshake. */
export function initiateNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array,
  payload = EMPTY, temporary = ephemeral()) {
  const state = initialState(prologue, local.publicKey, remote)
  state.mixHash(temporary.publicKey)
  state.mixDH(temporary, remote) // es
  const first = state.encrypt(state.mixDH(local, remote), payload) // ss
  return {
    message: Buffer.concat([temporary.publicKey, first]),
    finish(message: Uint8Array): { keys: NoiseKeys; payload: Uint8Array } {
      const other = readFlight(message)
      const finishing = state.fork()
      finishing.mixHash(other)
      finishing.mixDH(temporary, other) // ee
      const payload = finishing.decrypt(finishing.mixDH(local, other), message.subarray(32)) // se
      return { keys: finishing.split(true), payload }
    }
  }
}

export function answerNoise(local: NoiseKeyPair, remote: Uint8Array, prologue: Uint8Array, message: Uint8Array,
  payload = EMPTY, temporary = ephemeral()): { message: Uint8Array; keys: NoiseKeys; payload: Uint8Array } {
  const other = readFlight(message)
  const state = initialState(prologue, remote, local.publicKey)
  state.mixHash(other)
  state.mixDH(local, other) // es
  const read = state.decrypt(state.mixDH(local, remote), message.subarray(32)) // ss
  state.mixHash(temporary.publicKey)
  state.mixDH(temporary, other) // ee
  const second = state.encrypt(state.mixDH(temporary, remote), payload) // se
  return { message: Buffer.concat([temporary.publicKey, second]), keys: state.split(false), payload: read }
}
