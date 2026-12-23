import assert from 'node:assert/strict'
import { test } from 'node:test'
import { randomBytes } from 'node:crypto'
import { Tasks, cloudflareWorld, signedIn, until } from './host-harness.mjs'
import { workDir } from './helpers.mjs'
import { RunnerHub, TaskBase, GeniWorkspace, geniTypes, GeniHost, GeniClient, GeniLinkClient, GeniLinkHost, isGeniResponse } from './.build/togle.mjs'

const id = () => randomBytes(12).toString('hex')
async function service(t, desktop, workspace) {
  const host = new GeniHost({
    ai: () => ({ identity: 'connection', connection: { name: 'Local', available: true, tools: true, windows: [] } }),
    storage: { read: async () => null, write: async () => {} },
    workspace: workspace ?? { sessions: async () => [], workers: async () => [], releaseExpired() {}, reset() {},
      host: () => desktop.state().me.name, refreshUsage: async () => {} },
    calendar: { load: async () => {}, status: () => [], dispose() {} },
    todo: { list: async () => [] }, currentCall: () => undefined, phones: () => desktop.geniPhones(),
    changed: () => desktop.notifyGeni()
  })
  desktop.on('changed', () => { desktop.notifyGeni(false); host.notice() })
  desktop.registerGeni(host)
  await host.start(false)
  t.after(() => host.dispose())
  const change = async change => {
    const { data: { epoch } } = await host.query({ op: 'snapshot' })
    return host.query({ op: 'change', request: { id: id(), epoch, change } })
  }
  return { host, grant: (peer, allowed) => change({ op: 'allow-phone', id: peer.state().me.device, allowed }) }
}

test('the actual phone and two desktop managers exchange only granted data over encrypted Reach', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = () => Object.assign(new Tasks(), { phone: {}, phoneMessage: async () => 'sent' })
  const a = await device('Primary', 'computer', { account: signedIn('geni-primary-test'), tasks: tasks() })
  await a.connectAccount()
  await until(() => a.state().connection === 'on', 'group connection')
  const b = await device('Laptop', 'computer', { tasks: tasks() })
  await add(a, b)
  const one = await service(t, a)
  const two = await service(t, b)
  const phone = await device('Phone', 'phone')
  await add(a, phone)
  const other = await device('Other', 'phone')
  await add(a, other)
  const primary = a.state().me.device
  const secondary = b.state().me.device
  const phoneId = phone.state().me.device
  await until(() => phone.geniState(primary)?.allowed === false, 'grant requests on a secure channel')
  await assert.rejects(phone.queryGeni(primary, { op: 'snapshot' }), /Allow this phone/)
  await a.setDeviceControl(phoneId, true)
  await a.setDeviceControl(other.state().me.device, true)
  assert.equal(a.geniPhones().find(p => p.id === phoneId)?.eligible, true)
  await one.grant(phone, true)
  await until(() => phone.geniState(primary)?.allowed, 'desktop to share Geni')
  await until(() => other.geniState(primary)?.allowed === false, 'access refused to other phone')
  await assert.rejects(other.queryGeni(primary, { op: 'snapshot' }))
  const client = new GeniClient(query => phone.queryGeni(primary, query))
  t.after(() => client.dispose())
  await client.refresh()
  assert.ifError(client.get().error)
  const current = () => client.get().view
  assert.equal(current().host, 'Primary')
  assert.equal(current().phones, undefined)
  const event = await client.change({ op: 'save-event', draft: {
    title: 'Private planning', calendar: 'local', minutes: 30, guests: []
  } })
  assert.ok(event?.id, client.get().error)
  assert.equal((await one.host.query({ op: 'snapshot' })).data.events[0].id, event.id)
  assert.equal((await two.host.query({ op: 'snapshot' })).data.events.length, 0)
  await assert.rejects(phone.queryGeni(primary, { op: 'change', request: { id: id(), epoch: current().epoch,
    change: { op: 'allow-phone', allowed: true, id: other.state().me.device } } }), /selected desktop/)
  await assert.rejects(phone.queryGeni(primary, { op: 'ask', epoch: current().epoch, prompt: {
    id: id(), text: 'What is on screen?', mode: 'meeting', live: 'live1'
  } }), /Live meeting/)
  await client.change({ op: 'pause', paused: true })
  assert.equal(current().paused, true)
  await client.change({ op: 'pause', paused: false })
  assert.equal(current().paused, false)
  await until(() => b.state().devices.find(d => d.device === phoneId), 'phone on second computer')
  await b.setDeviceControl(phoneId, true)
  await two.grant(phone, true)
  await until(() => phone.geniState(secondary)?.allowed, 'second host independently opted in')
  assert.equal((await phone.queryGeni(secondary, { op: 'snapshot' })).data.host, 'Laptop')
  await one.grant(phone, false)
  await until(() => !phone.geniState(primary)?.allowed, 'desktop grant revoked')
  await assert.rejects(phone.queryGeni(primary, { op: 'snapshot' }))
  assert.equal((await phone.queryGeni(secondary, { op: 'snapshot' })).data.host, 'Laptop')
  await b.setChatAccess(phoneId, false)
  await until(() => !phone.geniState(secondary)?.allowed, 'device permission revoked')
  assert.equal(two.host.canUse(phoneId), false)
  await assert.rejects(phone.queryGeni(secondary, { op: 'snapshot' }))
})

test('Check again gets an explicit answer even with no grant and no workspace details leak', async () => {
  const replies = []
  const desktop = new GeniLinkHost(async (_, note) => {
    replies.push(note)
    phone.receive('primary', note)
  }, () => true, Date.now)
  const phone = new GeniLinkClient((_, note) => desktop.receive('phone', note), () => true, Date.now, () => {})
  desktop.register({ canUse: () => false, badge: () => ({ status: 'online', count: 9 }), query: () => assert.fail('private read') })
  phone.watch('primary')
  desktop.changed()
  desktop.changed(false)
  assert.equal(replies.length, 1)
  phone.watch('primary', true)
  assert.equal(replies.length, 2)
  assert.deepEqual(phone.state('primary'), { allowed: false, revision: 2 })
  assert.ok(replies.every(note => !note.allowed && !note.badge))
  await assert.rejects(phone.query('primary', { op: 'history' }), /Review Geni access/)
  phone.close()
})

test('split responses preserve UTF-8, ignore a different desktop and reject a revoked request', async () => {
  let allowed = true
  let hold = false
  const parts = []
  const result = { op: 'history', data: Array.from({ length: 35 }, (_, i) =>
    ({ id: String(i), at: Date.now(), role: 'user', text: '事業 🎙️ ꜰ'.repeat(980) })) }
  const desktop = new GeniLinkHost(async (_, note) => {
    if (hold && note.kind === 'geni-data') parts.push(note)
    else phone.receive('primary', note)
  }, () => allowed, Date.now)
  const phone = new GeniLinkClient((_, note) => desktop.receive('phone', note), () => true, Date.now, () => {})
  desktop.register({ canUse: () => allowed, query: async () => result })
  phone.watch('primary')
  // Same request ID from a different peer must never complete this read.
  hold = true
  const query = phone.query('primary', { op: 'history' })
  await until(() => parts[0]?.parts === parts.length && parts.length > 1, 'all parts')
  for (const note of [...parts].reverse()) {
    phone.receive('other', note)
    phone.receive('primary', note)
    phone.receive('primary', note)
  }
  assert.deepEqual(await query, result)
  const later = phone.query('primary', { op: 'history' })
  allowed = false
  desktop.changed(false)
  await assert.rejects(later, /Allow this phone/)
  assert.equal(isGeniResponse({ op: 'history', data: [{ id: 'bad', text: {} }] }), false)
  phone.close()
})

test('a phone can review a remote session through its selected Geni desktop and pause its timed grant', async t => {
  const { device, add } = await cloudflareWorld(t)
  const primary = await device('Primary', 'computer', { account: signedIn('geni-host-test'),
    tasks: Object.assign(new Tasks(), { phone: {}, phoneMessage: async () => 'sent' }) })
  await primary.connectAccount()
  await until(() => primary.state().connection === 'on', 'group connection')
  const folder = workDir('geni-link')
  class Worker extends TaskBase {
    runner = 'codex'
    id = 'remote'
    title = 'Check the export'
    folder = folder
    supportsYolo = true
    sent = []
    constructor() { super(); this.setBase('working') }
    async send(text) { this.sent.push(text) }
    async stop() { this.setBase('stopped') }
    async close() {}
  }
  const worker = new Worker()
  let laptop
  const hub = new RunnerHub({ changed: () => laptop?.tasksChanged(), backends: [{ runner: 'codex',
    close: async () => {}, list: async () => [], detect: async () => ({ installed: true }), start: async () => worker }] })
  t.after(() => hub.dispose())
  await hub.start({ runner: 'codex', prompt: 'Check the export', folder })
  laptop = await device('Work', 'computer', { tasks: {
    list: view => hub.list(view), stop: key => hub.stop(key), terminal: {}, phone: {},
    phoneMessage: (...args) => hub.sendFromPhone(...args), setYolo: (...args) => hub.setYolo(...args)
  } })
  await add(primary, laptop)
  const selected = primary.state().me.device
  await laptop.setDeviceControl(selected, true)
  await laptop.setTerminalAccess(selected, true, folder)
  const phone = await device('Phone', 'phone')
  await add(primary, phone)
  const workspace = new GeniWorkspace({ list: async () => [], status: async () => [], managedView() {} },
    () => primary, () => ({}))
  const { grant } = await service(t, primary, workspace)
  await primary.setDeviceControl(phone.state().me.device, true)
  await grant(phone, true)
  await until(() => phone.geniState(selected)?.allowed, 'phone access to Geni')
  const client = new GeniClient(query => phone.queryGeni(selected, query))
  t.after(() => client.dispose())
  const current = () => client.get().view?.sessions.find(s => s.key === 'codex:remote')
  const seen = async predicate => until(async () => {
    await client.refresh()
    return predicate(current()) && current()
  }, 'remote session update')
  const decide = (session, action) => client.change({ op: 'session', decision: { ...geniTypes.geniTarget(session), ...action } })
  const first = await seen(s => s?.yolo?.change && s.send && s.stop)
  assert.equal(first.host, 'Work')
  worker.emit({ type: 'message', text: 'The export completed.' })
  await seen(s => s && s.version !== first.version)
  assert.equal(await decide(first, { action: 'stop' }), undefined)
  assert.match(client.get().error, /changed/)
  assert.equal(worker.state, 'working')
  assert.ok(await decide(current(), { action: 'yolo', enabled: true }), client.get().error)
  assert.equal(worker.yolo.enabled, true)
  await seen(s => s?.yolo?.enabled && s.yolo.until)
  assert.ok(await client.change({ op: 'pause', paused: true }), client.get().error)
  await until(() => !worker.yolo.enabled, 'Geni to end the remote YOLO grant')
  await client.change({ op: 'pause', paused: false })
  worker.emit({ type: 'turn-ended', outcome: 'completed' })
  worker.setBase('idle')
  laptop.tasksChanged()
  assert.ok(await client.change({ op: 'assistant-name', name: 'Mira' }), client.get().error)
  const done = await seen(s => s?.send && !s.stop)
  assert.ok(await decide(done, { action: 'send', text: 'Check the Mac export.' }), client.get().error)
  assert.deepEqual(worker.sent, ['Mira · on your behalf\nCheck the Mac export.'])
})
