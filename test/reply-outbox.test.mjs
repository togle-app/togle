import assert from 'node:assert/strict'
import { test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { OUTBOX_FILE, RemoteReplyRefused, ReplyOutbox } from './.build/togle.mjs'

const device = 'a'.repeat(22)
const task = 'hermes:report'
const first = { what: 'send-message', id: 'a'.repeat(24), task, text: 'Run the checks', quote: 'Ready to proceed?' }
const second = { ...first, id: 'b'.repeat(24), text: 'Include the result' }

function store() {
  let saved = null
  return {
    read: async file => { assert.equal(file, OUTBOX_FILE); return structuredClone(saved) },
    write: async (file, data) => { assert.equal(file, OUTBOX_FILE); saved = structuredClone(data) },
    remove: async () => { saved = null }
  }
}

test('replies survive a restart offline and drain in order when the host is ready', async t => {
  let now = 1000
  let readiness = 'wait'
  const disk = store()
  const received = []
  let acknowledge
  const send = async (to, message) => {
    assert.equal(to, device)
    received.push(message)
    if (received.length === 1) await new Promise(resolve => { acknowledge = resolve })
    return 'queued'
  }
  const open = async () => {
    const queue = new ReplyOutbox(disk, () => now, () => {}, () => readiness, send)
    t.after(() => queue.stop())
    await queue.load()
    return queue
  }
  const offline = await open()
  await offline.add(device, first)
  await offline.add(device, second)
  await offline.add(device, first)
  offline.stop()
  const restarted = await open()
  restarted.wake(device)
  await setImmediate()
  assert.deepEqual(received, [])
  assert.deepEqual(restarted.list(device, task).map(reply => [reply.id, reply.state]), [[first.id, 'waiting'], [second.id, 'waiting']])

  readiness = 'ready'
  now += 48 * 60 * 60_000
  restarted.wake(device)
  await setImmediate()
  assert.deepEqual(received, [{ ...first, createdAt: now }])
  assert.deepEqual(restarted.list(device, task).map(reply => reply.state), ['sending', 'waiting'])
  await assert.rejects(restarted.remove(device, first.id), /finish sending/)
  acknowledge()
  await setImmediate()
  assert.deepEqual(received, [first, second].map(reply => ({ ...reply, createdAt: now })))
  assert.deepEqual(restarted.list(device, task), [])
  assert.deepEqual(await disk.read(OUTBOX_FILE), [])
})

test('a transport failure keeps the original request for deduplication on restart', async t => {
  let now = 1000
  const disk = store()
  const attempts = []
  const open = async () => {
    const queue = new ReplyOutbox(disk, () => now, () => {}, () => 'ready', async (_to, message) => {
      attempts.push(message)
      if (attempts.length === 1) throw new Error('Transport timed out')
      return 'sent'
    })
    t.after(() => queue.stop())
    await queue.load()
    return queue
  }
  const firstRun = await open()
  await firstRun.add(device, first)
  await setImmediate()
  assert.equal(firstRun.list(device, task)[0].state, 'waiting')
  firstRun.stop()
  now += 60_000
  const secondRun = await open()
  secondRun.wake(device)
  await setImmediate()
  assert.deepEqual(attempts, [{ ...first, createdAt: 1000 }, { ...first, createdAt: 1000 }])
  assert.deepEqual(secondRun.list(device, task), [])
})

test('a previously attempted reply stays ahead of messages queued afterward', async t => {
  let readiness = 'wait'
  const sent = []
  const queue = new ReplyOutbox(store(), () => 2000, () => {}, () => readiness, async (_to, message) => {
    sent.push(message)
    return 'sent'
  })
  t.after(() => queue.stop())
  await queue.load()
  await queue.add(device, second)
  await queue.add(device, first, 1000)
  readiness = 'ready'
  queue.wake(device)
  await setImmediate()
  assert.deepEqual(sent, [{ ...first, createdAt: 1000 }, { ...second, createdAt: 2000 }])
})

test('a host confirmation is visible as the saved reply leaves the queue', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 1000 })
  const disk = store()
  const snapshots = []
  const host = Promise.withResolvers()
  const queue = new ReplyOutbox(disk, Date.now, () => {
    snapshots.push({ pending: queue.list(), confirmations: queue.confirmations() })
  }, () => 'ready', () => host.promise)
  t.after(() => queue.stop())
  await queue.load()
  await queue.add(device, first)
  await setImmediate()
  assert.deepEqual(queue.confirmations(), [])

  host.resolve('queued')
  await setImmediate()
  const confirmation = { device, task, id: first.id, delivery: 'queued', at: 1000 }
  assert.deepEqual(snapshots.find(snapshot => !snapshot.pending.length), { pending: [], confirmations: [confirmation] })
  assert.deepEqual(await disk.read(OUTBOX_FILE), [])
  t.mock.timers.tick(29_999)
  assert.deepEqual(queue.confirmations(), [confirmation])
  t.mock.timers.tick(1)
  assert.deepEqual(snapshots.at(-1), { pending: [], confirmations: [] })
})

test('a host refusal and revoked access are shown without retrying and can be removed', async t => {
  let readiness = 'wait'
  const received = []
  const queue = new ReplyOutbox(store(), () => 1000, () => {}, () => readiness, async (_to, message) => {
    received.push(message)
    throw new RemoteReplyRefused('The runner refused the reply.')
  })
  t.after(() => queue.stop())
  await queue.load()
  await queue.add(device, first)
  readiness = 'ready'
  queue.wake(device)
  await setImmediate()
  assert.equal(queue.list(device, task)[0]?.error, 'The runner refused the reply.')
  readiness = 'denied'
  await queue.add(device, second)
  await setImmediate()
  assert.equal(received.length, 1)
  assert.deepEqual(queue.list(device, task).map(reply => reply.state), ['failed', 'failed'])
  await queue.remove(device, second.id)
  assert.deepEqual(queue.list(device, task).map(reply => reply.id), [first.id])
})

test('the reviewed sign-in survives queue storage, deduplication and delivery after restart', async t => {
  let ready = false
  const disk = store()
  const received = []
  const work = { ...first, ifLogin: 'a'.repeat(32) }
  const open = async () => {
    const q = new ReplyOutbox(disk, () => 2000, () => {}, () => ready ? 'ready' : 'wait',
      async (_device, message) => { received.push(message); return 'sent' })
    t.after(() => q.stop())
    await q.load()
    return q
  }
  const queue = await open()
  await queue.add(device, work)
  await assert.rejects(queue.add(device, { ...work, ifLogin: 'b'.repeat(32) }), /Compose/)
  await assert.rejects(queue.add(device, { ...second, ifLogin: 'invalid' }), /queued/)
  assert.equal(queue.list()[0].ifLogin, undefined)
  queue.stop()
  const next = await open()
  ready = true
  next.wake(device)
  await setImmediate()
  assert.deepEqual(received, [{ ...work, createdAt: 2000 }])
  assert.deepEqual(next.list(), [])
})
