import assert from 'node:assert/strict'
import { test } from 'node:test'
import { TaskDelivery } from './.build/togle.mjs'

test('task delivery negotiates per peer and reuses a legacy packet after reconnect until acknowledged', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const delivery = new TaskDelivery()
  const sent = []
  const relay = Promise.withResolvers()
  t.after(() => { delivery.clear(); relay.resolve() })

  const transmit = async box => { sent.push(box); return relay.promise }
  const seal = (stamp, previous) => previous ?? { box: 'sealed message', stamp }
  await delivery.send('older reader', seal, async box => { sent.push(box) }, () => true)
  assert.equal(sent[0].stamp, undefined)

  delivery.advertise('reader', true)
  const sending = delivery.send('reader', seal, transmit, () => true)
  const original = sent[1]
  assert.equal(original.stamp.sequence, 1)
  delivery.suspend('reader')
  t.mock.timers.tick(800)
  assert.equal(sent.length, 2)
  delivery.advertise('reader', true)
  assert.equal(sent[2], original)

  let confirmed = false
  void sending.then(() => { confirmed = true })
  delivery.confirm('older reader', original.stamp)
  delivery.confirm('reader', { ...original.stamp, sequence: 2 })
  await Promise.resolve()
  assert.equal(confirmed, false)
  delivery.confirm('reader', original.stamp)
  await sending
  assert.equal(confirmed, true)
  delivery.suspend('reader')
  delivery.advertise('reader', true)
  assert.equal(sent.length, 3)

  let allowed = true
  const acceptAtRelay = async box => { sent.push(box) }
  await delivery.send('reader', seal, acceptAtRelay, () => allowed)
  const next = sent[3].stamp
  assert.deepEqual(next, { stream: original.stamp.stream, sequence: 2 })
  delivery.advertise('other reader', true)
  await delivery.send('other reader', seal, acceptAtRelay, () => true)
  const other = sent[4].stamp
  assert.equal(other.sequence, 1)
  assert.notEqual(other.stream, next.stream)

  // The relay accepted both notes. They remain pending until receipt, expiry or revocation.
  delivery.suspend()
  allowed = false
  delivery.advertise('reader', true)
  assert.equal(sent.length, 5)
  t.mock.timers.tick(15_000)
  delivery.advertise('other reader', true)
  assert.equal(sent.length, 5)
})

test('task delivery distinguishes reordered updates from replays', () => {
  const recipient = new TaskDelivery()
  const stamp = sequence => ({ stream: 's'.repeat(16), sequence })
  assert.deepEqual(recipient.receive('host', stamp(2)), { delivery: stamp(2), first: true })
  assert.deepEqual(recipient.receive('host', stamp(1)), { delivery: stamp(1), first: true })
  recipient.suspend('host')
  assert.deepEqual(recipient.receive('host', stamp(2)), { delivery: stamp(2), first: false })
  assert.equal(recipient.receive('host', stamp(130))?.first, true)
  assert.equal(recipient.receive('host', stamp(2)), undefined)
  assert.equal(recipient.receive('another host', stamp(2))?.first, true)
})

test('the device mailbox holds a result while its peer is away and replays it under the next connection', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const delivery = new TaskDelivery()
  const sent = []
  let allowed = true
  let session = 0
  t.after(() => delivery.clear())

  const send = async stamp => { sent.push({ stamp, session }) }
  const current = () => allowed
  assert.equal(delivery.mail('controller', send, current), false, 'older clients keep the direct send')
  delivery.advertiseMailbox('controller', true)
  delivery.suspend('controller')
  assert.equal(delivery.mail('controller', send, current), true)
  t.mock.timers.tick(800)
  assert.deepEqual(sent, [], 'there is no box for an offline peer yet')

  session = 1
  delivery.advertise('controller', true, true)
  assert.equal(sent.length, 1)
  const first = sent[0]
  const report = { at: 3, confirm() {} }
  const seal = stamp => ({ box: 'later task report', stamp })
  await delivery.send('controller', seal, async box => {
    delivery.confirm('controller', box.stamp, report.at)
  }, current, { replay: true, report })
  delivery.suspend('controller')
  session = 2
  delivery.advertise('controller', true, true)
  assert.deepEqual(sent[1], { stamp: first.stamp, session: 2 }, 'a task report receipt does not remove a different message')
  delivery.confirm('controller', first.stamp)
  delivery.suspend('controller')
  delivery.advertise('controller', true)
  assert.equal(sent.length, 2)

  delivery.suspend('controller')
  assert.equal(delivery.mail('controller', send, current), true)
  allowed = false
  delivery.advertise('controller', true)
  assert.equal(sent.length, 2, 'revoked permission discards queued content')
})
