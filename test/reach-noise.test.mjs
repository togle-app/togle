import assert from 'node:assert/strict'
import { createPrivateKey, createPublicKey } from 'node:crypto'
import { test } from 'node:test'
import { answerNoise, DeviceChannel, DeviceSessions, initiateNoise, makeIdentity, noiseEncrypt, noiseIdentity } from './.build/togle.mjs'

// Published Noise_KK_25519_AESGCM_SHA256 test keys and vector.
// https://github.com/haskell-cryptography/cacophony/blob/master/vectors/cacophony.txt
const vector = {
  "init_prologue": "4a6f686e2047616c74",
  "init_static": "e61ef9919cde45dd5f82166404bd08e38bceb5dfdfded0a34c8df7ed542214d1",
  "init_ephemeral": "893e28b9dc6ca8d611ab664754b8ceb7bac5117349a4439a6b0569da977c464a",
  "resp_static": "4a3acbfdb163dec651dfa3194dece676d437029c62a408b4c5ea9114246e4893",
  "resp_ephemeral": "bbdb4cdbd309f1a1f2e1456967fe288cadd6f712d65dc7b7793d5e63da6b375b",
  "handshake_hash": "c03693acd830588fac76dd414c9e100e8c601d27511de855100239f7705fa3f2",
  "messages": [
    {
      "payload": "4c756477696720766f6e204d69736573",
      "ciphertext": "ca35def5ae56cec33dc2036731ab14896bc4c75dbb07a61f879f8e3afa4c79448564738a841228e693caeec4c497a8bd562231c3e51a1f03c4fd45dfe3a67870"
    },
    {
      "payload": "4d757272617920526f746862617264",
      "ciphertext": "95ebc60d2b1fa672c1f46a8aa265ef51bfe38e7ccb39ec5be34069f144808843b94504c4d83506f5dd2568b68490eba8ed6f9cf2cca194a273c56d7ae3c558"
    },
    {
      "payload": "462e20412e20486179656b",
      "ciphertext": "6a5c10a201d4e3a08f79f64949e55731f774913a4d949bda3fcebf"
    },
    {
      "payload": "4361726c204d656e676572",
      "ciphertext": "4e8a1bf06926fdd74e2f516e2b0c11cc1dc3387fadeb75389d4342"
    }
  ]
}

const fromHex = hex => Buffer.from(hex, 'hex')
function fixedKey(hex) {
  const prefix = fromHex('302e020100300506032b656e04220420')
  const privateKey = createPrivateKey({ key: Buffer.concat([prefix, fromHex(hex)]), format: 'der', type: 'pkcs8' })
  return { privateKey, publicKey: createPublicKey(privateKey).export({ format: 'der', type: 'spki' }).subarray(-32) }
}

test('the Noise KK handshake and both split keys match the published vector', () => {
  const local = fixedKey(vector.init_static), peer = fixedKey(vector.resp_static)
  const prologue = fromHex(vector.init_prologue)
  const [first, second, initiatorRecord, responderRecord] = vector.messages
  const request = initiateNoise(local, peer.publicKey, prologue, fromHex(first.payload), fixedKey(vector.init_ephemeral))
  assert.equal(request.message.toString('hex'), first.ciphertext)
  const response = answerNoise(peer, local.publicKey, prologue, request.message, fromHex(second.payload), fixedKey(vector.resp_ephemeral))
  assert.equal(response.message.toString('hex'), second.ciphertext)
  assert.equal(response.payload.toString('hex'), first.payload)
  const { keys, payload } = request.finish(response.message)
  assert.equal(payload.toString('hex'), second.payload)
  assert.equal(keys.hash.toString('hex'), vector.handshake_hash)
  assert.deepEqual(keys.send, response.keys.receive)
  assert.deepEqual(keys.receive, response.keys.send)
  const firstNonce = Buffer.alloc(12), aad = Buffer.alloc(0)
  assert.equal(noiseEncrypt(keys.send, firstNonce, aad, fromHex(initiatorRecord.payload)).toString('hex'), initiatorRecord.ciphertext)
  assert.equal(noiseEncrypt(keys.receive, firstNonce, aad, fromHex(responderRecord.payload)).toString('hex'), responderRecord.ciphertext)
})

test('a device session opens reordered records once and rejects records from its previous handshake', () => {
  const alice = makeIdentity(), bob = makeIdentity()
  const first = noiseIdentity(alice), second = noiseIdentity(bob)
  const context = Buffer.from('paired device test')
  const connect = () => {
    const request = initiateNoise(first, second.publicKey, context)
    const response = answerNoise(second, first.publicKey, context, request.message)
    return [
      new DeviceChannel(request.finish(response.message).keys, alice.device, bob.device),
      new DeviceChannel(response.keys, bob.device, alice.device)
    ]
  }
  const [sender, receiver] = connect()
  const one = sender.seal(Buffer.from('one')), two = sender.seal(Buffer.from('two'))
  assert.equal(receiver.open(two).toString(), 'two')
  assert.equal(receiver.open(one).toString(), 'one')
  assert.throws(() => receiver.open(two), /already arrived/)
  const three = sender.seal(Buffer.from('three'))
  const authenticated = Buffer.from(three.box, 'base64url')
  authenticated[authenticated.length - 1] ^= 1
  assert.throws(() => receiver.open({ ...three, box: authenticated.toString('base64url') }))
  assert.equal(receiver.open(three).toString(), 'three', 'failed authentication leaves the counter available')

  const [newSender, newReceiver] = connect()
  assert.notEqual(newReceiver.id, receiver.id)
  assert.throws(() => newReceiver.open(three), /different encryption session/)
  assert.equal(newReceiver.open(newSender.seal(Buffer.from('fresh connection'))).toString(), 'fresh connection')
})

test('unreadable peer capabilities cannot fall back to the older encryption protocol', async () => {
  const { device } = makeIdentity()
  const sessions = new DeviceSessions({ store: { read: async () => ({ identity: device, peers: [null] }) } })
  await assert.rejects(sessions.load(device), /saved device encryption settings/)
})
