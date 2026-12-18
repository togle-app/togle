// What a host lets each device of its group do, and which sessions it shares, over the Cloudflare test relay: signed updates for the
// managing desktop, phone access set from a computer, new devices that start view-only, permissions an older beta saved, and the
// sessions of one folder read and steered by the paired controllers.
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, realpath, rm, symlink } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

const { issuePass } = await import('./.build/togle.mjs')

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
  const options = { tasks }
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

test('view-only approval survives a membership update during enrollment', async t => {
  let finishEnrollment
  const { device } = await cloudflareWorld(t, {
    enroll(frame, finish) {
      if (frame.kind === 'phone') finishEnrollment = finish
      else finish()
    }
  })
  t.after(() => finishEnrollment?.())
  const tasks = new Tasks()
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  const host = await device('Managing computer', 'computer', { account: signedIn('token-view-only-choice'), tasks })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the managing computer')
  await host.setActOnThis(true)
  const phone = await device('Phone', 'phone')
  const pending = await review(host, phone)
  assert.equal(pending.alreadyPaired, false)

  const approved = host.confirmAdd(pending.device, false)
  await until(() => finishEnrollment, 'the delayed enrollment reply')
  const { device: id, sign, agree } = phone.identity
  const joinedAt = Date.now() - 1_000
  const previous = issuePass(host.identity, {
    device: id, sign, agree, joinedAt, name: 'Phone', role: 'phone', pairedBy: host.identity.device
  }, joinedAt)
  // An earlier signed membership reaches the computer while the relay acknowledges this invitation.
  assert.equal(host.book.add(previous), true)
  const reply = finishEnrollment
  finishEnrollment = undefined
  reply()
  await approved
  await until(() => phone.state().standing === 'member', 'the phone to pair')

  const current = host.book.get(id)
  assert.ok(current.joinedAt > joinedAt)
  assert.equal(current.pairedBy, undefined)
  const access = host.state().devices.find(peer => peer.device === id)
  assert.equal(access.remoteControl, false)
  assert.equal(access.chatReplies, false)
  for (const kind of ['control', 'chat']) {
    const grant = host.access.grants(kind)
    assert.ok(grant.blocked.includes(id))
    assert.equal(grant.joined[id], current.joinedAt)
  }
})

test('new devices are view-only on a host that allows remote actions', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = path.resolve(task.folder)
  tasks.tasks[0].screen = true
  tasks.terminal = async () => assert.fail('Pairing grants must leave Terminal off')
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  tasks.tasks.push({ ...tasks.tasks[0], key: 'nested', folder: path.join(tasks.tasks[0].folder, 'nested') })
  const store = memoryStore()
  const options = {
    account: signedIn('token-beta'), tasks, store,
  }
  let host = await device('Beta PC', 'computer', options)
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the hosted beta computer')
  const viewer = await device('Beta laptop')
  await add(host, viewer)
  const remote = () => viewer.remoteTasks().find(item => item.device === host.state().me.device)
  const visible = tasks.tasks.map(task => task.key)
  await until(() => remote()?.at, 'the initial host report')
  assert.deepEqual(remote().tasks.map(task => task.key), visible)
  assert.equal(host.state().actOnThis, false)
  await host.setSharedFolder(tasks.tasks[0].folder)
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
  await host.setActOnThis(false)
  const pending = await review(host, controller)
  // The add screen's Allow control switch grants access even when the computer previously paused remote actions.
  assert.equal(pending.canShareAccess, true)
  await assert.rejects(host.confirmAdd(viewerId, true), /Review the device/)
  await host.confirmAdd(pending.device, true)
  const granted = () => controller.remoteTasks().find(peer => peer.device === hostId)
  await until(() => granted()?.canAct, 'the explicitly approved controls')
  assert.equal(host.state().devices.find(peer => peer.device === pending.device).chatReplies, true)
  // Granting control right after adding is the same as granting it in Devices later.
  const explicit = await device('Beta explicit controller')
  await add(host, explicit, true)
  const explicitGrant = () => explicit.remoteTasks().find(peer => peer.device === hostId)
  await until(() => explicitGrant()?.canAct, 'the controls granted at pairing')
  assert.deepEqual(host.state().terminalPeers, [])
  assert.equal(granted().tasks[0].remoteTerminal, undefined)
  assert.equal(granted().start, undefined)
  assert.equal(explicitGrant().tasks[0].remoteTerminal, undefined)
  assert.equal(explicitGrant().start, undefined)
  assert.equal(remote().canAct, false)
  await controller.act(hostId, { what: 'stop', task })
  assert.deepEqual(tasks.done, [['stop', task]])
  await host.setSharedFolder(null)
  assert.deepEqual(remote().tasks.map(task => task.key), visible, 'removing the Terminal folder preserves the session list')
})

test('legacy permissions survive upgrade and per-device revocation blocks pending actions', { timeout: 30_000 }, async t => {
  const { device, add } = await cloudflareWorld(t)
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-chat-access-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const controller = await device('Chat controller', 'computer', { account: signedIn('token-chat-access') })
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
  const options = { store, tasks }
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
  const controller = await device('Headless group computer', 'computer', { account: signedIn('token-headless'), timing: () => {} })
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
    store, tasks,
  })
  const waiting = await review(controller, host)
  assert.equal(waiting.role, 'server')
  // The add screen offers a server none of this computer's access, and refuses it when asked.
  assert.equal(waiting.canShareAccess, false)
  await assert.rejects(controller.confirmAdd(waiting.device, true), /Sharing access is unavailable/)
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

/**
 * A Linux host that shares a folder with remote actions on, in a group whose relay refuses the devices named in `removed`.
 * `prepare` gets the managing computer before it adds the host.
 */
async function sharingHost(t, prepare = () => {}) {
  const removed = new Set()
  // The hosted relay refuses a device that was removed from its group; this one does the same for the devices named here.
  const { device, add } = await cloudflareWorld(t, { decline: member => removed.has(member.device) ? { error: 'This device was removed.' } : undefined })
  const controller = await device('Headless group computer', 'computer', { account: signedIn('token-headless') })
  await controller.connectAccount()
  await until(() => controller.state().connection === 'on', 'the managing computer')
  prepare(controller)
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {
    detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  tasks.phoneMessage = async () => 'queued'
  const store = memoryStore()
  const options = { store, tasks }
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

// What a device has when it is invited again depends on its pass. The pass names the time the managing computer added the device:
// a renewal keeps that time, and adding the device again after a removal gives a new one. A device whose new pass names another
// time than its saved pass joins as a new device. The relay's refusal alone changes nothing the device saved: only a pass signed by
// the managing computer does.
async function refusedThenRestarted({ device, host, options }) {
  await host.stop()
  const restarted = await device('Linux VPS', 'server', options)
  await until(() => restarted.state().needsInvitation, 'the restarted server to be refused')
  return restarted
}

test('a Linux host that was removed and is invited again starts with no folder and no remote control', async t => {
  const world = await sharingHost(t)
  const { add, controller, host, hostId, snapshot, removed, task } = world
  removed.add(hostId)
  await controller.remove(hostId)
  await until(() => host.state().problem === 'The managing computer removed this device.' && host.state().link === 'refused', 'the server to be told it was removed')
  assert.equal(host.state().sharedFolder, task.folder, 'the relay’s word alone leaves what the server saved')
  const restarted = await refusedThenRestarted(world)
  assert.equal(restarted.state().sharedFolder, task.folder)
  removed.delete(hostId)
  const shown = await add(controller, restarted)
  assert.equal(shown.alreadyPaired, false, 'the managing computer adds it as a device it does not have')
  assert.equal(restarted.state().me.device, hostId)
  assert.equal(restarted.state().sharedFolder, undefined)
  assert.equal(restarted.state().actOnThis, false)
  await until(() => snapshot()?.at, 'the server to show its new sharing state')
  assert.deepEqual(snapshot().tasks, [], 'it shares no folder')
  // What it saved before the removal stays unread after a restart too.
  await restarted.stop()
  const again = await world.device('Linux VPS', 'server', world.options)
  assert.equal(again.state().me.device, hostId)
  assert.equal(again.state().standing, 'member')
  assert.equal(again.state().sharedFolder, undefined)
  assert.equal(again.state().actOnThis, false)
  // A new approval needs a new grant, even when the same computer adds the server again.
  await again.setSharedFolder(task.folder, { includeTerminal: true, actOnThis: true })
  await until(() => snapshot()?.tasks.length, 'the folder shared again')
  assert.equal(snapshot().canAct, false, 'the grant from before the removal is gone')
  await assert.rejects(controller.act(hostId, { what: 'stop', task: 'codex:t1' }))
})

test('a save of the sharing settings that is under way when a removed host joins again does not put its folder back', async t => {
  const world = await sharingHost(t)
  const { add, controller, host, hostId, removed, options } = world
  removed.add(hostId)
  await controller.remove(hostId)
  await until(() => host.state().link === 'refused', 'the server to be told it was removed')
  const restarted = await refusedThenRestarted(world)
  removed.delete(hostId)
  // A change of the sharing settings is being written while the welcome arrives. It ends after the server started to clear.
  const { store } = options
  const write = store.write
  const written = Promise.withResolvers()
  let holding = true
  store.write = async (name, value) => {
    if (holding && name === 'reach-settings') await written.promise
    return write(name, value)
  }
  const underWay = restarted.setActOnThis(true)
  const clearing = Promise.withResolvers()
  const forget = restarted.forgetSharing.bind(restarted)
  restarted.forgetSharing = () => { clearing.resolve(); return forget() }
  const added = add(controller, restarted)
  await clearing.promise
  holding = false
  written.resolve()
  await underWay
  await added
  assert.equal(restarted.state().sharedFolder, undefined)
  assert.equal(restarted.state().actOnThis, false)
  assert.equal(store.files.get('reach-settings').sharedFolder, undefined)
})

test('a Linux host its managing computer still lists keeps its folder and its grants when it is invited again', async t => {
  const world = await sharingHost(t)
  const { add, controller, hostId, snapshot, removed, task } = world
  // The relay refuses the server, as it does one whose pass ran out. The managing computer has not removed it.
  removed.add(hostId)
  const restarted = await refusedThenRestarted(world)
  removed.delete(hostId)
  const shown = await add(controller, restarted)
  assert.equal(shown.alreadyPaired, true)
  assert.equal(restarted.state().sharedFolder, task.folder)
  assert.equal(restarted.state().actOnThis, true)
  await until(() => snapshot()?.tasks.length && snapshot().canAct, 'the shared folder with remote control, as before')
})

/** Makes a managing computer issue passes as Beta 45 did: with no time of joining. */
function issuesPassesAsBeta45(controller) {
  const enroll = controller.enrollDevice.bind(controller)
  controller.enrollDevice = async (...args) => {
    const welcome = await enroll(...args)
    const { v: _v, issuedAt, expiresAt: _expires, issuer: _issuer, signature: _signature, joinedAt: _joinedAt, ...device } = welcome.pass
    const pass = issuePass(controller.identity, device, issuedAt + 1)
    assert.ok(controller.book.add(pass, issuedAt + 1))
    const { book, relayPass } = controller.bookNote(pass)
    return { ...welcome, pass, book, relayPass }
  }
}

test('a managing computer from before passes named the time of joining leaves a removed host what it had', async t => {
  const world = await sharingHost(t, issuesPassesAsBeta45)
  const { add, controller, host, hostId, snapshot, removed, task } = world
  assert.equal(host.book.get(hostId).joinedAt, undefined)
  removed.add(hostId)
  await controller.remove(hostId)
  await until(() => host.state().link === 'refused', 'the server to be told it was removed')
  const restarted = await refusedThenRestarted(world)
  removed.delete(hostId)
  await add(controller, restarted)
  assert.equal(restarted.book.get(hostId).joinedAt, undefined)
  assert.equal(restarted.state().sharedFolder, task.folder)
  assert.equal(restarted.state().actOnThis, true)
  await until(() => snapshot()?.tasks.length && snapshot().canAct, 'the shared folder with remote control, as that release left it')
})

test('a removed host whose first new invitation was approved but never reached it still joins as a new device on the next', async t => {
  const world = await sharingHost(t)
  const { add, controller, host, hostId, snapshot, removed, task } = world
  removed.add(hostId)
  await controller.remove(hostId)
  await until(() => host.state().link === 'refused', 'the server to be told it was removed')
  const restarted = await refusedThenRestarted(world)
  removed.delete(hostId)
  // The managing computer approves and lists the server again, but its welcome is lost on the way.
  const accept = restarted.acceptCloudflarePair
  restarted.acceptCloudflarePair = async () => {}
  await controller.openInvite()
  await restarted.joinInvitation(controller.state().invite.code, controller.options.account)
  await until(() => controller.state().adding?.stage === 'confirm', 'the add screen')
  await controller.confirmAdd(controller.state().adding.device)
  await until(() => controller.state().devices.some(peer => peer.device === hostId), 'the managing computer to list the server again')
  assert.equal(restarted.state().sharedFolder, task.folder, 'nothing reached the server yet')
  restarted.cancelInvitation()
  controller.cancelAdd()
  restarted.acceptCloudflarePair = accept
  // The next invitation finds the server in the managing computer's list. Its pass still names the new time of joining.
  const shown = await add(controller, restarted)
  assert.equal(shown.alreadyPaired, true)
  assert.equal(restarted.state().sharedFolder, undefined)
  assert.equal(restarted.state().actOnThis, false)
  await until(() => snapshot()?.at, 'the server to show its new sharing state')
  assert.deepEqual(snapshot().tasks, [])
})

test('a removed computer that is invited again has given no access, also after a restart', async t => {
  const removed = new Set()
  const { device, add } = await cloudflareWorld(t, { decline: member => removed.has(member.device) ? { error: 'This device was removed.' } : undefined })
  const managing = await device('Managing PC', 'computer', { account: signedIn('token-desktop') })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the managing computer')
  const managingId = managing.state().me.device
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = path.resolve(task.folder)
  tasks.terminal = {}
  const options = { store: memoryStore(), tasks, account: managing.options.account }
  let desktop = await device('Second PC', 'computer', options)
  await add(managing, desktop)
  const desktopId = desktop.state().me.device
  await desktop.setSharedFolder(tasks.tasks[0].folder)
  await desktop.setActOnThis(true)
  await desktop.setControlAccess(managingId, true)
  await desktop.setTerminalAccess(managingId, true)
  assert.deepEqual(desktop.state().terminalPeers, [managingId])
  // Membership is saved before the member socket is connected. Removal is delivered over that socket.
  await until(() => desktop.state().connection === 'on', 'the second computer to finish connecting')
  removed.add(desktopId)
  await managing.remove(desktopId)
  await until(() => desktop.state().needsInvitation, 'the computer to be told it was removed')
  removed.delete(desktopId)
  await add(managing, desktop)
  const grants = () => desktop.state().devices.find(peer => peer.device === managingId)
  assert.deepEqual(desktop.state().terminalPeers, [])
  assert.equal(grants().remoteControl, false)
  // The folder and the switch are this computer's own choices and stay. Nobody holds a grant to use them.
  assert.equal(desktop.state().sharedFolder, tasks.tasks[0].folder)
  await desktop.stop()
  desktop = await device('Second PC', 'computer', options)
  assert.equal(desktop.state().sharedFolder, tasks.tasks[0].folder)
  assert.deepEqual(desktop.state().terminalPeers, [], 'the Terminal access saved before the removal stays gone')
  assert.equal(grants().remoteControl, false)
})

/**
 * A sharing host and a laptop that holds Remote control, Chat replies and Terminal on it. `readded()` has the managing computer
 * remove the laptop and add it again: its pass then names a new time of joining.
 */
async function hostWithLaptop(t) {
  const world = await sharingHost(t)
  const { add, device, controller, host, removed, options } = world
  options.tasks.terminal = {}
  const laptop = await device('Laptop', 'computer', { account: controller.options.account })
  await add(controller, laptop)
  const laptopId = laptop.state().me.device
  await host.setControlAccess(laptopId, true)
  await host.setChatAccess(laptopId, true)
  await host.setTerminalAccess(laptopId, true)
  const held = reach => reach.state().devices.find(peer => peer.device === laptopId)
  assert.equal(held(host).remoteControl, true)
  assert.deepEqual(host.state().terminalPeers, [laptopId])
  const joined = () => controller.book.get(laptopId).joinedAt
  const readded = async () => {
    const before = joined()
    await until(() => laptop.state().connection === 'on', 'the laptop to finish connecting')
    removed.add(laptopId)
    await controller.remove(laptopId)
    await until(() => laptop.state().needsInvitation, 'the laptop to be told it was removed')
    removed.delete(laptopId)
    await add(controller, laptop)
    assert.notEqual(joined(), before)
  }
  return { ...world, laptop, laptopId, held, joined, readded }
}

test('turning control off and back on cannot silently restore Terminal, including after restart', async t => {
  const { host, laptopId, held, device, options } = await hostWithLaptop(t)
  await host.setDeviceControl(laptopId, false)
  assert.equal(held(host).remoteControl, false)
  assert.deepEqual(host.state().terminalPeers, [])
  await host.stop()
  const restarted = await device('Linux VPS', 'server', options)
  await restarted.setDeviceControl(laptopId, true)
  assert.equal(held(restarted).remoteControl, true)
  assert.equal(held(restarted).chatReplies, true)
  assert.deepEqual(restarted.state().terminalPeers, [])
  await restarted.setTerminalAccess(laptopId, true)
  await restarted.setControlAccess(laptopId, false)
  await restarted.setControlAccess(laptopId, true)
  assert.deepEqual(restarted.state().terminalPeers, [])
})

test('a Terminal save in progress cannot restore access after control is revoked', async t => {
  const { host, laptopId, options } = await hostWithLaptop(t)
  await host.setTerminalAccess(laptopId, false)
  const writing = Promise.withResolvers(), release = Promise.withResolvers()
  const write = options.store.write
  options.store.write = async (file, value) => {
    if (file === 'reach-settings' && value.terminalPeers?.includes(laptopId)) {
      writing.resolve()
      await release.promise
    }
    await write(file, value)
  }
  const enabling = host.setTerminalAccess(laptopId, true)
  await writing.promise
  const revoking = host.setDeviceControl(laptopId, false)
  try {
    await until(() => !host.state().devices.find(peer => peer.device === laptopId).remoteControl, 'control revoked')
  } finally { release.resolve() }
  await Promise.all([enabling, revoking])
  await host.setDeviceControl(laptopId, true)
  assert.deepEqual(host.state().terminalPeers, [])
  assert.equal((await options.store.read('reach-settings')).terminalPeers, undefined)
})

test('a Terminal grant stays inside the approved project even when sharing is reconfigured', async t => {
  const { host, laptopId, controller, task } = await hostWithLaptop(t)
  const manager = controller.state().me.device
  await host.setSharedFolder(task.folder, { includeSubfolders: true })
  assert.deepEqual(host.state().terminalPeers, [], 'expanding access to subfolders needs a new approval')
  await host.setTerminalAccess(laptopId, true)
  await host.setSharedFolder(task.folder, { includeSubfolders: false })
  assert.deepEqual(host.state().terminalPeers, [laptopId], 'narrowing a grant keeps it')
  await host.setSharedFolder(path.resolve('new-workspace'), {
    actOnThis: true, managingControl: manager, managingTerminal: { device: manager, on: true }
  })
  assert.deepEqual(host.state().terminalPeers, [manager], 'only an explicit approval applies to the new project')
})

test('a host that was off while a device was removed and added again gives that device nothing it held before', async t => {
  const world = await hostWithLaptop(t)
  const { device, controller, host, hostId, laptopId, held, joined, readded, options } = world
  await host.stop()
  // The removal is gone from the book by the time the server is back: all it gets is the laptop's pass with a new time of joining.
  await readded()
  let restarted = await device('Linux VPS', 'server', options)
  assert.equal(held(restarted).remoteControl, true, 'what the server saved, before it hears from the managing computer')
  await until(() => restarted.book.get(laptopId)?.joinedAt === joined(), 'the laptop’s new pass to reach the server')
  assert.equal(held(restarted).remoteControl, false)
  assert.equal(held(restarted).chatReplies, false)
  assert.deepEqual(restarted.state().terminalPeers, [])
  assert.equal(restarted.book.wasRemoved(laptopId), false, 'it never saw the removal')
  // Nothing has to be saved for that: the lists name the time each grant was given under, and that time is read again.
  await restarted.stop()
  restarted = await device('Linux VPS', 'server', options)
  assert.equal(held(restarted).remoteControl, false)
  assert.deepEqual(restarted.state().terminalPeers, [])
  assert.equal(restarted.state().devices.find(peer => peer.device === controller.state().me.device).remoteControl, true, 'the managing computer keeps its own grant')
  // A new grant is a grant to the laptop as it is now, and Terminal needs its own again.
  await restarted.setControlAccess(laptopId, true)
  assert.equal(held(restarted).remoteControl, true)
  assert.deepEqual(restarted.state().terminalPeers, [])
  await restarted.setTerminalAccess(laptopId, true)
  assert.deepEqual(restarted.state().terminalPeers, [laptopId])
  assert.equal(restarted.state().me.device, hostId)
})

test('the managing computer is told that a phone it added again holds nothing on a host that was off', async t => {
  const world = await sharingHost(t)
  const { add, device, controller, host, hostId, removed, options } = world
  const phone = await device('Phone', 'phone')
  await add(controller, phone)
  const phoneId = phone.state().me.device
  const shown = () => controller.state().devices.find(peer => peer.device === hostId)?.phoneAccess?.find(item => item.device === phoneId)?.access
  await host.setControlAccess(phoneId, true)
  await until(() => shown() === 'control', 'the phone’s access on the server, as the managing computer shows it')
  await host.stop()
  removed.add(phoneId)
  await controller.remove(phoneId)
  await until(() => phone.state().needsInvitation, 'the phone to be told it was removed')
  removed.delete(phoneId)
  await add(controller, phone)
  const restarted = await device('Linux VPS', 'server', options)
  // The server answers by its rule as soon as it has the phone's new pass. It also writes its list again, which sends a new report.
  await until(() => shown() === 'view', 'the phone shown with no access on the server')
  assert.equal(restarted.state().devices.find(peer => peer.device === phoneId).remoteControl, false)
  await until(() => !options.store.files.get('reach-control-access').devices.includes(phoneId), 'the saved list to be written again')
})

test('a host that comes back by invitation gives a device that was added again nothing it held before', async t => {
  const world = await hostWithLaptop(t)
  const { add, controller, hostId, laptopId, held, readded, removed, task } = world
  // The relay refuses the server, as it does one whose pass ran out. It is still on the managing computer's list.
  removed.add(hostId)
  const restarted = await refusedThenRestarted(world)
  await readded()
  removed.delete(hostId)
  const shown = await add(controller, restarted)
  assert.equal(shown.alreadyPaired, true)
  // The server keeps its own folder and switch. Its new book replaced the old one, and the laptop in it is another membership.
  assert.equal(restarted.state().sharedFolder, task.folder)
  assert.equal(restarted.state().actOnThis, true)
  assert.equal(held(restarted).remoteControl, false)
  assert.equal(held(restarted).chatReplies, false)
  assert.deepEqual(restarted.state().terminalPeers, [])
  assert.equal(restarted.state().devices.find(peer => peer.device === controller.state().me.device).remoteControl, true)
})

test('a removed host that the relay lets in with its old pass does not take its new pass from a book', async t => {
  const world = await sharingHost(t)
  const { add, device, controller, host, hostId, removed, task, options } = world
  removed.add(hostId)
  await controller.remove(hostId)
  await until(() => host.state().link === 'refused', 'the server to be told it was removed')
  const refused = await refusedThenRestarted(world)
  removed.delete(hostId)
  // The managing computer approves the server again, and its welcome is lost on the way.
  refused.acceptCloudflarePair = async () => {}
  await controller.openInvite()
  await refused.joinInvitation(controller.state().invite.code, controller.options.account)
  await until(() => controller.state().adding?.stage === 'confirm', 'the add screen')
  await controller.confirmAdd(controller.state().adding.device)
  await until(() => controller.state().devices.some(peer => peer.device === hostId), 'the managing computer to list the server again')
  refused.cancelInvitation()
  controller.cancelAdd()
  await refused.stop()
  // This relay admits the server with the pass it still holds (the hosted relay refuses a pass from before a removal). The managing
  // computer greets it with a book in which its pass names a new time of joining.
  const restarted = await device('Linux VPS', 'server', options)
  await until(() => restarted.state().needsInvitation, 'the server to ask for an invitation again')
  assert.equal(restarted.state().problem, 'Ask the managing computer for a new invitation to reconnect.')
  assert.notEqual(restarted.book.get(hostId).joinedAt, controller.book.get(hostId).joinedAt, 'it did not take the pass')
  assert.equal(restarted.state().sharedFolder, task.folder)
  // The invitation is where its new membership starts, as a new device.
  await add(controller, restarted)
  assert.equal(restarted.book.get(hostId).joinedAt, controller.book.get(hostId).joinedAt)
  assert.equal(restarted.state().sharedFolder, undefined)
  assert.equal(restarted.state().actOnThis, false)
})

test('lists saved before they kept the time of joining are taken over once, and follow the passes from then on', async t => {
  const world = await hostWithLaptop(t)
  const { device, host, laptopId, held, joined, readded, options } = world
  const { store } = options
  await host.stop()
  // As Beta 45 saved them: the devices by name, and nothing about when their passes said they joined.
  for (const file of ['reach-control-access', 'reach-chat-access']) delete store.files.get(file).joined
  delete store.files.get('reach-settings').terminalJoined
  let restarted = await device('Linux VPS', 'server', options)
  assert.equal(held(restarted).remoteControl, true)
  assert.equal(held(restarted).chatReplies, true)
  assert.deepEqual(restarted.state().terminalPeers, [laptopId])
  assert.equal(store.files.get('reach-control-access').joined[laptopId], joined(), 'written down as the server last knew the laptop')
  assert.equal(store.files.get('reach-settings').terminalJoined[laptopId], joined())
  await restarted.stop()
  await readded()
  restarted = await device('Linux VPS', 'server', options)
  await until(() => restarted.book.get(laptopId)?.joinedAt === joined(), 'the laptop’s new pass to reach the server')
  assert.equal(held(restarted).remoteControl, false)
  assert.deepEqual(restarted.state().terminalPeers, [])
})
