// What a host lets a phone do, set from the managing computer, over the Cloudflare test relay.
import assert from 'node:assert/strict'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

test('the managing computer can grant or revoke phone access on an authorized Linux host', async t => {
  const { device, add } = await cloudflareWorld(t)
  const manager = await device('Managing PC', 'computer', { account: signedIn('token-host-phone-access') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the device group')
  const managerId = manager.state().me.device
  const other = await device('Paired laptop')
  await add(manager, other)
  const phone = await device('Paired phone', 'phone')
  await add(manager, phone)
  const phoneId = phone.state().me.device
  const second = await device('View-only phone', 'phone')
  await add(manager, second)
  const secondId = second.state().me.device

  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  tasks.phone = {}
  tasks.terminal = async () => assert.fail('A grant must never start a session')
  tasks.watchTerminal = async () => assert.fail('A grant must never stream data')
  tasks.changePane = async () => assert.fail('A grant must never start a shell')
  task.folderTerminal = true
  task.paneKeys = []
  tasks.phoneMessage = async (key, text) => { tasks.done.push(['reply', key, text]); return 'sent' }
  const store = memoryStore()
  const host = await device('Linux host', 'server', {
    tasks, store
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
  assert.deepEqual(phone.state().manager, { device: managerId, name: 'Managing PC' })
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
  const terminal = (who, allow = true) => who.setPhoneTerminal(hostId, phoneId, allow)
  const allowed = () => onDesktop(manager)?.find(entry => entry.device === phoneId)?.terminal
  await assert.rejects(terminal(manager), /Phone access is unavailable/)
  await host.setTerminalAccess(managerId, true)
  await until(() => allowed() === false, 'the separate terminal setting')
  await assert.rejects(terminal(other), /Phone access is unavailable/)
  await assert.rejects(manager.setPhoneTerminal(hostId, secondId, true), /Allow Chat/)
  await terminal(manager)
  await until(() => allowed() && onPhone()?.tasks[0]?.panes?.token, 'a direct phone grant on the server')
  const old = onPhone().tasks[0].panes.token
  await terminal(manager, false)
  await until(() => !allowed() && !onPhone()?.tasks[0]?.panes, 'separate revocation')
  assert.ok(onPhone()?.tasks[0].canSend)
  await terminal(manager)
  await until(() => allowed() && onPhone()?.tasks[0]?.panes?.token && onPhone().tasks[0].panes.token !== old, 'a fresh grant')
  await manager.setHostPhoneAccess(hostId, phoneId, false)
  await until(() => onPhone()?.phoneAccessViaManager === 'view' && !onPhone()?.tasks[0]?.canSend, 'the phone to return to view only')
  await assert.rejects(phone.act(hostId, { ...reply, id: 'b'.repeat(24) }), /view-only access/)
  assert.equal(local(phoneId).remoteControl, false)
  assert.equal(local(managerId).remoteControl, true)
  assert.match(host.state().acted[0].what, /Made Paired phone view only/)
  assert.equal((await store.read('reach-chat-access')).devices.includes(phoneId), false)
  await host.setControlAccess(phoneId, true)
  assert.equal(local(phoneId).chatReplies, false, 'restoring task controls alone cannot revive a revoked Chat grant')
  await assert.rejects(phone.act(hostId, { ...reply, id: 'c'.repeat(24) }), /Chat replies|send messages|chat access/i)
  assert.deepEqual(host.state().terminalPeers, [managerId])
  assert.equal(allowed(), false)
  assert.equal(tasks.done.length, 1)
})
