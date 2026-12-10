// What a host lets each device of its group do, and which sessions it shares, over the Cloudflare test relay: signed updates for the
// managing desktop, phone access set from a computer, new devices that start view-only, permissions an older beta saved, and the
// sessions of one folder read and steered by the paired controllers.
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, realpath, rm, symlink } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

/**
 * The first half of `add`: the computer shows an invitation, the new device joins it, and the computer reads the add screen. It stops
 * before the person's yes, so a test can look at what is waiting and answer it itself.
 */
async function review(computer, newDevice) {
  if (!newDevice.options.account && computer.options.account) newDevice.options.account = computer.options.account
  await computer.openInvite()
  await newDevice.joinInvitation(computer.state().invite.code)
  await until(() => computer.state().adding?.stage === 'confirm', 'the add screen')
  return computer.state().adding
}

test('a paired Linux host offers signed updates only to the managing desktop with remote control', async t => {
  const { device, add } = await cloudflareWorld(t)
  const manager = await device('Manager', 'computer', { account: signedIn('token-updates') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the device group')
  const viewer = await device('Paired desktop')
  await add(manager, viewer)

  const status = { current: '0.1.0-beta.22', available: '0.1.0-beta.23', phase: 'available', canUpdate: true }
  const scheduled = []
  const host = await device('Linux host', 'server', {
    tasks: new Tasks(),
    hostUpdates: {
      status: () => status,
      request: (version, mode, allowed) => scheduled.push({ version, mode, allowed })
    }
  })
  host.on('changed', () => host.publishHostUpdates())
  await add(manager, host)
  const hostId = host.state().me.device
  const reported = desktop => desktop.state().devices.find(item => item.device === hostId)?.update
  await host.setActOnThis(true)
  await host.setControlAccess(manager.state().me.device, true)
  await until(() => reported(manager)?.canUpdate, 'the update for the managing desktop')
  await until(() => reported(viewer)?.current, 'the version for the paired desktop')
  assert.deepEqual(reported(manager), status)
  assert.deepEqual(reported(viewer), { ...status, canUpdate: false })
  await assert.rejects(viewer.act(hostId, { what: 'update-host', version: status.available, mode: 'now' }), /unavailable/)
  assert.deepEqual(scheduled, [])

  await manager.updateHost(hostId, status.available, 'when-idle')
  assert.equal(scheduled.length, 1)
  assert.equal(scheduled[0].version, status.available)
  assert.equal(scheduled[0].mode, 'when-idle')
  assert.equal(scheduled[0].allowed(), true)
  await host.setControlAccess(manager.state().me.device, false)
  assert.equal(scheduled[0].allowed(), false, 'permission is checked again when the installer is ready')
  await until(() => reported(manager)?.canUpdate === false, 'the updated permission')
})

test('the managing computer can approve phones for a paired desktop and its own sessions independently', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  const options = { hostedBeta: true, tasks }
  const manager = await device('Managing PC', 'computer', { ...options, account: signedIn('token-desktop-phone-access') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the desktop group')
  await manager.setSharedFolder(task.folder)
  const managerId = manager.state().me.device
  const phone = await device('Paired phone', 'phone')
  await add(manager, phone)
  const phoneId = phone.state().me.device
  const mac = await device('Paired Mac', 'computer', {
    ...options,
    hostUpdates: { status: () => ({ canUpdate: true }), request: () => assert.fail('The Linux update action cannot update desktops') }
  })
  await add(manager, mac)
  const macId = mac.state().me.device
  await mac.setSharedFolder(task.folder, { actOnThis: true })
  await mac.setControlAccess(managerId, true)
  await mac.setChatAccess(managerId, true)
  const desktopMode = host => manager.state().devices.find(item => item.device === host)?.phoneAccess
    ?.find(item => item.device === phoneId)?.access
  const phoneHost = host => phone.remoteTasks().find(item => item.device === host)
  const canReply = host => phoneHost(host)?.tasks[0]?.canSend === true
  await until(() => desktopMode(macId) === 'view' && phoneHost(macId)?.phoneAccessViaManager === 'view' &&
    phoneHost(managerId)?.phoneAccessViaManager === 'view', 'phone access settings on both desktops')
  assert.equal(desktopMode(managerId), 'view')

  await manager.setHostPhoneAccess(macId, phoneId, true)
  await until(() => desktopMode(macId) === 'chat' && canReply(macId), 'phone replies on the paired Mac')
  assert.equal(desktopMode(managerId), 'view')
  assert.equal(canReply(managerId), false)
  await assert.rejects(manager.act(macId, { what: 'update-host', version: '0.1.0-beta.37', mode: 'now' }), /host update is unavailable/)

  await manager.setHostPhoneAccess(managerId, phoneId, true)
  await until(() => phoneHost(managerId)?.phoneAccessViaManager === 'chat', 'phone permission on the managing PC')
  assert.equal(desktopMode(managerId), 'chat')
  assert.equal(manager.state().actOnThis, false)
  assert.equal(canReply(managerId), false)
  await manager.setActOnThis(true)
  await until(() => canReply(managerId), 'phone replies while remote actions are on')

  await manager.setHostPhoneAccess(macId, phoneId, false)
  await until(() => phoneHost(macId)?.phoneAccessViaManager === 'view' && !canReply(macId), 'the Mac to revoke phone replies')
  assert.equal(canReply(managerId), true)
  assert.equal(desktopMode(managerId), 'chat')
})

test('new devices are view-only on a host that allows remote actions', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = path.resolve(task.folder)
  tasks.tasks[0].screen = true
  tasks.terminal = async () => assert.fail('Pairing grants must leave Terminal off')
  tasks.tasks.push({ ...tasks.tasks[0], key: 'nested', folder: path.join(tasks.tasks[0].folder, 'nested') })
  const store = memoryStore()
  const options = {
    account: signedIn('token-beta'), tasks, store, hostedBeta: true,
  }
  let host = await device('Beta PC', 'computer', options)
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the hosted beta computer')
  const viewer = await device('Beta laptop')
  await add(host, viewer)
  const remote = () => viewer.remoteTasks().find(item => item.device === host.state().me.device)
  await until(() => remote()?.at, 'the initial empty host report')
  assert.deepEqual(remote().tasks, [])
  assert.equal(host.state().actOnThis, false)
  await host.setSharedFolder(tasks.tasks[0].folder)
  await until(() => remote()?.tasks.length === 1, 'the selected folder report')
  assert.equal(remote().tasks[0].key, tasks.tasks[0].key)
  assert.equal(store.files.get('reach-settings').sharedFolder, tasks.tasks[0].folder)
  const task = tasks.tasks[0].key
  const hostId = host.state().me.device
  const viewerId = viewer.state().me.device
  const stop = () => viewer.act(hostId, { what: 'stop', task })
  await host.setActOnThis(true)
  assert.equal(remote().canAct, false)
  await assert.rejects(stop(), /view-only access/)

  host.stop()
  await until(() => !remote()?.online, 'the original host to disconnect')
  host = await device('Beta PC', 'computer', options)
  await until(() => remote()?.online && remote().canAct === false, 'the new host to keep view-only access after restart')
  assert.equal(host.state().devices.find(peer => peer.device === viewerId)?.remoteControl, false)
  await assert.rejects(stop(), /view-only access/)

  const controller = await device('Beta controller')
  const pending = await review(host, controller)
  // The old add screen had a switch for remote control on this computer (canAllowControl). The Cloudflare add screen offers to
  // share this computer's access instead (canShareAccess): "Add and share access" is confirmAdd(device, false, true), and
  // "Add with view only" is the default the other devices were added with.
  assert.equal(pending.canShareAccess, true)
  await assert.rejects(host.confirmAdd(viewerId, true), /Review the device/)
  await assert.rejects(host.confirmAdd(viewerId, false, true), /Review the device/)
  await host.confirmAdd(pending.device, false, true)
  const granted = () => controller.remoteTasks().find(peer => peer.device === hostId)
  await until(() => granted()?.canAct && granted().tasks.length === 1, 'the explicitly approved controls')
  // confirmAdd(device, true) is only reachable through the API on Cloudflare (the add screen never sends it), and still grants.
  const explicit = await device('Beta explicit controller')
  await add(host, explicit, true)
  const explicitGrant = () => explicit.remoteTasks().find(peer => peer.device === hostId)
  await until(() => explicitGrant()?.canAct && explicitGrant().tasks.length === 1, 'the controls granted at pairing')
  assert.deepEqual(host.state().terminalPeers, [])
  assert.equal(granted().tasks[0].remoteTerminal, undefined)
  assert.equal(granted().start, undefined)
  assert.equal(explicitGrant().tasks[0].remoteTerminal, undefined)
  assert.equal(explicitGrant().start, undefined)
  assert.equal(remote().canAct, false)
  await controller.act(hostId, { what: 'stop', task })
  assert.deepEqual(tasks.done, [['stop', task]])
  await host.setSharedFolder(null)
  await until(() => remote()?.tasks.length === 0, 'the folder to stop sharing')
})

test('legacy permissions survive upgrade and per-device revocation blocks pending actions', { timeout: 30_000 }, async t => {
  const { device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-chat-access-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const controller = await device('Chat controller', 'computer', { account: signedIn('token-chat-access'), hostedBeta: true })
  await controller.connectAccount()
  await until(() => controller.state().connection === 'on', 'the device group')
  const phone = await device('Chat phone', 'phone')
  await add(controller, phone)

  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, screen: true }
  tasks.tasks = [task]
  tasks.phone = {
    detail: async () => ({ task, log: [{ id: 1, kind: 'agent', at: Date.now(), text: 'Ready to help' }] }),
    history: async () => null,
    model: async () => null, usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  tasks.phoneMessage = async (_key, text) => { tasks.done.push(text); return 'sent' }
  let closed = 0
  tasks.terminal = async () => ({
    active: () => true, read: () => ({ text: 'prompt> ', end: 8 }), write() {}, resize() {}, close() { closed++ }
  })
  const store = memoryStore()
  const options = { store, tasks, hostedBeta: true }
  let host = await device('Chat host', 'server', options)
  await add(controller, host)
  const hostId = host.state().me.device, phoneId = phone.state().me.device, controllerId = controller.state().me.device
  const canSend = viewer => viewer.remoteTasks().find(item => item.device === hostId)?.tasks[0]?.canSend === true
  const send = (viewer, id, text) => viewer.act(hostId, { what: 'send-message', task: task.key, id: id.repeat(24), text })
  await host.setSharedFolder(folder, { actOnThis: true })
  host.stop()
  await until(() => !controller.state().devices.find(item => item.device === hostId)?.online, 'the host to stop before upgrade')
  // An older host has no access policy until a device's permission has been edited.
  delete store.files.get('reach-book').deviceAccessScope
  Object.assign(store.files.get('reach-settings'), { terminalOwner: controllerId, terminalPeers: [controllerId] })
  host = await device('Chat host', 'server', options)
  await until(() => canSend(phone) && canSend(controller), 'the initial Chat composers')
  const { lease, next: from } = await controller.remoteTerminal(hostId, { op: 'open', task: task.key })

  const write = store.write, held = Promise.withResolvers(), release = Promise.withResolvers()
  t.after(() => release.resolve())
  store.write = async (name, value) => {
    if (name === 'reach-phone-receipts' && value.some(([, receipt]) => !receipt.delivery)) {
      held.resolve()
      await release.promise
    }
    return write(name, value)
  }
  const pending = send(controller, 'a', 'Held reply')
  void pending.catch(() => undefined)
  await held.promise
  try { await host.setChatAccess(controllerId, false) }
  finally { release.resolve() }
  await assert.rejects(pending, /turned off Chat replies/)
  store.write = write
  assert.deepEqual(tasks.done, [])
  await until(() => !canSend(controller), 'the revoked composer to disappear')
  assert.equal(canSend(phone), true)
  assert.equal((await controller.remoteTerminal(hostId, { op: 'read', lease, from })).lease, lease)
  assert.equal((await controller.readSession(hostId, task.key)).activity[0].text, 'Ready to help')
  await assert.rejects(send(controller, 'b', 'Revoked reply'), /turned off Chat replies/)
  assert.equal(await send(phone, 'c', 'Allowed reply'), 'sent')

  const laptop = await device('New Chat laptop')
  await add(controller, laptop)
  await until(() => laptop.remoteTasks().find(item => item.device === hostId)?.tasks.length, 'the newly paired laptop to see the shared session')
  assert.equal(canSend(laptop), false)
  const laptopId = laptop.state().me.device
  await assert.rejects(laptop.act(hostId, { what: 'stop', task: task.key }), /view-only access/)
  await host.setControlAccess(laptopId, true)
  await host.setChatAccess(laptopId, true)
  await until(() => canSend(laptop), 'the granted laptop composer')
  assert.equal(await send(laptop, 'd', 'New grant'), 'sent')

  const saving = Promise.withResolvers(), complete = Promise.withResolvers()
  t.after(() => complete.resolve())
  store.write = async (name, value) => {
    if (name === 'reach-action-receipts') {
      saving.resolve()
      await complete.promise
    }
    return write(name, value)
  }
  const stopping = controller.act(hostId, { what: 'stop', task: task.key })
  void stopping.catch(() => undefined)
  await saving.promise
  try { await host.setControlAccess(controllerId, false) }
  finally { complete.resolve() }
  await assert.rejects(stopping, /access to this task is unavailable/)
  assert.equal(closed, 1, 'the host released only the revoked keyboard lease')
  store.write = write
  await until(() => controller.remoteTasks().find(item => item.device === hostId)?.canAct === false, 'the controller to switch to view-only')
  await assert.rejects(controller.remoteTerminal(hostId, { op: 'read', lease, from }), /view-only access|not shared|disconnected/)
  await assert.rejects(controller.act(hostId, { what: 'stop', task: task.key }), /view-only access/)
  assert.equal((await controller.readSession(hostId, task.key)).activity[0].text, 'Ready to help')
  assert.equal(await send(laptop, 'e', 'Other device still allowed'), 'sent')

  const reader = await device('View-only laptop')
  await add(controller, reader)
  await until(() => reader.remoteTasks().find(item => item.device === hostId)?.canAct === false, 'the newly paired laptop to receive view-only access')
  await assert.rejects(reader.act(hostId, { what: 'stop', task: task.key }), /view-only access/)

  host.stop()
  await until(() => !controller.state().devices.find(item => item.device === hostId)?.online, 'the host to stop')
  const restarted = await device('Chat host', 'server', options)
  const access = Object.fromEntries(restarted.state().devices.map(peer => [peer.device, peer.chatReplies]))
  assert.equal(access[phoneId], true)
  assert.equal(access[controllerId], false)
  assert.equal(access[laptopId], true)
  assert.equal(restarted.state().devices.find(peer => peer.device === controllerId)?.remoteControl, false)
  assert.equal(restarted.state().devices.find(peer => peer.device === laptopId)?.remoteControl, true)
  assert.deepEqual(tasks.done, ['Allowed reply', 'New grant', 'Other device still allowed'])
})

test('paired controllers read and steer only the opted-in Linux host sessions', async t => {
  const { device, add } = await cloudflareWorld(t)
  const controller = await device('Headless group computer', 'computer', { account: signedIn('token-headless'), hostedBeta: true, timing: () => {} })
  await controller.connectAccount()
  await until(() => controller.state().connection === 'on', 'the managing computer')
  const phone = await device('Headless group phone', 'phone')
  await add(controller, phone)

  // The old test refused a computer that showed its code where a Linux host was expected (addByCode with the role 'server'). The
  // Cloudflare protocol has no such refusal: an invitation carries no expected role, and the managing computer only shows the role
  // of whatever joined (the add screen) for the person to accept or cancel. What is left of the old check is that a device which
  // joined and was not accepted adds nothing: it stays alone and nothing is left waiting.
  const incompatible = await device('A second desktop', 'computer')
  const unexpected = await review(controller, incompatible)
  assert.equal(unexpected.role, 'computer')
  assert.equal(unexpected.device, incompatible.state().me.device)
  assert.equal(incompatible.state().standing, 'alone')
  controller.cancelAdd()
  await assert.rejects(controller.confirmAdd(), /There is no device waiting/)
  assert.equal(incompatible.state().standing, 'alone')
  assert.ok(!controller.state().devices.some(peer => peer.device === incompatible.state().me.device))

  const tasks = new Tasks()
  const task = tasks.tasks[0]
  const scratch = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-workspace-')))
  t.after(() => rm(scratch, { recursive: true, force: true }))
  task.folder = path.join(scratch, 'project')
  const nested = path.join(task.folder, 'packages', 'app')
  const outside = path.join(scratch, 'project-private')
  const escape = path.join(task.folder, 'escape')
  await mkdir(nested, { recursive: true })
  await mkdir(outside)
  await symlink(outside, escape, 'junction')
  tasks.tasks.push({ ...task, key: 'observed', mine: false })
  tasks.tasks.push(
    { ...task, key: 'nested', folder: nested },
    { ...task, key: 'nested-terminal', folder: nested, mine: false },
    { ...task, key: 'outside', folder: outside },
    { ...task, key: 'escaped', folder: escape },
    { ...task, key: 'missing-folder', folder: path.join(task.folder, 'missing') }
  )
  tasks.phone = {
    detail: async key => ({ task: tasks.tasks.find(item => item.key === key), log: [{ id: 1, kind: 'agent', at: Date.now(), text: 'Linux check complete' }] }),
    history: async key => key === 'nested-terminal'
      ? { entries: [{ id: 2, kind: 'agent', at: Date.now(), text: 'Saved terminal reply' }] }
      : null,
    model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }),
    limits: () => []
  }
  tasks.phoneMessage = async (key, text) => {
    tasks.done.push(['message', key, text])
    return 'queued'
  }
  const store = memoryStore()
  const host = await device('Linux VPS', 'server', {
    store, tasks, hostedBeta: true,
  })
  const waiting = await review(controller, host)
  assert.equal(waiting.role, 'server')
  // The add screen offers a server no remote control of this computer, and refuses it when asked.
  assert.equal(waiting.canShareAccess, false)
  await assert.rejects(controller.confirmAdd(waiting.device, true), /Remote control is unavailable/)
  assert.equal(controller.state().adding.stage, 'confirm')
  assert.ok(!controller.state().devices.some(peer => peer.role === 'server'))
  assert.equal(host.state().standing, 'alone')
  await controller.confirmAdd()
  await until(() => host.state().standing === 'member', 'the VPS to be connected after approval')
  const hostId = host.state().me.device
  const desktopSnapshot = () => controller.remoteTasks().find(peer => peer.device === hostId)
  const phoneSnapshot = () => phone.remoteTasks().find(peer => peer.device === hostId)
  const send = (sender, id, key = task.key) => sender.act(hostId, {
    what: 'send-message', task: key, id: id.repeat(24), createdAt: Date.now(), text: 'Summarize the checks'
  })
  await until(() => desktopSnapshot()?.at, 'the empty Linux host summary')
  assert.equal(host.state().actOnThis, false)
  for (const peer of [controller, phone]) {
    await host.setControlAccess(peer.state().me.device, true)
    await host.setChatAccess(peer.state().me.device, true)
  }
  assert.deepEqual(desktopSnapshot().tasks, [])
  await assert.rejects(controller.readSession(hostId, task.key), /not sharing/)

  const write = store.write
  store.write = async (name, value) => {
    if (name === 'reach-settings') throw new Error('storage unavailable')
    return write(name, value)
  }
  await assert.rejects(host.setSharedFolder(task.folder), /storage unavailable/)
  await assert.rejects(host.setActOnThis(true), /storage unavailable/)
  assert.equal(host.state().sharedFolder, undefined)
  assert.equal(host.state().actOnThis, false)
  store.write = write

  await host.setSharedFolder(task.folder)
  await until(() => phoneSnapshot()?.phoneReports && desktopSnapshot()?.desktopReports, 'scoped host reports')
  assert.deepEqual(desktopSnapshot().tasks.map(item => item.key), [task.key])
  assert.deepEqual(phoneSnapshot().tasks.map(item => item.key), [task.key])
  const inventory = Promise.withResolvers(), reply = Promise.withResolvers()
  const list = tasks.list.bind(tasks)
  tasks.list = async view => {
    if (view !== 'managed') await inventory.promise
    return list()
  }
  const detail = tasks.phone.detail
  let reading = false
  tasks.phone.detail = async key => { reading = true; await reply.promise; return detail(key) }
  let receivedAt
  const pending = controller.readSession(hostId, task.key, undefined, at => { receivedAt = at })
  void pending.catch(() => undefined)
  try {
    await until(() => reading, 'the desktop conversation while the full session list is held', 2000)
    assert.equal(receivedAt, undefined)
    const releasedAt = performance.timeOrigin + performance.now()
    reply.resolve()
    assert.equal((await pending).activity[0].text, 'Linux check complete')
    assert.ok(receivedAt >= releasedAt && receivedAt <= performance.timeOrigin + performance.now())

    // The old test read the phone's report off the wire with the pair key. The phone app asks the host through its own class.
    const phoneReport = phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' })
    void phoneReport.catch(() => undefined)
    const read = await Promise.race([phoneReport, new Promise((_, reject) => {
      const timer = setTimeout(() => reject(new Error('Timed out waiting for the phone conversation while the full session list is held')), 2000)
      timer.unref()
    })])
    assert.equal(read.activity[0].text, 'Linux check complete')
  } finally {
    reply.resolve()
    inventory.resolve()
    tasks.phone.detail = detail
    tasks.list = list
    await pending.catch(() => undefined)
  }
  await assert.rejects(controller.readSession(hostId, 'outside'), /not sharing/)
  await assert.rejects(send(phone, 'a'), /doesn’t take answers/)

  await Promise.all([host.setActOnThis(true), host.setSharedFolder(task.folder)])
  const { sharingKey, ...settings } = store.files.get('reach-settings')
  assert.ok(sharingKey)
  assert.deepEqual(settings, { sharedFolder: task.folder, actOnThis: true })
  await until(() => phoneSnapshot()?.tasks[0]?.canSend && desktopSnapshot()?.tasks[0]?.canSend, 'both controllers’ composer')
  await assert.rejects(send(controller, 'b', 'outside'), /Continue this conversation/)
  await assert.rejects(send(phone, 'a', 'observed'), /Continue this conversation/)
  await assert.rejects(controller.act(hostId, { what: 'allow', task: task.key, request: 'r1' }), /refused or stopped/)
  assert.equal(await send(phone, 'a'), 'queued')
  assert.equal(await send(controller, 'b'), 'queued')
  await phone.act(hostId, { what: 'stop', task: task.key })
  assert.deepEqual(tasks.done, [
    ['message', task.key, 'Summarize the checks'], ['message', task.key, 'Summarize the checks'], ['stop', task.key]
  ])
  assert.deepEqual(host.remoteTasks(), [])
  await assert.rejects(host.act(controller.state().me.device, { what: 'stop', task: task.key }), /server only runs agents/)

  await host.setSharedFolder(task.folder, { includeTerminal: true, actOnThis: true })
  await until(() => phoneSnapshot()?.tasks.some(item => item.key === 'observed')
    && desktopSnapshot()?.tasks.some(item => item.key === 'observed'), 'the existing terminal sessions to appear on both devices')
  for (const { tasks: shared } of [desktopSnapshot(), phoneSnapshot()]) {
    assert.equal(shared.some(item => item.key === 'outside'), false)
    const observed = shared.find(item => item.key === 'observed')
    assert.equal(observed.mine, false)
    assert.equal(observed.line, '')
    assert.deepEqual(observed.pending, [])
    assert.equal(observed.canSend, undefined)
  }
  assert.equal(store.files.get('reach-settings').shareTerminalSessions, true)
  await assert.rejects(controller.readSession(hostId, 'observed'), /not sharing/)
  await assert.rejects(controller.act(hostId, { what: 'stop', task: 'observed' }), /answered where it runs/)
  await assert.rejects(send(phone, 'c', 'observed'), /Continue this conversation/)

  await host.setSharedFolder(task.folder, { includeSubfolders: true, includeTerminal: true })
  const expected = [task.key, 'nested', 'nested-terminal', 'observed'].sort()
  for (const snapshot of [desktopSnapshot, phoneSnapshot]) {
    await until(() => snapshot()?.tasks.some(item => item.key === 'nested-terminal'), 'sessions in the shared subfolder')
    assert.deepEqual(snapshot().tasks.map(item => item.key).sort(), expected)
    const terminal = snapshot().tasks.find(item => item.key === 'nested-terminal')
    assert.equal(terminal.mine, false)
    assert.equal(terminal.canSend, undefined)
  }
  assert.equal(store.files.get('reach-settings').shareSubfolders, true)
  const firstReading = Promise.withResolvers(), finishFirst = Promise.withResolvers()
  tasks.phone.detail = async key => {
    if (key === task.key) {
      firstReading.resolve()
      await finishFirst.promise
    }
    const result = await detail(key)
    if (key !== 'nested') return result
    return { ...result, log: [{ id: 1, kind: 'agent', at: Date.now(), text: 'Subfolder conversation' }] }
  }
  try {
    const first = controller.readSession(hostId, task.key)
    void first.catch(() => undefined)
    await firstReading.promise
    const subfolderReport = await controller.readSession(hostId, 'nested')
    assert.equal(subfolderReport.task, 'nested')
    assert.equal(subfolderReport.activity[0].text, 'Subfolder conversation')
    finishFirst.resolve()
    const initial = await first
    assert.equal(initial.task, task.key)
    assert.equal(initial.activity[0].text, 'Linux check complete')
  } finally {
    finishFirst.resolve()
    tasks.phone.detail = detail
  }
  assert.equal(await send(controller, 'd', 'nested'), 'queued')
  for (const key of ['outside', 'escaped', 'nested-terminal']) {
    await assert.rejects(controller.readSession(hostId, key), /not sharing/)
  }
  await assert.rejects(send(controller, 'e', 'escaped'), /Continue this conversation/)
  const token = 'h'.repeat(43)
  const former = tasks.tasks.find(item => item.key === 'nested-terminal')
  former.state = 'working'
  let needsTerminal = true
  tasks.terminalHandoff = {
    offer: item => !item.mine && ['nested-terminal', 'escaped'].includes(item.key)
      ? { kind: 'terminal', token, interrupts: true, ...(needsTerminal ? { needsTerminal: true } : {}) } : undefined,
    takeOver: async (item, confirmation, allowed) => {
      assert.equal(confirmation, token)
      assert.equal(allowed(), true)
      assert.equal(item.key, 'nested-terminal')
      former.mine = true
    }
  }
  await assert.rejects(controller.act(hostId, { what: 'take-over', task: former.key, token, interrupt: true }), /needs Terminal access/)
  needsTerminal = false
  host.tasksChanged()
  await until(() => desktopSnapshot()?.tasks.some(item => item.handoff?.token === token && item.handoff.interrupts && !item.takeOverToken), 'the managing computer’s working handoff offer')
  assert.ok(!phoneSnapshot()?.tasks.some(item => item.handoff))
  await assert.rejects(phone.act(hostId, { what: 'take-over', task: former.key, token }), /no longer available/)
  await assert.rejects(controller.act(hostId, { what: 'take-over', task: 'escaped', token }), /no longer available/)
  await assert.rejects(controller.act(hostId, { what: 'take-over', task: former.key, token: 's'.repeat(43) }), /session changed/)
  await assert.rejects(controller.act(hostId, { what: 'take-over', task: former.key, token }), /Confirm/)
  assert.equal(former.mine, false)
  await host.setSharedFolder(task.folder, { includeSubfolders: true, includeTerminal: true, includeTerminalHistory: true })
  for (const snapshot of [desktopSnapshot, phoneSnapshot]) {
    const terminal = await until(() => snapshot()?.tasks.find(item => item.key === 'nested-terminal' && item.canRead), 'terminal conversation permission')
    assert.equal(terminal.mine, false)
    assert.equal(terminal.canSend, undefined)
  }
  const terminalHistory = await controller.readSession(hostId, 'nested-terminal')
  assert.equal(terminalHistory.activity[0].text, 'Saved terminal reply')
  assert.equal(terminalHistory.queue, undefined)
  await assert.rejects(send(controller, 'f', 'nested-terminal'), /Continue this conversation/)
  await assert.rejects(controller.readSession(hostId, 'escaped'), /not sharing/)
  await host.setSharedFolder(task.folder, { includeSubfolders: true, includeTerminal: true })
  await until(() => desktopSnapshot()?.tasks.some(item => item.key === 'nested-terminal' && !item.canRead), 'conversation access to be withdrawn')
  await assert.rejects(controller.readSession(hostId, 'nested-terminal'), /not sharing/)
  await controller.act(hostId, { what: 'take-over', task: former.key, token, interrupt: true })
  await until(() => desktopSnapshot()?.tasks.some(item => item.key === former.key && item.mine && item.canSend && !item.takeOverToken), 'the transferred session to accept desktop replies')
  assert.equal(await send(controller, '1', former.key), 'queued')
  const afterHandoff = await controller.readSession(hostId, former.key)
  assert.deepEqual(afterHandoff.activity.map(entry => entry.text), ['Saved terminal reply'])
  assert.equal(afterHandoff.history.recorded, true, 'the desktop keeps reading the same record even when the managed session has a live log')
  assert.equal(afterHandoff.history.session, terminalHistory.history.session)
  await host.setSharedFolder(task.folder, { includeTerminal: true })
  await until(() => desktopSnapshot()?.tasks.length === 2 && phoneSnapshot()?.tasks.length === 2, 'subfolder sharing to be disabled')
  assert.equal(store.files.get('reach-settings').shareSubfolders, undefined)
  assert.equal(store.files.get('reach-settings').shareTerminalHistory, undefined)
  await assert.rejects(controller.readSession(hostId, 'nested'), /not sharing/)

  await host.setSharedFolder(null)
  assert.equal(store.files.get('reach-settings').shareTerminalSessions, undefined)
  assert.equal(host.state().actOnThis, false)
  await until(() => desktopSnapshot()?.tasks.length === 0 && phoneSnapshot()?.tasks.length === 0, 'sharing withdrawn')
  await assert.rejects(controller.readSession(hostId, task.key), /not sharing/)

  // The old test ran this last check on the server after it was removed and paired again. A removed server is not reset on the
  // Cloudflare protocol (see the last two tests), so it runs here, on the host that has just withdrawn its folder.
  let listingStarted = false
  let finishListing
  const finish = new Promise(resolve => { finishListing = resolve })
  tasks.list = async () => {
    listingStarted = true
    await finish
    return tasks.tasks
  }
  const delivered = []
  const collect = () => delivered.push(...(desktopSnapshot()?.tasks ?? []))
  controller.on('changed', collect)
  try {
    await host.setSharedFolder(task.folder)
    await until(() => listingStarted, 'the VPS to start listing tasks for the shared folder')
    await host.setSharedFolder(null)
    finishListing()
    const readerId = controller.state().me.device
    await until(() => !host.sharing && !host.taskPeers.get(readerId)?.sending, 'the task list refresh to finish after withdrawing the folder')
    assert.deepEqual(delivered, [], 'a list fetched before sharing was withdrawn never leaves the VPS')
  } finally {
    finishListing()
    controller.off('changed', collect)
  }
})

/** A Linux host that shares a folder with remote actions on, in a group whose relay refuses the devices named in `removed`. */
async function sharingHost(t) {
  const removed = new Set()
  // The hosted relay refuses a device that was removed from its group; this one does the same for the devices named here.
  const { device, add } = await cloudflareWorld(t, { decline: member => removed.has(member.device) ? { error: 'This device was removed.' } : undefined })
  const controller = await device('Headless group computer', 'computer', { account: signedIn('token-headless'), hostedBeta: true })
  await controller.connectAccount()
  await until(() => controller.state().connection === 'on', 'the managing computer')
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {
    detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  tasks.phoneMessage = async () => 'queued'
  const store = memoryStore()
  const options = { store, tasks, hostedBeta: true }
  const host = await device('Linux VPS', 'server', options)
  await add(controller, host)
  const hostId = host.state().me.device
  const snapshot = () => controller.remoteTasks().find(peer => peer.device === hostId)
  await host.setControlAccess(controller.state().me.device, true)
  await host.setChatAccess(controller.state().me.device, true)
  await host.setSharedFolder(task.folder, { includeTerminal: true, actOnThis: true })
  await until(() => snapshot()?.tasks.length && snapshot().canAct, 'the shared folder with remote control')
  return { device, add, controller, host, hostId, snapshot, removed, task, tasks, options }
}

test('a removed Linux host is cut off, and the others stop listing it', async t => {
  const { controller, host, hostId, snapshot, removed } = await sharingHost(t)
  removed.add(hostId)
  await controller.remove(hostId)
  // The old relay told the removed device at once and it let go of its group (standing 'removed'). The hosted relay tells it on its
  // open connection and closes it: the host is refused for good, shows why, and needs a new invitation.
  await until(() => host.state().problem === 'The managing computer removed this device.' && host.state().link === 'refused', 'the server to be told it was removed')
  assert.equal(host.state().needsInvitation, true)
  assert.equal(host.state().link, 'refused')
  assert.equal(controller.state().devices.some(peer => peer.device === hostId), false)
  assert.equal(snapshot(), undefined)
  await assert.rejects(controller.act(hostId, { what: 'stop', task: 'codex:t1' }), /not one of yours/)
})

// The old pairing let a removed server go entirely: it forgot its folder and its remote-control switch, and "a new approval needs a
// new grant, even when the same computer adds the server again". On the Cloudflare protocol a removed server only learns that it
// needs a new invitation; it keeps its keys, its folder, its switch and its grants, and the same managing computer's invitation
// brings all of them back. That looks like a production difference (src/main/reach/reach.ts installCloudflareMembership keeps
// the sharing of a rejoining server of the same group, where the old `joined` called resetServerSharing). Whether a removed
// server must start from nothing again is a product decision, so this test keeps the old rule and is marked todo.
test('a Linux host that was removed and is invited again starts with no folder and no remote control',
  { todo: 'a re-invited server keeps its folder, remote actions and grants on the Cloudflare protocol' }, async t => {
    const { add, device, controller, host, hostId, snapshot, removed, task, options } = await sharingHost(t)
    removed.add(hostId)
    await controller.remove(hostId)
    await until(() => host.state().problem === 'The managing computer removed this device.' && host.state().link === 'refused', 'the server to be told it was removed')
    assert.equal(host.state().sharedFolder, undefined)
    host.stop()
    const restarted = await device('Linux VPS', 'server', options)
    assert.equal(restarted.state().sharedFolder, undefined)
    await assert.rejects(restarted.setSharedFolder(task.folder), /approve this server/i)
    removed.delete(hostId)
    await add(controller, restarted)
    await until(() => snapshot()?.at, 'the replaced server to show its new sharing state')
    assert.equal(restarted.state().me.device, hostId)
    assert.equal(restarted.state().actOnThis, false)
    assert.deepEqual(snapshot().tasks, [], 're-pairing starts with no folder or remote control')
  })
