import assert from 'node:assert/strict'
import crypto, { createCipheriv, createDecipheriv, createHash, createHmac, createPrivateKey, createPublicKey, diffieHellman, generateKeyPairSync } from 'node:crypto'
import { test } from 'node:test'
import { ml_kem768 } from '@noble/post-quantum/ml-kem.js'
import {
  answerHybridNoise, answerNoise, DeviceChannel, DeviceSessions, initiateHybridNoise, initiateNoise, makeIdentity, noiseEncrypt,
  noiseIdentity, publicKeys, signedBy, signWith
} from './.build/togle.mjs'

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

test('ML-KEM-768 makes the keys of a published NIST value', () => {
  // ACVP ML-KEM-keyGen-FIPS203, test case 26, with digests in place of its 1,184 and 2,400 byte keys.
  const keys = ml_kem768.keygen(fromHex('662F991D44C84D2580DD89393968EC2DDD33B905195C3596EC5293CD714F78CB' +
    'C843F5583D31B7593C28859DA3A127764D124352B6A7CC5B87D74FFC22894E05'))
  const digest = bytes => createHash('sha256').update(bytes).digest('hex')
  assert.equal(digest(keys.publicKey), '1d36fae0368a910719b0a7f18524d0c4d4bad9f531a6b83d1b61ad2c37e1b165')
  assert.equal(digest(keys.secretKey), 'c9080ab64d442e821563837d4212f611ee0f7cdeca271e7f9623a4c7dd2c5a6a')
})

/**
 * The handshake with ML-KEM, written a second time from docs/reach.md with only what Node has built in, ML-KEM included.
 * It plays the other device, so the two have to agree on every byte.
 */
function secondImplementation(prologue, initiator, responder) {
  const hmac = (key, ...parts) => parts.reduce((mac, part) => mac.update(part), createHmac('sha256', key)).digest()
  let hash = createHash('sha256').update('Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256').digest()
  let chaining = hash, key
  const nonce = Buffer.alloc(12)
  const state = {
    mixHash(data) { hash = createHash('sha256').update(hash).update(data).digest() },
    mixKey(secret) {
      const temporary = hmac(chaining, secret)
      chaining = hmac(temporary, Buffer.from([1]))
      key = hmac(temporary, chaining, Buffer.from([2]))
    },
    seal(text) {
      const cipher = createCipheriv('aes-256-gcm', key, nonce).setAAD(hash)
      const packet = Buffer.concat([cipher.update(text), cipher.final(), cipher.getAuthTag()])
      state.mixHash(packet)
      return packet
    },
    open(packet) {
      const cipher = createDecipheriv('aes-256-gcm', key, nonce).setAAD(hash).setAuthTag(packet.subarray(-16))
      const text = Buffer.concat([cipher.update(packet.subarray(0, -16)), cipher.final()])
      state.mixHash(packet)
      return text
    },
    split() {
      const temporary = hmac(chaining, Buffer.alloc(0))
      const first = hmac(temporary, Buffer.from([1]))
      return { first, second: hmac(temporary, first, Buffer.from([2])), hash }
    }
  }
  for (const part of [prologue, initiator, responder]) state.mixHash(part)
  return state
}
const curveKey = () => {
  const { publicKey, privateKey } = generateKeyPairSync('x25519')
  return { privateKey, publicKey: publicKey.export({ format: 'der', type: 'spki' }).subarray(-32) }
}
const agree = (own, other) => diffieHellman({ privateKey: own.privateKey,
  publicKey: createPublicKey({ key: Buffer.concat([fromHex('302a300506032b656e032100'), other]), format: 'der', type: 'spki' }) })

test('the handshake with ML-KEM agrees with a second implementation, whichever side that plays',
  { skip: typeof crypto.encapsulate !== 'function' && 'this Node has no ML-KEM of its own' }, () => {
    const local = curveKey(), peer = curveKey(), context = Buffer.from('paired device test')
    const kemHeader = generateKeyPairSync('ml-kem-768').publicKey.export({ format: 'der', type: 'spki' }).subarray(0, -1184)

    const request = initiateHybridNoise(local, peer.publicKey, context)
    assert.equal(request.message.length, 32 + 1184 + 16 + 16)
    const answering = secondImplementation(context, local.publicKey, peer.publicKey)
    const temporary = curveKey(), given = request.message.subarray(0, 32)
    answering.mixHash(given)
    answering.mixKey(agree(peer, given)) // es
    const kemKey = answering.open(request.message.subarray(32, 1232)) // e1
    answering.mixKey(agree(peer, local.publicKey)) // ss
    assert.equal(answering.open(request.message.subarray(1232)).length, 0)
    answering.mixHash(temporary.publicKey)
    answering.mixKey(agree(temporary, given)) // ee
    const sealed = crypto.encapsulate(createPublicKey({ key: Buffer.concat([kemHeader, kemKey]), format: 'der', type: 'spki' }))
    const ciphertext = answering.seal(sealed.ciphertext) // ekem1
    answering.mixKey(sealed.sharedKey)
    answering.mixKey(agree(temporary, local.publicKey)) // se
    const { keys } = request.finish(Buffer.concat([temporary.publicKey, ciphertext, answering.seal(Buffer.alloc(0))]))
    let expected = answering.split()
    assert.deepEqual([keys.send, keys.receive, keys.hash].map(String), [expected.first, expected.second, expected.hash].map(String))

    const starting = secondImplementation(context, peer.publicKey, local.publicKey)
    const own = curveKey(), kem = generateKeyPairSync('ml-kem-768')
    starting.mixHash(own.publicKey)
    starting.mixKey(agree(own, local.publicKey)) // es
    const offered = starting.seal(kem.publicKey.export({ format: 'der', type: 'spki' }).subarray(-1184)) // e1
    starting.mixKey(agree(peer, local.publicKey)) // ss
    const response = answerHybridNoise(local, peer.publicKey, context, Buffer.concat([own.publicKey, offered, starting.seal(Buffer.alloc(0))]))
    assert.equal(response.message.length, 32 + 1088 + 16 + 16)
    const theirs = response.message.subarray(0, 32)
    starting.mixHash(theirs)
    starting.mixKey(agree(own, theirs)) // ee
    starting.mixKey(crypto.decapsulate(kem.privateKey, starting.open(response.message.subarray(32, 1136)))) // ekem1
    starting.mixKey(agree(peer, theirs)) // se
    assert.equal(starting.open(response.message.subarray(1136)).length, 0)
    expected = starting.split()
    assert.deepEqual([response.keys.receive, response.keys.send, response.keys.hash].map(String),
      [expected.first, expected.second, expected.hash].map(String))
  })

test('the session keys need both the X25519 and the ML-KEM secret, and a changed byte ends the handshake', () => {
  const local = fixedKey(vector.init_static), peer = fixedKey(vector.resp_static), context = Buffer.from('paired device test')
  const mine = fixedKey(vector.init_ephemeral), theirs = fixedKey(vector.resp_ephemeral)
  const seed = Buffer.alloc(64, 1), random = Buffer.alloc(32, 2)
  const run = ({ temporary = mine, answering = theirs, secret = random } = {}) => {
    const request = initiateHybridNoise(local, peer.publicKey, context, undefined, temporary, seed)
    const response = answerHybridNoise(peer, local.publicKey, context, request.message, undefined, answering, secret)
    const { keys } = request.finish(response.message)
    assert.deepEqual(keys.send, response.keys.receive)
    assert.deepEqual(keys.receive, response.keys.send)
    return { request, response, send: keys.send.toString('hex') }
  }
  const first = run()
  assert.equal(run().send, first.send, 'the same secrets give the same keys')
  assert.notEqual(run({ secret: Buffer.alloc(32, 3) }).send, first.send, 'another ML-KEM secret under the same X25519 keys')
  assert.notEqual(run({ answering: curveKey() }).send, first.send, 'another X25519 key under the same ML-KEM secret')

  const changed = (message, at) => { const copy = Buffer.from(message); copy[at] ^= 1; return copy }
  for (const at of [0, 40, 1231, 1240])
    assert.throws(() => answerHybridNoise(peer, local.publicKey, context, changed(first.request.message, at)), `offer byte ${at}`)
  const request = initiateHybridNoise(local, peer.publicKey, context)
  const response = answerHybridNoise(peer, local.publicKey, context, request.message)
  for (const at of [0, 40, 1135, 1140]) assert.throws(() => request.finish(changed(response.message, at)), `answer byte ${at}`)
  assert.deepEqual(request.finish(response.message).keys.send, response.keys.receive, 'a changed answer leaves the true one usable')
  assert.throws(() => answerHybridNoise(peer, local.publicKey, context, initiateNoise(local, peer.publicKey, context).message), /Invalid Noise/)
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
  for (const saved of [{ peers: [null] }, { peers: [device], hybrid: [null] }, { peers: [device], hybrid: 'all' }]) {
    const sessions = new DeviceSessions({ store: { read: async () => ({ identity: device, ...saved }) } })
    await assert.rejects(sessions.load(device), /saved device encryption settings/)
  }
})

/** Two paired devices and the wire between them. The first one starts the handshake. `older` names those with an older Togle. */
function devices() {
  const identities = [makeIdentity(), makeIdentity()].sort((a, b) => a.device < b.device ? -1 : 1)
  const stores = identities.map(() => {
    const values = new Map()
    return { values, read: async name => values.get(name) ?? null, write: async (name, value) => { values.set(name, value) } }
  })
  return {
    identities, stores,
    async connect({ older = [], change = note => note } = {}) {
      const sent = [], upgrades = []
      let wire = Promise.resolve()
      const sessions = identities.map((identity, index) => {
        const other = identities[1 - index]
        return new DeviceSessions({
          store: stores[index], sign: signWith, verify: signedBy,
          scope: () => ({ identity, group: 'a group' }),
          trusted: device => device === other.device ? publicKeys(other) : undefined,
          send: async (_device, note, channel) => {
            const given = change(structuredClone(note), index)
            // An older Togle does not sign that it can do more, and does not see that the other device does.
            if (given.kind === 'noise-hello' && older.length) delete given.hybrid
            sent.push({ from: index, ...given })
            const box = channel?.seal(Buffer.from(JSON.stringify(given)))
            wire = wire.then(() => box ? void sessions[1 - index].open(box) : sessions[1 - index].receive(identity.device, given, false))
          },
          ready() {},
          upgradeChanged: (_device, required) => upgrades.push([index, required])
        })
      })
      for (const [index, session] of sessions.entries()) await session.load(identities[index].device)
      for (const [index, session] of sessions.entries()) session.greet(identities[1 - index].device)
      const channel = index => sessions[index].channel(identities[1 - index].device)
      const settle = async () => { for (let seen; seen !== wire;) { seen = wire; await seen; await new Promise(setImmediate) } }
      await settle()
      return { sessions, sent, upgrades, channel, settle, kinds: () => new Set(sent.map(note => note.kind)),
        older: index => sessions[index].olderEncryption(identities[1 - index].device),
        updateRequired: index => sessions[index].updateRequired(identities[1 - index].device),
        close: () => sessions.forEach(session => session.disconnect()) }
    },
    pins: index => stores[index].values.get('reach-session-peers')
  }
}

test('two current devices use ML-KEM, keep one session and remember each other', async () => {
  const group = devices()
  const link = await group.connect()
  assert.deepEqual(link.kinds(), new Set(['noise-hello', 'noise-hybrid-offer', 'noise-hybrid-answer', 'noise-confirm']))
  assert.ok(link.channel(0))
  assert.equal(link.channel(0).id, link.channel(1)?.id)
  for (const index of [0, 1]) {
    assert.equal(link.older(index), false)
    assert.equal(link.updateRequired(index), false)
    assert.deepEqual(group.pins(index), { identity: group.identities[index].device,
      peers: [group.identities[1 - index].device], hybrid: [group.identities[1 - index].device] })
  }
  link.close()
})

test('a device with an older Togle connects as before and is told apart', async () => {
  const group = devices()
  const link = await group.connect({ older: [1] })
  assert.deepEqual(link.kinds(), new Set(['noise-hello', 'noise-offer', 'noise-answer', 'noise-confirm']))
  assert.equal(link.channel(0).id, link.channel(1)?.id)
  assert.equal(link.older(0), true)
  assert.equal(link.updateRequired(0), false)
  assert.deepEqual(group.pins(0).hybrid, [])
  link.close()

  const updated = await group.connect()
  assert.equal(updated.kinds().has('noise-offer'), false)
  assert.equal(updated.older(0), false)
  assert.deepEqual(group.pins(0).hybrid, [group.identities[1].device])
  updated.close()
})

for (const returning of [0, 1]) {
  test(`a device that ${returning ? 'answers' : 'starts'} the handshake gets no session when it comes back with an older Togle`, async () => {
    const group = devices(), current = 1 - returning
    ;(await group.connect()).close()
    // The older Togle keeps no list of who can do more.
    const { hybrid: _hybrid, ...older } = group.pins(returning)
    group.stores[returning].values.set('reach-session-peers', older)

    const link = await group.connect({ older: [returning] })
    assert.equal(link.updateRequired(current), true)
    assert.deepEqual(link.upgrades, [[current, true]])
    assert.equal(link.channel(current), undefined)
    assert.equal(link.sent.some(note => note.from === current && note.kind !== 'noise-hello'), false, 'no offer and no answer')
    // Its roster still says that it supports fresh keys, which does not undo this.
    link.sessions[current].observeBook(group.identities[returning].device, true)
    assert.equal(link.updateRequired(current), true)
    link.close()

    const updated = await group.connect()
    assert.equal(updated.updateRequired(current), false)
    assert.equal(updated.channel(0).id, updated.channel(1)?.id)
    updated.close()
  })
}

test('a relay can neither talk two devices out of ML-KEM nor disturb them with an old message', async () => {
  const group = devices()
  const forged = await group.connect({ change: note => note.kind === 'noise-hello' ? { ...note, hybrid: note.signature } : note })
  assert.deepEqual(forged.kinds(), new Set(['noise-hello']), 'a hello with a wrong signature starts nothing')
  forged.close()

  const lowered = await group.connect({ change: note =>
    note.kind === 'noise-hybrid-offer' ? { ...note, kind: 'noise-offer', message: 'A'.repeat(64) } : note })
  assert.deepEqual(lowered.kinds(), new Set(['noise-hello', 'noise-offer']), 'an offer of the older kind gets no answer')
  assert.equal(lowered.channel(1), undefined)
  lowered.close()

  const link = await group.connect()
  const [first, second] = group.identities, id = link.channel(0).id
  const token = Buffer.alloc(16, 7).toString('base64url')
  const old = { kind: 'noise-hello', token, signature: signWith(second, 'togle-reach-noise-hello-v1', ['a group', second.device, first.device, token]) }
  await link.sessions[0].receive(second.device, old, false)
  await link.settle()
  assert.equal(link.updateRequired(0), false)
  assert.equal(link.channel(0).id, id)
  link.close()
})
