// Reach between devices, through a stand-in courier (fake-courier.mjs): the first computer signs in and starts the
// devices, another computer and a server are added by their codes (a wrong code adds nothing), a computer's tasks reach
// the other computer and not the server, Refuse and Stop from another device are done and recorded, and a removed
// device is let go. Also Togle's sign-in to Studio and its connection, against stand-ins.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, realpath, rm, symlink, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { after, before, test } from 'node:test'
import { fakeCourier } from './fake-courier.mjs'
import { Reach as PhoneReach } from './.build/phone-reach.mjs'

const { accountConfig, applyGroupChange, cleanGroups, codeFromDeviceLink, decodeSessionReport, deviceLinkStep, CourierLink, fillRecentReport, MAX_FRAME_BYTES, PhoneMessageNotDispatched, Reach, remoteWaitingNotices, ReportSessionChanged, StudioAccount, taskNotificationText, WRONG_CODE, makeIdentity, openReachNote, unlock } = await import('./.build/togle.mjs')

test('VPS setup links carry only a pairing code and require the signed-in managing PC', () => {
  const uri = 'togle://connect?code=7F3K-92QD'
  assert.equal(codeFromDeviceLink(['Togle Beta.exe', '--app-user-model-id=beta', uri]), '7F3K-92QD')
  assert.equal(codeFromDeviceLink([uri, uri.toLowerCase()]), '7F3K-92QD')
  assert.equal(codeFromDeviceLink([uri, 'togle://connect?code=ABCD-EFGH']), undefined)
  for (const invalid of [uri + '&approve=true', uri + '#extra', uri + '\n', uri.replace('7F3K', '7F3I'),
    uri.replace('togle:', 'https:'), uri.replace('connect', 'user@connect'), uri.replace('connect', 'connect/other')]) {
    assert.equal(codeFromDeviceLink([invalid]), undefined)
  }
  const me = { device: 'this', name: 'This computer', role: 'computer' }
  const state = { me, account: { email: 'test@example.test' }, canManageDevices: true, standing: 'member', link: 'member', connection: 'on' }
  assert.equal(deviceLinkStep({}), 'wait')
  assert.equal(deviceLinkStep({ ...state, account: undefined }), 'account')
  assert.equal(deviceLinkStep({ ...state, accountPaused: true }), 'account')
  assert.equal(deviceLinkStep({ ...state, canManageDevices: false }), 'devices')
  assert.equal(deviceLinkStep({ ...state, connection: 'needs-pro' }), 'devices')
  assert.equal(deviceLinkStep({ ...state, adding: { stage: 'confirm' } }), 'busy')
  assert.equal(deviceLinkStep(state), 'ready')
  assert.equal(deviceLinkStep({ ...state, cloudflareOnly: true }), 'devices')
})

test('only public account keys and HTTPS origins can enter release packages', () => {
  const key = 'sb_publishable_test'
  const origin = 'https://account.example.com'
  const jwt = role => ['header', Buffer.from(JSON.stringify({ role })).toString('base64url'), 'signature'].join('.')
  assert.equal(accountConfig(), undefined)
  assert.deepEqual(accountConfig(origin + '/', key), { url: origin, publicKey: key })
  assert.equal(accountConfig(origin, jwt('anon')).url, origin)
  assert.throws(() => accountConfig(origin))
  assert.throws(() => accountConfig(undefined, key))
  for (const secret of ['sb_secret_private', jwt('service_role')]) assert.throws(() => accountConfig(origin, secret))
  for (const unsafe of ['http://example.com', 'http://127.0.0.1:54321', 'https://localhost', 'https://one:two@example.com', origin + '/unexpected']) {
    assert.throws(() => accountConfig(unsafe, key))
  }
  assert.equal(accountConfig('http://127.0.0.1:54321', key, true).url, 'http://127.0.0.1:54321')
})

const memoryStore = () => {
  const files = new Map()
  return { files, read: async (name) => structuredClone(files.get(name) ?? null), write: async (name, value) => { if (value === null) files.delete(name); else files.set(name, structuredClone(value)) } }
}

const signedIn = (token) => ({ who: () => ({ email: 'ana@example.com', user: 'ana' }), token: async () => token, signOut: async () => {}, load: async () => {} })

/** The agents on a computer, as Reach sees them: one task waits to run a command. */
class Tasks {
  constructor() {
    this.done = []
    this.tasks = [{
      key: 'codex:t1', id: 't1', runner: 'codex', agent: 'Codex', title: 'Apply the staging plan', folder: '/work/infra', state: 'waiting',
      updatedAt: Date.now(), mine: true, commandsRunning: false, line: 'Wants to run terraform apply',
      pending: [{ id: 'r1', kind: 'command', command: 'terraform apply -var-file=staging.tfvars', offersAlways: false, danger: 'Changes what runs in production' }]
    }, {
      key: 'claude:s9', id: 's9', runner: 'claude', agent: 'Claude Code', title: 'Fix the login redirect', folder: '/work/website', state: 'working',
      updatedAt: Date.now(), mine: false, commandsRunning: false, line: 'Working', pending: []
    }, {
      // A task in the background with the agent's own screen (Claude Code): its screen is open in Togle on that computer.
      key: 'claude:bg1', id: 'bg1', runner: 'claude', agent: 'Claude Code', title: 'Rebuild the pricing page', folder: '/work/website', state: 'waiting',
      updatedAt: Date.now(), mine: true, commandsRunning: false, line: 'Wants to run npm run migrate', terminal: true, screen: true, job: 'abc12345',
      pending: [{ id: 'r2', kind: 'command', command: 'npm run migrate', offersAlways: false }]
    }, {
      // An agent without a protocol, run in a terminal of Togle's own: Togle only watches it.
      key: 'term-aider:t1', id: 't1', runner: 'term-aider', agent: 'Aider', title: 'Rename the module', folder: '/work/api-server', state: 'working',
      updatedAt: Date.now(), mine: true, commandsRunning: false, line: 'Working', terminal: true, pending: []
    }]
  }
  async list() { return structuredClone(this.tasks) }
  answer(key, request, decision) { this.done.push(['answer', key, request, decision]); const task = this.tasks.find((item) => item.key === key); task.pending = task.pending.filter((item) => item.id !== request) }
  async stop(key) { this.done.push(['stop', key]) }
  async endCommands(key) { this.done.push(['end-commands', key]); return 1 }
}

const until = async (check, what, ms = 8000) => {
  const began = Date.now()
  for (;;) {
    const value = await check()
    if (value) return value
    if (Date.now() - began > ms) throw new Error(`Timed out waiting for ${what}`)
    await new Promise((resolve) => setTimeout(resolve, 20))
  }
}

let courier
const started = []
const device = async (name, kind = 'computer', extra = {}) => {
  const reach = new Reach({ courier: courier.url, store: memoryStore(), kind, name: () => name, delays: [50, 100], ...extra })
  await reach.start()
  started.push(reach)
  return reach
}

before(async () => { courier = await fakeCourier({ tokens: new Map([['token-ana', 'ana'], ['token-pause', 'pause'], ['token-pilot', 'pilot'], ['token-reports', 'reports'], ['token-desktop-reports', 'desktop-reports'], ['token-beta', 'beta'], ['token-headless', 'headless'], ['token-terminal', 'terminal'], ['token-approval', 'approval'], ['token-presence', 'presence'], ['token-start', 'start'], ['token-folder-review', 'folder-review'], ['token-review-continue', 'review-continue'], ['token-attachments', 'attachments'], ['token-monitoring', 'monitoring'], ['token-chat-access', 'chat-access'], ['token-updates', 'updates'], ['token-host-phone-access', 'host-phone-access'], ['token-desktop-phone-access', 'desktop-phone-access']]) }) })
after(async () => {
  for (const reach of started) reach.stop()
  await courier.close()
})

/** Adds a device by its code at a computer, the way the person does: type the code, read the add screen, say yes. */
async function add(computer, newDevice, allowControl = false) {
  await newDevice.showCode()
  const { code } = newDevice.state().code
  await computer.addByCode(code.toLowerCase())
  await until(() => computer.state().adding?.stage === 'confirm', 'the add screen')
  const shown = computer.state().adding
  await computer.confirmAdd(shown.device, allowControl)
  await until(() => newDevice.state().standing === 'member' && computer.state().adding?.stage === 'added', 'the device to be added')
  return shown
}

test('a paired Linux host offers signed updates only to the managing desktop with remote control', async () => {
  const manager = await device('Manager', 'computer', { account: signedIn('token-updates') })
  await manager.connectAccount()
  await until(() => manager.state().standing === 'member', 'the device group')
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

test('the managing computer can grant or revoke phone access on an authorized Linux host', async t => {
  const manager = await device('Managing PC', 'computer', { account: signedIn('token-host-phone-access') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the device group')
  const managerId = manager.state().me.device
  const other = await device('Paired laptop')
  await add(manager, other)
  const phone = new PhoneReach({ courier: courier.url, store: memoryStore(), name: () => 'Paired phone', kind: 'phone' })
  started.push(phone)
  await phone.start()
  await add(manager, phone)
  const phoneId = phone.state().me.device
  const second = await device('View-only phone', 'phone')
  await add(manager, second)
  const secondId = second.state().me.device

  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {}
  tasks.terminal = async () => assert.fail('Phone access must leave Terminal off')
  tasks.phoneMessage = async (key, text) => { tasks.done.push(['reply', key, text]); return 'sent' }
  const store = memoryStore()
  const host = await device('Linux host', 'server', {
    hostedBeta: true, desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true, tasks, store
  })
  await add(manager, host)
  const hostId = host.state().me.device
  await host.setSharedFolder(task.folder, { actOnThis: true })
  await host.setControlAccess(other.state().me.device, true)
  await host.setChatAccess(other.state().me.device, true)
  const onDesktop = desktop => desktop.state().devices.find(item => item.device === hostId)?.phoneAccess
  const onPhone = () => phone.remoteTasks().find(item => item.device === hostId)
  const local = device => host.state().devices.find(item => item.device === device)
  const act = { what: 'host-phone-access', phone: phoneId, allow: true }
  await until(() => onPhone()?.phoneReports, 'the view-only session')
  assert.equal(onDesktop(manager), undefined)
  await assert.rejects(manager.act(hostId, act), /Phone access is unavailable/)
  assert.equal(local(phoneId).remoteControl, false)

  await host.setControlAccess(managerId, true)
  await assert.rejects(manager.act(hostId, act), /Phone access is unavailable/)
  await host.setChatAccess(managerId, true)
  await until(() => onDesktop(manager)?.some(item => item.device === phoneId && item.access === 'view') &&
    onPhone()?.phoneAccessViaManager === 'view', 'the managing computer to see the access settings')
  assert.equal(onDesktop(other), undefined)
  await assert.rejects(other.act(hostId, act), /Phone access is unavailable/)
  await assert.rejects(manager.act(hostId, { ...act, phone: other.state().me.device }), /Phone access is unavailable/)
  assert.equal(local(phoneId).chatReplies, false)

  const checking = Promise.withResolvers(), release = Promise.withResolvers()
  t.after(() => release.resolve())
  const confirm = host.link.confirmPeerOnline
  host.link.confirmPeerOnline = async function (...args) {
    checking.resolve()
    await release.promise
    return confirm.apply(this, args)
  }
  const rejected = assert.rejects(manager.setHostPhoneAccess(hostId, phoneId, true), /Phone access is unavailable/)
  await checking.promise
  try { await host.setActOnThis(false) } finally { release.resolve() }
  await rejected
  host.link.confirmPeerOnline = confirm
  assert.equal(local(phoneId).remoteControl, false)
  await until(() => onDesktop(manager) === undefined, 'the paused server to withdraw the controls')
  await host.setActOnThis(true)
  await until(() => onDesktop(manager)?.length === 2, 'the controls once remote actions resume')

  const write = store.write
  store.write = async (name, value) => {
    if (name === 'reach-control-access' && value.devices.includes(phoneId)) throw new Error('Permission storage unavailable')
    return write(name, value)
  }
  try {
    await assert.rejects(manager.setHostPhoneAccess(hostId, phoneId, true), /Permission storage unavailable/)
    assert.equal(local(phoneId).remoteControl, false)
    assert.equal(local(phoneId).chatReplies, false)
    assert.equal(onPhone().tasks[0].canSend, undefined)
  } finally { store.write = write }

  await manager.setHostPhoneAccess(hostId, phoneId, true)
  await until(() => onDesktop(manager)?.some(item => item.device === phoneId && item.access === 'chat') &&
    onPhone()?.phoneAccessViaManager === 'chat' && onPhone().tasks[0]?.canSend, 'the new phone permissions')
  assert.equal(local(secondId).remoteControl, false)
  assert.equal(local(secondId).chatReplies, false)
  assert.deepEqual(host.state().terminalPeers, [])
  const reply = { what: 'send-message', task: task.key, id: 'a'.repeat(24), createdAt: Date.now(), text: 'Reply from the phone' }
  assert.equal(await phone.act(hostId, reply), 'sent')
  assert.deepEqual(tasks.done, [['reply', task.key, reply.text]])
  await manager.setHostPhoneAccess(hostId, phoneId, false)
  await until(() => onPhone()?.phoneAccessViaManager === 'view' && !onPhone()?.tasks[0]?.canSend, 'the phone to return to view only')
  await assert.rejects(phone.act(hostId, { ...reply, id: 'b'.repeat(24) }), /view-only access/)
  assert.equal(local(phoneId).remoteControl, false)
  assert.equal(local(managerId).remoteControl, true)
  assert.match(host.state().acted[0].what, /Made Paired phone view only/)
})

test('the managing computer can approve phones for a paired desktop and its own sessions independently', async () => {
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {}
  tasks.phoneMessage = async () => 'sent'
  const options = { hostedBeta: true, desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true, tasks }
  const manager = await device('Managing PC', 'computer', { ...options, account: signedIn('token-desktop-phone-access') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the desktop group')
  await manager.setSharedFolder(task.folder)
  const managerId = manager.state().me.device
  const phone = new PhoneReach({ courier: courier.url, store: memoryStore(), name: () => 'Paired phone', kind: 'phone' })
  started.push(phone)
  await phone.start()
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

test('new devices are view-only on a host that allows remote actions', async () => {
  const tasks = new Tasks()
  for (const task of tasks.tasks) task.folder = path.resolve(task.folder)
  tasks.tasks[0].screen = true
  tasks.terminal = async () => assert.fail('Pairing grants must leave Terminal off')
  tasks.tasks.push({ ...tasks.tasks[0], key: 'nested', folder: path.join(tasks.tasks[0].folder, 'nested') })
  const store = memoryStore()
  const options = {
    account: signedIn('token-beta'), tasks, store, hostedBeta: true, phonePilot: true, desktopActivity: true
  }
  let host = await device('Beta PC', 'computer', options)
  await host.connectAccount()
  await until(() => host.state().standing === 'member', 'the hosted beta computer')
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
  await controller.showCode()
  await host.addByCode(controller.state().code.code)
  await until(() => host.state().adding?.stage === 'confirm', 'the controller approval')
  const pending = host.state().adding
  assert.equal(pending.canAllowControl, true)
  await assert.rejects(host.confirmAdd(viewerId, true), /Review the device/)
  await host.confirmAdd(pending.device, true)
  const granted = () => controller.remoteTasks().find(peer => peer.device === hostId)
  await until(() => granted()?.canAct && granted().tasks.length === 1, 'the explicitly approved controls')
  assert.deepEqual(host.state().terminalPeers, [])
  assert.equal(granted().tasks[0].remoteTerminal, undefined)
  assert.equal(granted().start, undefined)
  assert.equal(remote().canAct, false)
  await controller.act(hostId, { what: 'stop', task })
  assert.deepEqual(tasks.done, [['stop', task]])
  await host.setSharedFolder(null)
  await until(() => remote()?.tasks.length === 0, 'the folder to stop sharing')
})

test('legacy permissions survive upgrade and per-device revocation blocks pending actions', { timeout: 30_000 }, async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-chat-access-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const controller = await device('Chat controller', 'computer', { account: signedIn('token-chat-access'), hostedBeta: true })
  await controller.connectAccount()
  await until(() => controller.state().standing === 'member', 'the device group')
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
  const options = { store, tasks, hostedBeta: true, desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true }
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
  const controller = await device('Headless group computer', 'computer', { account: signedIn('token-headless'), hostedBeta: true, desktopActivity: true, timing: () => {} })
  await controller.connectAccount()
  await until(() => controller.state().standing === 'member', 'the managing computer')
  const phone = await device('Headless group phone', 'phone')
  await add(controller, phone)

  const incompatible = await device('A second desktop', 'computer')
  await incompatible.showCode()
  await controller.addByCode(incompatible.state().code.code, 'server')
  await until(() => controller.state().adding?.stage === 'failed', 'the wrong setup role to be rejected')
  assert.equal(incompatible.state().standing, 'alone')
  await assert.rejects(controller.confirmAdd(), /There is no device waiting/)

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
    store, tasks, hostedBeta: true, phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true
  })
  await host.showCode()
  await controller.addByCode(host.state().code.code, 'server')
  await until(() => controller.state().adding?.stage === 'confirm', 'the VPS waiting for the PC owner to approve it')
  assert.equal(controller.state().adding.role, 'server')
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

    let report
    const receive = box => {
      if (box.from !== hostId) return
      const note = unlock(phone.keyFor(phone.book.get(hostId)), box)
      if (note.kind === 'phone-report' && note.n === 'server-report') report = note.report
    }
    phone.link.on('box', receive)
    try {
      await phone.send(hostId, {
        kind: 'phone-read', n: 'server-report', at: Date.now(),
        query: { kind: 'session', task: task.key, view: 'chat' }
      })
      assert.equal((await until(() => report, 'the phone conversation while the full session list is held', 2000)).activity[0].text, 'Linux check complete')
    } finally { phone.link.off('box', receive) }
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

  await host.setSharedFolder(task.folder, { includeTerminal: true, actOnThis: true })
  await controller.remove(hostId)
  await until(() => host.state().standing === 'removed', 'the server to lose its device group')
  assert.equal(host.state().sharedFolder, undefined)
  host.stop()
  const resetHost = await device('Linux VPS', 'server', { store, tasks, hostedBeta: true, desktopActivity: true })
  assert.equal(resetHost.state().sharedFolder, undefined)
  await assert.rejects(resetHost.setSharedFolder(task.folder), /approve this server/i)
  await add(controller, resetHost)
  await until(() => desktopSnapshot()?.at, 'the replaced server to show its new sharing state')
  assert.equal(resetHost.state().me.device, hostId)
  assert.equal(resetHost.state().actOnThis, false)
  assert.deepEqual(desktopSnapshot().tasks, [], 're-pairing starts with no folder or remote control')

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
    await resetHost.setSharedFolder(task.folder)
    await until(() => listingStarted, 'the VPS to start listing tasks for the shared folder')
    await resetHost.setSharedFolder(null)
    finishListing()
    const readerId = controller.state().me.device
    await until(() => !resetHost.sharing && !resetHost.taskPeers.get(readerId)?.sending, 'the task list refresh to finish after withdrawing the folder')
    assert.deepEqual(delivered, [], 'a list fetched before sharing was withdrawn never leaves the VPS')
  } finally {
    finishListing()
    controller.off('changed', collect)
  }
})

test('task sharing keeps the desktop up to date during a slow phone delivery', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-fast-tasks', 'fast-tasks']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-fast-task-sharing-')))
  t.after(async () => { await relay.close(); await rm(folder, { recursive: true, force: true }) })
  const tasks = new Tasks()
  const task = { ...tasks.tasks[0], folder, state: 'idle', pending: [] }
  tasks.tasks = [task]
  tasks.phone = {
    detail: async () => ({ task, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
  }
  const controller = await device('Task reader', 'computer', { courier: relay.url, account: signedIn('token-fast-tasks'), hostedBeta: true })
  await controller.connectAccount()
  const host = await device('Task host', 'server', {
    courier: relay.url, tasks, hostedBeta: true, desktopActivity: true, phonePilot: true, phoneActivity: true
  })
  await add(controller, host)
  const phone = await device('Task phone', 'phone', { courier: relay.url })
  await add(controller, phone)
  await host.setSharedFolder(folder)
  const hostId = host.state().me.device
  const sharedTask = viewer => viewer.remoteTasks().find(peer => peer.device === hostId)?.tasks.find(item => item.key === task.key)
  const bothSee = title => sharedTask(controller)?.title === title && sharedTask(phone)?.title === title
  await until(() => bothSee(task.title) && !host.sharing, 'the initial task lists and a quiet host')

  const snapshots = []
  tasks.list = async () => {
    snapshots.push(task.title)
    return structuredClone(tasks.tasks)
  }
  const phoneConnection = relay.online.get(phone.state().me.device)
  const sendToPhone = phoneConnection.send
  const phoneTitles = []
  phoneConnection.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId) {
      const note = unlock(phone.keyFor(phone.book.get(hostId)), frame.box)
      const row = note.kind === 'tasks' && note.tasks.find(item => item.key === task.key)
      if (row) phoneTitles.push(row.title)
    }
    sendToPhone(frame)
  }
  const connection = relay.online.get(hostId)
  const send = connection.send
  let held
  connection.send = frame => {
    if (frame.t === 'ok' && frame.queued === false && phoneTitles.length && !held) { held = frame; return }
    send(frame)
  }
  try {
    task.title = 'First update'
    host.tasksChanged()
    assert.deepEqual(snapshots, ['First update'], 'the first listing starts without waiting for the batching timer')
    await until(() => held && bothSee('First update'), 'both updates and the outstanding phone acknowledgement')
    assert.equal(sharedTask(controller).line, task.line)
    assert.equal(sharedTask(phone).line, '')

    task.title = 'Intermediate update'
    host.tasksChanged()
    task.title = 'Second update'
    host.tasksChanged()
    await until(() => sharedTask(controller)?.title === 'Second update', 'the desktop update while the phone acknowledgement is held', 2000)
    task.title = 'Latest update'
    host.tasksChanged()
    await until(() => sharedTask(controller)?.title === 'Latest update', 'another desktop update before the phone acknowledgement', 2000)
    assert.deepEqual(phoneTitles, ['First update'])
    assert.deepEqual(snapshots, ['First update', 'Second update', 'Latest update'])

    connection.send = send
    send(held)
    await until(() => bothSee('Latest update') && !host.sharing, 'the phone to catch up after the acknowledgement')
    assert.deepEqual(phoneTitles, ['First update', 'Latest update'])
    assert.deepEqual(snapshots, ['First update', 'Second update', 'Latest update', 'Latest update'])
  } finally {
    connection.send = send
    phoneConnection.send = sendToPhone
    host.stop()
    controller.stop()
    phone.stop()
  }
})

test('task lists send only changes to compatible desktops and recover from a missing update', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-task-sync', 'task-sync']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-task-sync-')))
  const reader = await device('Desktop reader', 'computer', { courier: relay.url, account: signedIn('token-task-sync'), hostedBeta: true })
  const legacy = await device('Older desktop', 'computer', { courier: relay.url })
  const sendLegacy = legacy.send.bind(legacy)
  legacy.send = (device, note) => sendLegacy(device, { ...note, taskChanges: undefined, taskStatusChanges: undefined, taskRecentOrder: undefined })
  const tasks = new Tasks()
  const sample = tasks.tasks[0]
  const makeTask = (id, offset) => ({ ...sample, id, key: `codex:${id}`, folder, title: `Task ${id}`, state: 'idle',
    pending: [], updatedAt: sample.updatedAt + offset })
  const [edited, removed, first, second, added] = ['edited', 'removed', 'first', 'second', 'added'].map(makeTask)
  tasks.tasks = [edited, removed, first, second]
  const host = await device('Task server', 'server', { courier: relay.url, tasks, hostedBeta: true })
  t.after(async () => {
    for (const peer of [host, reader, legacy]) peer.stop()
    await relay.close()
    await rm(folder, { recursive: true, force: true })
  })
  await reader.connectAccount()
  await add(reader, host)
  await add(reader, legacy)
  await host.setSharedFolder(folder)
  const hostId = host.state().me.device
  const readerId = reader.state().me.device
  const report = viewer => viewer.remoteTasks().find(peer => peer.device === hostId)
  const initial = await until(() => report(reader)?.tasks.length === 4 && report(legacy)?.tasks.length === 4 &&
    !host.sharing && report(reader), 'both full task lists')

  const watch = viewer => {
    const notes = []
    viewer.link.on('box', box => {
      if (box.from !== hostId) return
      const note = unlock(viewer.keyFor(viewer.book.get(hostId)), box)
      if (note.kind === 'tasks' || note.kind === 'task-changes') notes.push(note)
    })
    return notes
  }
  const desktopNotes = watch(reader), legacyNotes = watch(legacy)
  edited.title = 'Edited task title'
  tasks.tasks = [edited, first, second, added]
  host.tasksChanged()
  await until(() => desktopNotes.length && legacyNotes.length && !host.sharing, 'both task-list updates')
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
  await until(() => legacyNotes.length > beforeLegacyRefresh, 'an older desktop that supports full-row changes to refresh')
  const beforeStatus = legacyNotes.length
  edited.line = 'Waiting for tests to finish'
  edited.state = 'working'
  edited.updatedAt = added.updatedAt + 1
  host.tasksChanged()
  await until(() => report(reader)?.tasks.find(row => row.key === edited.key)?.line === edited.line &&
    legacyNotes.length > beforeStatus && !host.sharing, 'the status to reach both desktop versions')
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
  await until(() => desktopNotes.length > beforeTie && !host.sharing, 'the task order with tied timestamps')
  const latest = desktopNotes.at(-1)
  const tiedKeys = [first.key, edited.key, added.key, second.key]
  assert.deepEqual(latest.order, tiedKeys, 'a timestamp tie can require an explicit order')
  assert.deepEqual(report(reader).tasks.map(task => task.key), tiedKeys)

  const socket = relay.online.get(readerId)
  const send = socket.send
  let missing, missingAt, recovery
  socket.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId) {
      const note = unlock(reader.keyFor(reader.book.get(hostId)), frame.box)
      if (note.kind === 'task-changes' && !missing) { missing = frame; missingAt = note.at; return }
      if (note.kind === 'tasks') { recovery = frame; return }
    }
    send(frame)
  }
  first.title = 'Changed during the missed update'
  host.tasksChanged()
  await until(() => missing && !host.sharing, 'the relay to hold one change while acknowledging it')
  second.title = 'Changed in the next update'
  host.tasksChanged()
  await until(() => recovery, 'the desktop to request a full list after the gap')
  assert.equal(desktopNotes.at(-1).base, missingAt)
  assert.equal(report(reader).at, latest.at, 'the desktop keeps its last complete list while the reply is held')
  send(missing)
  await until(() => desktopNotes.at(-1).at === missingAt, 'the late change to arrive')
  assert.equal(report(reader).at, latest.at)
  socket.send = send
  send(recovery)
  const repaired = await until(() => report(reader).tasks.some(task => task.title === second.title) &&
    !host.sharing && report(reader), 'the full task list to repair the gap')
  assert.ok(repaired.tasks.some(task => task.title === first.title))
  assert.deepEqual(repaired.tasks.map(task => task.key), tiedKeys)

  const notesBeforeReconnect = desktopNotes.length
  socket.ws.terminate()
  await until(() => relay.online.get(readerId) !== socket && desktopNotes.length > notesBeforeReconnect,
    'a fresh task report after reconnect')
  assert.equal(desktopNotes[notesBeforeReconnect].kind, 'tasks')
  assert.deepEqual(desktopNotes[notesBeforeReconnect].tasks.map(task => task.key), tiedKeys)
})

test('a phone receives task changes and can refresh against its current list', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-phone-sync', 'phone-sync']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-sync-')))
  const owner = await device('Managing computer', 'computer', { courier: relay.url, account: signedIn('token-phone-sync'), hostedBeta: true })
  const tasks = new Tasks()
  const first = { ...tasks.tasks[0], folder, pending: [], state: 'idle' }
  const second = { ...first, key: 'codex:second', updatedAt: first.updatedAt - 1 }
  tasks.tasks = [first, second]
  tasks.phone = { detail: async () => ({ task: first, log: [] }), history: async () => null, model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => [] }
  const host = await device('Shared host', 'server', { courier: relay.url, tasks, hostedBeta: true, phonePilot: true, phoneActivity: true })
  const phone = await device('Phone', 'phone', { courier: relay.url })
  t.after(async () => { owner.stop(); host.stop(); phone.stop(); await relay.close(); await rm(folder, { recursive: true, force: true }) })
  await owner.connectAccount()
  await add(owner, host)
  await add(owner, phone)
  await host.setSharedFolder(folder)
  const hostId = host.state().me.device
  const shown = () => phone.remoteTasks().find(row => row.device === hostId)
  await until(() => shown()?.tasks.length === 2 && !host.sharing, 'the phone to see both shared tasks')
  const reports = []
  phone.link.on('box', box => {
    if (box.from !== hostId) return
    const note = unlock(phone.keyFor(phone.book.get(hostId)), box)
    if (note.kind === 'tasks' || note.kind === 'task-changes') reports.push(note)
  })
  const ask = base => phone.send(hostId, { kind: 'want', at: Date.now(), taskChanges: true, taskStatusChanges: true, taskRecentOrder: true, base })
  await ask()
  const initial = await until(() => reports[0], 'the phone to receive a full baseline')
  assert.equal(initial.kind, 'tasks')
  second.state = 'working'
  second.updatedAt = first.updatedAt + 1
  host.tasksChanged()
  const change = await until(() => reports[1], 'the update to reach the phone')
  assert.equal(change.kind, 'task-changes')
  assert.deepEqual(change.status, [{ key: second.key, state: 'working', updatedAt: second.updatedAt }])
  assert.equal(change.order, 'recent')
  assert.deepEqual(shown().tasks.map(task => task.key), [second.key, first.key])
  await ask(change.at)
  await ask(initial.at)
  const recovered = await until(() => reports.slice(2).find(note => note.kind === 'tasks'), 'a refresh against a stale list')
  assert.deepEqual(reports.slice(2), [recovered], 'only the stale refresh needs a reply')

  const phoneId = phone.state().me.device
  const requests = []
  const observe = box => {
    if (box.from !== phoneId) return
    const note = unlock(host.keyFor(host.book.get(phoneId)), box)
    if (note.kind === 'want') requests.push(note.base)
  }
  const reading = Promise.withResolvers(), release = Promise.withResolvers()
  const replies = []
  const send = host.send.bind(host)
  host.link.on('box', observe)
  host.send = async (device, note) => {
    if (device === phoneId && (note.kind === 'tasks' || note.kind === 'task-changes')) {
      replies.push(note.kind)
      if (replies.length === 1) { reading.resolve(); await release.promise }
    }
    await send(device, note)
  }
  try {
    first.title = 'Verify the release'
    await ask(recovered.at)
    await reading.promise
    await ask(recovered.at)
    await ask()
    await until(() => requests.length === 3, 'the duplicate refresh and full recovery request to reach the host')

    release.resolve()
    const missed = await until(() => !host.taskPeers.get(phoneId)?.sending && reports[3], 'the host to finish replying')
    assert.equal(missed.kind, 'task-changes')
    assert.equal(missed.base, recovered.at)
    assert.deepEqual(missed.status, [{ key: first.key, title: first.title }])
    assert.deepEqual(replies, ['task-changes', 'tasks'], 'the duplicate needs no second list and the recovery gets a full list')
  } finally {
    release.resolve()
    host.send = send
    host.link.off('box', observe)
  }

  const acknowledgments = [Promise.withResolvers(), Promise.withResolvers()]
  const delivered = []
  host.send = async (device, note, timeout) => {
    await send(device, note, timeout)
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
})

test('a busy host shares its full task list within the encrypted frame limit', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-large-task-list', 'large-task-list']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-large-task-list-')))
  const tasks = new Tasks()
  const sample = tasks.tasks[0]
  const commands = ['echo ready', 'echo ' + 'x'.repeat(250_000), ...Array(38).fill('echo ' + '界'.repeat(7_500))]
  tasks.tasks = commands.map((command, index) => ({
    ...sample, key: `codex:task-${index}`, title: `Task ${index}`, folder, screen: true,
    updatedAt: sample.updatedAt - index, pending: [{ id: 'review', kind: 'command', folder,
      command, raw: command, remoteApprovalId: `review-${index}`, offersAlways: false }]
  }))
  tasks.terminal = async () => { throw new Error('This test only reads the task list') }
  tasks.approve = () => {}
  const owner = await device('Task list desktop', 'computer', { courier: relay.url, account: signedIn('token-large-task-list'), hostedBeta: true })
  const host = await device('Busy task host', 'server', { courier: relay.url, tasks, hostedBeta: true })
  t.after(async () => { owner.stop(); host.stop(); await relay.close(); await rm(folder, { recursive: true, force: true }) })
  await owner.connectAccount()
  await add(owner, host)
  const ownerId = owner.state().me.device, hostId = host.state().me.device
  const report = () => owner.remoteTasks().find(peer => peer.device === hostId)
  const socket = relay.online.get(ownerId)
  const send = socket.send
  const reports = []
  let holding = true
  socket.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId) {
      const note = unlock(owner.keyFor(owner.book.get(hostId)), frame.box)
      if ((note.kind === 'tasks' && note.tasks.length) || note.kind === 'task-changes') {
        reports.push({ frame, note, bytes: Buffer.byteLength(JSON.stringify(frame)) })
        if (holding) return
      }
    }
    send(frame)
  }
  await host.setControlAccess(ownerId, true)
  await host.setSharedFolder(folder, { actOnThis: true, managingTerminal: { device: ownerId, on: true } })
  const first = await until(() => reports[0], 'the relay to hold the full task list')
  assert.ok(first.bytes <= MAX_FRAME_BYTES, `Encrypted task list was ${first.bytes} bytes`)
  assert.equal(report().tasks.length, 0)
  holding = false
  send(first.frame)
  const shared = await until(() => report()?.tasks.length === commands.length && report(), 'all the tasks to arrive')
  assert.ok(shared.tasks.every(task => task.remoteTerminal && task.state === 'waiting'))
  assert.equal(shared.tasks[0].pending[0].command, commands[0])
  assert.match(shared.tasks[0].pending[0].approval, /^[\w-]{43}$/)
  assert.equal(shared.tasks[1].pending[0].command, 'Review this command on its computer')
  assert.equal(shared.tasks[1].pending[0].approval, undefined)
  const compact = shared.tasks.find(task => task.key !== shared.tasks[1].key && !task.pending[0].approval)
  assert.ok(compact, 'the list can keep a task without its large review details')
  const changed = tasks.tasks.find(task => task.key === compact.key)
  changed.pending[0].command = changed.pending[0].raw = 'echo updated'
  host.tasksChanged()
  const updated = await until(() => report()?.tasks.find(task => task.key === compact.key && task.pending[0].command === 'echo updated'),
    'the task to gain a complete, smaller approval')
  assert.match(updated.pending[0].approval, /^[\w-]{43}$/)
  assert.deepEqual(report().tasks.map(task => task.key), shared.tasks.map(task => task.key))
  assert.equal(reports.at(-1).note.kind, 'task-changes')
  assert.ok(reports.every(({ bytes }) => bytes <= MAX_FRAME_BYTES))
  assert.equal(relay.online.get(ownerId), socket)
})

test('a desktop keeps its last valid task list while a malformed report is replaced', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-task-validation', 'task-validation']]) })
  const gate = Promise.withResolvers()
  const tasks = new Tasks()
  const reader = await device('Task list reader', 'computer', { courier: relay.url, account: signedIn('token-task-validation') })
  const host = await device('Task list host', 'computer', { courier: relay.url, tasks })
  t.after(async () => {
    gate.resolve()
    reader.stop()
    host.stop()
    await relay.close()
  })
  await reader.connectAccount()
  await add(reader, host)
  const readerId = reader.state().me.device, hostId = host.state().me.device
  const report = () => reader.remoteTasks().find(peer => peer.device === hostId)
  const initial = await until(() => report()?.tasks.length === tasks.tasks.length && report(), 'the initial task list')
  const send = host.send.bind(host)
  let replacement
  host.send = (device, note) => {
    if (device === readerId && note.kind === 'tasks') {
      replacement = note
      return gate.promise.then(() => send(device, note))
    }
    return send(device, note)
  }
  const received = new Set()
  reader.link.on('box', box => {
    if (box.from === hostId) received.add(unlock(reader.keyFor(reader.book.get(hostId)), box).at)
  })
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
    await until(() => received.has(note.at), 'the malformed update to arrive')
    assert.deepEqual(report(), initial)
  }
  const full = await until(() => replacement, 'the host to send a replacement list')
  assert.equal(reader.notificationTasks().find(peer => peer.device === hostId)?.online, false)
  assert.ok(full.at < at, 'the replacement predates the invalid timestamps')
  gate.resolve()
  const repaired = await until(() => report()?.at === full.at && report(), 'the replacement task list to be accepted')
  assert.deepEqual(repaired.tasks, full.tasks)
  assert.equal(repaired.tasks.find(row => row.key === tasks.tasks[0].key)?.title, 'Updated on the host')
  assert.equal(reader.notificationTasks().find(peer => peer.device === hostId)?.online, true)
})

test('a clock difference rejects remote controls and reads promptly and they work after the clocks agree', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-request-time', 'request-time']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-request-time-')))
  let offset = 0, terminals = 0, reads = 0
  const owner = await device('Controller with a clock', 'computer', { courier: relay.url,
    account: signedIn('token-request-time'), hostedBeta: true, now: () => Date.now() + offset })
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
  const host = await device('Host with a clock', 'server', { courier: relay.url, tasks, hostedBeta: true, desktopActivity: true })
  t.after(async () => { owner.stop(); host.stop(); await relay.close(); await rm(folder, { recursive: true, force: true }) })
  await owner.connectAccount()
  await add(owner, host)
  const ownerId = owner.state().me.device, hostId = host.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  await until(() => owner.remoteTasks().some(peer => peer.device === hostId && peer.desktopReports &&
    peer.tasks.some(row => row.key === task.key && row.remoteTerminal)), 'Chat and Terminal access to be advertised')

  const socket = relay.online.get(ownerId)
  const send = socket.send
  let held
  socket.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId && unlock(owner.keyFor(owner.book.get(hostId)), frame.box).kind === 'acted') {
      held = frame
      return
    }
    send(frame)
  }
  offset = 3 * 60_000
  const stop = { what: 'stop', task: task.key }
  const action = owner.act(hostId, stop)
  void action.catch(() => undefined)
  const clockProblem = /time window.*date and time/i
  try {
    await until(() => held, 'the host to reply before the action timeout', 1500)
    assert.deepEqual(tasks.done, [])
  } finally { socket.send = send }
  send(held)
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
})

test('a remote terminal is opt-in for each desktop, has one controller and rejects replayed keys after revocation', async t => {
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-reach-terminal-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const tasks = new Tasks()
  const task = { ...tasks.tasks[2], folder: root, runner: 'claude', state: 'failed', pending: [], screen: true, terminal: false }
  tasks.tasks = [task, { ...task, key: 'not-owned', mine: false }, { ...task, key: 'other-folder', folder: path.dirname(root) }]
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
  const owner = await device('Terminal controller', 'computer', { account: signedIn('token-terminal'), hostedBeta: true })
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
  const host = await device('Terminal host', 'server', { tasks, hostedBeta: true, store })
  for (const peer of [desktop, phone, host]) await add(owner, peer)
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
  await host.setSharedFolder(root, {
    includeTerminal: true, actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true }
  })
  assert.equal(host.terminalSetup().allowed, true)
  const offered = (viewer) => viewer.remoteTasks().find(item => item.device === id)?.tasks.filter(item => item.remoteTerminal).map(item => item.key)
  await until(() => offered(owner)?.[0] === task.key, 'the granted terminal')
  assert.deepEqual(offered(owner), [task.key])
  await assert.rejects(desktop.remoteTerminal(id, { op: 'open', task: task.key }), /not shared/)
  await assert.rejects(phone.remoteTerminal(id, { op: 'open', task: task.key }), /unavailable/)
  assert.equal(host.state().devices.find(peer => peer.device === desktopId)?.remoteControl, false)
  await assert.rejects(host.setTerminalAccess(desktopId, true), /enable remote control for this desktop/)
  await host.setControlAccess(desktopId, true)
  await host.setTerminalAccess(desktopId, true)
  await until(() => offered(desktop)?.[0] === task.key, 'the independently granted desktop')
  const hostConnection = courier.online.get(id)
  const sendToHost = hostConnection.send
  let directory
  hostConnection.send = frame => {
    if (frame.t === 'ok' && frame.devices) { directory = frame; return }
    sendToHost(frame)
  }
  let first
  const opening = owner.remoteTerminal(id, { op: 'open', task: task.key, size: { cols: 91, rows: 27 } })
    .then(frame => { first = frame })
  void opening.catch(() => undefined)
  try {
    const available = await until(() => writingReceipt && directory, 'the relay check while saving the open receipt', 2000)
    sendToHost(available)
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
    if (directory && host.link.waiting.has(directory.id)) sendToHost(directory)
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
  live = true
  const held = await desktop.remoteTerminal(id, { op: 'open', task: task.key, outputReceipts: true })
  assert.equal(held.watchOnSync, true)
  assert.equal(held.outputReceipts, true)
  const viewer = courier.online.get(desktop.state().me.device)
  const forward = viewer.send
  let reply
  let packedScreen
  viewer.send = frame => {
    if (frame.t === 'box' && frame.box.from === id) {
      const note = unlock(desktop.keyFor(desktop.book.get(id)), frame.box)
      if (note.kind === 'terminal-response' && !reply) { reply = frame; return }
      if (note.kind === 'terminal-output' && note.frame.compressed) packedScreen = note.frame.data
    }
    forward(frame)
  }
  const frames = []
  const pushed = (device, frame) => { if (device === id) frames.push(frame) }
  desktop.on('terminalOutput', pushed)
  const subscribed = desktop.remoteTerminal(id, { op: 'sync', lease: held.lease, sequence: 1, from: held.next, size: { cols: 88, rows: 28 }, watch: true })
  void subscribed.catch(() => undefined)
  try {
    await until(() => reply, 'the relay to hold the first sync reply')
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
    viewer.send = forward
    desktop.off('terminalOutput', pushed)
    if (reply) forward(reply)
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
})

test('remote approval needs a Terminal grant and the current reviewable request', async t => {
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
  tasks.approve = (key, id, matches) => {
    const live = task.pending.find(item => item.id === id)
    if (!live || !matches(live)) throw new Error('That request changed or was answered.')
    tasks.answer(key, id, 'allow-once')
  }
  const owner = await device('Approval owner', 'computer', { account: signedIn('token-approval'), hostedBeta: true })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the approval group')
  const desktop = await device('Another approval desktop')
  const host = await device('Approval host', 'server', { tasks, hostedBeta: true })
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
})

test('a paired desktop sees when the Claude turn ends while its monitors continue', async () => {
  const tasks = new Tasks()
  const task = { ...tasks.tasks[2], state: 'working', pending: [],
    monitors: [{ id: 'm1', label: 'Watch the checks' }, { id: 'm2', label: 'Watch the deploy' }],
    shells: [{ id: 's1', label: 'check-deploy --token=sample-credential' }] }
  tasks.tasks = [task]
  const host = await device('Monitoring host', 'computer', { account: signedIn('token-monitoring'), tasks })
  await host.connectAccount()
  await host.setActOnThis(true)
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
})

test('only Terminal access can start a new task on the host, in its current shared folder', async t => {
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
  const owner = await device('Starting desktop', 'computer', { account: signedIn('token-start'), hostedBeta: true, store: managerStore })
  await owner.connectAccount()
  const host = await device('Start host', 'computer', { tasks, hostedBeta: true, phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true })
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
})

test('a remote task start can be confirmed after the reply is lost and the server restarts', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-receipt', 'receipt']]) })
  t.after(() => relay.close())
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
  const hostOptions = { courier: relay.url, tasks, store, hostedBeta: true }
  const owner = await device('Starting PC', 'computer', { courier: relay.url, account: signedIn('token-receipt'), hostedBeta: true })
  await owner.connectAccount()
  const host = await device('Starting server', 'server', hostOptions)
  await add(owner, host)
  const ownerId = owner.state().me.device
  const hostId = host.state().me.device
  await host.setSharedFolder(root, { actOnThis: true, managingControl: ownerId, managingTerminal: { device: ownerId, on: true } })
  const offer = () => owner.remoteTasks().find(peer => peer.device === hostId && peer.online)?.start
  const { token } = await until(offer, 'the start offer')
  const start = { what: 'start-task', id: 'a'.repeat(24), token, runner: 'codex', text: 'Run the release checks' }
  const target = relay.online.get(ownerId)
  const send = target.send
  let held
  target.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId) {
      const note = unlock(owner.keyFor(owner.book.get(hostId)), frame.box)
      if (note.kind === 'acted' && note.startedTask === 'codex:started-1') { held = frame; return }
    }
    send(frame)
  }
  const interrupted = owner.startRemoteTask(hostId, start).then(() => 'confirmed', error => error.message)
  await until(() => held, 'the relay to hold the start confirmation')
  const saved = await store.read('reach-start-receipts')
  assert.ok(saved, 'the task receipt is written before its reply')
  assert.equal(saved.find(([key]) => key === `${ownerId}:${start.id}`)[1].task, 'codex:started-1')
  assert.ok(!JSON.stringify(saved).includes(start.text))
  assert.ok(!JSON.stringify(saved).includes(token))
  assert.equal(tasks.tasks.length, 1)
  target.send = send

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
  host.stop()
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
})

test('a remote Claude folder review opens only for the desktop whose task needs it', async t => {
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
  const owner = await device('Starting computer', 'computer', { account: signedIn('token-folder-review'), hostedBeta: true })
  await owner.connectAccount()
  const host = await device('Claude host', 'server', { hostedBeta: true, tasks })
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
})

test('continuing a saved Claude session offers its folder review to the requesting desktop', async t => {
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
  const owner = await device('Managing desktop', 'computer', { account: signedIn('token-review-continue'), hostedBeta: true })
  await owner.connectAccount()
  const host = await device('Claude host', 'server', { hostedBeta: true, tasks, phonePilot: true, phoneActivity: true, desktopActivity: true, phoneMessages: true })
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
})

test('a phone can continue a saved Claude job through Chat using the existing grants', async t => {
  const relay = await fakeCourier({ tokens: new Map([['phone-continue', 'phone-continue']]) })
  t.after(() => relay.close())
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-continue-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const task = { key: 'claude:saved', id: 'saved', runner: 'claude', agent: 'Claude Code', title: 'Saved conversation', folder,
    state: 'idle', job: 'f0a1c550', updatedAt: Date.now(), mine: false, commandsRunning: false, line: '', pending: [] }
  const active = { ...task, key: 'claude:active', id: 'active', state: 'working' }
  const tasks = new Tasks()
  tasks.tasks = [task, active]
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
  const manager = await device('Managing PC', 'computer', { courier: relay.url, account: signedIn('phone-continue') })
  await manager.connectAccount()
  const host = await device('Linux host', 'server', {
    courier: relay.url, tasks, hostedBeta: true, desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true
  })
  const phone = new PhoneReach({ courier: relay.url, store: memoryStore(), name: () => 'Phone', kind: 'phone' })
  started.push(phone)
  await phone.start()
  await add(manager, host)
  await add(manager, phone)
  const hostId = host.state().me.device, phoneId = phone.state().me.device
  const shared = key => phone.remoteTasks().find(peer => peer.device === hostId)?.tasks.find(item => item.key === key)
  const resume = { what: 'take-over', task: task.key, token }
  const reply = { what: 'send-message', task: task.key, text: 'hi', id: 'b'.repeat(24) }
  await host.setSharedFolder(folder, { actOnThis: true, includeTerminal: true, includeTerminalHistory: true })
  await host.setControlAccess(phoneId, true)
  await until(() => shared(task.key)?.canRead, 'saved conversation for reading')
  assert.equal(shared(task.key).handoff, undefined)
  await assert.rejects(phone.act(hostId, resume), /no longer available/)
  await host.setChatAccess(phoneId, true)
  await until(() => shared(task.key)?.handoff?.token === token, 'saved session available to continue')
  assert.deepEqual(shared(task.key).handoff, { kind: 'saved', token })
  assert.equal(shared(task.key).remoteTerminal, undefined)
  assert.equal(shared(active.key).handoff, undefined)
  await assert.rejects(phone.act(hostId, { ...resume, task: active.key, token: activeToken, interrupt: true }), /Continue this session on its host/)
  await assert.rejects(phone.act(hostId, reply), /Continue this conversation/)
  await assert.rejects(phone.act(hostId, resume), /review the folder/)
  assert.equal(task.mine, false)
  folderTrusted = true
  pause = true
  const canceled = assert.rejects(phone.act(hostId, resume), /Access changed/)
  await checking.promise
  await host.setChatAccess(phoneId, false)
  release.resolve()
  await canceled
  assert.equal(task.mine, false)
  await until(() => !shared(task.key)?.handoff, 'the continuation offer to be removed')
  await host.setChatAccess(phoneId, true)
  await until(() => shared(task.key)?.handoff?.token === token, 'the restored continuation offer')
  await phone.act(hostId, resume)
  await until(() => shared(task.key)?.mine && shared(task.key)?.canSend, 'the reply composer on the same session')
  assert.equal(await phone.act(hostId, reply), 'sent')
  assert.deepEqual(tasks.done, [[task.key, 'hi']])
})

test('a paired desktop reads scoped pictures and sends actual file bytes to the agent on a headless host', async t => {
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
  const owner = await device('Attachment desktop', 'computer', { account: signedIn('token-attachments'), hostedBeta: true })
  await owner.connectAccount()
  const host = await device('Attachment host', 'server', { tasks, hostedBeta: true, attachmentFolder: profile,
    phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true })
  await add(owner, host)
  const id = host.state().me.device
  const ownerId = owner.state().me.device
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
  const connection = courier.online.get(id)
  const sendToHost = connection.send
  const sendFromOwner = owner.send.bind(owner)
  for (const parallel of [true, false]) {
    let held, later = 0
    if (!parallel) owner.send = (device, note) => sendFromOwner(device, note.kind === 'act' && note.act.what === 'attachment-begin'
      ? { ...note, act: { ...note.act, transfer: undefined, binary: undefined, largeChunks: undefined } } : note)
    connection.send = frame => {
      if (frame.t === 'box' && frame.box.from === ownerId) {
        const note = openReachNote(host.keyFor(host.book.get(ownerId)), frame.box)
        if (note.kind === 'act' && note.act.what === 'attachment-chunk' && note.act.id === reply.id) {
          if (note.act.file === 0 && note.act.offset === 0) { held = frame; return }
          if (++later === 1 && parallel) sendToHost(frame)
        }
      }
      sendToHost(frame)
    }
    const uploading = owner.sendFiles(id, reply, files)
    void uploading.catch(() => undefined)
    try {
      await until(() => held, 'the first upload chunk to be held')
      const { data } = openReachNote(host.keyFor(host.book.get(ownerId)), held.box).act
      assert.equal(Buffer.isBuffer(data), parallel, 'the upload uses raw bytes only after negotiation')
      const bytes = Buffer.isBuffer(data) ? data : Buffer.from(data, 'base64url')
      assert.equal(bytes.length, parallel ? chunkSize : legacyChunkSize)
      assert.ok(held.box.box.length <= binaryBoxLimit, 'the larger upload fits the earlier frame budget')
      if (parallel) await until(() => later === 4 && owner.asked.size === 1, 'all later chunks to be accepted before the first', 1500)
      else assert.equal(owner.asked.size, 1, 'the older host gets one chunk at a time')
      assert.equal(log.length, parallel ? 1 : 2, 'an incomplete upload is not handed to the agent')
      assert.equal(uploads().length, parallel ? 0 : 1)
      connection.send = sendToHost
      sendToHost(held)
      held = undefined
      assert.equal(await uploading, 'sent')
    } finally {
      connection.send = sendToHost
      owner.send = sendFromOwner
      if (held) sendToHost(held)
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
      owner.send = (device, note) => sendFromOwner(device, note.kind === 'act' && note.act.what === 'attachment-picture'
        ? { ...note, act: { ...note.act, binary, largeChunks: undefined } } : note)
      assert.equal(await owner.readPicture(id, task.key, sent.attachments[0].picture), 'data:image/png;base64,' + png.toString('base64'))
      assert.equal(largestPreviewBox <= smallBinaryBoxLimit, binary === true, 'older previews use the supported chunk size and encoding')
      assert.ok(largestPreviewBox <= binaryBoxLimit)
    }
  } finally {
    owner.send = sendFromOwner
    owner.link.off('box', inspectPreviewBox)
  }

  let incomplete, staleChunk
  owner.send = (device, note) => {
    if (note.kind === 'act' && note.act.what === 'attachment-begin') incomplete = note.act
    if (note.kind === 'act' && note.act.what === 'attachment-chunk') {
      staleChunk = note.act
      return sendFromOwner(device, { ...note, act: { ...note.act, data: Buffer.from('bad').toString('base64url') } })
    }
    return sendFromOwner(device, note)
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
})

let pc, laptop, server, pcTasks
test('the first computer to sign in starts the devices; a computer and a server are added by their codes', async () => {
  pcTasks = new Tasks()
  pc = await device('Windows PC', 'computer', { account: signedIn('token-ana'), tasks: pcTasks })
  assert.deepEqual([pc.state().standing, pc.state().link], ['alone', 'off'], 'nothing connects before the person signs in or shows a code')
  await pc.connectAccount()
  await until(() => pc.state().standing === 'member', 'the first computer')
  assert.deepEqual(pc.state().devices.map((item) => [item.name, item.me]), [['Windows PC', true]])
  assert.equal(pc.state().connection, 'on')

  laptop = await device('MacBook', 'computer', { tasks: new Tasks() })
  const shown = await add(pc, laptop, true)
  assert.deepEqual([shown.name, shown.role], ['MacBook', 'computer'], 'the add screen says what joins, and as what')
  server = await device('build-server', 'server', { tasks: new Tasks() })
  assert.deepEqual([(await add(pc, server)).role], ['server'])

  await until(() => laptop.state().devices.length === 3 && laptop.state().devices.every((item) => item.online), 'the laptop to know every device')
  assert.deepEqual(pc.state().devices.map((item) => item.name), ['Windows PC', 'build-server', 'MacBook'], 'this computer first, then by name')
  assert.equal(courier.records.get(server.state().me.device).kind, 'server')
  assert.equal(courier.records.get(server.state().me.device).addedBy, pc.state().me.device)
})

test('paired computers control each other and phones can answer a current Codex choice in the pilot workspace', async () => {
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  const [command] = task.pending
  const question = { id: 'rpc-1', kind: 'question', codexInputId: 'one-live-question', questions: [
    { id: 'color', text: 'Which color?', options: ['Blue', 'Green'], secret: false, free: false }
  ], offersAlways: false }
  task.pending = [question, command]
  tasks.tasks.push({ ...task, key: 'codex:outside', folder: path.join(task.folder, 'other'), pending: [question] })
  tasks.tasks.push({ ...task, key: 'codex:command', pending: [command] })
  const answerChoice = (owned, key, request, choice) => {
    const current = owned.tasks.find(item => item.key === key && item.pending.some(pending => pending.codexInputId === request))
    if (!current) throw new Error('That Codex question is no longer available.')
    owned.done.push([key, request, choice])
    current.pending = current.pending.filter(pending => pending.codexInputId !== request)
  }
  tasks.replyChoice = (...args) => answerChoice(tasks, ...args)
  const otherTasks = new Tasks()
  const otherTask = otherTasks.tasks[0]
  const otherQuestion = { ...question, codexInputId: 'other-live-question' }
  otherTask.pending = [otherQuestion]
  otherTasks.replyChoice = (...args) => answerChoice(otherTasks, ...args)
  const host = await device('Pilot PC', 'computer', { account: signedIn('token-pilot'), tasks, phonePilot: true, pilotFolder: path.resolve(task.folder) })
  await host.connectAccount()
  await until(() => host.state().standing === 'member', 'the pilot host')
  const other = await device('Other PC', 'computer', { tasks: otherTasks, phonePilot: true, pilotFolder: path.resolve(otherTask.folder) })
  const spare = await device('Spare PC', 'computer', { phonePilot: true })
  const phone = await device('Pilot phone', 'phone')
  await add(host, other, true)
  await add(host, spare)
  await add(host, phone, true)
  const hostId = host.state().me.device
  const otherId = other.state().me.device
  await other.setControlAccess(hostId, true)
  await other.setControlAccess(phone.state().me.device, true)
  const report = (viewer, device) => viewer.remoteTasks().find(entry => entry.device === device)
  const tasksOn = (viewer, device) => report(viewer, device)?.tasks
  const requestOn = (viewer, device) => tasksOn(viewer, device)?.find(item => item.key === task.key)?.pending[0]
  const request = await until(() => requestOn(phone, hostId)?.choices && requestOn(phone, hostId), 'listed choices on the phone')
  assert.deepEqual(request, { id: 'one-live-question', kind: 'question', question: 'Which color?', choices: ['Blue', 'Green'] })
  assert.deepEqual(tasksOn(phone, hostId), [{
    key: task.key, title: task.title, agent: 'Codex', folder: '', state: 'waiting', line: '',
    pending: [request], mine: true, commandsRunning: false, updatedAt: 0
  }])
  for (const what of ['refuse', 'stop', 'end-commands', 'allow']) {
    await assert.rejects(phone.act(hostId, { what, task: task.key, request: command.id }), /only select an answer/)
  }
  assert.deepEqual(await until(() => requestOn(other, hostId)?.choices && requestOn(other, hostId), 'listed choices on the other computer'), request)
  assert.deepEqual(await until(() => requestOn(host, otherId)?.choices && requestOn(host, otherId), 'the first computer sees the other one’s question'), { ...request, id: otherQuestion.codexInputId })
  assert.equal(tasksOn(other, hostId).find(item => item.key === task.key).pending[1].command, command.command)
  assert.ok(!tasksOn(other, hostId).some(item => item.key === 'codex:outside'))
  const spareId = spare.state().me.device
  const spareReport = await until(() => report(other, spareId)?.online && report(other, spareId), 'a paired computer before its first task report')
  assert.equal(spareReport.at, 0)
  assert.deepEqual(spareReport.tasks, [])
  assert.equal(report(phone, spareId), undefined)
  const act = { what: 'reply-choice', task: task.key, request: request.id, choice: 1 }
  await until(() => phone.state().devices.some(device => device.device === spareId && device.online), 'the phone sees the spare computer')
  await assert.rejects(phone.act(spareId, act), /view-only access/)
  spare.stop()
  await until(() => report(other, spareId)?.online === false, 'the spare computer stays in the list when offline')
  await assert.rejects(phone.act(otherId, act), /no longer available/)
  await host.setActOnThis(false)
  await assert.rejects(phone.act(hostId, act), /doesn’t take answers/)
  await assert.rejects(other.act(hostId, act), /doesn’t take answers/)
  await until(() => tasksOn(phone, hostId)?.length === 0, 'the phone task to disappear')
  await until(() => report(other, hostId)?.canAct === false && !requestOn(other, hostId)?.choices, 'the other desktop sees view-only access')
  await host.setActOnThis(true)
  await until(() => requestOn(phone, hostId)?.choices && requestOn(other, hostId)?.choices, 'both controllers see the choices again')
  for (const choice of [-1, 2, 'Green']) await assert.rejects(other.act(hostId, { ...act, choice }), /Select one/)
  await assert.rejects(other.act(hostId, { ...act, task: 'codex:outside' }), /no longer available/)
  await assert.rejects(other.act(hostId, { ...act, request: question.id }), /no longer available/)
  assert.deepEqual(tasks.done, [])
  await other.act(hostId, act)
  await host.act(otherId, { ...act, request: otherQuestion.codexInputId, choice: 0 })
  await until(() => tasksOn(phone, hostId)?.length === 0, 'the answered task to disappear from the phone')
  await assert.rejects(phone.act(hostId, act), /no longer available/)
  assert.deepEqual(tasks.done, [[task.key, request.id, 1]])
  assert.deepEqual(otherTasks.done, [[otherTask.key, otherQuestion.codexInputId, 0]])
  assert.equal(host.state().acted[0].name, 'Other PC')
  assert.equal(other.state().acted[0].name, 'Pilot PC')

  const fresh = { ...question, codexInputId: 'fresh-question' }
  task.pending = [fresh, command]
  host.tasksChanged()
  await until(() => requestOn(phone, hostId)?.id === fresh.codexInputId && requestOn(other, hostId)?.id === fresh.codexInputId, 'the next question on both devices')
  const concurrent = await Promise.allSettled([
    phone.act(hostId, { ...act, request: fresh.codexInputId }),
    other.act(hostId, { ...act, request: fresh.codexInputId, choice: 0 })
  ])
  assert.equal(concurrent.filter(answer => answer.status === 'fulfilled').length, 1)
  assert.match(concurrent.find(answer => answer.status === 'rejected').reason.message, /no longer available/)
  assert.equal(tasks.done.filter(([, requestId]) => requestId === fresh.codexInputId).length, 1)

  const phoneQuestion = { ...question, codexInputId: 'phone-answer' }
  task.pending = [phoneQuestion]
  host.tasksChanged()
  await until(() => requestOn(phone, hostId)?.id === phoneQuestion.codexInputId, 'the phone has a fresh question')
  await phone.act(hostId, { ...act, request: phoneQuestion.codexInputId })
  assert.equal(host.state().acted[0].name, 'Pilot phone')
  assert.deepEqual(tasks.done.at(-1), [task.key, phoneQuestion.codexInputId, 1])
})

test('phone reports are limited to managed sessions in the opted-in folder', async () => {
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  const outside = { ...task, key: 'codex:outside', folder: path.join(task.folder, 'other') }
  const observed = { ...task, key: 'codex:observed', mine: false }
  const hermes = { ...task, key: 'hermes:inside', agent: 'Hermes', runner: 'hermes', state: 'idle', pending: [] }
  tasks.tasks.push(outside, observed, hermes)
  const details = []
  const meter = []
  const messages = []
  const queued = []
  const revision = 'q'.repeat(43)
  let queueCanSend = false
  tasks.phoneMessage = async (key, text, quote) => {
    messages.push([key, text, quote])
    queued.push(text)
    return 'queued'
  }
  tasks.phoneQueue = async (key, version, action, index) => {
    assert.equal(key, task.key)
    if (version !== revision) throw new Error('The queue changed.')
    assert.equal(action, 'remove')
    queued.splice(index, 1)
  }
  const at = Date.now()
  const log = [
    { id: 1, at, kind: 'you', text: 'Check the release' },
    { id: 2, at, kind: 'command', text: 'private command output' },
    { id: 3, at, kind: 'agent', text: 'A session token could expire. DB_PASSWORD="sample words" REGION=eu' },
  ]
  const hermesPrompt = { id: 1, at, kind: 'you', text: 'Check the Linux build' }
  const hermesReply = { id: 102, at, kind: 'agent', text: 'The Linux build passed.' }
  let hermesHistory = [{ ...hermesPrompt, id: 101 }, hermesReply]
  tasks.phone = {
    detail: async key => {
      details.push(key)
      if (key === hermes.key) return { task: hermes, log: [hermesPrompt] }
      return { task, log }
    },
    history: async key => key === hermes.key ? { entries: hermesHistory } : null,
    model: async () => ({ model: 'gpt-6.2-sol', effort: 'high', fast: true }),
    usage: async (runner, id) => {
      meter.push([runner, id])
      if (runner === 'hermes') return { kind: 'providers', period: 'all', sources: [
        { provider: 'OpenAI', billing: 'subscription', tokens: 456 },
        { provider: 'Kimi', billing: 'api', tokens: 789, cost: { currency: 'USD', amount: 0.04 } }
      ] }
      return { kind: 'tokens', period: id ? 'session' : '7d', total: id ? 123 : 567 }
    },
    limits: () => [{ label: 'weekly', usedPercent: 32, resetsAt: Date.now() + 100_000 }],
    queue: () => queued.length ? { revision, messages: [...queued], canSend: queueCanSend } : undefined
  }
  const store = memoryStore()
  const hostOptions = {
    account: signedIn('token-reports'), tasks, phonePilot: true,
    phoneActivity: true, phoneMessages: true, accountUsage: true, pilotFolder: task.folder, store
  }
  const host = await device('Reports computer', 'computer', hostOptions)
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the reports host')
  await host.setActOnThis(false)
  const phone = await device('Reports phone', 'phone')
  const laptop = await device('Reports laptop', 'computer')
  await add(host, phone, true)
  await add(host, laptop)
  const hostId = host.state().me.device
  const report = await until(() => phone.remoteTasks().find(peer => peer.phoneReports && peer.device === hostId), 'the phone’s report capability')
  assert.equal(report.canAct, false)
  assert.equal(report.phoneChatChanges, true)
  assert.deepEqual(report.tasks.map(item => [item.key, item.line, item.pending]), [[task.key, '', []], [hermes.key, '', []]])
  const changedAt = task.updatedAt + 1
  task.updatedAt = changedAt
  host.tasksChanged()
  const streaming = setInterval(() => host.tasksChanged(), 80)
  try {
    await until(() => phone.remoteTasks().find(peer => peer.device === hostId)?.tasks
      .some(item => item.key === task.key && item.updatedAt === changedAt), 'session updates during continuous output', 3500)
  } finally { clearInterval(streaming) }
  assert.equal(laptop.remoteTasks().find(peer => peer.device === hostId)?.phoneReports, undefined)
  await assert.rejects(laptop.readSession(hostId, task.key), /not sharing/)
  const replies = new Map()
  phone.link.on('box', box => {
    if (box.from !== hostId) return
    const note = unlock(phone.keyFor(phone.book.get(hostId)), box)
    if (note.kind === 'phone-report') replies.set(note.n, note.report)
  })
  const send = (sender, n, query) => sender.send(hostId, { kind: 'phone-read', n, at: Date.now(), query })
  const read = async (n, query) => {
    await send(phone, n, query)
    await until(() => replies.has(n), `the report ${n}`)
    return replies.get(n)
  }
  assert.equal(await read('outside', { kind: 'session', task: outside.key }), undefined)
  assert.equal(await read('observed', { kind: 'session', task: observed.key }), undefined)
  await send(laptop, 'computer', { kind: 'session', task: task.key })
  const result = await read('activity', { kind: 'session', task: task.key })
  assert.equal(result.model, 'GPT 6.2 Sol · high · Fast')
  assert.deepEqual(result.activity, [
    { kind: 'you', text: 'Check the release' },
    { kind: 'work', text: '1 step: ran 1 command' },
    { kind: 'agent', text: 'A session token could expire. DB_PASSWORD=•••• REGION=eu' },
  ])
  assert.deepEqual(result.usage.readings, ['123 tokens'])
  const measured = await read('usage', { kind: 'usage' })
  assert.deepEqual(measured.agents.map(agent => agent.runner), ['codex', 'hermes'])
  assert.deepEqual(measured.agents[0].usage.readings, ['567 tokens · Last 7 days'])
  assert.equal(measured.agents[0].usage.limits[0].usedPercent, 32)
  assert.match(measured.agents[1].usage.readings[0], /^OpenAI subscription · 456 tokens$/)
  assert.match(measured.agents[1].usage.readings[1], /^Kimi API · /)
  assert.deepEqual(details, [task.key])
  assert.deepEqual(meter, [['codex', task.id], ['codex', undefined], ['hermes', undefined]])
  const message = '## Results\n\n' + 'Each check passed. '.repeat(90).trimEnd()
  log.push({ id: 4, at, kind: 'agent', text: message })
  const chat = await read('chat', { kind: 'session', task: task.key, view: 'chat' })
  assert.equal(chat.activity[0].delivery, 'delivered')
  assert.deepEqual(chat.activity.at(-1), { kind: 'agent', text: message, id: 4, at })
  assert.equal(chat.activity[1].text, '1 step: ran 1 command')
  const recentQuery = { kind: 'session', task: task.key, view: 'chat', since: null }
  const recent = await read('phone-recent', { ...recentQuery, cursorToken: true })
  assert.deepEqual(recent.activity, chat.activity)
  assert.match(recent.history.token, /^[\w-]{43}$/)
  assert.equal(recent.history.earlier, undefined)
  const extra = { id: 5, at, kind: 'agent', text: 'Ready for review' }
  log.push(extra)
  const updated = await read('phone-delta', { ...recentQuery, cursorToken: recent.history.token })
  assert.equal(updated.history.delta, true)
  assert.deepEqual(updated.activity, [extra])
  assert.deepEqual(updated.history.cursor.slice(0, recent.activity.length), [0, 1, 2, 3])
  host.chatCursors.clear()
  const resumed = await read('phone-cursor-match', { ...recentQuery, cursorToken: updated.history.token })
  assert.deepEqual(resumed.activity, [])
  assert.equal(resumed.history.delta, true)
  assert.deepEqual(resumed.history.cursor, [0, 1, 2, 3, 4])
  assert.equal(resumed.history.token, updated.history.token)

  log.pop()
  host.chatCursors.clear()
  const recovered = await read('phone-cursor-miss', { ...recentQuery, cursorToken: updated.history.token })
  assert.deepEqual(recovered.activity, chat.activity)
  assert.equal(recovered.history.delta, undefined)
  const earlier = await read('older-phone', { kind: 'session', task: task.key })
  assert.equal(earlier.activity.at(-1).text.length, 800)
  assert.equal(earlier.activity.at(-1).id, undefined)

  const originalLength = log.length
  const usageReadsBeforePaging = meter.length
  log.push(...Array.from({ length: 48 }, (_, index) => ({ id: index + 10, at, kind: 'agent', text: `Message ${index + 1}` })))
  try {
    const latestPage = await read('latest-page', { ...recentQuery, cursorToken: true })
    assert.equal(latestPage.activity.length, 24)
    assert.equal(latestPage.activity[0].text, 'Message 25')
    const older = { session: latestPage.history.session, recorded: latestPage.history.recorded, before: latestPage.history.earlier }
    assert.match(older.before, /^[\w-]{43}$/)
    const olderQuery = { kind: 'session', view: 'chat', task: task.key, older }
    const olderPage = await read('earlier-page', olderQuery)
    assert.deepEqual(olderPage.activity.map(row => row.text), Array.from({ length: 24 }, (_, index) => `Message ${index + 1}`))
    assert.equal(olderPage.history.before, older.before)
    assert.match(olderPage.history.earlier, /^[\w-]{43}$/)
    assert.equal(olderPage.history.cursor, undefined)
    assert.equal(olderPage.queue, undefined)
    const oldest = await read('oldest-page', { ...olderQuery, older: { ...older, before: olderPage.history.earlier } })
    assert.equal(oldest.activity[0].text, 'Check the release')
    assert.equal(oldest.history.earlier, undefined)
    assert.equal(await read('outside-history', { ...olderQuery, task: outside.key }), undefined)
    assert.equal(await read('wrong-history', { ...olderQuery, older: { ...older, session: 'z'.repeat(43) } }), undefined)
    assert.equal(meter.length, usageReadsBeforePaging + 1, 'older pages do not fetch usage again')
  } finally { log.length = originalLength }

  const hermesChat = await read('hermes-chat', { kind: 'session', task: hermes.key, view: 'chat' })
  assert.deepEqual(hermesChat.activity, [
    { ...hermesPrompt, id: 101, delivery: 'delivered' },
    hermesReply,
  ])
  hermesHistory = []
  const startingHermes = await read('hermes-starting', { kind: 'session', task: hermes.key, view: 'chat' })
  assert.deepEqual(startingHermes.activity, [{ ...hermesPrompt, delivery: 'delivered' }])

  const messageAct = { what: 'send-message', task: task.key, id: 'a'.repeat(24), text: 'Review the checks', quote: 'Check complete.' }
  await assert.rejects(phone.act(hostId, messageAct), /doesn’t take answers/)
  await host.setActOnThis(true)
  await until(() => phone.remoteTasks().find(peer => peer.device === hostId)?.tasks.some(row => row.key === task.key && row.canSend && row.canStop), 'the writable conversation')
  await assert.rejects(laptop.act(hostId, messageAct))
  await assert.rejects(phone.act(hostId, { ...messageAct, task: outside.key }), /Continue this conversation/)
  await assert.rejects(phone.act(hostId, { ...messageAct, task: observed.key }), /Continue this conversation/)
  assert.equal(await phone.act(hostId, messageAct), 'queued')
  assert.equal(await phone.act(hostId, messageAct), 'queued')
  assert.deepEqual(messages, [[task.key, 'Review the checks', 'Check complete.']])
  await assert.rejects(phone.act(hostId, { ...messageAct, text: 'Different text' }), /already sent/)
  host.chatCursors.clear()
  const withQueue = await read('queue', { ...recentQuery, cursorToken: recent.history.token })
  assert.deepEqual(withQueue.activity, [])
  assert.deepEqual(withQueue.queue, { revision, messages: ['Review the checks'], canSend: false })
  const queueToken = createHash('sha256').update(JSON.stringify([revision, withQueue.queue.messages, false, null])).digest('base64url')
  const refreshQueue = { ...recentQuery, cursorToken: recent.history.token, queueToken }
  assert.equal((await read('queue-unchanged', refreshQueue)).queue, 'unchanged')
  queueCanSend = true
  assert.deepEqual((await read('queue-ready', refreshQueue)).queue, { ...withQueue.queue, canSend: true })
  queueCanSend = false

  const readingQueue = Promise.withResolvers(), releaseQueue = Promise.withResolvers()
  const detail = tasks.phone.detail
  const phoneId = phone.state().me.device
  tasks.phone.detail = async key => {
    readingQueue.resolve()
    await releaseQueue.promise
    return detail(key)
  }
  const queuedWhileAllowed = read('queue-revoked', refreshQueue)
  try {
    await readingQueue.promise
    await host.setControlAccess(phoneId, false)
  } finally {
    tasks.phone.detail = detail
    releaseQueue.resolve()
  }
  assert.equal((await queuedWhileAllowed).queue, undefined)
  await until(() => phone.remoteTasks().some(peer => peer.device === hostId && peer.canAct === false), 'revoked phone control')
  await host.setControlAccess(phoneId, true)
  await until(() => phone.remoteTasks().some(peer => peer.device === hostId && peer.canAct), 'restored phone control')
  log.push({ id: 5, at, kind: 'you', text: 'In transit', delivery: 'sent' })
  const forwarding = await read('forwarding', { kind: 'session', task: task.key, view: 'chat' })
  assert.equal(forwarding.activity.at(-1).delivery, 'sent')
  await assert.rejects(phone.act(hostId, { what: 'manage-queue', task: task.key, revision: 'b'.repeat(43), action: 'remove', index: 0 }), /queue changed/)
  await phone.act(hostId, { what: 'manage-queue', task: task.key, revision, action: 'remove', index: 0 })
  await phone.act(hostId, { what: 'stop', task: task.key })
  assert.deepEqual(queued, [])
  assert.deepEqual(tasks.done.at(-1), ['stop', task.key])

  // An acknowledgment can get lost after dispatch. A restarted host keeps both a confirmed
  // receipt and an interrupted reservation, independently of the encrypted envelope's nonce.
  const uncertain = { ...messageAct, id: 'c'.repeat(24), text: 'Second review', createdAt: Date.now() }
  const save = store.write
  store.write = async (name, value) => {
    if (name === 'reach-phone-receipts' && value.some(([key, receipt]) => key.endsWith(uncertain.id) && receipt.delivery))
      throw new Error('disk unavailable')
    return save(name, value)
  }
  await assert.rejects(phone.act(hostId, uncertain), /verify the message receipt/)
  store.write = save
  assert.equal(messages.length, 2)
  const originalSend = tasks.phoneMessage
  tasks.phoneMessage = async () => { throw new PhoneMessageNotDispatched('The message queue is full.') }
  const retryable = { ...messageAct, id: 'e'.repeat(24), createdAt: Date.now() }
  await assert.rejects(phone.act(hostId, retryable), /queue is full/)
  tasks.phoneMessage = originalSend
  assert.equal(await phone.act(hostId, retryable), 'queued')
  assert.equal(messages.length, 3)
  assert.ok(!JSON.stringify(store.files.get('reach-phone-receipts')).includes('Second review'))
  host.stop()
  await until(() => !phone.state().devices.find(item => item.device === hostId)?.online, 'the host to disconnect')
  const restarted = await device('Reports computer', 'computer', hostOptions)
  assert.equal(restarted.state().me.device, hostId)
  await until(() => phone.remoteTasks().some(peer => peer.device === hostId && peer.online && peer.canAct), 'the restarted host')
  assert.equal(await phone.act(hostId, messageAct), 'queued')
  await assert.rejects(phone.act(hostId, uncertain), /Delivery could not be confirmed/)
  await assert.rejects(phone.act(hostId, { ...messageAct, id: 'd'.repeat(24), createdAt: Date.now() - 2 * 86_400_000 }), /too old to retry/)
  assert.equal(messages.length, 3)
})

test('opening another remote Chat can finish while the previous conversation is still loading', async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-chat-reads', 'chat-reads']]) })
  t.after(() => relay.close())
  const tasks = new Tasks()
  const earlier = { ...tasks.tasks[0], folder: path.resolve(tasks.tasks[0].folder) }
  const opened = { ...earlier, key: 'codex:opened', id: 'opened' }
  tasks.tasks = [earlier, opened]
  tasks.phone = {
    history: async () => null,
    model: async () => null,
    usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
    limits: () => []
  }
  const host = await device('Chat host', 'computer', {
    courier: relay.url, account: signedIn('token-chat-reads'), tasks, pilotFolder: earlier.folder,
    desktopActivity: true, phonePilot: true, phoneActivity: true
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the Chat host')
  const hostId = host.state().me.device

  for (const role of ['computer', 'phone']) {
    await t.test(role, async t => {
      const reader = await device('Chat reader', role, { courier: relay.url })
      await add(host, reader)
      await until(() => reader.remoteTasks().some(peer => peer.device === hostId &&
        (role === 'phone' ? peer.phoneReports : peer.desktopReports)), 'the shared conversations')

      const release = Promise.withResolvers()
      t.after(() => release.resolve())
      const details = []
      tasks.phone.detail = async key => {
        details.push(key)
        if (key === earlier.key) await release.promise
        return { task: tasks.tasks.find(task => task.key === key), log: [] }
      }
      const replies = new Map()
      const receive = box => {
        if (box.from !== hostId) return
        const note = unlock(reader.keyFor(reader.book.get(hostId)), box)
        if (note.kind === 'phone-report') replies.set(note.n, note.report)
      }
      reader.link.on('box', receive)
      t.after(() => reader.link.off('box', receive))
      const ask = (n, task, options) => reader.send(hostId, { kind: 'phone-read', n, at: Date.now(), query: { kind: 'session', task, view: 'chat', ...options } })

      await ask('earlier', earlier.key)
      await until(() => details.length, 'the first conversation to start loading')
      await ask('earlier-again', earlier.key)
      await ask('opened', opened.key)
      const current = await until(() => replies.get('opened'), 'the newly opened conversation while the earlier read is held', 2000)
      assert.equal(current.task, opened.key)
      assert.deepEqual(details, [earlier.key, opened.key])
      assert.equal(replies.has('earlier'), false)
      release.resolve()
      await until(() => replies.get('earlier-again'), 'the queued read for the earlier conversation')
      assert.deepEqual([...replies.keys()], ['opened', 'earlier', 'earlier-again'])

      const history = tasks.phone.history
      const releaseHistory = Promise.withResolvers()
      const sessionsRead = []
      const newSession = `${role}-after-clear`
      tasks.phone.history = async (_key, _all, session) => {
        sessionsRead.push(session)
        if (sessionsRead.length === 1) await releaseHistory.promise
        if (session !== earlier.sessionId) throw new ReportSessionChanged()
        return { entries: [{ kind: 'agent', id: 1, at: Date.now(), text: 'From the new conversation' }] }
      }
      try {
        await ask('after-clear', earlier.key, { since: null })
        await until(() => sessionsRead.length, 'the saved conversation read to start')
        earlier.sessionId = newSession
        releaseHistory.resolve()
        const afterClear = await until(() => replies.get('after-clear'), 'the report for the current session', 2000)
        assert.deepEqual(sessionsRead, [earlier.id, newSession])
        assert.equal(afterClear.history.session, createHash('sha256').update(newSession).digest('base64url'))
        assert.equal(afterClear.activity[0].text, 'From the new conversation')
      } finally {
        releaseHistory.resolve()
        tasks.phone.history = history
        delete earlier.sessionId
      }
    })
  }
})

test('a phone reads the same saved Chat as a desktop, including long replies and earlier messages', async t => {
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  const long = 'Details from the saved conversation. '.repeat(200) + '\n\nNext steps are ready.'
  const prose = 'File the token deletion as its own ticket. The npmDependencyConfiguration value stays the same.'
  const at = Date.now()
  const saved = Array.from({ length: 26 }, (_, index) => ({ id: index + 1, kind: 'agent', at, text: 'Saved message ' + (index + 1) }))
  saved[0].text = long + ' From earlier.'
  saved[24].text = prose
  saved[25].text = long
  const start = Promise.withResolvers()
  const release = Promise.withResolvers()
  tasks.phone = {
    detail: async () => ({ task, log: [{ id: 1, kind: 'agent', at, text: 'Short live copy' }] }),
    history: async () => { start.resolve(); await release.promise; return { entries: saved } },
    usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
    model: async () => null,
    limits: () => [],
  }
  const host = await device('Chat history host', 'computer', {
    account: signedIn('token-reports'), tasks, pilotFolder: task.folder,
    phonePilot: true, phoneActivity: true, desktopActivity: true
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the Chat history host')
  const phone = new PhoneReach({ courier: courier.url, store: memoryStore(), name: () => 'Android reader', kind: 'phone' })
  started.push(phone)
  await phone.start()
  await add(host, phone)
  const desktop = await device('Desktop reader')
  await add(host, desktop)
  const hostId = host.state().me.device
  await until(() => phone.remoteTasks().find(peer => peer.device === hostId)?.phoneReports &&
    desktop.remoteTasks().find(peer => peer.device === hostId)?.desktopReports, 'reports for both readers')

  const query = { kind: 'session', task: task.key, view: 'chat' }
  try {
    const reading = phone.readPhoneReport(hostId, query)
    await Promise.race([start.promise, reading.then(() => assert.fail('The phone skipped the saved conversation.'))])
    const preview = await reading
    assert.equal(preview.livePreview, true)
    assert.equal(preview.activity[0].text, 'Short live copy')
    release.resolve()
    const [mobile, computer] = await Promise.all([phone.readPhoneReport(hostId, query), desktop.readSession(hostId, task.key)])
    assert.equal(mobile.history.recorded, true)
    assert.deepEqual(mobile.activity, computer.activity)
    assert.equal(mobile.activity.find(entry => entry.id === saved[24].id)?.text, prose)
    assert.equal(mobile.activity.at(-1).text, long)
    const { session, recorded, earlier: before } = mobile.history
    const earlier = await phone.readPhoneReport(hostId, { ...query, older: { session, recorded, before } })
    assert.equal(earlier.activity[0].text, long + ' From earlier.')
  } finally { release.resolve() }
})

test('desktop terminal history and agent usage are explicit read-only grants for phones', async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-share-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const tasks = new Tasks()
  const task = { ...tasks.tasks[1], folder, pending: [] }
  const child = path.join(folder, 'part')
  await mkdir(child)
  const nested = { ...task, key: 'claude:nested', folder: child }
  tasks.tasks = [task, nested, { ...task, key: 'claude:outside', folder: path.dirname(folder) }]
  const metering = Promise.withResolvers()
  const release = Promise.withResolvers()
  let hold = false
  tasks.status = async () => [{ runner: 'codex', name: 'Codex', installed: true }]
  tasks.phone = {
    detail: async () => ({ task, log: [] }),
    history: async () => ({ entries: [{ id: 1, at: Date.now(), kind: 'agent', text: 'Saved terminal reply' }] }),
    model: async () => null,
    usage: async (_runner, id) => {
      if (!id && hold) { metering.resolve(); await release.promise }
      return { kind: 'tokens', period: id ? 'session' : '7d', total: id ? 12 : 34 }
    },
    limits: () => [{ label: 'Weekly', usedPercent: 17 }],
  }
  const host = await device('Desktop sharing host', 'computer', {
    account: signedIn('token-beta'), tasks, hostedBeta: true, phonePilot: true, phoneActivity: true, desktopActivity: true
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the desktop host')
  await host.shareRecentSessions(folder)
  assert.equal(host.state().shareSubfolders, true)
  assert.equal(host.state().shareTerminalHistory, true)
  await host.setSharedFolder(folder, { includeTerminalHistory: false })
  const phone = new PhoneReach({ courier: courier.url, store: memoryStore(), name: () => 'View-only Android reader', kind: 'phone' })
  started.push(phone)
  await phone.start()
  await add(host, phone)
  const hostId = host.state().me.device
  const phoneId = phone.state().me.device
  const snapshot = () => phone.remoteTasks().find(peer => peer.device === hostId)
  await until(() => snapshot()?.phoneReports, 'the scoped report')
  assert.deepEqual(snapshot().tasks, [])
  assert.equal(snapshot().agentUsage, false)
  assert.deepEqual(await phone.readPhoneReport(hostId, { kind: 'usage' }), { kind: 'usage', agents: [] })
  await host.setUsageAccess(phoneId, true)
  await until(() => snapshot()?.agentUsage === true, 'the phone usage grant')
  const report = await phone.readPhoneReport(hostId, { kind: 'usage' })
  assert.deepEqual(report.agents.map(agent => agent.runner), ['codex'], 'usage includes the installed agent without shared sessions')
  assert.equal(report.agents[0].usage.limits[0].usedPercent, 17)
  assert.equal(snapshot().canAct, false)

  hold = true
  try {
    const denied = assert.rejects(phone.readPhoneReport(hostId, { kind: 'usage' }), /report/i)
    await metering.promise
    await host.setUsageAccess(phoneId, false)
    release.resolve()
    await denied
    await until(() => snapshot()?.agentUsage === false, 'the withdrawn usage grant')
  } finally { release.resolve() }

  await assert.rejects(host.shareRecentSessions(path.dirname(folder), true), /shared folder changed/)
  assert.equal(host.state().sharedFolder, folder)
  assert.deepEqual(snapshot().tasks, [])
  await host.shareRecentSessions(folder, true)
  const observed = await until(() => snapshot()?.tasks[0], 'the observed session')
  assert.deepEqual(snapshot().tasks.map(item => item.key), [task.key, nested.key])
  assert.equal(observed.canRead, true)
  assert.equal(observed.canSend, undefined)
  const chat = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' })
  assert.equal(chat.activity[0].text, 'Saved terminal reply')
  assert.deepEqual(chat.usage.readings, ['12 tokens'])
  assert.deepEqual(chat.usage.limits, [])
  await host.setSharedFolder(folder, { includeTerminalHistory: false })
  await until(() => !snapshot()?.tasks.length, 'the withdrawn terminal conversation')
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' }), /unavailable/)
})

test('a paired desktop reads a shared conversation from its host with remote actions off', async t => {
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  const outside = { ...task, key: 'codex:outside', folder: path.join(task.folder, 'other') }
  const observed = { ...task, key: 'codex:observed', mine: false }
  tasks.tasks.push(outside, observed)
  const at = Date.now()
  const log = [
    { id: 1, at, kind: 'you', text: 'Check the new layout', delivery: 'delivered' },
    { id: 2, at, kind: 'command', text: 'Private command output' },
    { id: 3, at, kind: 'agent', text: 'All five specs pass (129 tests). A session token could expire. password=demo-secret-123' }
  ]
  const details = []
  tasks.phone = {
    detail: async key => { details.push(key); return { task, log } },
    history: async () => null,
    model: async () => ({ model: 'gpt-6.2-sol', effort: 'high', fast: true }),
    usage: async () => ({ kind: 'tokens', period: 'session', total: 305, trackedApi: { kind: 'cost', scope: 'agent-sessions', amounts: [{ currency: 'USD', amount: 9 }] } }),
    limits: () => [{ label: 'weekly', usedPercent: 92 }]
  }
  const host = await device('Desktop reports host', 'computer', {
    account: signedIn('token-desktop-reports'), tasks, desktopActivity: true, pilotFolder: task.folder
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the desktop report host')
  await host.setActOnThis(false)
  const other = await device('Desktop report reader', 'computer', { timing: () => {} })
  const phone = await device('Phone without reports', 'phone')
  await add(host, other)
  await add(host, phone)
  const hostId = host.state().me.device
  const shared = await until(() => other.remoteTasks().find(peer => peer.device === hostId && peer.desktopReports), 'the shared desktop session')
  assert.equal(shared.canAct, false)
  assert.equal(shared.phoneReports, undefined)
  await assert.rejects(phone.readSession(hostId, task.key), /not sharing/)
  await assert.rejects(other.readSession(hostId, observed.key), /not sharing/)
  await assert.rejects(other.readSession(hostId, outside.key), /not sharing/)
  const report = await other.readSession(hostId, task.key)
  assert.deepEqual(report.activity, [
    { kind: 'you', text: 'Check the new layout', id: 1, at, delivery: 'delivered' },
    { kind: 'work', text: '1 step: ran 1 command', id: 2, at },
    { kind: 'agent', text: 'All five specs pass (129 tests). A session token could expire. password=••••', id: 3, at }
  ])
  assert.equal(report.model, 'GPT 6.2 Sol · high · Fast')
  assert.deepEqual(details, [task.key])

  const recent = await other.readSession(hostId, task.key, undefined, undefined, null)
  assert.deepEqual(recent.activity, report.activity)
  const { session, recorded, cursor, token } = recent.history
  assert.equal(cursor?.length, 3, 'the first recent page provides its refresh cursor')
  assert.match(token, /^[\w-]{43}$/, 'the host offers a token for the page it shared')
  const since = { session, recorded, entries: cursor }
  let reportOnWire
  let queryOnWire
  const capture = box => {
    if (box.from !== hostId) return
    const note = unlock(other.keyFor(other.book.get(hostId)), box)
    if (note.kind === 'phone-report' && note.report?.task === task.key) reportOnWire = note.report
  }
  other.link.on('box', capture)
  t.after(() => other.link.off('box', capture))
  const readerId = other.state().me.device
  const captureQuery = box => {
    if (box.from !== readerId) return
    const note = unlock(host.keyFor(host.book.get(readerId)), box)
    if (note.kind === 'phone-read' && note.query?.task === task.key) queryOnWire = note.query
  }
  host.link.on('box', captureQuery)
  t.after(() => host.link.off('box', captureQuery))
  const original = log.slice()
  log.splice(1, 2, { ...log[2], text: 'Updated layout check' }, { id: 4, at, kind: 'agent', text: 'Ready for review' })
  const reading = Promise.withResolvers(), reply = Promise.withResolvers()
  const detail = tasks.phone.detail
  tasks.phone.detail = async key => { reading.resolve(); await reply.promise; return detail(key) }
  let receivedAt
  const pending = other.readSession(hostId, task.key, undefined, at => { receivedAt = at }, { ...since, token })
  await reading.promise
  assert.equal(receivedAt, undefined)
  assert.equal(queryOnWire.cursorToken, token)
  assert.equal(queryOnWire.since, null, 'the reader sends a token without the row identifiers')
  tasks.phone.detail = detail
  const releasedAt = performance.timeOrigin + performance.now()
  reply.resolve()
  const changed = await pending
  assert.ok(receivedAt >= releasedAt && receivedAt <= performance.timeOrigin + performance.now())
  assert.equal(changed.history.delta, true)
  assert.deepEqual(changed.activity.map(entry => [entry.id, entry.text]), [[3, 'Updated layout check'], [4, 'Ready for review']])
  assert.equal(changed.history.cursor.length, 3)
  assert.equal(changed.history.cursor[0], cursor[0], 'unchanged rows can be reused')
  assert.ok(!changed.history.cursor.includes(cursor[1]), 'removed rows leave the recent page')
  assert.deepEqual(reportOnWire.history.cursor, [0, ...changed.history.cursor.slice(1)], 'the wire reply uses a position for the cached row')
  const current = { ...since, entries: changed.history.cursor, token: changed.history.token }
  const unchanged = await other.readSession(hostId, task.key, undefined, undefined, current)
  assert.equal(unchanged.history.delta, true)
  assert.deepEqual(unchanged.activity, [])
  assert.deepEqual(reportOnWire.history.cursor, [0, 1, 2], 'an unchanged page sends positions for all cached rows')
  assert.deepEqual(unchanged.history.cursor, changed.history.cursor, 'the reader expands the positions before rendering')
  const wrongIndex = { ...reportOnWire, history: { ...reportOnWire.history, cursor: [0, 1, 3] } }
  const base = { ...since, compact: true, entries: changed.history.cursor }
  assert.equal(decodeSessionReport(wrongIndex, task.key, base), undefined, 'references must point inside the requested page')
  assert.deepEqual(unchanged.usage, report.usage)
  assert.equal(unchanged.model, report.model)
  const usage = tasks.phone.usage
  try {
    const sources = Array.from({ length: 8 }, (_, index) => ({ provider: `Provider ${index}`, tokens: 1000, billing: 'api' }))
    tasks.phone.usage = async () => ({ kind: 'providers', period: 'session', sources })
    const legacyUsage = await other.readSession(hostId, task.key)
    assert.equal(legacyUsage.usage.token, undefined)
    assert.deepEqual(legacyUsage.usage.measured.sources, sources)
    const fullUsage = await other.readSession(hostId, task.key, undefined, undefined, { ...since, entries: [], usageToken: true })
    assert.match(fullUsage.usage.token, /^[\w-]{43}$/)
    const knownUsage = { ...since, entries: fullUsage.history.cursor, token: fullUsage.history.token, usageToken: fullUsage.usage.token }
    const usageRefresh = await other.readSession(hostId, task.key, undefined, undefined, knownUsage)
    assert.equal(queryOnWire.usageToken, knownUsage.usageToken)
    assert.deepEqual(reportOnWire.usage, { readings: [], limits: [], token: knownUsage.usageToken, unchanged: true })
    const repeatedBytes = Buffer.byteLength(JSON.stringify(reportOnWire.usage)) + Buffer.byteLength(JSON.stringify({ usageToken: queryOnWire.usageToken }))
    assert.ok(repeatedBytes < Buffer.byteLength(JSON.stringify(legacyUsage.usage)) / 2)
    assert.deepEqual(fillRecentReport(usageRefresh, fullUsage).usage, fullUsage.usage)
    assert.equal(decodeSessionReport(reportOnWire, task.key, current), undefined, 'an unsolicited usage reference is invalid')

    sources[0].tokens += 1
    const updatedUsage = await other.readSession(hostId, task.key, undefined, undefined, knownUsage)
    assert.equal(updatedUsage.usage.measured.sources[0].tokens, 1001)
    assert.notEqual(updatedUsage.usage.token, knownUsage.usageToken)
  } finally { tasks.phone.usage = usage }
  const retry = await other.readSession(hostId, task.key, undefined, undefined, { ...since, token })
  assert.deepEqual(retry.activity, changed.activity, 'an older acknowledged page can still refresh after a newer reply')

  host.chatCursors.clear()
  const resumed = await other.readSession(hostId, task.key, undefined, undefined, current)
  assert.equal(resumed.history.delta, true)
  assert.deepEqual(resumed.activity, [])
  assert.deepEqual(reportOnWire.history.cursor, [0, 1, 2])
  assert.deepEqual(resumed.history.cursor, current.entries)
  assert.equal(resumed.history.token, current.token)

  host.chatCursors.clear()
  const recovered = await other.readSession(hostId, task.key, undefined, undefined, { ...since, token })
  assert.equal(recovered.history.delta, undefined)
  assert.deepEqual(recovered.activity.map(entry => entry.id), [1, 3, 4], 'a changed page is returned in the same reply')
  assert.equal(recovered.history.token, current.token)

  const replyToReport = host.replyToReport
  host.replyToReport = read => {
    const { cursorToken: _unsupported, ...query } = read.query
    return replyToReport.call(host, { ...read, query })
  }
  try {
    const legacyHost = await other.readSession(hostId, task.key, undefined, undefined, current)
    assert.deepEqual(legacyHost.activity, recovered.activity, 'a host that ignores tokens still returns the recent page')
    assert.equal(legacyHost.history.token, undefined)
  } finally { host.replyToReport = replyToReport }

  const different = await other.readSession(hostId, task.key, undefined, undefined, { ...since, token, session: 'x'.repeat(43) })
  assert.equal(queryOnWire.cursorToken, true, 'the reader offers a full cursor when its token does not match')
  assert.equal(queryOnWire.since.session, 'x'.repeat(43))
  assert.equal(different.history.delta, undefined)
  assert.deepEqual(different.activity.map(entry => entry.id), [1, 3, 4])
  log.splice(0, log.length, ...original)

  const paragraph = 'The draft lists each change and the verification results.\n'
  const nextStep = 'Next: Review the draft before publishing it.'
  const longReply = `Draft for review\n\n${paragraph.repeat(140)}\n${nextStep}`
  log.push({ id: 4, at, kind: 'agent', text: longReply })
  log.push({ id: 5, at, kind: 'agent', text: `Long draft\n\n${paragraph.repeat(450)}\npassword=demo-private-value\n${nextStep}` })
  const longReport = await other.readSession(hostId, task.key)
  assert.ok(longReport.activity.find(entry => entry.id === 4)?.text === longReply, 'the desktop gets the full draft and its next step')
  const clipped = longReport.activity.at(-1).text
  assert.ok(clipped.length <= 18_000 && clipped.startsWith('Long draft') && clipped.endsWith(nextStep))
  assert.ok(clipped.includes('\n\n…\n\n') && !clipped.includes('demo-private-value'))

  let nonce = 'legacy-desktop-chat'
  let legacyReport
  const oldReader = box => {
    if (box.from !== hostId) return
    const note = unlock(other.keyFor(other.book.get(hostId)), box)
    if (note.kind === 'phone-report' && note.n === nonce) legacyReport = note.report
  }
  other.link.on('box', oldReader)
  try {
    await until(() => !host.reporting.has(`${other.state().me.device}:session`), 'the host to finish the previous reply')
    await other.send(hostId, { kind: 'phone-read', n: nonce, at: Date.now(), query: { kind: 'session', task: task.key, view: 'chat' } })
    const legacy = await until(() => legacyReport, 'the reply to a desktop without long replies')
    assert.equal(legacy.history.cursor, undefined)
    assert.ok(legacy.activity.every(entry => entry.text.length <= 6_000))
    assert.ok(legacy.activity.at(-1).text.endsWith(nextStep), 'an older desktop still gets the next step')
    nonce = 'legacy-desktop-cursor'
    legacyReport = undefined
    await other.send(hostId, { kind: 'phone-read', n: nonce, at: Date.now(), query: { kind: 'session', task: task.key, view: 'chat', since } })
    const legacyDelta = await until(() => legacyReport, 'the reply to a desktop using string cursors')
    assert.equal(legacyDelta.history.delta, true)
    assert.ok(legacyDelta.history.cursor.every(entry => typeof entry === 'string'))
    assert.equal(legacyDelta.history.token, undefined)
  } finally { other.link.off('box', oldReader) }

  const transcript = Array.from({ length: 75 }, (_, index) => ({
    id: index + 1, at: at + index, kind: index % 2 ? 'agent' : 'you', text: `Message ${index + 1}`
  }))
  transcript[1].text = longReply
  const fullReads = []
  tasks.phone.history = async (_key, all) => {
    fullReads.push(all)
    return { entries: all ? transcript : transcript.slice(-16), more: !all }
  }
  const tail = await other.readSession(hostId, task.key)
  assert.deepEqual(tail.activity.map(entry => entry.id), transcript.slice(-16).map(entry => entry.id))
  assert.deepEqual(fullReads, [false], 'opening a conversation reads only its recent history')
  let page = tail
  let loaded = tail.activity
  while (page.history.earlier) {
    const { session, recorded, earlier: before } = page.history
    page = await other.readSession(hostId, task.key, { session, recorded, before })
    assert.equal(page.history.before, before)
    assert.ok(page.activity.length <= 24)
    loaded = [...page.activity, ...loaded]
  }
  assert.deepEqual(loaded.map(entry => entry.id), transcript.map(entry => entry.id), 'each older message arrives once')
  assert.ok(loaded[1].text === longReply, 'earlier pages include the full reply too')
  assert.equal(fullReads.length, 4)
  task.sessionId = 'different-native-session'
  await assert.rejects(other.readSession(hostId, task.key, { session: tail.history.session, recorded: true, before: tail.history.earlier }), /unavailable/)
  assert.deepEqual(report.usage, {
    readings: ['305 tokens'],
    limits: [],
    measured: { kind: 'tokens', period: 'session', total: 305 }
  }, 'sharing this session alone keeps broader cost and limits private')
  const readsBeforeScopeChange = details.length
  // The host still checks the scope when a session changes between listing and opening it.
  task.folder = outside.folder
  await assert.rejects(other.readSession(hostId, task.key), /conversation is unavailable/)
  assert.equal(details.length, readsBeforeScopeChange)
  await host.remove(other.state().me.device)
  await until(() => other.state().standing === 'removed', 'the reader to be removed')
  await assert.rejects(other.readSession(hostId, task.key), /not sharing/)
})

test('retrying or reconnecting replaces an unpaired Linux host code', async () => {
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless'), hostedBeta: true })
  await managing.connectAccount()
  const host = await device('New Linux server', 'server', { hostedBeta: true })
  await host.showCode()
  const first = host.state().code.code

  await host.showCode()
  const beforeDrop = host.state().code.code
  assert.notEqual(beforeDrop, first)
  await assert.rejects(managing.addByCode(first, 'server'), /No device shows/)

  courier.dropAll()
  await until(() => !host.state().code, 'the disconnected host to stop showing its old code')
  const current = await until(() => host.state().code, 'the reconnected host to show a new code')
  assert.notEqual(current.code, beforeDrop)
  await until(() => managing.state().connection === 'on', 'the managing PC to reconnect')
  await managing.addByCode(current.code, 'server')
  await until(() => managing.state().adding?.stage === 'confirm', 'the new code to open the approval screen')
  assert.equal(host.state().standing, 'alone')
  courier.dropAll()
  await until(() => managing.state().adding?.stage === 'failed', 'the old approval to be dismissed when the connection drops')
  await assert.rejects(managing.confirmAdd(), /There is no device waiting/)
  await until(() => managing.state().connection === 'on', 'the controller to reconnect')
  const replacement = await until(() => host.state().code?.code !== current.code && host.state().code, 'the server to show a new invitation')
  await managing.addByCode(replacement.code, 'server')
  await until(() => managing.state().adding?.stage === 'confirm', 'the replacement approval prompt')
  await managing.confirmAdd()
  await until(() => host.state().standing === 'member', 'the host to join after approval')
})

test('a wrong code adds nothing, and the device shows a new code by itself', async () => {
  const phone = await device('Phone', 'phone')
  await phone.showCode()
  const first = phone.state().code.code
  const wrong = `${first.slice(0, 5)}${first[5] === 'A' ? 'B' : 'A'}${first.slice(6)}`
  await pc.addByCode(wrong)
  await until(() => pc.state().adding?.stage === 'failed', 'the computer to give up')
  assert.equal(pc.state().adding.message, WRONG_CODE)
  await until(() => phone.state().code && phone.state().code.code !== first, 'a new code on the phone')
  assert.equal(phone.state().standing, 'alone')
  assert.equal(courier.records.has(phone.state().me.device), false, 'the courier never heard of it as a device of the account')
  await assert.rejects(pc.addByCode(first), /used once already|No device shows/, 'the old code is spent')
  phone.cancelCode()
  assert.equal(phone.state().code, undefined)
})

test('a computer’s tasks reach the other computer, never the server; Refuse and Stop from there are done and recorded', async () => {
  pc.tasksChanged()
  const remote = await until(() => laptop.remoteTasks().find((item) => item.name === 'Windows PC' && item.tasks.length), 'the PC’s tasks on the laptop')
  const task = remote.tasks.find((item) => item.key === 'codex:t1')
  assert.equal(task.folder, 'infra')
  assert.equal(task.pending[0].command, 'terraform apply -var-file=staging.tfvars')
  assert.equal(remote.role, 'computer')
  await new Promise((resolve) => setTimeout(resolve, 300))
  assert.deepEqual(server.remoteTasks(), [], 'a server only runs agents: it sees no other device’s tasks')

  const pcId = pc.state().me.device
  await laptop.act(pcId, { what: 'refuse', task: 'codex:t1', request: 'r1' })
  assert.deepEqual(pcTasks.done.at(-1), ['answer', 'codex:t1', 'r1', 'refuse'])
  await laptop.act(pcId, { what: 'stop', task: 'codex:t1' })
  assert.deepEqual(pcTasks.done.at(-1), ['stop', 'codex:t1'])
  const acted = pc.state().acted
  assert.equal(acted[0].name, 'MacBook')
  assert.equal(acted[0].what, 'Stopped Apply the staging plan')
  assert.match(acted[1].what, /^Refused terraform apply/)

  await assert.rejects(laptop.act(pcId, { what: 'refuse', task: 'codex:t1', request: 'r1' }), /answered already/)
  await assert.rejects(laptop.act(pcId, { what: 'stop', task: 'claude:s9' }), /Togle doesn’t run that task/)
  await assert.rejects(server.act(pcId, { what: 'stop', task: 'codex:t1' }), /server only runs agents/)
  await pc.setActOnThis(false)
  await assert.rejects(laptop.act(pcId, { what: 'stop', task: 'codex:t1' }), /doesn’t take answers from other devices/)
  await pc.setActOnThis(true)
  assert.equal(pcTasks.done.length, 2, 'nothing else was done')
})

test('a remote action checks the relay while saving its receipt and waits for both results', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-action-checks', 'action-checks']]) })
  t.after(() => relay.close())
  const store = memoryStore()
  const tasks = new Tasks()
  const host = await device('Action host', 'computer', { courier: relay.url, account: signedIn('token-action-checks'), tasks, store })
  await host.connectAccount()
  const controller = await device('Action controller', 'computer', { courier: relay.url })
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
  const connection = relay.online.get(hostId)
  const send = connection.send
  let directory
  connection.send = frame => {
    if (frame.t === 'ok' && frame.devices) { directory = frame; return }
    send(frame)
  }
  try {
    const act = { what: 'stop', task }
    const sender = controller.state().me.device
    const queries = []
    relay.beforeDirectory.set(hostId, frame => { queries.push(frame.device) })
    const first = controller.act(hostId, act)
    void first.catch(() => undefined)
    await writing.promise
    const available = await until(() => directory, 'the relay check to arrive while the receipt write is held', 2000)
    assert.deepEqual(queries, [sender], 'the host asks the relay for this sender only')
    assert.ok(available.devices.length > 1, 'an older relay can still return the complete directory')
    send(available)
    await until(() => !host.link.waiting.has(available.id), 'the host to receive the directory reply')
    assert.deepEqual(tasks.done, [], 'an online sender still needs a durable receipt')
    finishWrite.resolve()
    await first
    assert.equal(dropped, true, 'the first successful receipt was lost')
    const requests = sendFromController.mock.calls.map(call => call.arguments[1]).filter(note => note.kind === 'act' || note.kind === 'act-receipt')
    assert.deepEqual(requests.map(note => note.kind), ['act', 'act-receipt'])
    assert.equal(requests[1].n, requests[0].n)
    assert.deepEqual(tasks.done, [['stop', task]])

    directory = undefined
    const denied = assert.rejects(controller.act(hostId, act), /unavailable/)
    void denied.catch(() => undefined)
    const offline = await until(() => directory, 'the second directory check')
    await until(async () => (await store.read('reach-action-receipts'))?.length === 2, 'the second receipt to be saved')
    assert.deepEqual(tasks.done, [['stop', task]], 'a saved receipt still needs a directory reply')
    send({ ...offline, devices: offline.devices.map(peer => peer.device === sender ? { ...peer, online: false } : peer) })
    await denied
    assert.deepEqual(tasks.done, [['stop', task]])
  } finally {
    finishWrite.resolve()
    connection.send = send
    host.stop()
    controller.stop()
  }
})

test('a disconnect saves an unconfirmed desktop reply and its retry uses the host receipt', { timeout: 15_000 }, async t => {
  const relay = await fakeCourier({ tokens: new Map([['token-action-reconnect', 'action-reconnect']]) })
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-action-reconnect-')))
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
  const owner = await device('Action desktop', 'computer', {
    courier: relay.url, account: signedIn('token-action-reconnect'), hostedBeta: true
  })
  const hostOptions = { courier: relay.url, tasks, store, hostedBeta: true,
    desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true }
  const host = await device('Action server', 'server', hostOptions)
  t.after(async () => { owner.stop(); host.stop(); await relay.close(); await rm(folder, { recursive: true, force: true }) })
  await owner.connectAccount()
  await add(owner, host)
  await host.setSharedFolder(folder, { actOnThis: true, managingControl: owner.state().me.device })
  const hostId = host.state().me.device
  const summary = () => owner.remoteTasks().find(peer => peer.device === hostId)
  await until(() => summary()?.tasks.some(row => row.canSend), 'the shared conversation')

  const attempts = []
  const send = owner.send.bind(owner)
  const relayReply = Promise.withResolvers()
  let holdRelayReply = false, relayReplied = false
  owner.send = (device, note) => {
    if (device === hostId && note.kind === 'act' && note.act.what === 'send-message') attempts.push(note.act)
    const sent = send(device, note)
    if (!holdRelayReply || device !== hostId || note.kind !== 'act' || note.act.what !== 'stop') return sent
    return sent.then(() => { relayReplied = true; return relayReply.promise })
  }
  const connection = relay.online.get(owner.state().me.device)
  const deliver = connection.send
  const held = []
  connection.send = frame => {
    if (frame.t === 'box' && frame.box.from === hostId) {
      const note = unlock(owner.keyFor(owner.book.get(hostId)), frame.box)
      if (note.kind === 'acted' && note.ok) { held.push(note); return }
    }
    deliver(frame)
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
    connection.send = deliver
    host.stop()

    const problem = await until(() => outcome, 'the disconnect to settle Stop before its timeout', 1500)
    assert.match(problem, /lost its connection to Action server before confirming the result/)
    assert.deepEqual(await reply, { value: 'waiting' })
    await until(() => owner.queuedReplies(hostId)[0]?.state === 'waiting', 'the queued reply to wait for reconnect', 1500)
    assert.equal(owner.queuedReplies(hostId)[0].id, message.id)
    assert.equal(owner.asked.size, 0)

    const restarted = await device('Action server', 'server', hostOptions)
    t.after(() => restarted.stop())
    assert.equal(restarted.state().me.device, hostId)
    await until(() => !owner.queuedReplies(hostId).length, 'the saved reply to drain after reconnect', 2000)
    assert.equal(attempts.length, 2)
    assert.deepEqual(attempts[0], message)
    assert.deepEqual(attempts[1], message)
    assert.deepEqual(delivered, [message.text], 'the saved receipt prevents delivering the reply twice')

    await assert.rejects(owner.sendReply(hostId, { ...message, id: 'd'.repeat(24), text: 'Reject this reply' }), /agent refused the reply/)
    assert.deepEqual(owner.queuedReplies(hostId), [], 'a host refusal is shown immediately')

    holdRelayReply = true
    let confirmed = false
    void owner.act(hostId, stop).then(() => { confirmed = true }, () => undefined)
    await until(() => relayReplied && confirmed, 'the host confirmation to settle Stop while the relay reply is held', 1500)
    assert.deepEqual(tasks.done, [['stop', task.key], ['stop', task.key]])
  } finally {
    connection.send = deliver
    owner.send = send
    relayReply.resolve()
  }
})

test('the host honors its remote-actions switch even while a validated request is in flight', async () => {
  const host = pc.state().me.device
  const total = pcTasks.done.length
  courier.beforeDirectory.set(host, () => { void pc.setActOnThis(false) })
  try {
    await assert.rejects(laptop.act(host, { what: 'stop', task: 'codex:t1' }), /unavailable/)
    assert.equal(pcTasks.done.length, total)
  } finally { await pc.setActOnThis(true) }
})

test('a task in the background is refused and stopped from another device like any other, its screen open or not; a terminal Togle only watches is not', async () => {
  pc.tasksChanged()
  const remote = await until(() => laptop.remoteTasks().find((item) => item.name === 'Windows PC' && item.tasks.some((task) => task.key === 'claude:bg1')), 'the task in the background on the laptop')
  assert.equal(remote.tasks.find((item) => item.key === 'claude:bg1').terminal, undefined, 'it is not marked as a terminal that is only watched')
  assert.equal(remote.tasks.find((item) => item.key === 'term-aider:t1').terminal, true)
  const pcId = pc.state().me.device
  await laptop.act(pcId, { what: 'refuse', task: 'claude:bg1', request: 'r2' })
  assert.deepEqual(pcTasks.done.at(-1), ['answer', 'claude:bg1', 'r2', 'refuse'])
  await laptop.act(pcId, { what: 'stop', task: 'claude:bg1' })
  assert.deepEqual(pcTasks.done.at(-1), ['stop', 'claude:bg1'])
  const before = pcTasks.done.length
  await assert.rejects(laptop.act(pcId, { what: 'stop', task: 'term-aider:t1' }), /runs in a terminal. It is answered only at its own computer/)
  assert.equal(pcTasks.done.length, before, 'what Togle only watches is left alone')
})

test('a removed device is let go at once, and the others stop listing it', async () => {
  const laptopId = laptop.state().me.device
  await pc.remove(laptopId)
  await until(() => laptop.state().standing === 'removed', 'the laptop to know it was removed')
  assert.equal(laptop.state().devices.length, 0)
  assert.equal(courier.records.has(laptopId), false)
  await until(() => !server.state().devices.some((item) => item.device === laptopId), 'the server to hear of it')
  assert.deepEqual(pc.state().devices.map((item) => item.name), ['Windows PC', 'build-server'])
  await assert.rejects(server.remove(pc.state().me.device), /computer that is one of your devices/, 'a server removes nobody')
})

test('a device removed while it was off learns it when it connects again', async () => {
  const store = memoryStore()
  const tablet = await device('Tablet', 'computer', { store })
  await add(pc, tablet)
  const tabletId = tablet.state().me.device
  tablet.stop()
  await until(() => !pc.state().devices.find((item) => item.device === tabletId)?.online, 'the tablet to be off')
  await pc.remove(tabletId)
  // Togle starts again on the tablet, with what it kept: it thinks it is one of the devices until the courier says otherwise.
  const again = await device('Tablet', 'computer', { store })
  assert.equal(again.state().standing, 'member')
  await until(() => again.state().standing === 'removed', 'the tablet to learn it was removed')
  assert.equal(again.state().devices.length, 0)
  again.cancelCode()
})

test('the devices find each other again after the courier drops every connection', async () => {
  const seen = { pc: [], server: [] }
  pc.on('changed', () => seen.pc.push(pc.state().link))
  server.on('changed', () => seen.server.push(server.state().link))
  courier.dropAll()
  await until(() => seen.pc.includes('connecting') && seen.server.includes('connecting'), 'both to notice the drop')
  await until(() => pc.state().link === 'member' && server.state().link === 'member', 'both to be back', 10_000)
  await until(() => pc.state().devices.find((item) => item.name === 'build-server')?.online, 'the server to show online again', 10_000)
})

test('a signed-in computer can start an isolated group and a saved key can recover only its old group', async () => {
  const account = signedIn('token-ana')
  const other = await device('Another group', 'computer', { account })
  await other.connectAccount()
  assert.equal(other.state().standing, 'member')
  assert.deepEqual(other.state().devices.map(item => item.name), ['Another group'])
  assert.equal(pc.state().link, 'member')

  const key = await pc.recoveryKeyForCopy()
  assert.match(key, /^togle-recovery:v1:[A-Za-z0-9_-]{22}:[A-Za-z0-9_-]{43}$/)
  assert.ok(!JSON.stringify(pc.state()).includes(key))
  const fresh = await device('Replacement computer', 'computer', { account })
  const wrongKey = key.slice(0, -43) + 'A'.repeat(43)
  await assert.rejects(fresh.connectAccount(wrongKey), /recovery key/)
  assert.equal(pc.state().link, 'member')
  await fresh.connectAccount(key)
  await until(() => pc.state().standing === 'removed' && server.state().standing === 'removed', 'the old group to be disconnected')
  assert.deepEqual(fresh.state().devices.map(item => item.name), ['Replacement computer'])
  assert.equal(other.state().link, 'member', 'recovery leaves other groups alone')
  assert.notEqual(await fresh.recoveryKeyForCopy(), key)
})

test('sign-out hides the group and the same account resumes it after an app restart', async () => {
  let who = { email: 'test@example.com', user: 'pause' }
  const account = { who: () => who, token: async () => who?.user === 'pause' ? 'token-pause' : undefined, signOut: async () => { who = undefined } }
  const store = memoryStore()
  const approved = []
  const approveDeviceChange = async operation => { approved.push(operation) }
  const host = await device('Bound PC', 'computer', { account, store, approveDeviceChange })
  const id = host.state().me.device
  await host.connectAccount()
  await until(() => host.state().canManageDevices, 'first verification')
  await host.signOut()
  assert.equal(host.state().accountPaused, true)
  assert.deepEqual(host.state().devices, [])
  await until(() => !courier.online.has(id), 'sign-out to disconnect the host')
  host.stop()
  const resumed = await device('Bound PC', 'computer', { account, store, approveDeviceChange })
  who = { email: 'elsewhere@example.com', user: 'another' }
  resumed.accountChanged()
  assert.equal(resumed.state().accountPaused, true)
  assert.deepEqual(resumed.remoteTasks(), [])
  who = { email: 'test@example.com', user: 'pause' }
  resumed.accountChanged()
  await until(() => resumed.state().link === 'member', 'the verified account to resume')
  assert.equal(resumed.state().me.device, id)
  assert.deepEqual(approved, ['enable'], 'routine reconnect does not prompt again')
})

test('Togle account sign-in: an email code and an encrypted session that renews before it expires', async () => {
  const calls = []
  let clock = 1_000_000
  let plan = { plan: 'trial', trial_ends: '2026-11-20T09:00:00Z', pro_ends: null }
  const reply = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
  const fetcher = async (url, init) => {
    const path = new URL(url).pathname + new URL(url).search
    calls.push([path, JSON.parse(init.body ?? '{}'), init.headers.authorization])
    if (path === '/auth/v1/otp?redirect_to=https%3A%2F%2Ftogle.app') return reply(200, {})
    if (path === '/auth/v1/verify') return JSON.parse(init.body).token === '123456' ? reply(200, { access_token: 'a1', refresh_token: 'f1', expires_in: 3600, user: { id: 'u1', email: 'ana@example.com' } }) : reply(403, {})
    if (path === '/auth/v1/token?grant_type=refresh_token') return reply(200, { access_token: 'a2', refresh_token: 'f2', expires_in: 3600, user: { id: 'u1', email: 'ana@example.com' } })
    if (path === '/rest/v1/rpc/my_pro_waitlist') return reply(200, false)
    if (path === '/rest/v1/rpc/join_pro_waitlist') return reply(200, true)
    if (path === '/rest/v1/rpc/leave_pro_waitlist') return reply(200, false)
    if (path === '/rest/v1/rpc/my_plan') return reply(200, [plan])
    if (path === '/auth/v1/logout?scope=local') return new Response(null, { status: 204 })
    return reply(404, {})
  }
  const kept = memoryStore()
  const account = new StudioAccount({ url: 'http://studio.test', publicKey: 'public', fetch: fetcher, now: () => clock, store: { read: () => kept.read('s'), write: (value) => kept.write('s', value) } })
  await assert.rejects(account.sendCode('not an address'), /email address/)
  await account.sendCode(' ana@example.com ')
  assert.deepEqual(calls[0].slice(0, 2), ['/auth/v1/otp?redirect_to=https%3A%2F%2Ftogle.app', { email: 'ana@example.com', create_user: true }])
  await assert.rejects(account.verify('ana@example.com', '000000'), /didn’t work/)
  await account.verify('ana@example.com', '123 456')
  assert.equal(account.who().email, 'ana@example.com')
  assert.equal(await account.token(), 'a1')
  assert.equal(await account.waitlist('u1', 'status'), false)
  assert.deepEqual(calls.at(-1), ['/rest/v1/rpc/my_pro_waitlist', {}, 'Bearer a1'])
  const before = calls.length
  await assert.rejects(account.waitlist('other', 'join'), /Sign in/)
  assert.equal(calls.length, before, 'a stale window cannot change a different account')
  assert.equal(await account.waitlist('u1', 'join'), true)
  assert.equal(await account.waitlist('u1', 'leave'), false)
  clock += 3600_000
  assert.equal(await account.token(), 'a2', 'renewed when it runs out')
  assert.equal((await kept.read('s')).refresh, 'f2', 'kept for the next start')
  assert.deepEqual(await account.plan(), { plan: 'trial', trialEnds: Date.parse('2026-11-20T09:00:00Z') })
  plan = { plan: 'pro', public_beta: true }
  assert.deepEqual(await account.plan('u1'), { plan: 'pro' }, 'Studio’s public beta alone grants no device access')
  plan.reach_beta = true
  assert.equal(await account.plan('another-user'), undefined)
  assert.deepEqual(await account.plan('u1'), { plan: 'pro', reachBeta: true })
  await account.signOut()
  assert.deepEqual(calls.at(-1), ['/auth/v1/logout?scope=local', {}, 'Bearer a2'])
  assert.equal(account.who(), undefined)
  assert.equal(await kept.read('s'), null)
  await assert.rejects(account.waitlist('u1', 'join'), /Sign in/)
})

test('a stored Togle session stays bound to its service and a revoked refresh token signs out locally', async () => {
  const kept = memoryStore()
  const url = 'https://accounts.example.test'
  const user = { id: 'u1', email: 'ana@example.com' }
  const token = 'header.' + Buffer.from(JSON.stringify({ iss: url + '/auth/v1' })).toString('base64url') + '.signature'
  const saved = { access: token, refresh: 'old-refresh', expiresAt: 10000000, user: user.id, email: user.email }
  const opts = { url, publicKey: 'public', now: () => 1000000, store: { read: () => kept.read('s'), write: value => kept.write('s', value) } }
  await kept.write('s', saved)
  const previous = new StudioAccount(opts)
  await previous.load()
  assert.equal((await previous.token()), token, 'old sessions without an explicit origin can reopen against their issuer')
  for (const record of [saved, { ...saved, origin: url }]) {
    await kept.write('s', record)
    const another = new StudioAccount({ ...opts, url: 'https://elsewhere.example.test' })
    assert.equal(await another.token(), undefined)
  }
  let changed = 0
  const fetch = async address => {
    assert.equal(new URL(address).pathname, '/auth/v1/token')
    return new Response('{}', { status: 401 })
  }
  const expired = new StudioAccount({ ...opts, now: () => saved.expiresAt, fetch, changed: () => { changed++ } })
  await assert.rejects(expired.waitlist(user.id, 'join'), /Sign in/)
  assert.equal(changed, 1)
  assert.equal(await kept.read('s'), null)
})

test('a fresh directory fixes stale presence and a silent connection reconnects itself', async () => {
  const owner = await device('Presence desktop', 'computer', { account: signedIn('token-presence'), presence: { every: 180, timeout: 180 } })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the presence group')
  const host = await device('Presence VPS', 'server')
  await add(owner, host)
  const self = owner.state().me.device
  const peer = host.state().me.device
  const online = () => owner.remoteTasks().find(item => item.device === peer)?.online
  await until(online, 'the peer to be online')
  const original = courier.online.get(self)
  const wentOffline = new Promise(resolve => {
    const see = () => {
      if (online() !== false) return
      owner.off('changed', see)
      resolve()
    }
    owner.on('changed', see)
  })
  original.send({ t: 'online', device: peer, online: false })
  await wentOffline
  await until(online, 'the roster to restore presence without a new online notice')
  assert.equal(courier.online.get(self), original)

  courier.beforeDirectory.set(self, () => false)
  await until(() => courier.online.get(self) && courier.online.get(self) !== original && online(), 'a stalled socket to reconnect and restore presence')
  assert.equal(host.state().link, 'member', 'the VPS stayed connected while the desktop recovered')
  owner.stop()
})

test('the connection to the courier: a refused device is not tried again', async () => {
  const identity = makeIdentity()
  const link = new CourierLink({ url: courier.url, identity, kind: 'computer', delays: [30] })
  link.start()
  await until(() => link.state === 'guest', 'a guest')
  const twin = new CourierLink({ url: courier.url, identity, kind: 'computer', delays: [30] })
  twin.start()
  await until(() => link.state === 'refused', 'the older connection to be refused')
  assert.equal(link.refusal.code, 'elsewhere')
  await new Promise((resolve) => setTimeout(resolve, 200))
  assert.equal(link.state, 'refused', 'and not tried again')
  await assert.rejects(link.request({ t: 'room-open', session: 'x'.repeat(22) }), /The device connection is unavailable/)
  twin.stop()
})
