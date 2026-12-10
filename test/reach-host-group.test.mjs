// A person's group of devices from the first sign-in on, over the Cloudflare test relay: the first computer starts the group, a
// computer and a server are added by invitation, tasks and actions pass between them, a removed device is let go, and the devices find
// each other again after the relay drops every connection. The tests run one after the other and share the group they build.
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { after, before, test } from 'node:test'
import { setTimeout as wait } from 'node:timers/promises'
import { Tasks, cloudflareWorld, memoryStore, shareFolder, signedIn, until } from './host-harness.mjs'

let world, relay, pc, laptop, server, pcTasks, scratch, shared
const stops = []
// The hosted relay refuses a device that was removed from its group; this one does the same for the devices named here.
const removed = new Set()
// A test may look at, or hold, the relay's answer to a device's question who is online.
const asked = { devices: undefined }

before(async () => {
  world = await cloudflareWorld({ after: stop => stops.push(stop) }, {
    decline: member => removed.has(member.device) ? { error: 'This device was removed.' } : undefined,
    devices: (...args) => asked.devices?.(...args)
  })
  relay = world.relay
  scratch = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-group-')))
  shared = path.join(scratch, 'infra')
  await mkdir(shared)
})
after(async () => {
  for (const stop of stops.reverse()) await stop()
  await rm(scratch, { recursive: true, force: true })
})

test('the first computer to sign in starts the devices; a computer and a server are added by invitation', async () => {
  const { device, add } = world
  pcTasks = new Tasks()
  // The agents here work in the folder the computer shares.
  for (const task of pcTasks.tasks) task.folder = shared
  pc = await device('Windows PC', 'computer', { account: signedIn('token-ana'), tasks: pcTasks, hostedBeta: true })
  assert.deepEqual([pc.state().standing, pc.state().link], ['alone', 'off'], 'nothing connects before the person signs in')
  await pc.connectAccount()
  await until(() => pc.state().standing === 'member', 'the first computer')
  await shareFolder(pc, shared)
  assert.deepEqual(pc.state().devices.map((item) => [item.name, item.me]), [['Windows PC', true]])
  assert.equal(pc.state().connection, 'on')

  laptop = await device('MacBook', 'computer', { tasks: new Tasks(), hostedBeta: true })
  const shown = await add(pc, laptop, true)
  assert.deepEqual([shown.name, shown.role], ['MacBook', 'computer'], 'the add screen says what joins, and as what')
  server = await device('build-server', 'server', { tasks: new Tasks(), hostedBeta: true })
  assert.deepEqual([(await add(pc, server)).role], ['server'])

  await until(() => laptop.state().devices.length === 3 && laptop.state().devices.every((item) => item.online), 'the laptop to know every device')
  assert.deepEqual(pc.state().devices.map((item) => item.name), ['Windows PC', 'build-server', 'MacBook'], 'this computer first, then by name')
  const serverId = server.state().me.device
  await until(() => relay.members.has(serverId), 'the server to connect')
  assert.equal(relay.kinds.get(serverId), 'server')
  assert.equal(pc.book.get(serverId).issuer, pc.state().me.device, 'the first computer signed the server’s pass')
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

test('the host honors its remote-actions switch even while a validated request is in flight', async () => {
  const host = pc.state().me.device
  const total = pcTasks.done.length
  // The relay is asked whether the sender is online while the request is being checked; the switch is turned off meanwhile.
  asked.devices = (_frame, _answer, member) => {
    if (member.device !== host) return
    asked.devices = undefined
    void pc.setActOnThis(false)
  }
  try {
    await assert.rejects(laptop.act(host, { what: 'stop', task: 'codex:t1' }), /unavailable/)
    assert.equal(pcTasks.done.length, total)
  } finally {
    asked.devices = undefined
    await pc.setActOnThis(true)
  }
})

test('a removed device is let go: the others stop listing it and the relay refuses it from then on', async () => {
  const laptopId = laptop.state().me.device
  removed.add(laptopId)
  await pc.remove(laptopId)
  await until(() => !server.state().devices.some((item) => item.device === laptopId), 'the server to hear of it')
  assert.deepEqual(pc.state().devices.map((item) => item.name), ['Windows PC', 'build-server'])
  assert.equal(relay.members.has(laptopId), false)
  // The hosted relay tells the removed device on its open connection and closes it: the device is refused for good and shows why.
  await until(() => laptop.state().problem === 'The managing computer removed this device.' && laptop.state().link === 'refused', 'the laptop to be told it was removed')
  assert.equal(laptop.state().needsInvitation, true)
  await assert.rejects(server.remove(pc.state().me.device), /computer that is one of your devices/, 'a server removes nobody')
})

test('a device removed while it was off is refused when it connects again', async () => {
  const { device, add } = world
  const store = memoryStore()
  const account = signedIn('token-ana')
  const tablet = await device('Tablet', 'computer', { store, hostedBeta: true })
  await add(pc, tablet)
  const tabletId = tablet.state().me.device
  await tablet.stop()
  await until(() => !pc.state().devices.find((item) => item.device === tabletId)?.online, 'the tablet to be off')
  removed.add(tabletId)
  await pc.remove(tabletId)
  // Togle starts again on the tablet, with what it kept: it thinks it is one of the devices until the relay says otherwise.
  const again = await device('Tablet', 'computer', { store, account, hostedBeta: true })
  assert.equal(again.state().standing, 'member')
  await until(() => /new invitation/.test(again.state().problem ?? ''), 'the tablet to be told to ask for a new invitation')
})

test('the devices find each other again after the relay drops every connection', async () => {
  const seen = { pc: [], server: [] }
  pc.on('changed', () => seen.pc.push(pc.state().link))
  server.on('changed', () => seen.server.push(server.state().link))
  relay.dropAll()
  await until(() => seen.pc.includes('connecting') && seen.server.includes('connecting'), 'both to notice the drop')
  await until(() => pc.state().link === 'member' && server.state().link === 'member', 'both to be back', 10_000)
  await until(() => pc.state().devices.find((item) => item.name === 'build-server')?.online, 'the server to show online again', 10_000)
})

test('a signed-in computer can start an isolated group and a saved key can recover only its old group', async () => {
  const { device } = world
  const account = signedIn('token-ana')
  const other = await device('Another group', 'computer', { account, hostedBeta: true })
  await other.connectAccount()
  assert.equal(other.state().standing, 'member')
  assert.deepEqual(other.state().devices.map(item => item.name), ['Another group'])
  assert.equal(pc.state().link, 'member')

  const key = await pc.recoveryKeyForCopy()
  assert.match(key, /^togle-recovery:v1:[A-Za-z0-9_-]{22}:[A-Za-z0-9_-]{43}$/)
  assert.ok(!JSON.stringify(pc.state()).includes(key))
  const fresh = await device('Replacement computer', 'computer', { account, hostedBeta: true })
  const wrongKey = key.slice(0, -43) + 'A'.repeat(43)
  // The relay checks the key against the one it was given when the group was set up; the client reports its refusal in general words.
  await assert.rejects(fresh.connectAccount(wrongKey), /could not recover your devices/)
  assert.equal(pc.state().link, 'member')
  await fresh.connectAccount(key)
  // The replaced group's devices are cut off and refused from then on. A device that is not the old manager is told to ask for a
  // new invitation; the old manager only finds that it cannot connect any more (the hosted relay also tells it which computer replaced it).
  await until(() => /new invitation/.test(server.state().problem ?? '') && pc.state().link !== 'member', 'the old group to be disconnected')
  assert.deepEqual(fresh.state().devices.map(item => item.name), ['Replacement computer'])
  assert.equal(other.state().link, 'member', 'recovery leaves other groups alone')
  assert.notEqual(await fresh.recoveryKeyForCopy(), key)
})

test('sign-out hides the group and the same account resumes it after an app restart', async t => {
  const { relay, device } = await cloudflareWorld(t, { accounts: new Map([['token-pause', 'pause']]) })
  let who = { email: 'test@example.com', user: 'pause' }
  const account = { who: () => who, token: async () => who?.user === 'pause' ? 'token-pause' : undefined, signOut: async () => { who = undefined } }
  const store = memoryStore()
  const approved = []
  const approveDeviceChange = async operation => { approved.push(operation) }
  const host = await device('Bound PC', 'computer', { account, store, approveDeviceChange, hostedBeta: true })
  const id = host.state().me.device
  await host.connectAccount()
  await until(() => host.state().canManageDevices, 'first verification')
  await until(() => relay.members.has(id), 'the host to connect')
  await host.signOut()
  assert.equal(host.state().accountPaused, true)
  assert.deepEqual(host.state().devices, [])
  await until(() => !relay.members.has(id), 'sign-out to disconnect the host')
  await host.stop()
  const resumed = await device('Bound PC', 'computer', { account, store, approveDeviceChange, hostedBeta: true })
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

test('a fresh roster fixes stale presence and a silent connection reconnects itself', async t => {
  const stalled = new Set()
  const { relay, device, add } = await cloudflareWorld(t, { devices: (_frame, _answer, member) => stalled.has(member.device) ? false : undefined })
  const owner = await device('Presence desktop', 'computer', { account: signedIn('token-presence'), hostedBeta: true, presence: { every: 180, timeout: 180 } })
  await owner.connectAccount()
  await until(() => owner.state().standing === 'member', 'the presence group')
  const host = await device('Presence VPS', 'server', { hostedBeta: true })
  await add(owner, host)
  const self = owner.state().me.device
  const peer = host.state().me.device
  const online = () => owner.remoteTasks().find(item => item.device === peer)?.online
  await until(online, 'the peer to be online')
  const original = relay.members.get(self)
  const wentOffline = new Promise(resolve => {
    const see = () => {
      if (online() !== false) return
      owner.off('changed', see)
      resolve()
    }
    owner.on('changed', see)
  })
  original.send(JSON.stringify({ t: 'online', device: peer, online: false }))
  await wentOffline
  await until(online, 'the roster to restore presence without a new online notice')
  assert.equal(relay.members.get(self), original)

  stalled.add(self)
  await until(() => relay.members.get(self) && relay.members.get(self) !== original && online(), 'a stalled socket to reconnect and restore presence')
  assert.equal(host.state().link, 'member', 'the VPS stayed connected while the desktop recovered')
})

test('a device that connects again refuses its earlier connection, which is not tried again', async t => {
  const { device } = await cloudflareWorld(t)
  const store = memoryStore()
  const account = signedIn('token-ana')
  const first = await device('Twin', 'computer', { account, store, hostedBeta: true })
  await first.connectAccount()
  await until(() => first.state().link === 'member', 'the first connection')
  const twin = await device('Twin', 'computer', { account, store, hostedBeta: true })
  await until(() => first.state().link === 'refused', 'the older connection to be refused')
  assert.equal(first.link.refusal.code, 'elsewhere')
  await wait(200)
  assert.equal(first.state().link, 'refused', 'and not tried again')
  await assert.rejects(first.link.request({ t: 'devices' }), /The device connection is unavailable/)
  await twin.stop()
})
