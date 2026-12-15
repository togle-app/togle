// How a host checks and confirms an action another device asks of it, over the Cloudflare test relay: it asks the relay whether the
// sender is online while it saves a receipt, it waits for both answers, and a reply lost on the way is settled by the saved receipt.
import assert from 'node:assert/strict'
import { mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { PhoneMessageNotDispatched } from './.build/togle.mjs'
import { Tasks, cloudflareWorld, memoryStore, observeNotes, shareFolder, signedIn, until } from './host-harness.mjs'

const folderFor = async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-actions-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  return folder
}

// Pairing can finish before the new controller has received the host's task list.
async function waitForTask(viewer, host, key) {
  const device = host.state().me.device
  await until(() => viewer.remoteTasks().some(peer => peer.device === device && peer.online &&
    peer.tasks.some(task => task.key === key)), 'the shared task on the connected host')
}

test('device activity redacts credentials before storage, display and notifications', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks(), store = memoryStore()
  const acted = []
  const host = await device('Host', 'computer', { account: signedIn('test-activity'), tasks, store })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the host to connect')
  await host.setActOnThis(true)
  const viewer = await device('Laptop DB_PASSWORD=fixture-name', 'computer')
  await add(host, viewer, true)
  host.on('acted', entry => acted.push(entry))
  const task = tasks.tasks[0]
  task.title = 'Review API_KEY=fixture-title\nSecond line'
  const request = task.pending[0]
  request.command = 'deploy --token fixture-value DB_PASSWORD=fixture-command'
  await waitForTask(viewer, host, task.key)
  await viewer.act(host.state().me.device, { what: 'refuse', task: task.key, request: request.id })
  assert.equal(acted.length, 1)
  assert.deepEqual(host.state().acted, acted)
  assert.deepEqual(await store.read('reach-acted'), acted)
  assert.match(acted[0].what, /^Refused /)
  assert.match(acted[0].what, /Review/)
  assert.doesNotMatch(acted[0].name + acted[0].what, /fixture-|[\r\n]/)
  assert.equal(request.command.includes('fixture-command'), true, 'the local task is unchanged')
})

test('device activity upgrades old records without surfacing private or malformed fields', async t => {
  const { device } = await cloudflareWorld(t)
  const store = memoryStore()
  const record = { device: 'a'.repeat(22), name: 'Laptop', at: Date.now(), what: 'Stopped Test DB_PASSWORD=fixture-old' }
  await store.write('reach-acted', [null, { ...record, extra: 'fixture-extra' }, { ...record, what: {} }])
  const host = await device('Host', 'computer', { store })
  const entries = host.state().acted
  assert.equal(entries.length, 1)
  assert.equal(entries[0].device, record.device)
  assert.match(entries[0].what, /^Stopped Test /)
  assert.doesNotMatch(JSON.stringify(entries), /fixture-/)
  assert.deepEqual(await store.read('reach-acted'), entries)
})

test('a slow activity cleanup never holds up startup or overwrites a newer event', async t => {
  const { device, add } = await cloudflareWorld(t)
  const store = memoryStore(), tasks = new Tasks()
  const release = Promise.withResolvers()
  t.after(() => release.resolve())
  const old = { at: Date.now(), device: 'b'.repeat(22), name: 'Desk', what: 'Stopped DB_PASSWORD=fixture' }
  await store.write('reach-acted', [old])
  const save = store.write
  let writing = false
  store.write = async (name, entries) => {
    if (name === 'reach-acted' && !writing) { writing = true; await release.promise }
    return save(name, entries)
  }
  let host
  const starting = device('Host', 'computer', { tasks, store, account: signedIn('test-activity-delay') }).then(value => { host = value })
  try {
    await until(() => writing, 'the cleanup to start')
    await until(() => host, 'startup while the cleanup write is held', 500)
    await host.connectAccount()
    await host.setActOnThis(true)
    const laptop = await device('Laptop', 'computer')
    await add(host, laptop, true)
    await waitForTask(laptop, host, tasks.tasks[0].key)
    const stopped = laptop.act(host.state().me.device, { what: 'stop', task: tasks.tasks[0].key })
    await until(() => host.state().acted.length === 2, 'the new event')
    release.resolve()
    await stopped
    assert.deepEqual(await store.read('reach-acted'), host.state().acted)
    assert.doesNotMatch(JSON.stringify(host.state().acted), /fixture/)
  } finally { release.resolve(); await starting }
})

test('a refusal lost during a reconnect reaches the phone without repeating its action', { timeout: 15_000 }, async t => {
  const noteOf = observeNotes(t)
  let lost
  let hostId
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const packet = noteOf(box)
      const result = packet?.kind === 'mail' ? packet.message : packet
      if (!lost && box.from === hostId && result?.kind === 'acted' && result.ok === false) {
        lost = packet
        reply()
        return
      }
      forward()
      reply()
    }
  })
  const folder = await folderFor(t)
  const tasks = new Tasks()
  const task = { ...tasks.tasks[2], folder, state: 'working', pending: [] }
  tasks.tasks = [task]
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  let attempts = 0
  tasks.stop = async () => {
    attempts++
    throw new Error('The agent did not accept Stop.')
  }
  const owner = await device('Group manager', 'computer', { account: signedIn('token-mailbox') })
  await owner.connectAccount()
  const host = await device('Action host', 'server', { tasks })
  const phone = await device('Chat phone', 'phone')
  await add(owner, host)
  await add(owner, phone)
  hostId = host.state().me.device
  await shareFolder(host, folder)
  await host.setDeviceControl(phone.state().me.device, true)
  await until(() => phone.remoteTasks().some(peer => peer.device === hostId && peer.tasks.some(row => row.canStop)), 'the phone can stop the task')

  const outcome = phone.act(hostId, { what: 'stop', task: task.key }).then(
    () => 'confirmed', error => error.message,
  )
  await until(() => lost, 'the rejected action result to be lost')
  relay.dropAll()
  let result
  outcome.then(value => { result = value })
  await until(() => result, 'the same refusal to arrive on the new connection', 4000)
  assert.equal(result, 'The agent did not accept Stop.')
  assert.equal(attempts, 1)
})

test('a remote action checks the relay while saving its receipt and waits for both results', { timeout: 15_000 }, async t => {
  // The relay's answer to the host's question "is this sender online" can be held here.
  const questions = []
  let holdFor
  const { device, add } = await cloudflareWorld(t, {
    devices: (frame, answer, member) => {
      if (member.device !== holdFor) return
      questions.push({ frame, answer })
      return false
    }
  })
  const folder = await folderFor(t)
  const store = memoryStore()
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = folder
  const host = await device('Action host', 'computer', { account: signedIn('token-action-checks'), tasks, store })
  await host.connectAccount()
  await shareFolder(host, folder)
  const controller = await device('Action controller', 'computer', {})
  await add(host, controller, true)
  const hostId = host.state().me.device
  const task = tasks.tasks[0].key
  await until(() => controller.remoteTasks().some(peer => peer.device === hostId && peer.tasks.some(item => item.key === task)), 'the shared task')

  let dropped = false
  const sendFromHost = host.send
  t.mock.method(host, 'send', (device, note, ...args) => {
    if (!dropped && note.kind === 'acted' && note.ok) {
      dropped = true
      return Promise.resolve()
    }
    return sendFromHost.call(host, device, note, ...args)
  })
  const sendFromController = t.mock.method(controller, 'send')

  const writing = Promise.withResolvers(), finishWrite = Promise.withResolvers()
  const write = store.write
  store.write = async (name, value) => {
    if (name === 'reach-action-receipts') { writing.resolve(); await finishWrite.promise }
    await write(name, value)
  }
  try {
    const act = { what: 'stop', task }
    const sender = controller.state().me.device
    holdFor = hostId
    const first = controller.act(hostId, act)
    void first.catch(() => undefined)
    await writing.promise
    const asked = await until(() => questions[0], 'the relay check to arrive while the receipt write is held', 2000)
    assert.deepEqual(questions.map(question => question.frame.device), [sender], 'the host asks the relay for this sender only')
    asked.answer()
    await until(() => !host.link.waiting.has(asked.frame.id), 'the host to receive the relay reply')
    assert.deepEqual(tasks.done, [], 'an online sender still needs a durable receipt')
    finishWrite.resolve()
    await first
    assert.equal(dropped, true, 'the first successful receipt was lost')
    const requests = sendFromController.mock.calls.map(call => call.arguments[1]).filter(note => note.kind === 'act' || note.kind === 'act-receipt')
    assert.deepEqual(requests.map(note => note.kind), ['act', 'act-receipt'])
    assert.equal(requests[1].n, requests[0].n)
    assert.deepEqual(tasks.done, [['stop', task]])

    questions.length = 0
    const denied = assert.rejects(controller.act(hostId, act), /unavailable/)
    void denied.catch(() => undefined)
    const offline = await until(() => questions[0], 'the second relay check', 2000)
    await until(async () => (await store.read('reach-action-receipts'))?.length === 2, 'the second receipt to be saved')
    assert.deepEqual(tasks.done, [['stop', task]], 'a saved receipt still needs a relay reply')
    offline.answer([{ device: sender, kind: 'computer', online: false }])
    await denied
    assert.deepEqual(tasks.done, [['stop', task]])
  } finally {
    finishWrite.resolve()
    holdFor = undefined
  }
})

test('a disconnect saves an unconfirmed desktop reply and its retry uses the host receipt', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  let hostId, ownerId
  let holdReceipts = true
  const held = []
  const { relay, device, add } = await cloudflareWorld(t, {
    // The relay accepts the host's receipts and then loses them on the way to the desktop.
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (holdReceipts && box.from === hostId && box.to === ownerId && note?.kind === 'acted' && note.ok) { held.push(note); reply(); return }
      forward()
      reply()
    }
  })
  const folder = await folderFor(t)
  const store = memoryStore()
  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, state: 'working', pending: [] }
  tasks.tasks = [task]
  tasks.phone = {
    detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  const delivered = []
  tasks.phoneMessage = async (_task, text) => {
    if (text === 'Reject this reply') throw new PhoneMessageNotDispatched('The agent refused the reply.')
    delivered.push(text)
    return 'sent'
  }
  const owner = await device('Action desktop', 'computer', { account: signedIn('token-action-reconnect') })
  const hostOptions = { tasks, store }
  const host = await device('Action server', 'server', hostOptions)
  await owner.connectAccount()
  await add(owner, host)
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: owner.state().me.device })
  hostId = host.state().me.device
  ownerId = owner.state().me.device
  const summary = () => owner.remoteTasks().find(peer => peer.device === hostId)
  await until(() => summary()?.tasks.some(row => row.canSend), 'the shared conversation')

  const attempts = []
  const send = owner.send.bind(owner)
  const relayReply = Promise.withResolvers()
  let holdRelayReply = false, relayReplied = false
  owner.send = (device, note, ...rest) => {
    if (device === hostId && note.kind === 'act' && note.act.what === 'send-message') attempts.push(note.act)
    const sent = send(device, note, ...rest)
    if (!holdRelayReply || device !== hostId || note.kind !== 'act' || note.act.what !== 'stop') return sent
    return sent.then(() => { relayReplied = true; return relayReply.promise })
  }
  const stop = { what: 'stop', task: task.key }
  let outcome
  void owner.act(hostId, stop).then(() => { outcome = 'confirmed' }, error => { outcome = error.message })
  const message = { what: 'send-message', id: 'c'.repeat(24), task: task.key, text: 'Report the checks', quote: 'The local run is complete.', createdAt: Date.now() }
  try {
    const reply = owner.sendReply(hostId, message).then(value => ({ value }), error => ({ error }))
    await until(() => held.length === 2 && owner.link.waiting.size === 0, 'both host receipts to be held after relay acceptance')
    assert.deepEqual(tasks.done, [['stop', task.key]])
    assert.deepEqual(delivered, [message.text])
    assert.equal(outcome, undefined)
    assert.deepEqual(owner.queuedReplies(hostId), [], 'a live send stays on the direct path')
    // The connection drops before either receipt arrives. A control that the relay forwarded waits for the reconnect and is then
    // confirmed by the host's receipt, without running again. A reply is not a control: it is queued, and after the reconnect the
    // desktop asks the host for its receipt instead of sending the text again.
    holdReceipts = false
    relay.dropAll()
    assert.deepEqual(await reply, { value: 'waiting' })
    await until(() => outcome === 'confirmed', 'Stop to be confirmed by the host receipt after the reconnect', 3000)
    await until(() => !owner.queuedReplies(hostId).length && owner.replyOutbox().confirmations.some(item => item.id === message.id && item.delivery === 'sent'),
      'the queued reply to be confirmed by the host receipt after the reconnect', 3000)
    assert.equal(owner.asked.size, 0)
    assert.deepEqual(attempts, [message], 'the text was sent once, and not again after the reconnect')
    assert.deepEqual(tasks.done, [['stop', task.key]], 'the saved receipt confirmed Stop without running it again')
    assert.deepEqual(delivered, [message.text], 'the saved receipt prevents delivering the reply twice')

    // The receipt of a reply is kept across a restart of the host.
    await host.stop()
    await until(() => !owner.remoteTasks().find(peer => peer.device === hostId)?.online, 'the owner to see the host leave')
    const restarted = await device('Action server', 'server', hostOptions)
    assert.equal(restarted.state().me.device, hostId)
    await until(() => owner.remoteTasks().find(peer => peer.device === hostId)?.online && summary()?.tasks.some(row => row.canSend), 'the restarted host to be online and sharing', 3000)
    assert.equal(await owner.act(hostId, message), 'sent')
    assert.deepEqual(delivered, [message.text], 'the receipt saved before the restart answers a repeat of the same message')

    await assert.rejects(owner.sendReply(hostId, { ...message, id: 'd'.repeat(24), text: 'Reject this reply' }), /agent refused the reply/)
    assert.deepEqual(owner.queuedReplies(hostId), [], 'a host refusal is shown immediately')

    holdRelayReply = true
    let confirmed = false
    void owner.act(hostId, stop).then(() => { confirmed = true }, () => undefined)
    await until(() => relayReplied && confirmed, 'the host confirmation to settle Stop while the relay reply is held', 1500)
    assert.deepEqual(tasks.done, [['stop', task.key], ['stop', task.key]])
  } finally {
    owner.send = send
    relayReply.resolve()
  }
})

test('a reply queued for a restarted server waits for a fresh report, and the agent’s acknowledgement clears it', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const folder = await folderFor(t)
  const store = memoryStore()
  const task = { key: 'codex:sample', id: 'sample', agent: 'Codex', runner: 'codex', title: 'Initial work', folder, mine: true,
    state: 'working', commandsRunning: false, pending: [], line: 'Working', updatedAt: Date.now() }
  let reportGate
  let receiptGate
  const dispatched = []
  const hostOptions = {
    store,
    tasks: {
      list: async () => { await reportGate; return [{ ...task }] },
      answer() {}, replyChoice() {}, stop: async () => {}, endCommands: async () => 0,
      phoneMessage: async (...args) => { dispatched.push(args); await receiptGate; return 'queued' },
      phone: {
        detail: async () => ({ task: { ...task }, log: [{ id: 1, kind: 'agent', at: Date.now(), text: task.title }] }),
        history: async () => null, model: async () => null, usage: async () => ({ kind: 'unavailable', reason: 'temporary' }),
        limits: () => []
      }
    }
  }
  const desktop = await device('Managing PC', 'computer', { account: signedIn('token-ana') })
  const host = await device('Linux host', 'server', hostOptions)
  await desktop.connectAccount()
  await add(desktop, host)
  const hostId = host.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: desktop.state().me.device })
  const summary = () => desktop.remoteTasks().find(item => item.device === hostId)
  await until(() => summary()?.tasks[0]?.canSend, 'the shared conversation')
  await host.stop()
  await until(() => summary()?.online === false, 'the server to go offline')
  const message = { what: 'send-message', id: 'd'.repeat(24), task: task.key, text: 'Report the checks', quote: 'Ready' }
  await desktop.queueReply(hostId, message)
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'waiting')

  const reportReady = Promise.withResolvers()
  reportGate = reportReady.promise
  const accepted = Promise.withResolvers()
  receiptGate = accepted.promise
  t.after(() => { reportReady.resolve(); accepted.resolve() })
  await device('Linux host', 'server', hostOptions)
  await until(() => relay.members.has(hostId), 'the new server socket')
  // The desktop shows the server as online only once it has read a current report from it, and the report is held here.
  await new Promise(resolve => setTimeout(resolve, 300))
  assert.equal(summary()?.online, false)
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'waiting')
  assert.deepEqual(dispatched, [], 'presence alone cannot release the reply')
  reportReady.resolve()
  await until(() => summary()?.online, 'the fresh report')
  await until(() => dispatched.length === 1, 'the queued reply to reach the runner after a fresh report')
  assert.deepEqual(dispatched, [[task.key, message.text, message.quote]])
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'sending')
  accepted.resolve()
  await until(() => !desktop.queuedReplies(hostId, task.key).length, 'the runner acknowledgement to clear the outbox')
  assert.deepEqual(relay.errors, [])
})

test('the receiving host checks a remote reply against the reviewed sign-in even for an older session', { timeout: 15_000 }, async t => {
  const { device, add } = await cloudflareWorld(t)
  const folder = await folderFor(t)
  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, state: 'working', pending: [] }
  tasks.tasks = [task]
  tasks.phone = { detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => [] }
  let current = 'a'.repeat(32)
  const sent = []
  tasks.phoneMessage = async (...args) => { sent.push(args); return 'sent' }
  tasks.checkSessionAccount = async (key, expected) => {
    if (key !== task.key || expected !== current) throw new Error('Agent account changed')
  }
  const desktop = await device('Managing PC', 'computer', { account: signedIn('token-work-reply') })
  const host = await device('Linux host', 'server', { tasks })
  await desktop.connectAccount()
  await add(desktop, host)
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: desktop.state().me.device })
  const hostId = host.state().me.device
  await until(() => desktop.remoteTasks().find(r => r.device === hostId)?.tasks[0]?.canSend, 'a shared conversation')
  const message = { what: 'send-message', id: '3'.repeat(24), task: task.key, text: 'Work only', ifLogin: current, createdAt: Date.now() }
  current = 'b'.repeat(32)
  await assert.rejects(desktop.act(hostId, message), /account changed/)
  assert.deepEqual(sent, [])
  current = message.ifLogin
  assert.equal(await desktop.act(hostId, { ...message, id: '5'.repeat(24) }), 'sent')
  assert.deepEqual(sent, [[task.key, 'Work only', undefined, current]])
})
