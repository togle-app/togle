// How a host delivers its task list to the other devices of its group, over the Cloudflare test relay: updates for a desktop are not
// held up by a slow phone, only changes are sent to desktops that can apply them, a phone can refresh against its current list, a
// busy host keeps its list inside the encrypted frame limit, a malformed report never replaces a valid list, and a clock
// difference rejects remote controls and reads.
import assert from 'node:assert/strict'
import { mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, observeNotes, shareFolder, signedIn, until } from './host-harness.mjs'

const { MAX_FRAME_BYTES } = await import('./.build/togle.mjs')

/**
 * The phone app is bundled with its own copy of the channel code, so `observeNotes` does not see what a phone seals. This reads the
 * notes the phone seals from the moment it is called, through the channel the phone already has with `peer` (a device added to a
 * group has one with the computer that added it). Returns `box => note`.
 */
function observePhoneNotes(t, phone, peer) {
  const channel = phone.deviceSessions.channel(peer)
  assert.ok(channel, 'the phone has a secure session with the device that added it')
  const notes = new Map()
  const prototype = Object.getPrototypeOf(channel)
  const seal = prototype.seal
  t.mock.method(prototype, 'seal', function (plaintext) {
    const box = seal.call(this, plaintext)
    notes.set(box.box, JSON.parse(plaintext.toString('utf8')))
    return box
  })
  return box => notes.get(box.box)
}

test('task sharing keeps the desktop up to date during a slow phone delivery', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-fast-task-sharing-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, state: 'idle', pending: [] }
  tasks.tasks = [task]
  tasks.phone = {
    detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  let hostId, phoneId, readPhoneNote = () => undefined
  // The old relay's slow acknowledgment is, on the Cloudflare protocol, the phone's receipt for a sequenced task report: the host
  // waits for it before it sends that phone another list. A report is sent again (same delivery id) when no receipt arrives.
  let watching = false, holding = false, released = false
  const heldReceipts = []
  const phoneDeliveries = new Map(), phoneCopies = new Map()
  const phoneTitles = () => [...phoneDeliveries.values()].map(rowTitle)
  const rowTitle = note => {
    if (note.kind === 'tasks') return note.tasks.find(item => item.key === task.key)?.title
    if (note.kind === 'task-changes') return [...note.changed, ...(note.status ?? [])].find(item => item.key === task.key)?.title
  }
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box) ?? readPhoneNote(box)
      if (watching && note && box.from === hostId && box.to === phoneId) {
        if (rowTitle(note) !== undefined) {
          const id = note.delivery ? `${note.delivery.stream}:${note.delivery.sequence}` : box.box
          if (!phoneDeliveries.has(id)) phoneDeliveries.set(id, note)
          phoneCopies.set(id, (phoneCopies.get(id) ?? 0) + 1)
          // Hold the phone's receipts from the first update until the test lets them through (once).
          if (!released) holding = true
        }
      }
      if (holding && note?.kind === 'task-delivery-ack' && box.from === phoneId) {
        heldReceipts.push(forward)
        reply()
        return
      }
      forward()
      reply()
    }
  })
  const controller = await device('Task reader', 'computer', { account: signedIn('token-fast-tasks') })
  await controller.connectAccount()
  const host = await device('Task host', 'server', { tasks })
  await add(controller, host)
  const phone = await device('Task phone', 'phone')
  await add(controller, phone)
  const controllerId = controller.state().me.device
  await until(() => phone.deviceSessions.channel(controllerId), 'the phone to have a secure session')
  readPhoneNote = observePhoneNotes(t, phone, controllerId)
  await host.setSharedFolder(folder)
  hostId = host.state().me.device
  phoneId = phone.state().me.device
  const sharedTask = viewer => viewer.remoteTasks().find(peer => peer.device === hostId)?.tasks.find(item => item.key === task.key)
  const bothSee = title => sharedTask(controller)?.title === title && sharedTask(phone)?.title === title
  // A report also has to be acknowledged before the host reads the list again, so wait for both devices to be idle.
  const quiet = () => !host.sharing && !host.taskPeers.get(controllerId)?.sending && !host.taskPeers.get(phoneId)?.sending
  await until(() => bothSee(task.title) && quiet(), 'the initial task lists and a quiet host')

  const snapshots = []
  tasks.list = async () => {
    snapshots.push(task.title)
    return structuredClone(tasks.tasks)
  }
  watching = true
  task.title = 'First update'
  host.tasksChanged()
  assert.deepEqual(snapshots, ['First update'], 'the first listing starts without waiting for the batching timer')
  await until(() => heldReceipts.length && bothSee('First update'), 'both updates and the outstanding phone acknowledgement')
  assert.equal(sharedTask(controller).line, task.line)
  assert.equal(sharedTask(phone).line, '')

  // The host stops waiting for a phone's receipt after two seconds, so the steps up to the release below have to finish inside that window.
  task.title = 'Intermediate update'
  host.tasksChanged()
  task.title = 'Second update'
  host.tasksChanged()
  await until(() => sharedTask(controller)?.title === 'Second update', 'the desktop update while the phone acknowledgement is held', 2000)
  task.title = 'Latest update'
  host.tasksChanged()
  await until(() => sharedTask(controller)?.title === 'Latest update', 'another desktop update before the phone acknowledgement', 2000)
  assert.deepEqual(phoneTitles(), ['First update'])
  assert.deepEqual(snapshots, ['First update', 'Second update', 'Latest update'])

  // With no receipt the host sends the first update to the phone once more, under the same delivery id, before it gives up waiting.
  await until(() => heldReceipts.length === 2, 'the host to send the first update again and the phone to acknowledge both copies')
  const [firstReport] = phoneDeliveries.values()
  assert.deepEqual([...phoneCopies.values()], [2])
  holding = false
  released = true
  for (const forward of heldReceipts.splice(0)) forward()
  await until(() => bothSee('Latest update') && quiet(), 'the phone to catch up after the acknowledgement')
  assert.deepEqual(phoneTitles(), ['First update', 'Latest update'])
  assert.deepEqual(snapshots, ['First update', 'Second update', 'Latest update', 'Latest update'])
  // Only the phone's receipt for the first update lets the host send a change against it, rather than a whole list.
  const [, catchUp] = phoneDeliveries.values()
  assert.equal(catchUp.kind, 'task-changes')
  assert.equal(catchUp.base, firstReport.at)
  assert.deepEqual(relay.errors, [])
})

test('task lists send only changes to compatible desktops and recover from a missing update', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-task-sync-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const sample = tasks.tasks[0]
  const makeTask = (id, offset) => ({ ...sample, id, key: `codex:${id}`, folder, title: `Task ${id}`, state: 'idle',
    pending: [], updatedAt: sample.updatedAt + offset })
  const [edited, removed, first, second, added] = ['edited', 'removed', 'first', 'second', 'added'].map(makeTask)
  tasks.tasks = [edited, removed, first, second]

  let hostId, readerId
  // The task reports the relay carries to each desktop, one entry for each delivery (a report the host sends again is counted once).
  const reportsTo = new Map(), carried = new Set(), acknowledged = new Set()
  const requests = []
  let loss
  const idOf = (box, note) => note.delivery ? `${box.to}:${note.delivery.stream}:${note.delivery.sequence}` : box.box
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note && box.from === hostId && ['tasks', 'task-changes', 'tasks-current'].includes(note.kind)) {
        const id = idOf(box, note)
        if (!carried.has(id)) {
          carried.add(id)
          if (!reportsTo.has(box.to)) reportsTo.set(box.to, [])
          reportsTo.get(box.to).push(note)
        }
        // A lost update: the relay accepts the first change for the desktop, and then the full list that repairs it, and delivers neither.
        if (loss && box.to === readerId) {
          if (!loss.update && note.kind === 'task-changes') loss.update = { id, note, forward }
          else if (loss.update && !loss.recovery && note.kind === 'tasks') loss.recovery = { id, note, forward }
          if (id === loss.update?.id || id === loss.recovery?.id) return reply()
        }
      }
      if (note?.kind === 'task-delivery-ack' && box.from === readerId) acknowledged.add(`${box.from}:${note.delivery.stream}:${note.delivery.sequence}`)
      if (loss && note?.kind === 'want' && box.from === readerId && box.to === hostId) requests.push(note)
      forward()
      reply()
    }
  })
  const reader = await device('Desktop reader', 'computer', { account: signedIn('token-task-sync') })
  const legacy = await device('Older desktop', 'computer')
  const sendLegacy = legacy.send.bind(legacy)
  // An older desktop does not ask for changes: the host sends it whole lists.
  legacy.send = (device, note, ...rest) => sendLegacy(device, { ...note, taskChanges: undefined, taskStatusChanges: undefined, taskRecentOrder: undefined }, ...rest)
  const host = await device('Task server', 'server', { tasks })
  await reader.connectAccount()
  await add(reader, host)
  await add(reader, legacy)
  await host.setSharedFolder(folder)
  hostId = host.state().me.device
  readerId = reader.state().me.device
  const legacyId = legacy.state().me.device
  const report = viewer => viewer.remoteTasks().find(peer => peer.device === hostId)
  // The host sends changes only against a list the desktop confirmed, so wait for the receipts of the last report too.
  const settled = () => !host.sharing && [readerId, legacyId].every(id => !host.taskPeers.get(id)?.sending && host.taskPeers.get(id)?.sent?.confirmed)
  const initial = await until(() => report(reader)?.tasks.length === 4 && report(legacy)?.tasks.length === 4 &&
    settled() && report(reader), 'both full task lists')

  const desktopNotes = [], legacyNotes = []
  reportsTo.set(readerId, desktopNotes)
  reportsTo.set(legacyId, legacyNotes)
  desktopNotes.length = 0
  legacyNotes.length = 0
  edited.title = 'Edited task title'
  tasks.tasks = [edited, first, second, added]
  host.tasksChanged()
  await until(() => desktopNotes.length && legacyNotes.length && settled(), 'both task-list updates')
  const [changes] = desktopNotes
  const keys = [added, second, first, edited].map(task => task.key)
  assert.equal(changes.kind, 'task-changes')
  assert.equal(changes.base, initial.at)
  assert.deepEqual(changes.changed.map(task => task.key), [added.key])
  assert.deepEqual(changes.status, [{ key: edited.key, title: edited.title }])
  assert.deepEqual(changes.order, keys)
  assert.deepEqual(report(reader).tasks.map(task => task.key), keys)
  assert.equal(report(reader).tasks.at(-1).title, 'Edited task title')
  assert.equal(legacyNotes[0].kind, 'tasks')
  assert.deepEqual(legacyNotes[0].tasks.map(task => task.key), keys)

  const beforeLegacyRefresh = legacyNotes.length
  await sendLegacy(hostId, { kind: 'want', at: Date.now(), taskChanges: true })
  await until(() => legacyNotes.length > beforeLegacyRefresh && settled(), 'an older desktop that supports full-row changes to refresh')
  const beforeStatus = legacyNotes.length
  edited.line = 'Waiting for tests to finish'
  edited.state = 'working'
  edited.updatedAt = added.updatedAt + 1
  host.tasksChanged()
  await until(() => report(reader)?.tasks.find(row => row.key === edited.key)?.line === edited.line &&
    legacyNotes.length > beforeStatus && settled(), 'the status to reach both desktop versions')
  const statusUpdate = desktopNotes.at(-1)
  const fullRow = legacyNotes.at(-1)
  const recentKeys = [edited.key, added.key, second.key, first.key]
  assert.deepEqual(statusUpdate.changed, [])
  assert.deepEqual(statusUpdate.status, [{ key: edited.key, state: edited.state, line: edited.line, updatedAt: edited.updatedAt }])
  assert.equal(statusUpdate.order, 'recent')
  assert.deepEqual(report(reader).tasks.map(task => task.key), recentKeys)
  assert.equal(report(reader).tasks[0].state, edited.state)
  assert.equal(fullRow.kind, 'task-changes')
  assert.equal(fullRow.status, undefined)
  assert.deepEqual(fullRow.order, recentKeys)
  assert.deepEqual(fullRow.changed, [report(reader).tasks[0]])
  assert.ok(Buffer.byteLength(JSON.stringify(statusUpdate)) < Buffer.byteLength(JSON.stringify(fullRow)))

  const beforeTie = desktopNotes.length
  first.updatedAt = edited.updatedAt
  tasks.tasks = [first, edited, second, added]
  host.tasksChanged()
  await until(() => desktopNotes.length > beforeTie && settled(), 'the task order with tied timestamps')
  const latest = desktopNotes.at(-1)
  const tiedKeys = [first.key, edited.key, added.key, second.key]
  assert.deepEqual(latest.order, tiedKeys, 'a timestamp tie can require an explicit order')
  assert.deepEqual(report(reader).tasks.map(task => task.key), tiedKeys)

  // The desktop never acknowledges a lost change, so the host sends the whole list again rather than a change against a list the
  // desktop may not hold. (On the old relay the desktop noticed the gap and asked for the full list; the host does not wait for that.)
  loss = {}
  first.title = 'Changed during the missed update'
  host.tasksChanged()
  await until(() => loss.update && !host.sharing, 'the relay to hold one change while acknowledging it')
  second.title = 'Changed in the next update'
  host.tasksChanged()
  await until(() => loss.recovery, 'the host to send a full list after the missing receipt')
  assert.equal(loss.update.note.base, latest.at)
  assert.equal(loss.recovery.note.kind, 'tasks')
  assert.deepEqual(requests, [], 'the desktop asked for nothing: the host replaced the report that was never confirmed')
  assert.equal(report(reader).at, latest.at, 'the desktop keeps its last complete list while the reply is held')
  loss.recovery.forward()
  const repaired = await until(() => report(reader).tasks.some(task => task.title === second.title) &&
    settled() && report(reader), 'the full task list to repair the gap')
  assert.ok(repaired.tasks.some(task => task.title === first.title))
  assert.deepEqual(repaired.tasks.map(task => task.key), tiedKeys)
  assert.equal(repaired.at, loss.recovery.note.at)
  loss.update.forward()
  await until(() => acknowledged.has(loss.update.id), 'the late change to arrive')
  assert.equal(report(reader).at, repaired.at, 'a late change never replaces a newer list')
  assert.deepEqual(report(reader).tasks, repaired.tasks)

  const notesBeforeReconnect = desktopNotes.length
  const socket = relay.members.get(readerId)
  socket.terminate()
  await until(() => relay.members.get(readerId) !== socket && desktopNotes.length > notesBeforeReconnect,
    'a fresh task report after reconnect')
  // The reader still holds the list the host sent last, so the host confirms that list with a short reply instead of sending it again.
  const confirmation = desktopNotes[notesBeforeReconnect]
  assert.equal(confirmation.kind, 'tasks-current')
  assert.equal(confirmation.resume.base, repaired.at)
  await until(() => report(reader).online && report(reader).at === confirmation.at, 'the confirmed list to become current')
  assert.equal(report(reader).tasks, repaired.tasks)
  assert.deepEqual(report(reader).tasks.map(task => task.key), tiedKeys)
  assert.deepEqual(relay.errors, [])
})

test('a phone receives task changes and can refresh against its current list', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-sync-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const first = { ...tasks.tasks[0], folder, pending: [], state: 'idle' }
  const second = { ...first, key: 'codex:second', updatedAt: first.updatedAt - 1 }
  tasks.tasks = [first, second]
  tasks.phone = { detail: async () => ({ task: first, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => [] }

  let hostId, phoneId, readPhoneNote = () => undefined, watching = false
  // What the phone is sent (a report the host sends again is counted once) and the bases it asks for.
  const reports = [], carried = new Set(), requests = []
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = watching ? readNote(box) ?? readPhoneNote(box) : undefined
      if (note?.kind === 'want' && box.from === phoneId && box.to === hostId) requests.push(note.base)
      if (note && ['tasks', 'task-changes'].includes(note.kind) && box.from === hostId && box.to === phoneId) {
        const id = note.delivery ? `${note.delivery.stream}:${note.delivery.sequence}` : box.box
        if (!carried.has(id)) {
          carried.add(id)
          reports.push(note)
        }
      }
      forward()
      reply()
    }
  })
  const owner = await device('Managing computer', 'computer', { account: signedIn('token-phone-sync') })
  const host = await device('Shared host', 'server', { tasks })
  const phone = await device('Phone', 'phone')
  await owner.connectAccount()
  await add(owner, host)
  await add(owner, phone)
  const ownerId = owner.state().me.device
  await until(() => phone.deviceSessions.channel(ownerId), 'the phone to have a secure session')
  readPhoneNote = observePhoneNotes(t, phone, ownerId)
  await host.setSharedFolder(folder)
  hostId = host.state().me.device
  phoneId = phone.state().me.device
  const shown = () => phone.remoteTasks().find(row => row.device === hostId)
  // The host sends changes only against a list the phone confirmed with its receipt, so wait for that receipt too.
  const settled = () => !host.sharing && !host.taskPeers.get(phoneId)?.sending && host.taskPeers.get(phoneId)?.sent?.confirmed
  await until(() => shown()?.tasks.length === 2 && settled(), 'the phone to see both shared tasks')
  watching = true
  const ask = base => phone.send(hostId, { kind: 'want', at: Date.now(), taskChanges: true, taskStatusChanges: true, taskRecentOrder: true, base })
  await ask()
  const initial = await until(() => reports[0], 'the phone to receive a full baseline')
  assert.equal(initial.kind, 'tasks')
  await until(settled, 'the baseline to be confirmed')
  second.state = 'working'
  second.updatedAt = first.updatedAt + 1
  host.tasksChanged()
  const change = await until(() => reports[1], 'the update to reach the phone')
  assert.equal(change.kind, 'task-changes')
  assert.deepEqual(change.status, [{ key: second.key, state: 'working', updatedAt: second.updatedAt }])
  assert.equal(change.order, 'recent')
  await until(() => shown().at === change.at && settled(), 'the phone to apply the update')
  assert.deepEqual(shown().tasks.map(task => task.key), [second.key, first.key])
  await ask(change.at)
  await ask(initial.at)
  const recovered = await until(() => reports.slice(2).find(note => note.kind === 'tasks'), 'a refresh against a stale list')
  await until(settled, 'the refreshed list to be confirmed')
  assert.deepEqual(reports.slice(2), [recovered], 'only the stale refresh needs a reply')

  requests.length = 0
  const reading = Promise.withResolvers(), release = Promise.withResolvers()
  const replies = []
  const send = host.send.bind(host)
  host.send = async (device, note, ...rest) => {
    if (device === phoneId && (note.kind === 'tasks' || note.kind === 'task-changes')) {
      replies.push(note.kind)
      if (replies.length === 1) { reading.resolve(); await release.promise }
    }
    await send(device, note, ...rest)
  }
  try {
    first.title = 'Verify the release'
    await ask(recovered.at)
    await reading.promise
    await ask(recovered.at)
    await ask()
    await until(() => requests.length === 3 && host.taskPeers.get(phoneId)?.requests?.has('full'),
      'the duplicate refresh and full recovery request to reach the host')

    release.resolve()
    const missed = await until(() => !host.taskPeers.get(phoneId)?.sending && reports[3], 'the host to finish replying')
    assert.equal(missed.kind, 'task-changes')
    assert.equal(missed.base, recovered.at)
    assert.deepEqual(missed.status, [{ key: first.key, title: first.title }])
    assert.deepEqual(replies, ['task-changes', 'tasks'], 'the duplicate needs no second list and the recovery gets a full list')
  } finally {
    release.resolve()
    host.send = send
  }

  const acknowledgments = [Promise.withResolvers(), Promise.withResolvers()]
  const delivered = []
  host.send = async (device, note, ...rest) => {
    await send(device, note, ...rest)
    if (device === phoneId && note.kind === 'task-changes' && delivered.length < acknowledgments.length) {
      const acknowledgment = acknowledgments[delivered.length]
      delivered.push(note)
      await acknowledgment.promise
    }
  }
  try {
    first.title = 'An update received before its acknowledgment'
    await ask(shown().at)
    const received = await until(() => delivered[0]?.at === shown().at && delivered[0], 'the phone to receive the change')
    acknowledgments[0].reject(new Error('The relay acknowledgment timed out'))
    await until(() => !host.taskPeers.get(phoneId)?.sending, 'the host to stop waiting for the acknowledgment')

    const reportCount = reports.length
    await ask(received.at)
    await until(() => host.taskPeers.get(phoneId)?.sent?.at === received.at, 'the refresh to confirm the received version')
    assert.equal(reports.length, reportCount)

    first.title = 'Only the change since the received update'
    await ask(received.at)
    const refreshed = await until(() => reports.at(-1)?.at > received.at && reports.at(-1), 'the phone to receive the refreshed list')
    assert.equal(refreshed.kind, 'task-changes')
    assert.equal(refreshed.base, received.at)
    await until(() => delivered[1], 'the next acknowledgment to be held')
    acknowledgments[1].reject(new Error('The relay acknowledgment timed out'))
    await until(() => !host.taskPeers.get(phoneId)?.sending, 'the second acknowledgment to time out')

    first.title = 'A fresh list without a confirmed base'
    host.tasksChanged()
    const pushed = await until(() => reports.at(-1)?.at > refreshed.at && reports.at(-1), 'the phone to receive the next push')
    assert.equal(pushed.kind, 'tasks')
  } finally {
    for (const acknowledgment of acknowledgments) acknowledgment.resolve()
    host.send = send
  }
  assert.deepEqual(relay.errors, [])
})

test('a busy host shares its full task list within the encrypted frame limit', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-large-task-list-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const sample = tasks.tasks[0]
  const commands = ['echo ready', 'echo ' + 'x'.repeat(250_000), ...Array(38).fill('echo ' + '界'.repeat(7_500))]
  tasks.tasks = commands.map((command, index) => ({
    ...sample, key: `codex:task-${index}`, title: `Task ${index}`, folder, screen: true,
    updatedAt: sample.updatedAt - index, pending: [{ id: 'review', kind: 'command', folder,
      command, raw: command, remoteApprovalId: `review-${index}`, offersAlways: false }]
  }))
  tasks.terminal = async () => { throw new Error('This test only reads the task list') }
  tasks.decideApproval = () => {}

  let hostId, ownerId
  // The reports the relay forwards to the desktop, as the frame it receives (the relay's `box` frame). The relay holds the first one.
  // A report the host sends again (it does when no receipt arrives) is held with it and counted for its size only.
  const reports = [], frames = []
  const held = new Map()
  let holding = true
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note && box.from === hostId && box.to === ownerId &&
          ((note.kind === 'tasks' && note.tasks.length) || note.kind === 'task-changes')) {
        const bytes = Buffer.byteLength(JSON.stringify({ t: 'box', box, at: Date.now() }))
        frames.push(bytes)
        const id = `${note.delivery?.stream}:${note.delivery?.sequence}`
        if (!reports.some(item => item.id === id)) reports.push({ id, note, bytes })
        if (holding) {
          if (!held.has(id)) held.set(id, forward)
          return reply()
        }
      }
      forward()
      reply()
    }
  })
  const owner = await device('Task list desktop', 'computer', { account: signedIn('token-large-task-list') })
  const host = await device('Busy task host', 'server', { tasks })
  await owner.connectAccount()
  await add(owner, host)
  ownerId = owner.state().me.device
  hostId = host.state().me.device
  const report = () => owner.remoteTasks().find(peer => peer.device === hostId)
  const socket = relay.members.get(ownerId)
  await host.setControlAccess(ownerId, true)
  await host.setSharedFolder(folder, { actOnThis: true, managingTerminal: { device: ownerId, on: true } })
  const first = await until(() => reports[0], 'the relay to hold the full task list')
  assert.ok(first.bytes <= MAX_FRAME_BYTES, `Encrypted task list was ${first.bytes} bytes`)
  assert.equal(report().tasks.length, 0)
  holding = false
  for (const forward of held.values()) forward()
  held.clear()
  const shared = await until(() => report()?.tasks.length === commands.length && report(), 'all the tasks to arrive')
  assert.ok(shared.tasks.every(task => task.remoteTerminal && task.state === 'waiting'))
  assert.equal(shared.tasks[0].pending[0].command, commands[0])
  assert.match(shared.tasks[0].pending[0].approval, /^[\w-]{43}$/)
  assert.equal(shared.tasks[1].pending[0].command, 'Review this command on its computer')
  assert.equal(shared.tasks[1].pending[0].approval, undefined)
  const compact = shared.tasks.find(task => task.key !== shared.tasks[1].key && !task.pending[0].approval)
  assert.ok(compact, 'the list can keep a task without its large review details')
  // The host sends changes only against a list the desktop confirmed with its receipt.
  await until(() => !host.sharing && !host.taskPeers.get(ownerId)?.sending && host.taskPeers.get(ownerId)?.sent?.confirmed,
    'the desktop to confirm the full list')
  const changed = tasks.tasks.find(task => task.key === compact.key)
  changed.pending[0].command = changed.pending[0].raw = 'echo updated'
  host.tasksChanged()
  const updated = await until(() => report()?.tasks.find(task => task.key === compact.key && task.pending[0].command === 'echo updated'),
    'the task to gain a complete, smaller approval')
  assert.match(updated.pending[0].approval, /^[\w-]{43}$/)
  assert.deepEqual(report().tasks.map(task => task.key), shared.tasks.map(task => task.key))
  assert.equal(reports.at(-1).note.kind, 'task-changes')
  assert.ok(frames.every(bytes => bytes <= MAX_FRAME_BYTES))
  assert.equal(relay.members.get(ownerId), socket)
  assert.deepEqual(relay.errors, [])
})

test('a desktop keeps its last valid task list while a malformed report is replaced', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const gate = Promise.withResolvers()
  t.after(() => gate.resolve())
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-task-validation-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = folder
  let hostId, readerId
  // The box the host sealed for each report, by the report's version, to know when the desktop has read it.
  const boxes = new Map()
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note && box.from === hostId && box.to === readerId && ['tasks', 'task-changes'].includes(note.kind)) boxes.set(note.at, box.box)
      forward()
      reply()
    }
  })
  const reader = await device('Task list reader', 'computer', { account: signedIn('token-task-validation') })
  const host = await device('Task list host', 'computer', { tasks })
  await shareFolder(host, folder, { includeTerminalHistory: true })
  await reader.connectAccount()
  await add(reader, host)
  readerId = reader.state().me.device
  hostId = host.state().me.device
  const report = () => reader.remoteTasks().find(peer => peer.device === hostId)
  const initial = await until(() => report()?.tasks.length === tasks.tasks.length && report(), 'the initial task list')
  const send = host.send.bind(host)
  let replacement
  host.send = (device, note, ...rest) => {
    if (device === readerId && note.kind === 'tasks') {
      replacement = note
      return gate.promise.then(() => send(device, note, ...rest))
    }
    return send(device, note, ...rest)
  }
  const read = new Set()
  const receive = reader.received.bind(reader)
  reader.received = async (box, ...rest) => {
    try { return await receive(box, ...rest) } finally { read.add(box.box) }
  }
  const task = initial.tasks[0]
  const at = initial.at + 60_000
  tasks.tasks[0].title = 'Updated on the host'
  const malformed = [
    { kind: 'task-changes', base: initial.at, at, changed: [{ ...task, pending: [{ id: 'request', kind: 'edit', files: 'file.txt' }] }] },
    { kind: 'tasks', at: at + 1, canAct: false, tasks: [...initial.tasks, null] },
    { kind: 'tasks', at: at + 2, tasks: [task, { ...task, title: 'Repeated task' }] },
    { kind: 'task-changes', base: initial.at, at: at + 3, order: ['codex:missing-task'], changed: [] },
    { kind: 'task-changes', base: initial.at, at: at + 4, changed: [], status: [{ key: task.key, state: 'invalid' }] },
    { kind: 'task-changes', base: initial.at, at: at + 5, changed: [], status: [{ key: task.key, canSend: true }] },
    { kind: 'task-changes', base: initial.at, at: at + 6, changed: [], status: [{ key: 'codex:missing-task', line: 'Unknown task' }] },
    { kind: 'task-changes', base: initial.at, at: at + 7, changed: [{ ...task, key: 'codex:new-task' }], order: 'recent' }
  ]
  for (const note of malformed) {
    await send(readerId, note)
    await until(() => read.has(boxes.get(note.at)), 'the malformed update to arrive')
    // The desktop keeps every row of its last valid list. On the Cloudflare protocol it also shows the host as not current until a
    // valid report arrives (the old relay kept it online), so only `online` differs from the list it had.
    assert.deepEqual(report(), { ...initial, online: false })
  }
  const full = await until(() => replacement, 'the host to send a replacement list')
  assert.equal(reader.notificationTasks().find(peer => peer.device === hostId)?.online, false)
  assert.ok(full.at < at, 'the replacement predates the invalid timestamps')
  gate.resolve()
  const repaired = await until(() => report()?.at === full.at && report(), 'the replacement task list to be accepted')
  assert.deepEqual(repaired.tasks, full.tasks)
  assert.equal(repaired.tasks.find(row => row.key === tasks.tasks[0].key)?.title, 'Updated on the host')
  assert.equal(reader.notificationTasks().find(peer => peer.device === hostId)?.online, true)
  assert.deepEqual(relay.errors, [])
})

test('a clock difference rejects remote controls and reads promptly and they work after the clocks agree', { timeout: 15_000 }, async t => {
  const readNote = observeNotes(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-request-time-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  let offset = 0, terminals = 0, reads = 0
  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, screen: true }
  tasks.tasks = [task]
  tasks.terminal = async () => {
    terminals++
    return { active: () => true, read: () => ({ text: 'ready', start: 0, end: 5 }), write: () => {}, resize: () => {}, close: () => {} }
  }
  tasks.phone = {
    detail: async () => { reads++; return { task, log: [] } }, history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  let hostId, ownerId, holding = false, held
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      if (holding && box.from === hostId && box.to === ownerId && readNote(box)?.kind === 'acted') {
        held = forward
        return reply()
      }
      forward()
      reply()
    }
  })
  const owner = await device('Controller with a clock', 'computer', { account: signedIn('token-request-time'), now: () => Date.now() + offset })
  const host = await device('Host with a clock', 'server', { tasks })
  await owner.connectAccount()
  await add(owner, host)
  ownerId = owner.state().me.device
  hostId = host.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  await until(() => owner.remoteTasks().some(peer => peer.device === hostId && peer.desktopReports &&
    peer.tasks.some(row => row.key === task.key && row.remoteTerminal)), 'Chat and Terminal access to be advertised')

  holding = true
  offset = 3 * 60_000
  const stop = { what: 'stop', task: task.key }
  const action = owner.act(hostId, stop)
  void action.catch(() => undefined)
  const clockProblem = /time window.*date and time/i
  try {
    await until(() => held, 'the host to reply before the action timeout', 1500)
    assert.deepEqual(tasks.done, [])
  } finally { holding = false }
  held()
  await assert.rejects(action, clockProblem)
  await Promise.all([
    assert.rejects(owner.remoteTerminal(hostId, { op: 'open', task: task.key }), clockProblem),
    assert.rejects(owner.readSession(hostId, task.key), clockProblem)
  ])
  assert.deepEqual([terminals, reads], [0, 0])
  assert.deepEqual(host.state().acted, [])

  offset = 0
  await owner.act(hostId, stop)
  const terminal = await owner.remoteTerminal(hostId, { op: 'open', task: task.key })
  assert.equal(terminal.data, 'ready')
  await owner.remoteTerminal(hostId, { op: 'close', lease: terminal.lease })
  assert.equal((await owner.readSession(hostId, task.key)).task, task.key)
  assert.deepEqual(tasks.done, [['stop', task.key]])
  assert.deepEqual(relay.errors, [])
})
