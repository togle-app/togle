// What a host does for the desktops that opt in to its Terminal, starting tasks, folder reviews and files, over the Cloudflare test relay:
// one controller per terminal and replayed keys refused after a revoke, approvals that need a Terminal grant, a task started only in the
// shared folder (and confirmed again after a lost reply and a restart), Claude folder reviews, Continue through Chat, and file bytes.
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, realpath, rm, symlink, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, memoryStore, observeNotes, shareFolder, signedIn, until } from './host-harness.mjs'

const { DeviceChannel, applyGroupChange, cleanGroups, remoteWaitingNotices, taskNotificationText } = await import('./.build/togle.mjs')

/**
 * Like observeNotes: `box => note`, read before the note is sealed. observeNotes reads every note as JSON, but a file chunk travels as
 * binary (a zero byte, the note's JSON, a zero byte, then the raw bytes), so here the bytes come back as `act.data` or `picture.data`.
 */
function observeFileNotes(t) {
  const notes = new Map()
  const seal = DeviceChannel.prototype.seal
  t.mock.method(DeviceChannel.prototype, 'seal', function (plaintext) {
    const box = seal.call(this, plaintext)
    const bytes = Buffer.from(plaintext)
    if (bytes[0] !== 0) notes.set(box.box, JSON.parse(bytes.toString('utf8')))
    else {
      const end = bytes.indexOf(0, 1)
      const note = JSON.parse(bytes.subarray(1, end).toString('utf8'))
      if (note.kind === 'act') note.act.data = bytes.subarray(end + 1)
      else note.picture.data = bytes.subarray(end + 1)
      notes.set(box.box, note)
    }
    return box
  })
  return box => notes.get(box.box)
}

test('a remote terminal is opt-in for each desktop, has one controller and rejects replayed keys after revocation', async t => {
  // The relay stand-in carries sealed boxes, so the test reads each note before it is sealed (observeNotes) and the relay's `deliver`
  // hook holds, or delivers twice, the boxes the test names. Nothing is held until `watching` is set.
  const noteOf = observeNotes(t)
  let watching
  let heldReply
  let packedScreen
  let replayHello
  let replayBox
  const answered = []
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = noteOf(box)
      if (note?.kind === 'terminal-response') answered.push([box.from, box.to])
      if (note?.kind === 'terminal-request' && note.request.op === 'sync' && note.request.input === 'hello\r') { replayHello = forward; replayBox = box }
      if (watching && box.from === watching.host && box.to === watching.viewer) {
        // The relay accepts the first sync reply but does not hand it over yet.
        if (note?.kind === 'terminal-response' && !heldReply) { heldReply = forward; reply(); return }
        if (note?.kind === 'terminal-output' && note.frame.compressed) packedScreen = note.frame.data
      }
      forward()
      reply()
    }
  })
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-reach-terminal-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const tasks = new Tasks()
  const task = { ...tasks.tasks[2], folder: root, runner: 'claude', state: 'failed', pending: [], screen: true, terminal: false }
  tasks.tasks = [task, { ...task, key: 'not-owned', mine: false }, { ...task, key: 'other-folder', folder: path.dirname(root) }]
  // The host also shares its sessions with phones, so the phone below has rows to look at.
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  let output = '\x1b[2Jready> ' + 'x'.repeat(15_000)
  let end = output.length
  let start = 0
  let live = false
  let painted
  let notifyOutput
  let opened = 0
  const writes = []
  const sizes = []
  tasks.terminal = async (key, folder, size) => {
    assert.equal(key, task.key)
    assert.equal(folder, root)
    if (size) sizes.push([size.cols, size.rows])
    opened++
    let active = true
    return {
      stream: 's'.repeat(22),
      active: () => active,
      read: () => ({ text: output, start, end }),
      snapshot: async () => painted,
      ...(live ? { onOutput: listener => { notifyOutput = listener; return () => { notifyOutput = undefined } } } : {}),
      write: input => { writes.push(input); output += 'echo'; end += 4 },
      resize: (cols, rows) => sizes.push([cols, rows]),
      close: () => { active = false }
    }
  }
  const owner = await device('Terminal controller', 'computer', { account: signedIn('token-terminal') })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the terminal group')
  const desktop = await device('Second desktop')
  const phone = await device('Terminal phone', 'phone')
  const store = memoryStore()
  const save = store.write
  const activityWrite = Promise.withResolvers()
  const receiptWrite = Promise.withResolvers()
  let writingReceipt = false
  store.write = async (name, value) => {
    if (name === 'reach-action-receipts') { writingReceipt = true; await receiptWrite.promise }
    if (name === 'reach-acted') await activityWrite.promise
    await save(name, value)
  }
  t.after(() => activityWrite.resolve())
  const host = await device('Terminal host', 'server', { tasks, store })
  for (const peer of [desktop, phone, host]) await add(owner, peer)
  // How many terminal requests the host has started handling, and the devices whose request it has finished.
  let started = 0
  const handled = []
  const terminalFrom = host.terminalFrom
  host.terminalFrom = async function (pass, note) {
    started++
    try { return await terminalFrom.call(this, pass, note) } finally { handled.push(pass.device) }
  }
  const id = host.state().me.device
  await host.setSharedFolder(root, { includeTerminal: true })
  await until(() => owner.remoteTasks().find(item => item.device === id)?.tasks.length === 2, 'the two shared summaries')
  assert.ok(owner.remoteTasks().find(item => item.device === id).tasks.every(item => !item.remoteTerminal))
  await assert.rejects(host.setTerminalAccess(undefined, true), /enable remote control/)
  await assert.rejects(host.setSharedFolder(root, {
    includeTerminal: true, actOnThis: true, managingTerminal: { device: desktop.state().me.device, on: true }
  }), /managing desktop changed/)
  assert.equal(host.terminalSetup().allowed, false)
  await assert.rejects(host.setTerminalAccess(undefined, true), /enable remote control/)
  await assert.rejects(host.setTerminalAccess(phone.state().me.device, true), /paired desktop/)
  const ownerId = owner.state().me.device
  const desktopId = desktop.state().me.device
  const phoneId = phone.state().me.device
  await host.setSharedFolder(root, {
    includeTerminal: true, actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true }
  })
  assert.equal(host.terminalSetup().allowed, true)
  const offered = (viewer) => viewer.remoteTasks().find(item => item.device === id)?.tasks.filter(item => item.remoteTerminal).map(item => item.key)
  await until(() => offered(owner)?.[0] === task.key, 'the granted terminal')
  assert.deepEqual(offered(owner), [task.key])
  await assert.rejects(desktop.remoteTerminal(id, { op: 'open', task: task.key }), /not shared/)
  // The phone app has no remote terminal (the old test asked the desktop class, with the phone's role, which refused on the device
  // itself). What is left to check is the host: it lists no terminal for the phone, and when the phone seals a terminal request anyway
  // the host handles it, opens nothing and answers nothing. observeNotes cannot read what the phone seals (the phone app has its own
  // copy of the encryption code), so the host's own handler shows that the request arrived.
  await host.setControlAccess(phoneId, true)
  await until(() => phone.remoteTasks().find(item => item.device === id)?.tasks.length, 'the phone to see the host summaries')
  assert.ok(phone.remoteTasks().find(item => item.device === id).tasks.every(item => !item.remoteTerminal))
  await phone.send(id, { kind: 'terminal-request', id: 'p'.repeat(22), at: Date.now(), request: { op: 'open', task: task.key } })
  await until(() => handled.includes(phoneId), 'the host to handle the phone’s terminal request')
  assert.deepEqual(answered.filter(([, to]) => to === phoneId), [], 'the host does not answer a phone’s terminal request')
  assert.equal(opened, 0)
  assert.equal(host.state().devices.find(peer => peer.device === desktopId)?.remoteControl, false)
  await assert.rejects(host.setTerminalAccess(desktopId, true), /enable remote control for this desktop/)
  await host.setControlAccess(desktopId, true)
  await host.setTerminalAccess(desktopId, true)
  await until(() => offered(desktop)?.[0] === task.key, 'the independently granted desktop')
  // The host asks the relay whether the viewer is online while it saves the open receipt. Hold the relay's answer.
  const hostConnection = relay.members.get(id)
  const sendToHost = hostConnection.send
  let directory
  hostConnection.send = function (data, ...rest) {
    const frame = JSON.parse(String(data))
    if (frame.t === 'ok' && frame.devices) { directory = frame; return }
    return sendToHost.call(this, data, ...rest)
  }
  let first
  const opening = owner.remoteTerminal(id, { op: 'open', task: task.key, size: { cols: 91, rows: 27 } })
    .then(frame => { first = frame })
  void opening.catch(() => undefined)
  try {
    const available = await until(() => writingReceipt && directory, 'the relay check while saving the open receipt', 2000)
    sendToHost.call(hostConnection, JSON.stringify(available))
    await until(() => !host.link.waiting.has(available.id), 'the host to receive the directory reply')
    assert.equal(opened, 0, 'an online viewer still needs a saved receipt')
    receiptWrite.resolve()
    await until(() => first, 'Terminal to open while saving activity is held', 1500)
    assert.deepEqual(host.state().acted.map(({ device, name, what }) => ({ device, name, what })), [
      { device: owner.state().me.device, name: 'Terminal controller', what: 'Opened remote Terminal' }
    ])
    assert.equal(await store.read('reach-acted'), null)
  } finally {
    hostConnection.send = sendToHost
    if (directory && host.link.waiting.has(directory.id)) sendToHost.call(hostConnection, JSON.stringify(directory))
    receiptWrite.resolve()
    activityWrite.resolve()
    await opening
  }
  assert.equal(first.reset, true)
  assert.equal(first.read, true)
  assert.equal(first.pipelined, true)
  assert.equal(first.sized, true)
  assert.deepEqual(sizes, [[91, 27]], 'the host received the viewer dimensions on open')
  assert.equal(first.data, output.slice(0, first.next))
  assert.ok(first.next < first.end, 'large snapshots are paged')
  await assert.rejects(desktop.remoteTerminal(id, { op: 'open', task: task.key }), /already using/)
  const input = { op: 'sync', lease: first.lease, sequence: 1, from: first.next, input: 'hello\r', size: { cols: 90, rows: 24 } }
  const second = await owner.remoteTerminal(id, input)
  assert.equal(second.data, output.slice(first.next))
  assert.deepEqual(sizes, [[91, 27], [90, 24]])
  assert.deepEqual(writes, ['hello\r'])
  const blank = await owner.remoteTerminal(id, { op: 'read', lease: first.lease, from: second.next })
  assert.equal(blank.data, '')
  await assert.rejects(owner.remoteTerminal(id, input), /lost its place/)
  assert.deepEqual(writes, ['hello\r'])
  const late = { ...input, size: undefined, sequence: 3, input: 'third' }
  const third = owner.remoteTerminal(id, late)
  await assert.rejects(owner.remoteTerminal(id, late), /lost its place/)
  assert.deepEqual(writes, ['hello\r'], 'a later batch waits for the missing keys')
  const earlier = owner.remoteTerminal(id, { ...late, sequence: 2, input: 'second' })
  await Promise.all([third, earlier])
  assert.deepEqual(writes, ['hello\r', 'second', 'third'])
  start = end
  output = '\x1b[?1049hnew screen'
  end += 'new screen'.length
  const reset = await owner.remoteTerminal(id, { op: 'sync', lease: first.lease, sequence: 4, from: first.next })
  assert.equal(reset.reset, true)
  assert.equal(reset.data, output, 'the retained terminal modes accompany a reset')
  assert.equal(reset.next, end)
  const closing = { ...late, sequence: 6, from: reset.next, input: 'discard on close' }
  const cancelled = assert.rejects(owner.remoteTerminal(id, closing), /disconnected/)
  await assert.rejects(owner.remoteTerminal(id, closing), /lost its place/)
  await owner.remoteTerminal(id, { op: 'close', lease: first.lease })
  await cancelled
  const resumed = await owner.remoteTerminal(id, { op: 'open', task: task.key, cursor: { stream: first.stream, from: reset.next } })
  assert.equal(resumed.reset, undefined)
  assert.equal(resumed.data, '')
  const resumeRequest = { op: 'open', task: task.key, cursor: { stream: resumed.stream, from: resumed.next }, resume: resumed.lease }
  await assert.rejects(owner.remoteTerminal(id, resumeRequest), /Open it again/)
  t.mock.timers.enable({ apis: ['Date'], now: Date.now() + 25_000 })
  let recovered
  try {
    await assert.rejects(owner.remoteTerminal(id, { op: 'read', lease: resumed.lease, from: resumed.next }), /connection timed out/)
    recovered = await owner.remoteTerminal(id, resumeRequest)
    assert.equal(recovered.stream, resumed.stream)
    assert.equal(recovered.data, '')
  } finally {
    t.mock.timers.reset()
  }
  const queued = { ...late, lease: recovered.lease, from: recovered.next, sequence: 2, input: 'never written' }
  const waiting = assert.rejects(owner.remoteTerminal(id, queued), /access ended/)
  await assert.rejects(owner.remoteTerminal(id, queued), /lost its place/)
  await host.setTerminalAccess(undefined, false)
  await waiting
  await assert.rejects(owner.remoteTerminal(id, { op: 'read', lease: recovered.lease, from: recovered.next }), /has not allowed/)
  assert.deepEqual(writes, ['hello\r', 'second', 'third'])
  // On this relay the same sealed key batch can also arrive twice. The host's encrypted session takes each record once, so a copy
  // delivered after the revocation writes nothing and gets no answer.
  assert.ok(replayHello, 'the relay saw the first keyboard batch')
  const answeredBefore = answered.length
  await until(() => handled.length === started, 'the host to finish the requests it has')
  const handledBefore = started
  let arrivals = 0
  host.link.on('box', arrived => { if (arrived.box === replayBox.box) arrivals++ })
  replayHello()
  await until(() => arrivals === 1, 'the copy to reach the host')
  await new Promise(resolve => setTimeout(resolve, 100))
  assert.equal(started, handledBefore, 'the host does not handle the copy')
  assert.deepEqual(writes, ['hello\r', 'second', 'third'])
  assert.equal(answered.length, answeredBefore)
  live = true
  const held = await desktop.remoteTerminal(id, { op: 'open', task: task.key, outputReceipts: true })
  assert.equal(held.watchOnSync, true)
  assert.equal(held.outputReceipts, true)
  watching = { host: id, viewer: desktopId }
  const frames = []
  const pushed = (device, frame) => { if (device === id) frames.push(frame) }
  desktop.on('terminalOutput', pushed)
  const subscribed = desktop.remoteTerminal(id, { op: 'sync', lease: held.lease, sequence: 1, from: held.next, size: { cols: 88, rows: 28 }, watch: true })
  void subscribed.catch(() => undefined)
  try {
    await until(() => heldReply, 'the relay to hold the first sync reply')
    assert.deepEqual(sizes.at(-1), [88, 28])
    const print = words => { output += words; end += words.length; notifyOutput() }
    const printed = 'Live while the reply is held\r\n'
    print(printed)
    await until(() => frames.some(frame => frame.lease === held.lease && frame.data === printed), 'live output before the sync reply')
    print('Second frame\r\n')
    await until(() => frames.length === 2, 'the second live frame')
    print('More output\r\n')
    await new Promise(resolve => setTimeout(resolve, 100))
    assert.equal(frames.length, 2)
    await desktop.remoteTerminal(id, { op: 'receipt', lease: held.lease, from: frames[1].next })
    await until(() => frames[2]?.data === 'More output\r\n', 'the encrypted viewer receipt to resume output')

    const backlog = 'An agent repaints the last row\r\n'.repeat(1700)
    const screen = '\x1b[H' + '\x1b[31mCurrent\x1b[0m output\r\n'.repeat(640)
    painted = { text: screen, end: end + backlog.length }
    print(backlog)
    await until(() => frames[3]?.reset, 'the current screen to replace the backlog')
    assert.ok(packedScreen?.length < 1000)
    assert.equal(frames[3].data, screen, 'the desktop receives the restored screen as ordinary terminal output')
    assert.equal(frames[3].next, end)
    assert.equal(frames[3].compressed, undefined)
  } finally {
    watching = undefined
    desktop.off('terminalOutput', pushed)
    heldReply?.()
  }
  await subscribed
  await host.setActOnThis(false)
  await assert.rejects(desktop.remoteTerminal(id, { op: 'sync', lease: held.lease, sequence: 2, from: end }), /has not allowed/)
  const activity = host.state().acted
  assert.deepEqual(activity.map(({ name, what }) => [name, what]), [
    ['Second desktop', 'Opened remote Terminal'],
    ['Terminal controller', 'Opened remote Terminal'],
    ['Terminal controller', 'Opened remote Terminal']
  ])
  await until(async () => (await store.read('reach-acted'))?.length === activity.length, 'the activity to be saved')
  assert.deepEqual(await store.read('reach-acted'), activity)
  assert.deepEqual(relay.errors, [])
})

test('remote approval needs a Terminal grant and the current reviewable request', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-reach-approval-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const tasks = new Tasks()
  const request = { id: 'r1', remoteApprovalId: 'first', kind: 'command', command: 'printf first', raw: 'printf first', folder: root, offersAlways: true }
  const positional = 'example-tool password sample-passphrase'
  const secret = { ...request, id: 'private', command: positional, raw: positional }
  const edit = { id: 'edit', remoteApprovalId: 'an-edit', kind: 'edit', folder: root, files: [path.join(root, 'src', 'index.ts')], offersAlways: false }
  const task = { ...tasks.tasks[2], folder: root, pending: [request, secret, edit] }
  tasks.tasks = [task]
  tasks.terminal = async () => { throw new Error('Chat approval does not need to open a terminal') }
  tasks.decideApproval = (key, id, decision, matches) => {
    const live = task.pending.find(item => item.id === id)
    if (!live || !matches(live)) throw new Error('That request changed or was answered.')
    tasks.answer(key, id, decision)
  }
  const owner = await device('Approval owner', 'computer', { account: signedIn('token-approval') })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the approval group')
  const desktop = await device('Another approval desktop')
  const host = await device('Approval host', 'server', { tasks })
  for (const peer of [desktop, host]) await add(owner, peer)
  const id = host.state().me.device
  const offered = viewer => viewer.remoteTasks().find(item => item.device === id)?.tasks[0]?.pending
  await host.setControlAccess(desktop.state().me.device, true)
  const ownerId = owner.state().me.device
  await host.setSharedFolder(root, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  const first = await until(() => offered(owner)?.find(item => item.approval), 'a reviewable approval')
  assert.equal(first.folder, root)
  assert.equal(first.command, request.raw)
  assert.equal(offered(owner).find(item => item.id === 'private').approval, undefined, 'redacted command details cannot be approved')
  assert.equal(offered(owner).find(item => item.id === 'private').command, 'Review this command on its computer')
  assert.deepEqual(offered(owner).find(item => item.id === 'edit').files, edit.files)
  assert.ok(offered(owner).find(item => item.id === 'edit').approval)
  await until(() => offered(desktop)?.length === 3, 'the other desktop to see requests')
  assert.ok(offered(desktop).every(item => !item.approval))
  const allow = { what: 'allow-once', task: task.key, request: request.id, token: first.approval }
  await assert.rejects(desktop.act(id, allow), /not granted approval access/)
  task.pending[0] = { ...request, remoteApprovalId: 'second' }
  await assert.rejects(owner.act(id, allow), /changed or was answered/)
  await assert.rejects(owner.act(id, { ...allow, what: 'refuse-approval' }), /changed or was answered/)
  assert.deepEqual(tasks.done, [])
  host.tasksChanged()
  const second = await until(() => offered(owner)?.find(item => item.id === request.id && item.approval !== first.approval && item.approval), 'the replacement request')
  await owner.act(id, { ...allow, token: second.approval })
  await assert.rejects(owner.act(id, { ...allow, token: second.approval }), /changed or was answered/)
  assert.deepEqual(tasks.done, [['answer', task.key, request.id, 'allow-once']])
  assert.match(host.state().acted[0].what, /Allowed a request once/)
  task.pending[0] = { ...request, remoteApprovalId: 'third' }
  host.tasksChanged()
  const third = await until(() => offered(owner)?.find(item => item.id === request.id && item.approval !== second.approval && item.approval), 'another approval')
  await host.setTerminalAccess(undefined, false)
  await assert.rejects(owner.act(id, { ...allow, token: third.approval }), /not granted approval access/)
  assert.equal(tasks.done.length, 1)
  assert.deepEqual(relay.errors, [])
})

test('a phone with Chat access can decide a reviewable approval without Terminal access', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-approval-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const command = 'cd other-worktree && git status --short'
  const request = { id: 'review', kind: 'command', command, raw: command, folder, remoteApprovalId: 'first' }
  const privateRequest = { ...request, id: 'private', raw: 'example-tool password sample-passphrase' }
  const task = { ...tasks.tasks[2], folder, pending: [request, privateRequest] }
  tasks.tasks = [task]
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  tasks.decideApproval = (key, id, decision, matches) => {
    const live = task.pending.find(item => item.id === id)
    if (!live || !matches(live)) throw new Error('That request changed or was answered.')
    tasks.answer(key, id, decision)
  }
  const owner = await device('Approval owner', 'computer', { account: signedIn('token-phone-approval') })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the approval group')
  const phone = await device('Chat phone', 'phone')
  const host = await device('Approval host', 'server', { tasks })
  for (const peer of [phone, host]) await add(owner, peer)
  await shareFolder(host, folder)
  const phoneId = phone.state().me.device
  const hostId = host.state().me.device
  const summary = () => phone.remoteTasks().find(item => item.device === hostId)?.tasks.find(item => item.key === task.key)
  await host.setControlAccess(phoneId, true)
  assert.equal((await until(summary, 'the phone summary')).pending.some(item => !!item.approval), false)
  await host.setChatAccess(phoneId, true)
  const seen = await until(() => summary()?.pending.find(item => item.approval), 'the phone approval')
  assert.equal(seen.command, command)
  assert.equal(seen.folder, folder)
  assert.equal(summary().remoteTerminal, undefined)
  assert.ok(!summary().pending.some(item => item.id === privateRequest.id && item.approval))
  // Revoke the grant after the phone sends its decision, before the host handles it.
  const deliver = Promise.withResolvers()
  let held = false
  const actOn = host.actOn
  t.mock.method(host, 'actOn', async function (pass, note) {
    if (!held && note.act.what === 'allow-once') {
      held = true
      await deliver.promise
    }
    return actOn.call(this, pass, note)
  })
  const allow = { what: 'allow-once', task: task.key, request: request.id, token: seen.approval }
  const inFlight = phone.act(hostId, allow)
  const refused = assert.rejects(inFlight, /approval access/)
  await until(() => held, 'the pending approval in transit')
  await host.setChatAccess(phoneId, false)
  deliver.resolve()
  await refused
  assert.deepEqual(tasks.done, [])
  task.pending[0] = { ...request, remoteApprovalId: 'second' }
  await host.setChatAccess(phoneId, true)
  const current = await until(() => summary()?.pending.find(item => item.approval && item.approval !== seen.approval), 'a fresh phone approval')
  await assert.rejects(phone.act(hostId, allow), /changed or was answered/)
  await phone.act(hostId, { ...allow, token: current.approval })
  await assert.rejects(phone.act(hostId, { ...allow, token: current.approval }), /changed or was answered/)
  task.pending.push({ ...request, remoteApprovalId: 'third' })
  host.tasksChanged()
  const replacement = await until(() => summary()?.pending.find(item => item.approval && item.approval !== current.approval), 'the next approval')
  await phone.act(hostId, { ...allow, what: 'refuse-approval', token: replacement.approval })
  assert.deepEqual(tasks.done, [
    ['answer', task.key, request.id, 'allow-once'],
    ['answer', task.key, request.id, 'refuse']
  ])
  assert.deepEqual(relay.errors, [])
})

test('a paired desktop sees when the Claude turn ends while its monitors continue', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-monitors-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const task = { ...tasks.tasks[2], folder, state: 'working', pending: [],
    monitors: [{ id: 'm1', label: 'Watch the checks' }, { id: 'm2', label: 'Watch the deploy' }],
    shells: [{ id: 's1', label: 'check-deploy --token=sample-credential' }] }
  tasks.tasks = [task]
  const host = await device('Monitoring host', 'computer', { account: signedIn('token-monitoring'), tasks })
  await host.connectAccount()
  await shareFolder(host, folder)
  const desktop = await device('Monitoring desktop')
  await add(host, desktop, true)
  const id = host.state().me.device
  const received = () => desktop.remoteTasks().find(peer => peer.device === id)?.tasks.find(row => row.key === task.key)
  const working = await until(received, 'the task summary')
  assert.deepEqual(working.monitors, [{ label: 'Watch the checks' }, { label: 'Watch the deploy' }])
  assert.deepEqual(working.shells, [{ label: 'check-deploy --token=••••' }])
  assert.equal(working.turnOver, undefined)
  task.turnOver = true
  host.tasksChanged()
  const watching = await until(() => received()?.turnOver && received(), 'the ended turn with the same monitors')
  assert.equal(watching.state, 'working')
  assert.deepEqual(watching.monitors, working.monitors)
  await assert.rejects(desktop.act(id, { what: 'stop', task: task.key }), /turn has already ended/)
  assert.deepEqual(tasks.done, [])
  Object.assign(task, { state: 'idle', turnOver: false, monitors: [], shells: [] })
  host.tasksChanged()
  const idle = await until(() => received()?.state === 'idle' && received(), 'the finished background work')
  assert.equal(idle.monitors, undefined)
  assert.equal(idle.shells, undefined)
  assert.equal(idle.turnOver, undefined)
  assert.deepEqual(relay.errors, [])
})

test('only Terminal access can start a new task on the host, in its current shared folder', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-remote-start-')))
  const outside = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-outside-shared-root-')))
  t.after(async () => { await rm(root, { recursive: true, force: true }); await rm(outside, { recursive: true, force: true }) })
  const nested = path.join(root, 'Projects', 'Backend')
  await mkdir(nested, { recursive: true })
  await symlink(outside, path.join(root, 'Outside'), process.platform === 'win32' ? 'junction' : 'dir')
  const tasks = new Tasks()
  tasks.tasks = []
  let groups = cleanGroups(null)
  tasks.groups = { get: () => groups, change: change => { groups = applyGroupChange(groups, change) } }
  tasks.terminal = async () => { throw new Error('Starting does not need an open terminal') }
  tasks.status = async () => [{ runner: 'codex', name: 'Codex', installed: true }, { runner: 'claude', name: 'Claude Code', installed: false }]
  let authorize
  tasks.start = async (request, checkAccess) => {
    if (request.prompt === 'Check after revocation') await new Promise(resolve => { authorize = resolve })
    checkAccess()
    tasks.done.push(request)
    const task = { key: 'codex:created', runner: 'codex', agent: 'Codex', title: request.prompt, folder: request.folder, state: 'idle',
      updatedAt: Date.now(), mine: true, commandsRunning: false, line: '', pending: [] }
    tasks.tasks.push(task)
    return task
  }
  const managerStore = memoryStore()
  const owner = await device('Starting desktop', 'computer', { account: signedIn('token-start'), store: managerStore })
  await owner.connectAccount()
  const host = await device('Start host', 'computer', { tasks })
  tasks.phone = {
    usage: async () => ({ kind: 'tokens', period: '7d', total: 1234 }),
    limits: () => [{ label: 'weekly', provider: 'OpenAI', usedPercent: 29 }]
  }
  tasks.phoneMessage = async () => 'sent'
  const viewer = await device('View desktop')
  const phone = await device('View phone', 'phone')
  for (const peer of [host, viewer, phone]) await add(owner, peer)
  const id = host.state().me.device
  const report = from => from.remoteTasks().find(peer => peer.device === id)
  await host.setSharedFolder(root, { actOnThis: true, includeSubfolders: true })
  for (const peer of [owner, viewer, phone]) await host.setControlAccess(peer.state().me.device, true)
  await host.setChatAccess(viewer.state().me.device, true)
  await until(() => report(owner)?.canAct, 'remote actions to be enabled')
  assert.equal(report(owner).start, undefined)
  await host.setTerminalAccess(owner.state().me.device, true)
  const offer = await until(() => report(owner)?.start, 'the Terminal desktop to see installed agents')
  assert.deepEqual(offer.agents, [{ runner: 'codex', name: 'Codex' }])
  assert.equal(offer.folder, path.basename(root))
  assert.equal(offer.browseFolders, true)
  assert.equal(offer.createFolders, true)
  assert.equal(offer.reviewClaudeFolder, undefined)
  assert.deepEqual(await owner.readRemoteFolders(id, offer.token, '', 0), { path: '', names: ['Projects'] })
  assert.deepEqual(await owner.readRemoteFolders(id, offer.token, 'Projects', 0), { path: 'Projects', names: ['Backend'] })
  await assert.rejects(owner.readRemoteFolders(id, offer.token, '..', 0), /Choose a folder shared/)
  await assert.rejects(owner.readRemoteFolders(id, offer.token, 'Outside', 0), /unavailable/)
  await assert.rejects(viewer.act(id, { what: 'list-folders', token: offer.token, folder: '', offset: 0 }), /Terminal access changed/)
  const newFolder = { what: 'create-folder', token: offer.token, parent: 'Projects', name: 'vsms' }
  await assert.rejects(viewer.act(id, newFolder), /Terminal access changed/)
  await assert.rejects(phone.act(id, newFolder), /phone can only/)
  await assert.rejects(owner.act(id, { ...newFolder, name: '../Elsewhere' }), /valid folder name/)
  await assert.rejects(owner.act(id, { ...newFolder, parent: 'Outside' }), /unavailable/)
  await assert.rejects(owner.act(id, { ...newFolder, parent: '', name: 'Outside' }), /already in use/)
  await assert.rejects(realpath(path.join(outside, 'vsms')), { code: 'ENOENT' })
  assert.deepEqual(await Promise.all([
    owner.createRemoteFolder(id, offer.token, 'Projects', 'vsms'),
    owner.createRemoteFolder(id, offer.token, 'Projects', 'vsms')
  ]), ['Projects/vsms', 'Projects/vsms'])
  assert.deepEqual(await owner.readRemoteFolders(id, offer.token, 'Projects', 0), { path: 'Projects', names: ['Backend', 'vsms'] })
  assert.equal(host.state().acted.filter(entry => entry.what === 'Created folder vsms').length, 1)
  assert.equal(report(viewer)?.start, undefined)
  assert.equal(report(phone)?.start, undefined)
  assert.equal(report(owner).agentUsage, true)
  assert.equal(report(viewer)?.agentUsage, undefined)
  const usage = await owner.readAgentUsage(id)
  assert.deepEqual(usage.agents[0].usage.measured, { kind: 'tokens', period: '7d', total: 1234 })
  assert.deepEqual(usage.agents[0].usage.limits, [{ label: 'weekly', provider: 'OpenAI', usedPercent: 29 }])
  await assert.rejects(viewer.readAgentUsage(id), /sharing agent usage/)
  await owner.changeRemoteGroups(id, { kind: 'make', id: 'reports-9', name: 'Release checks' })
  const group = await until(() => report(owner)?.groups?.find(row => row.name === 'Release checks'), 'the host to share the new group')
  assert.equal(group.startIn, path.basename(root))
  assert.equal(groups.made[0].workspace, root)
  assert.ok(!JSON.stringify(group).includes(root), 'the shared group lets the host resolve the real directory')
  const request = { what: 'start-task', id: 'a'.repeat(24), token: offer.token, runner: 'codex', text: 'Check the build', group: group.id, folder: 'Projects/Backend' }
  await assert.rejects(viewer.act(id, request), /not granted Terminal access/)
  await assert.rejects(phone.act(id, request), /phone can only/)
  await assert.rejects(owner.startRemoteTask(id, { ...request, id: 'b'.repeat(24), runner: 'claude' }), /agent is unavailable/)
  await assert.rejects(owner.startRemoteTask(id, { ...request, id: 'e'.repeat(24), folder: 'Outside' }), /unavailable/)
  assert.deepEqual(await Promise.all([owner.startRemoteTask(id, request), owner.startRemoteTask(id, request)]), ['codex:created', 'codex:created'])
  assert.deepEqual(tasks.done, [{ folder: nested, runner: 'codex', prompt: request.text, asks: true }])
  assert.equal(groups.placed['codex:created']?.group, 'made:reports-9')
  await until(() => report(viewer)?.tasks.some(task => task.key === 'codex:created' && task.canSend), 'the task to accept messages from a desktop')
  assert.equal(await viewer.act(id, { what: 'send-message', task: 'codex:created', id: 'c'.repeat(24), text: 'Give me the result' }), 'sent')
  tasks.tasks[0].state = 'waiting'
  tasks.tasks[0].pending = [{ id: 'approve-1', kind: 'command', command: 'npm test', offersAlways: false }]
  host.tasksChanged()
  const notices = () => remoteWaitingNotices(owner.notificationTasks())
  const notice = await until(() => notices().find(item => item.online), 'the managing PC to get an approval alert')
  assert.equal(notice.key, `remote:${id}:codex:created`)
  assert.equal(notice.canAllow, false)
  assert.match(taskNotificationText([notice], true).title, /^Start host · Codex needs input/)
  assert.equal(remoteWaitingNotices(viewer.notificationTasks()).length, 0)
  await owner.setDeviceNotifications(id, false)
  assert.equal(owner.state().devices.find(device => device.device === id).notifications, false)
  assert.deepEqual(await managerStore.read('reach-muted-notifications'), [id])
  assert.equal(notices().length, 0)
  await owner.setDeviceNotifications(id, true)
  assert.equal(notices().length, 1)
  tasks.tasks[0].pending = []
  tasks.tasks[0].waitingFor = 'permission prompt'
  tasks.tasks[0].screen = true
  host.tasksChanged()
  const terminalNotice = await until(() => notices().find(item => item.id.endsWith('#screen')), 'a native Terminal approval alert')
  assert.equal(terminalNotice.key, notice.key)
  assert.equal(terminalNotice.canAllow, false)
  assert.match(taskNotificationText([terminalNotice], true).title, /^Start host · Codex needs input/)
  assert.equal(remoteWaitingNotices(viewer.notificationTasks()).length, 0)
  await owner.setDeviceNotifications(id, false)
  assert.equal(notices().length, 0)
  await owner.setDeviceNotifications(id, true)
  assert.equal(notices()[0].id, terminalNotice.id)
  tasks.tasks[0].yolo = { enabled: true, version: 'fixture-yolo' }
  host.tasksChanged()
  await until(() => report(owner).tasks[0]?.yolo?.enabled, 'YOLO mode to reach the managing PC')
  assert.equal(notices().length, 0, 'the ordinary Terminal permission prompt is quiet during YOLO')
  tasks.tasks[0].waitingFor = 'an answer'
  host.tasksChanged()
  await until(() => notices().find(item => item.detail === 'an answer'), 'a native question still alerts in YOLO')
  tasks.tasks[0].waitingFor = undefined
  tasks.tasks[0].pending = [
    { id: 'approve-2', kind: 'command', command: 'npm test', offersAlways: false },
    { id: 'ask-1', kind: 'question', questions: [{ id: '0', text: 'Which theme?', options: ['Light', 'Dark'], free: false, secret: false }], offersAlways: false }
  ]
  host.tasksChanged()
  await until(() => notices().some(item => item.detail === 'Which theme?'), 'the real question to reach the managing PC')
  assert.deepEqual(notices().map(item => item.detailKind), ['question'])
  tasks.tasks[0].state = 'idle'
  host.tasksChanged()
  await until(() => notices().length === 0, 'the terminal approval notification to clear')
  const inFlight = assert.rejects(owner.startRemoteTask(id, { ...request, id: 'd'.repeat(24), text: 'Check after revocation' }), /Terminal access changed/)
  await until(() => authorize, 'the start to reach the runner')
  await host.setTerminalAccess(owner.state().me.device, false)
  authorize()
  await inFlight
  await until(() => !report(owner)?.start, 'the grant to disappear')
  assert.equal(tasks.done.length, 1)
  assert.deepEqual(relay.errors, [])
})

test('a remote task start can be confirmed after the reply is lost and the server restarts', { timeout: 15_000 }, async t => {
  // The host's confirmation is sealed, so the test reads each note before it is sealed (observeNotes) and the relay's `deliver`
  // hook drops the one that tells the desktop which task was started: the relay accepts the box and never hands it over.
  const noteOf = observeNotes(t)
  let ownerId, hostId
  let held
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = noteOf(box)
      if (!held && box.from === hostId && box.to === ownerId && note?.kind === 'acted' && note.startedTask === 'codex:started-1') { held = box; reply(); return }
      forward()
      reply()
    }
  })
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-start-receipt-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const tasks = new Tasks()
  tasks.tasks = []
  tasks.status = async () => [{ runner: 'codex', name: 'Codex', installed: true }]
  tasks.terminal = async () => { throw new Error('No terminal needed') }
  tasks.start = async (request, checkAccess) => {
    checkAccess()
    const task = { key: `codex:started-${tasks.tasks.length + 1}`, runner: 'codex', agent: 'Codex', title: request.prompt,
      folder: request.folder, state: 'idle', updatedAt: Date.now(), mine: true, commandsRunning: false, line: '', pending: [] }
    tasks.tasks.push(task)
    return task
  }
  const store = memoryStore()
  const hostOptions = { tasks, store }
  const owner = await device('Starting PC', 'computer', { account: signedIn('token-receipt') })
  await owner.connectAccount()
  const host = await device('Starting server', 'server', hostOptions)
  await add(owner, host)
  ownerId = owner.state().me.device
  hostId = host.state().me.device
  await host.setSharedFolder(root, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  const offer = () => owner.remoteTasks().find(peer => peer.device === hostId && peer.online)?.start
  const { token } = await until(offer, 'the start offer')
  const start = { what: 'start-task', id: 'a'.repeat(24), token, runner: 'codex', text: 'Run the release checks' }
  const interrupted = owner.startRemoteTask(hostId, start).then(() => 'confirmed', error => error.message)
  await until(() => held, 'the relay to hold the start confirmation')
  const saved = await store.read('reach-start-receipts')
  assert.ok(saved, 'the task receipt is written before its reply')
  assert.equal(saved.find(([key]) => key === `${ownerId}:${start.id}`)[1].task, 'codex:started-1')
  assert.ok(!JSON.stringify(saved).includes(start.text))
  assert.ok(!JSON.stringify(saved).includes(token))
  assert.equal(tasks.tasks.length, 1)

  const partial = { ...start, id: 'd'.repeat(24), text: 'Check the deployment' }
  const write = store.write
  store.write = async (name, value) => {
    if (name === 'reach-start-receipts' && value.some(([, receipt]) => receipt.task === 'codex:started-2'))
      throw new Error('disk unavailable after the runner started')
    await write(name, value)
  }
  await assert.rejects(owner.startRemoteTask(hostId, partial), /did not confirm the new task/)
  store.write = write
  assert.equal(tasks.tasks.length, 2)
  await host.stop()
  assert.match(await interrupted, /did not confirm the new task/)

  const restarted = await device('Starting server', 'server', hostOptions)
  const after = await until(() => offer()?.token !== token && offer(), 'the restarted server’s start offer')
  assert.equal(restarted.state().me.device, hostId)
  assert.equal(await owner.checkRemoteStart(hostId, start.id), 'codex:started-1')
  assert.equal(await owner.checkRemoteStart(hostId, 'b'.repeat(24)), undefined)
  assert.equal(await owner.checkRemoteStart(hostId, partial.id), undefined)
  await assert.rejects(owner.startRemoteTask(hostId, { ...start, token: after.token }), /task request changed/)
  await assert.rejects(owner.startRemoteTask(hostId, { ...partial, token: after.token }), /task request changed/)
  await assert.rejects(owner.act(hostId, { ...start, id: 'c'.repeat(24) }), /Terminal access changed/)
  assert.equal(tasks.tasks.length, 2)
  await restarted.setTerminalAccess(ownerId, false)
  await assert.rejects(owner.act(hostId, { what: 'check-start', token: after.token, id: start.id }), /Terminal access changed/)
  assert.deepEqual(relay.errors, [])
})

test('a remote Claude folder review opens only for the desktop whose task needs it', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-remote-folder-review-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const folder = path.join(root, 'New project')
  await mkdir(folder)
  const tasks = new Tasks()
  tasks.tasks = []
  tasks.status = async () => [{ runner: 'claude', name: 'Claude Code', installed: true }]
  tasks.terminal = async () => { throw new Error('No other terminal is shared') }
  let approved = false
  let closed = 0
  let finishOpening
  tasks.reviewFolder = async (directory, checkAccess) => {
    assert.equal(directory, folder)
    await new Promise(resolve => { finishOpening = resolve })
    checkAccess()
    const text = 'Trust this folder?'
    return {
      active: () => true, read: () => ({ text, end: text.length }),
      write: input => { if (input === 'y') approved = true }, resize() {}, close: () => { closed++ }
    }
  }
  tasks.start = async (request, checkAccess) => {
    checkAccess()
    if (!approved) throw new Error('Review this folder in Claude Code before starting the task.')
    tasks.done.push(request)
    const task = { key: 'claude:started', runner: 'claude', agent: 'Claude Code', title: request.prompt, folder: request.folder,
      state: 'idle', updatedAt: Date.now(), mine: true, commandsRunning: false, line: '', pending: [] }
    tasks.tasks.push(task)
    return task
  }
  const owner = await device('Starting computer', 'computer', { account: signedIn('token-folder-review') })
  await owner.connectAccount()
  const host = await device('Claude host', 'server', { tasks })
  const other = await device('Another desktop')
  await add(owner, host)
  await add(owner, other)
  const id = host.state().me.device
  const offerOf = peer => peer.remoteTasks().find(host => host.device === id)?.start
  await host.setSharedFolder(root, { actOnThis: true, includeSubfolders: true })
  for (const peer of [owner, other]) {
    await host.setControlAccess(peer.state().me.device, true)
    await host.setTerminalAccess(peer.state().me.device, true)
  }
  const offer = await until(() => offerOf(owner), 'the Claude start offer')
  await until(() => offerOf(other)?.reviewClaudeFolder, 'the second desktop’s start offer')
  assert.equal(offer.reviewClaudeFolder, true)
  const request = { what: 'start-task', id: 'a'.repeat(24), token: offer.token, runner: 'claude', text: 'Read my draft', folder: 'New project' }
  const review = { op: 'open', review: request.id }
  await assert.rejects(owner.remoteTerminal(id, review), /Start the task again/)
  await assert.rejects(owner.startRemoteTask(id, request), /Review this folder in Claude Code/)
  await assert.rejects(other.remoteTerminal(id, review), /Start the task again/)
  const opening = owner.remoteTerminal(id, review)
  await until(() => finishOpening, 'the host to begin opening the native review')
  assert.deepEqual(tasks.done, [])
  assert.equal(approved, false)
  finishOpening()
  const frame = await opening
  assert.equal(frame.data, 'Trust this folder?')
  await owner.remoteTerminal(id, { op: 'sync', lease: frame.lease, sequence: 1, from: frame.next, input: 'y' })
  await owner.remoteTerminal(id, { op: 'close', lease: frame.lease })
  await until(() => closed === 1, 'the review terminal to close')
  const retry = { ...request, id: 'b'.repeat(24) }
  assert.deepEqual(await Promise.all([owner.startRemoteTask(id, retry), owner.startRemoteTask(id, retry)]), ['claude:started', 'claude:started'])
  assert.deepEqual(tasks.done, [{ folder, runner: 'claude', prompt: 'Read my draft', asks: true }])

  finishOpening = undefined
  const interrupted = assert.rejects(owner.remoteTerminal(id, review), /Terminal access changed/)
  await until(() => finishOpening, 'the next review terminal to start opening')
  await host.setSharedFolder(root, { includeSubfolders: false })
  finishOpening()
  await interrupted
  const restricted = await until(() => offerOf(owner)?.token !== offer.token && offerOf(owner), 'the restricted shared project')
  assert.equal(restricted.createFolders, undefined)
  await assert.rejects(owner.act(id, { what: 'create-folder', token: restricted.token, parent: '', name: 'Blocked' }), /isn’t sharing subfolders/)
  await assert.rejects(realpath(path.join(root, 'Blocked')), { code: 'ENOENT' })
  assert.deepEqual(relay.errors, [])
})

test('continuing a saved Claude session offers its folder review to the requesting desktop', async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-continue-folder-review-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const task = { key: 'claude:saved', runner: 'claude', agent: 'Claude Code', title: 'Saved conversation', folder,
    state: 'idle', updatedAt: Date.now(), mine: false, commandsRunning: false, line: '', pending: [] }
  const tasks = new Tasks()
  tasks.tasks = [task]
  tasks.terminal = async () => { throw new Error('No live terminal is shared') }
  tasks.phone = { detail: async () => ({ task, log: [] }) }
  tasks.phoneMessage = async () => 'queued'
  const token = 'r'.repeat(43)
  const review = { op: 'open', review: token }
  const resume = { what: 'take-over', task: task.key, token }
  let approved = false
  let resumed = 0
  let closed = 0
  let heldReview
  tasks.reviewFolder = async (actual, checkAccess) => {
    assert.equal(actual, folder)
    if (heldReview) {
      heldReview.began.resolve()
      await heldReview.finished.promise
    }
    checkAccess()
    const text = 'Trust this folder?'
    return { active: () => true, read: () => ({ text, end: text.length }),
      write: input => { if (input === 'y') approved = true }, resize() {}, close: () => { closed++ } }
  }
  tasks.terminalHandoff = {
    offer: session => session.mine ? undefined : { kind: 'saved', token },
    takeOver: async (session, received, allowed) => {
      assert.equal(session.key, task.key)
      assert.equal(received, token)
      assert.equal(allowed(), true)
      if (!approved) throw new Error('Review this folder in Claude Code before starting the task.')
      resumed++
      task.mine = true
    }
  }
  const owner = await device('Managing desktop', 'computer', { account: signedIn('token-review-continue') })
  await owner.connectAccount()
  const host = await device('Claude host', 'server', { tasks })
  const other = await device('Other desktop')
  await add(owner, host)
  await add(owner, other)
  const hostId = host.state().me.device
  const ownerId = owner.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, includeTerminal: true, includeTerminalHistory: true })
  for (const peer of [owner, other]) await host.setControlAccess(peer.state().me.device, true)
  const offer = (peer = owner) => peer.remoteTasks().find(device => device.device === hostId)?.tasks.find(item => item.key === task.key)?.handoff
  await until(() => offer()?.token === token, 'saved session offer')
  assert.equal(offer().reviewClaudeFolder, undefined)
  await assert.rejects(owner.remoteTerminal(hostId, review), /cannot review/)
  for (const peer of [owner, other]) await host.setTerminalAccess(peer.state().me.device, true)
  await until(() => offer()?.reviewClaudeFolder && offer(other)?.reviewClaudeFolder, 'folder review capability')
  await assert.rejects(owner.remoteTerminal(hostId, review), /Choose Continue again/)
  await assert.rejects(owner.act(hostId, resume), /Review this folder in Claude Code/)
  await assert.rejects(other.remoteTerminal(hostId, review), /Choose Continue again/)

  const hold = { began: Promise.withResolvers(), finished: Promise.withResolvers() }
  heldReview = hold
  t.after(() => hold.finished.resolve())
  const opening = assert.rejects(owner.remoteTerminal(hostId, review), /Terminal access changed|Terminal access ended/)
  await hold.began.promise
  await host.setTerminalAccess(ownerId, false)
  hold.finished.resolve()
  await opening
  heldReview = undefined
  assert.equal(resumed, 0)

  await host.setTerminalAccess(ownerId, true)
  await assert.rejects(owner.act(hostId, resume), /Review this folder in Claude Code/)
  const frame = await owner.remoteTerminal(hostId, review)
  assert.equal(frame.data, 'Trust this folder?')
  assert.equal(approved, false)
  await owner.remoteTerminal(hostId, { op: 'sync', lease: frame.lease, sequence: 1, from: frame.next, input: 'y' })
  await owner.remoteTerminal(hostId, { op: 'close', lease: frame.lease })
  await until(() => closed === 1, 'the folder review to close')
  await owner.act(hostId, resume)
  assert.equal(resumed, 1)
  assert.equal(task.mine, true)
  assert.deepEqual(relay.errors, [])
})

for (const [kind, viewer] of [['server', 'phone'], ['computer', 'phone'], ['computer', 'managing desktop']])
test(`a ${viewer} can continue a saved Claude job on a ${kind} through Chat using the existing grants`, async t => {
  const { relay, device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-continue-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const task = { key: 'claude:saved', id: 'saved', runner: 'claude', agent: 'Claude Code', title: 'Saved conversation', folder,
    state: 'idle', job: 'f0a1c550', updatedAt: Date.now(), mine: false, commandsRunning: false, line: '', pending: [] }
  const active = { ...task, key: 'claude:active', id: 'active', state: 'working' }
  const busy = { ...task, key: 'claude:busy', id: 'busy', commandsRunning: true, line: 'local command preview' }
  const tasks = new Tasks()
  tasks.tasks = [task, active, busy]
  tasks.phone = { detail: async () => ({ task, log: [] }) }
  tasks.phoneMessage = async (key, words) => { tasks.done.push([key, words]); return 'sent' }
  const token = 'c'.repeat(43)
  const activeToken = 'a'.repeat(43)
  const checking = Promise.withResolvers(), release = Promise.withResolvers()
  t.after(() => release.resolve())
  let pause = false
  let folderTrusted = false
  tasks.terminalHandoff = {
    offer: async (item, fromPhone) => item.mine ? undefined : item.key === active.key
      ? { kind: 'terminal', token: activeToken, interrupts: true } : { kind: 'saved', token, ...(!fromPhone && { needsTerminal: true }) },
    takeOver: async (item, received, allowed, fromPhone) => {
      assert.equal(fromPhone, true)
      assert.equal(item.key, task.key)
      assert.equal(received, token)
      if (pause) {
        checking.resolve()
        await release.promise
      }
      if (!allowed()) throw new Error('Access changed')
      if (!folderTrusted) throw new Error('Review this folder in Claude Code before starting the task.')
      task.mine = true
    }
  }
  const manager = await device('Managing PC', 'computer', { account: signedIn('phone-continue') })
  await manager.connectAccount()
  const host = await device('Session host', kind, { tasks })
  await add(manager, host)
  const controller = viewer === 'phone' ? await device('Phone', 'phone') : manager
  if (controller !== manager) await add(manager, controller)
  const hostId = host.state().me.device, controllerId = controller.state().me.device
  const shared = key => controller.remoteTasks().find(peer => peer.device === hostId)?.tasks.find(item => item.key === key)
  const resume = { what: 'take-over', task: task.key, token }
  const reply = { what: 'send-message', task: task.key, text: 'hi', id: 'b'.repeat(24) }
  await host.setSharedFolder(folder, { actOnThis: true, includeTerminal: kind === 'server', includeTerminalHistory: true })
  await host.setControlAccess(controllerId, true)
  await host.setChatAccess(controllerId, false)
  await until(() => shared(task.key)?.canRead, 'saved conversation for reading')
  assert.equal(shared(task.key).handoff, undefined)
  await assert.rejects(controller.act(hostId, resume), /no longer available/)
  await host.setChatAccess(controllerId, true)
  await until(() => shared(task.key)?.handoff?.token === token, 'saved session available to continue')
  assert.deepEqual(shared(task.key).handoff, { kind: 'saved', token })
  assert.equal(shared(task.key).remoteTerminal, undefined)
  assert.equal(shared(active.key).handoff, undefined)
  assert.equal(shared(busy.key).handoff, undefined, 'an adapter cannot offer Continue during a running command')
  if (kind === 'server') {
    const preview = manager.remoteTasks().find(peer => peer.device === hostId)?.tasks.find(item => item.key === busy.key)
    assert.deepEqual([preview.line, preview.commandsRunning, preview.pending], ['', false, []])
  }
  await assert.rejects(controller.act(hostId, { ...resume, task: busy.key }), /Continue this session on its host/)
  await assert.rejects(controller.act(hostId, { ...resume, task: active.key, token: activeToken, interrupt: true }), /Continue this session on its host/)
  await assert.rejects(controller.act(hostId, { ...resume, interrupt: true }), /Continue this session on its host/)
  await assert.rejects(controller.act(hostId, reply), /Continue this conversation/)
  await assert.rejects(controller.act(hostId, resume), kind === 'computer'
    ? /on its computer to review the folder/ : /from your managing computer to review the folder/)
  assert.equal(task.mine, false)
  folderTrusted = true
  pause = true
  const canceled = assert.rejects(controller.act(hostId, resume), /Access changed/)
  await checking.promise
  await host.setChatAccess(controllerId, false)
  release.resolve()
  await canceled
  assert.equal(task.mine, false)
  await until(() => !shared(task.key)?.handoff, 'the continuation offer to be removed')
  await host.setChatAccess(controllerId, true)
  await until(() => shared(task.key)?.handoff?.token === token, 'the restored continuation offer')
  await controller.act(hostId, resume)
  await until(() => shared(task.key)?.mine && shared(task.key)?.canSend, 'the reply composer on the same session')
  assert.equal(await controller.act(hostId, reply), 'sent')
  assert.deepEqual(tasks.done, [[task.key, 'hi']])
  assert.deepEqual(relay.errors, [])
})

test('a paired desktop reads scoped pictures and sends actual file bytes to the agent on a headless host', async t => {
  // File chunks are sealed as binary notes (see observeFileNotes). The relay's `deliver` hook holds the first chunk of an upload and
  // delivers the first later chunk's box twice (the host's encrypted session takes a box once). The desktop also asks for that chunk
  // twice in separate boxes, as a request that was retried, which the host must take as one.
  const noteOf = observeFileNotes(t)
  let ownerId, hostId
  let upload
  const { relay, device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = noteOf(box)
      if (upload && box.from === ownerId && box.to === hostId && note?.kind === 'act' && note.act.what === 'attachment-chunk' && note.act.id === upload.id) {
        if (note.act.file === 0 && note.act.offset === 0) { upload.held = { box, forward }; reply(); return }
        const sizeBefore = upload.later.size
        const key = note.act.file + ':' + note.act.offset
        upload.later.set(key, (upload.later.get(key) ?? 0) + 1)
        if (sizeBefore === 0 && upload.parallel) forward()
      }
      forward()
      reply()
    }
  })
  const profile = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-attachments-')))
  t.after(() => rm(profile, { recursive: true, force: true }))
  const folder = path.join(profile, 'workspace')
  await mkdir(folder)
  await mkdir(path.join(profile, 'pasted'))
  const previousPicture = path.join(profile, 'pasted', 'paste-legacy.png')
  const legacyChunkSize = 96 * 1024
  const chunkSize = 128 * 1024
  const binaryBoxLimit = Math.ceil((chunkSize + 512) * 4 / 3)
  const smallBinaryBoxLimit = Math.ceil((legacyChunkSize + 512) * 4 / 3)
  const png = Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), Buffer.alloc(chunkSize - 8, 0x6c),
    Buffer.alloc(chunkSize), Buffer.alloc(33_400, 0x65)])
  const preview = Buffer.concat([png, Buffer.alloc(chunkSize, 0x21), Buffer.alloc(chunkSize, 0x37), Buffer.alloc(chunkSize, 0x88)])
  await writeFile(previousPicture, preview)
  const task = { key: 'codex:files', id: 'files', runner: 'codex', agent: 'Codex', title: 'Read screenshots', folder, state: 'idle',
    updatedAt: Date.now(), mine: true, screen: true, commandsRunning: false, line: '', pending: [] }
  const log = [{ id: 1, kind: 'you', at: Date.now(), text: `Picture: "${previousPicture}"` }]
  const tasks = new Tasks()
  tasks.tasks = [task]
  tasks.terminal = async () => { throw new Error('Staging files does not send terminal input') }
  tasks.status = async () => [{ runner: 'codex', name: 'Codex', installed: true }]
  tasks.start = async request => { tasks.done.push(request); return { ...task, key: 'codex:new-files' } }
  tasks.phone = { detail: async () => ({ task, log }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }), limits: () => [] }
  tasks.phoneMessage = async (key, words) => {
    assert.equal(key, task.key)
    log.push({ id: log.length + 1, kind: 'you', at: Date.now(), text: words })
    return 'sent'
  }
  const owner = await device('Attachment desktop', 'computer', { account: signedIn('token-attachments') })
  await owner.connectAccount()
  const host = await device('Attachment host', 'server', { tasks, attachmentFolder: profile })
  await add(owner, host)
  const id = host.state().me.device
  hostId = id
  ownerId = owner.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  const hostReport = () => owner.remoteTasks().find(item => item.device === id)
  await until(() => hostReport()?.tasks.some(row => row.canSend), 'the conversation to become writable')
  assert.equal(hostReport().attachments, true)
  assert.equal(hostReport().fileActions, true)
  const report = await owner.readSession(id, task.key)
  assert.ok(!JSON.stringify(report).includes(profile), 'the report contains a reference rather than a host filename')
  const previous = report.activity[0].attachments[0]
  assert.equal(previous.name, 'paste-legacy.png')
  const readChunk = host.pictureChunk.bind(host)
  const firstReply = Promise.withResolvers(), laterReplies = Promise.withResolvers()
  const offsets = []
  let largestPreviewBox = 0
  const inspectPreviewBox = box => { if (box.from === id) largestPreviewBox = Math.max(largestPreviewBox, box.box.length) }
  owner.link.on('box', inspectPreviewBox)
  host.pictureChunk = async (pass, action) => {
    offsets.push(action.offset)
    const chunk = await readChunk(pass, action)
    if (action.offset === chunkSize) await firstReply.promise
    if (action.offset > chunkSize) await laterReplies.promise
    return chunk
  }
  const reading = owner.readPicture(id, task.key, previous.picture)
  void reading.catch(() => undefined)
  try {
    await until(() => offsets.length >= 4, 'three chunk requests before the held replies', 1500)
    assert.deepEqual(offsets, [0, chunkSize, 2 * chunkSize, 3 * chunkSize])
    assert.equal(owner.asked.size, 3, 'preview requests in flight are bounded')
    laterReplies.resolve()
    await until(() => offsets.includes(5 * chunkSize), 'later chunks to make progress while the first is held', 1500)
    firstReply.resolve()
    assert.ok(await reading === 'data:image/png;base64,' + preview.toString('base64'), 'out-of-order replies form the original image')
    assert.equal(offsets.length, Math.ceil(preview.length / chunkSize), 'the larger chunks require fewer preview requests')
    assert.ok(largestPreviewBox >= chunkSize && largestPreviewBox <= binaryBoxLimit,
      `a full preview chunk is encoded once (${largestPreviewBox} characters)`)
  } finally {
    firstReply.resolve()
    laterReplies.resolve()
    host.pictureChunk = readChunk
    owner.link.off('box', inspectPreviewBox)
    await reading.catch(() => undefined)
  }
  assert.equal(await owner.readPicture(id, 'codex:someone-else', previous.picture), null)
  assert.equal(await owner.readPicture(id, task.key, 'z'.repeat(43)), null)

  const files = [{ name: 'screenshot.png', bytes: png }, { name: '../ notes.txt', bytes: Buffer.from('Some notes') }, { name: 'COM¹.txt', bytes: Buffer.from('Device logs') }]
  const reply = { what: 'send-message', task: task.key, id: 'f'.repeat(24), createdAt: Date.now(), text: '' }
  const uploads = () => host.state().acted.filter(row => row.what.startsWith('Uploaded '))
  const sendFromOwner = owner.send.bind(owner)
  for (const parallel of [true, false]) {
    upload = { id: reply.id, parallel, later: new Map(), held: undefined }
    let repeated = 0
    if (parallel) owner.send = (device, note, ...rest) => {
      const later = note.kind === 'act' && note.act.what === 'attachment-chunk' && !(note.act.file === 0 && note.act.offset === 0)
      if (later && ++repeated === 1) void sendFromOwner(device, note, ...rest).catch(() => undefined)
      return sendFromOwner(device, note, ...rest)
    }
    // A host that does not echo the transfer in its reply to attachment-begin takes one chunk at a time and text, not raw bytes.
    if (!parallel) owner.send = (device, note, ...rest) => sendFromOwner(device, note.kind === 'act' && note.act.what === 'attachment-begin'
      ? { ...note, act: { ...note.act, transfer: undefined, binary: undefined, largeChunks: undefined } } : note, ...rest)
    const uploading = owner.sendFiles(id, reply, files)
    void uploading.catch(() => undefined)
    try {
      await until(() => upload.held, 'the first upload chunk to be held')
      const { data } = noteOf(upload.held.box).act
      assert.equal(Buffer.isBuffer(data), parallel, 'the upload uses raw bytes only after negotiation')
      const bytes = Buffer.isBuffer(data) ? data : Buffer.from(data, 'base64url')
      assert.equal(bytes.length, parallel ? chunkSize : legacyChunkSize)
      assert.ok(upload.held.box.box.length <= binaryBoxLimit, 'the larger upload fits the earlier frame budget')
      if (parallel) {
        await until(() => upload.later.size === 4 && owner.asked.size === 1, 'all later chunks to be accepted before the first', 1500)
        await until(() => [...upload.later.values()].reduce((sum, count) => sum + count, 0) === 5, 'the repeated chunk to reach the relay', 1500)
        assert.deepEqual([...upload.later.values()].sort(), [1, 1, 1, 2], 'one chunk reached the relay in two boxes')
      }
      else assert.equal(owner.asked.size, 1, 'the older host gets one chunk at a time')
      assert.equal(log.length, parallel ? 1 : 2, 'an incomplete upload is not handed to the agent')
      assert.equal(uploads().length, parallel ? 0 : 1)
      const { forward } = upload.held
      upload.held = undefined
      forward()
      assert.equal(await uploading, 'sent')
    } finally {
      owner.send = sendFromOwner
      upload.held?.forward()
      upload = undefined
      await uploading.catch(() => undefined)
    }
  }
  assert.equal(log.length, 2)
  const installed = log.at(-1).text.split('\n').slice(1)
  assert.ok(installed.every(file => file.startsWith(path.join(profile, 'received-attachments') + path.sep)))
  assert.deepEqual(await readFile(installed[0]), png)
  assert.equal(await readFile(installed[1], 'utf8'), 'Some notes')
  assert.equal(await readFile(installed[2], 'utf8'), 'Device logs')
  const sent = (await owner.readSession(id, task.key)).activity.at(-1)
  assert.equal(sent.text, '')
  assert.deepEqual(sent.attachments.map(file => file.name), ['screenshot.png', '.._ notes.txt', '_COM¹.txt'])
  owner.link.on('box', inspectPreviewBox)
  try {
    for (const binary of [true, undefined]) {
      largestPreviewBox = 0
      owner.send = (device, note, ...rest) => sendFromOwner(device, note.kind === 'act' && note.act.what === 'attachment-picture'
        ? { ...note, act: { ...note.act, binary, largeChunks: undefined } } : note, ...rest)
      assert.equal(await owner.readPicture(id, task.key, sent.attachments[0].picture), 'data:image/png;base64,' + png.toString('base64'))
      assert.equal(largestPreviewBox <= smallBinaryBoxLimit, binary === true, 'older previews use the supported chunk size and encoding')
      assert.ok(largestPreviewBox <= binaryBoxLimit)
    }
  } finally {
    owner.send = sendFromOwner
    owner.link.off('box', inspectPreviewBox)
  }

  let incomplete, staleChunk
  owner.send = (device, note, ...rest) => {
    if (note.kind === 'act' && note.act.what === 'attachment-begin') incomplete = note.act
    if (note.kind === 'act' && note.act.what === 'attachment-chunk') {
      staleChunk = note.act
      return sendFromOwner(device, { ...note, act: { ...note.act, data: Buffer.from('bad').toString('base64url') } }, ...rest)
    }
    return sendFromOwner(device, note, ...rest)
  }
  try {
    await assert.rejects(owner.terminalFiles(id, task.key, [{ name: 'integrity.txt', bytes: Buffer.from('abc') }]), /files did not reach the device intact/)
  } finally { owner.send = sendFromOwner }
  assert.deepEqual(uploads().map(row => row.what), ['Uploaded 3 files for Chat'])
  const transfer = 'b'.repeat(24)
  assert.equal((await owner.requestAct(id, { ...incomplete, transfer })).attachmentTransfer, transfer)
  await assert.rejects(owner.requestAct(id, staleChunk), /attachment transfer was interrupted/)

  const terminalFiles = await owner.terminalFiles(id, task.key, files)
  assert.deepEqual(await readFile(terminalFiles[0]), png)
  assert.equal(log.length, 2, 'Terminal upload does not send a Chat message')
  const offer = hostReport().start
  const start = { what: 'start-task', id: 'd'.repeat(24), token: offer.token, runner: 'codex', text: 'Check the screenshot' }
  assert.equal(await owner.startRemoteTask(id, start, files), 'codex:new-files')
  assert.equal(await owner.startRemoteTask(id, start, files), 'codex:new-files')
  assert.equal(tasks.done.length, 1)
  assert.deepEqual(uploads().map(({ device, name, what }) => [device, name, what]), [
    [ownerId, 'Attachment desktop', 'Uploaded 3 files for a new task'],
    [ownerId, 'Attachment desktop', 'Uploaded 3 files for Terminal'],
    [ownerId, 'Attachment desktop', 'Uploaded 3 files for Chat']
  ])
  const startedWith = tasks.done[0].prompt.split('\n')
  assert.equal(startedWith[0], start.text)
  assert.deepEqual(await readFile(startedWith[3]), png)
  await host.setTerminalAccess(owner.state().me.device, false)
  await until(() => hostReport()?.desktopReports && !hostReport()?.fileActions && !hostReport()?.start, 'upload permissions to be withdrawn')
  await assert.rejects(owner.terminalFiles(id, task.key, files), /(?:isn.t|is not) accepting files/)
  await assert.rejects(owner.startRemoteTask(id, start, files), /Terminal access changed/)

  await host.setSharedFolder(null)
  await until(() => !owner.remoteTasks().find(item => item.device === id)?.desktopReports, 'the host to stop sharing conversations')
  assert.equal(await owner.readPicture(id, task.key, previous.picture), null)
  await assert.rejects(owner.sendFiles(id, reply, files), /isn.t accepting attachments/)
  assert.deepEqual(relay.errors, [])
})
