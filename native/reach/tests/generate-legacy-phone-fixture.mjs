// Build test/rolldown.config.mjs before running this generator. All inputs are public fixture values.
import assert from 'node:assert/strict'
import { createPrivateKey, createPublicKey } from 'node:crypto'
import { Book, deviceId, issuePass, issueRelayPass, publicKeys } from '../../../test/.build/togle.mjs'
import { Reach } from '../../../test/.build/phone-reach.mjs'

const issuedAt = Date.UTC(2026, 0, 1)
const account = 'fixture-account'
const relay = 'wss://relay.example.invalid/v1'
const scope = `native-dev|https://account.example.invalid|${relay}`

function identity(firstByte) {
  function key(prefix, value) {
    const der = Buffer.concat([Buffer.from(prefix, 'hex'), Buffer.alloc(32, value)])
    const privateKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
    const publicKey = createPublicKey(privateKey).export({ format: 'der', type: 'spki' }).subarray(-32)
    return [publicKey.toString('base64url'), der.toString('base64url')]
  }
  const [sign, signKey] = key('302e020100300506032b657004220420', firstByte)
  const [agree, agreeKey] = key('302e020100300506032b656e04220420', firstByte + 1)
  return { device: deviceId(sign, agree), sign, agree, signKey, agreeKey }
}

const manager = identity(1)
const phone = identity(3)
const removed = identity(5)
const revoked = Book.start(manager, 'Fixture manager', undefined, issuedAt)
  .remove(manager, phone.device, issuedAt + 1)
const differentLease = issuePass(manager, { ...publicKeys(phone), name: 'Fixture phone', role: 'phone' }, issuedAt + 1)
async function legacyBook(role) {
  const book = Book.start(manager, 'Fixture manager', undefined, issuedAt)
  const member = issuePass(manager, { ...publicKeys(phone), name: 'Fixture phone', role }, issuedAt)
  assert.ok(book.add(member, issuedAt))
  book.remove(manager, removed.device, issuedAt)

  let record
  const reach = new Reach({
    kind: 'phone', name: () => 'Fixture phone', courier: relay, deviceSessions: false,
    store: { read: async () => null, write: async (name, value) => {
      assert.equal(name, 'reach-book')
      record = value
    } }
  })
  // Use the Expo storage writer without starting a connection.
  await reach.saveBook(book, issueRelayPass(manager, account, member))
  return record
}

console.log(JSON.stringify({
  now: issuedAt + 1,
  scope,
  account,
  identity: phone,
  membership: await legacyBook('phone'),
  wrongRole: await legacyBook('server'),
  removed: removed.device,
  revoked,
  mismatchedRelayPass: issueRelayPass(manager, account, differentLease),
}, null, 2))
