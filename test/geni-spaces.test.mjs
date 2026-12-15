import { test } from 'node:test'
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { workDir } from './helpers.mjs'
import { RunnerHub, TaskBase, GeniHost, GeniSpaces, managerAccount, GeniWorkspace, scopedNative, isGeniResponse } from './.build/togle.mjs'

const folder = workDir('geni-spaces')
const key = () => randomBytes(16).toString('hex')
const phone = 'my-phone'
const ids = ['codex', 'claude']
const accounts = ['company', 'personal']
const login = i => ({ state: 'verified', tag: String(i + 1).repeat(32) })
const members = i => [{ id: 'local/' + ids[i], login: login(i).tag }]
const clone = structuredClone
async function fixture(t) {
  const providers = accounts.map(id => ({ account: id, identity: 'model/' + id,
    connection: { name: id, available: true, tools: true, windows: [] },
    provider: { id: 'test', supportsTools: true, stream: async (input, options) => {
      requests.push({ id, input })
      options.onDelta('Answer from ' + id)
    } } }))
  let active = 0, live, saved, directory
  const disk = new Map(), requests = [], deliveries = []
  const logins = ids.map((_, i) => login(i))
  const tasks = []
  const backends = ids.map((runner, i) => {
    class Task extends TaskBase {
      runner = runner
      id = 'task-' + i
      folder = folder
      title = accounts[i] + ' project'
      constructor() { super(); this.setBase('idle') }
      async send(input) { deliveries.push([runner, input]) }
      async close() {}
    }
    return { runner, name: runner, detect: async () => ({ installed: true }), list: async () => [],
      account: async () => logins[i], start: async () => new Task(), close: async () => {} }
  })
  const hub = new RunnerHub({ backends, changed() {} })
  for (const [i, runner] of ids.entries()) tasks.push(await hub.start({ runner, folder, prompt: accounts[i] + ' instructions' }))
  const todos = tasks.map((task, i) => ({ line: i, text: accounts[i] + ' todo', done: false, task: task.key }))
  const todo = { list: async () => todos, add: async text => {
    todos.push({ line: todos.length, text, done: false })
    return todos
  }, remove: async () => { throw new Error('unexpected removal') } }
  const provider = source => providers[source ? accounts.indexOf(source) : active]
  const open = async () => {
    directory = new GeniSpaces({ saved: clone(saved ?? null), write: data => { saved = clone(data) },
      provider, currentCall: () => live, background: false, changed() {},
      sources: () => accounts.map(id => ({ id, name: id, available: true })),
      defaultSource: () => accounts[active],
      create(link) {
        const workspace = new GeniWorkspace(hub, () => undefined, () => ({}))
        const host = new GeniHost({ workspace, ai: link.ai, focused: link.focused, isolated: !!link.get(),
          storage: { read: async () => clone(disk.get(link.namespace) ?? null), write: async data => { disk.set(link.namespace, clone(data)) } },
          todo, currentCall: () => link.focused() ? live : undefined,
          calendar: { load: async () => {}, status: () => [], dispose() {} },
          savedMeeting: async id => ({call:id, sources:[], transcript:[], notes:'Private company decisions'}),
          live: () => ({ call: live, sources: [], transcript: [] }), phones: () => [{ id: phone, eligible: true, name: 'Phone', pairing: 'pair' }], changed() {} })
        return { host, workspace }
      } })
    await directory.start()
  }
  await open()
  t.after(async () => { await directory.dispose(); await hub.dispose() })
  const query = async (q, peer) => (await directory.query(q, peer)).data
  const snapshot = peer => query({ op: 'snapshot' }, peer)
  const change = async (change, peer, epoch) => query({ op: 'change', request: { id: key(), epoch: epoch ?? (await snapshot(peer)).epoch, change } }, peer)
  const ask = async (text, peer) => query({ op: 'ask', prompt: { mode: 'agents', text, id: key() }, epoch: (await snapshot(peer)).epoch }, peer)
  const create = async i => (await change({ op: 'space-save', revision: (await snapshot()).setup.revision,
    name: accounts[i], source: accounts[i], members: members(i) })).id
  const grant = (allowed = true) => change({ op: 'allow-phone', id: phone, allowed })
  return {snapshot, create, grant, query, ask, change, disk, providers, requests, deliveries, logins, hub,
    switchTo: (id, peer) => change({ op: 'space-switch', id }, peer),
    restart: async () => { await directory.dispose(); await open() },
    select: i => { active = i; directory.notice() },
    listen: id => { live = id },
    startCall: async (id, owner = directory.meetingContext) => { live = id; await directory.meetingStarted(undefined,id,owner); return owner },
    endCall: async id => { live = undefined; await directory.meetingEnded(id) },
    canUse: () => directory.canUse(phone), badge: () => directory.badge(phone),
    tick: async () => { directory.notice(); await directory.tick() } }
}

test('two spaces isolate workers, provider input, skills, to-dos and phone permissions through restarts', async t => {
  const f = await fixture(t)
  await f.grant()
  await f.ask('single legacy question')
  const company = await f.create(0)
  assert.equal(f.canUse(), false)
  await f.grant()
  const first = await f.snapshot(phone)
  assert.deepEqual(first.sessions.map(s => s.runner), ['codex'])
  assert.deepEqual(first.todos.map(s => s.text), ['company todo'])
  assert.equal(first.setup, undefined)
  assert.ok(isGeniResponse({op:'snapshot', data:first}))
  await f.change({op:'save-skill', name:'Work brief', key:'brief', instructions:'Choose company priorities'})
  await f.change({op:'todo', change:{action:'add', text:'extra company item'}})
  await f.change({op:'preference', text:'Use company style', area:'agents'})
  await f.ask('What needs my attention first?')
  assert.ok(f.requests.at(-1).input.user.includes(first.sessions[0].title), f.requests.at(-1).input.user)
  assert.doesNotMatch(JSON.stringify(f.requests.at(-1)), /personal (instructions|project)|single legacy question/)
  const second = await f.create(1)
  const personal = await f.snapshot()
  assert.deepEqual(personal.sessions.map(s => s.runner), ['claude'])
  assert.equal(personal.skills.length, 0)
  assert.deepEqual(personal.todos.map(t => t.text), ['personal todo'])
  await assert.rejects(f.change({op:'todo', change:{action:'remove', ref:{line:0,text:'company todo'}}}), /workspace/)
  assert.equal(personal.memory.notes.length, 0)
  await f.ask('Plan my next step.')
  assert.equal(f.requests.at(-1).id, 'personal')
  assert.doesNotMatch(JSON.stringify(f.requests.at(-1)), /company (instructions|project|style|todo)/)
  assert.equal((await f.snapshot(phone)).spaces.length, 1)
  await assert.rejects(f.switchTo(second, phone), /available/)
  await f.grant()
  await f.switchTo(company, phone)
  assert.equal((await f.snapshot(phone)).skills[0].key, 'brief')
  assert.equal((await f.snapshot()).spaces.find(s => s.current).id, second)
  await f.restart()
  assert.equal((await f.snapshot()).spaces.find(s => s.current).id, second)
  await f.switchTo(company)
  assert.equal((await f.snapshot()).memory.notes[0].text, 'Use company style')
  assert.equal((await f.snapshot()).todos.length, 2)
  assert.equal((await f.query({op:'history'})).length, 2)
  await f.grant(false)
  assert.deepEqual((await f.snapshot(phone)).spaces.map(s => s.id), [second])
})

test('workspace changes revalidate permissions and identity before live, historical or new tasks can cross a boundary', async t => {
  const f = await fixture(t)
  const company = await f.create(0)
  await f.grant()
  const { epoch, setup } = await f.snapshot()
  await assert.rejects(f.change({op:'space-save', revision:setup.revision, name:'Copy', source:'personal', members:members(0)}), /current workspace/)
  await assert.rejects(f.change({op:'space-save', revision:setup.revision, name:'Phone change', source:'company', members:[]}, phone), /desktop/)
  const personal = await f.create(1)
  await assert.rejects(f.change({op:'pause', paused:true}, undefined, epoch), /changed/)
  f.listen('call')
  await assert.rejects(f.switchTo(company), /Finish the meeting/)
  f.listen(undefined)
  await f.switchTo(company)
  f.logins[0] = login(1)
  await f.hub.readAccount('codex', true)
  assert.deepEqual((await f.snapshot()).sessions, [])
  f.providers[0].account = 'different'
  assert.equal(f.canUse(), false)
  assert.equal((await f.snapshot()).setup.locked, true)
  await assert.rejects(f.ask('Please summarize'), /original AI/)
  await f.switchTo(personal)
  assert.equal((await f.snapshot()).setup.locked, false)
})

test('a changed default identity gets a separate Geni and no inherited phone authorization, the original can return', async t => {
  const f = await fixture(t)
  await f.grant()
  await f.ask('Original account question')
  f.select(1)
  assert.equal((await f.snapshot()).connection.name, 'personal')
  assert.deepEqual(await f.query({op:'history'}), [])
  assert.equal(f.canUse(), false)
  f.select(0)
  assert.equal((await f.query({op:'history'}))[0].text, 'Original account question')
  assert.equal(f.canUse(), true)
})

test('global installation metadata cannot cross a named workspace through the native reader', async () => {
  const read = scopedNative(async op => op === 'calls.list' ? [{id:'a'}, {id:'b'}] : 'private', id => id === 'a', () => 'b', 'work')
  for (const op of ['device.activity','assignment.read','ai.accounts','agents.catalog','meeting.transcript','outbox.list'])
    assert.equal(await read(op,{}), undefined)
  assert.deepEqual(await read('calls.list', {}), [{id:'a'}])
  assert.equal(await read('call.read',{callId:'b'}), undefined)
  assert.equal(await read('call.read',{callId:'a'}), 'private')
})

test('the desktop cannot redirect a granted phone by changing its own workspace', async t => {
  const f = await fixture(t)
  const company = await f.create(0)
  await f.grant()
  const first = await f.snapshot(phone)
  const personal = await f.create(1)
  await f.grant()
  const current = async () => (await f.snapshot(phone)).spaces.find(s => s.current).id
  assert.equal(await current(), company)
  await f.restart()
  assert.equal(await current(), company)
  await f.switchTo(personal, phone)
  await f.switchTo(company)
  assert.equal(await current(), personal)
  await f.restart()
  assert.equal(await current(), personal)
  await assert.rejects(f.query({op:'history', context:first.context}, phone), /changed/)
  await assert.rejects(f.query({op:'updates', context:first.context}, phone), /changed/)
  assert.equal((await f.snapshot()).spaces.find(s => s.current).id, company)
})

test('returning and restoring keep the content but require new phone grants, job reviews and AI consent', async t => {
  const f = await fixture(t)
  const setup = async () => (await f.snapshot()).setup
  const archive = async id => f.change({op:'space-archive', id, revision:(await setup()).revision})
  const restore = async id => f.change({op:'space-restore', id, revision:(await setup()).revision})
  const job = {id:key(), version:1, due:Date.now()+1000000, call:{kind:'release',worker:'local/codex',sources:[]}}
  await f.grant()
  await f.ask('My original question')
  const company = await f.create(0)
  await f.grant()
  await f.change({op:'preference', area:'agents', text:'Concentrate on blockers'})
  await f.change({op:'proactive', enabled:true})
  await archive(company)
  assert.equal(f.canUse(), false)
  assert.equal((await f.query({op:'history'}))[0].text, 'My original question')
  assert.equal((await setup()).archived[0].id, company)
  f.disk.get(company).jobs.push(job)
  const other = await f.create(1)
  await f.grant()
  await assert.rejects(f.change({op:'space-restore', id:company, revision:(await setup()).revision}, phone), /desktop/)
  const original = f.providers[0].account
  f.providers[0].account = 'different'
  await assert.rejects(restore(company), /original AI/)
  f.providers[0].account = original
  await restore(company)
  const view = await f.snapshot()
  assert.equal(view.memory.notes[0].text,'Concentrate on blockers')
  assert.equal(view.schedules[0].paused, true)
  assert.equal(view.schedules[0].version, 2)
  assert.equal(view.proactive, false)
  assert.equal(view.phones[0].allowed, false)
  assert.deepEqual((await f.snapshot(phone)).spaces.map(s => s.id), [other])
  await f.grant()
  await f.restart()
  assert.equal((await f.snapshot()).phones[0].allowed, true)
  assert.equal((await f.snapshot()).schedules[0].version, 2)
})

test('a resumed or saved meeting cannot follow a different default sign-in', async t => {
  const f = await fixture(t)
  const ask = async field => f.query({op:'ask', epoch:(await f.snapshot()).epoch,
    prompt:{id:key(), mode:'meeting', text:'What did we decide?', [field]:'private-call'}})
  const owner = await f.startCall('private-call')
  await f.endCall('private-call')
  f.select(1)
  await f.snapshot()
  await assert.rejects(ask('after'), /original Geni/)
  await f.startCall('private-call', owner)
  await assert.rejects(ask('live'), /original Geni/)
  await f.endCall('private-call')
  assert.equal(f.requests.length,0)
  f.select(0)
  await ask('after')
  assert.equal(f.requests[0].id,'company')
})

test('inactive spaces update the review count without a model request, only for authorized clients', async t => {
  const f = await fixture(t)
  const company = await f.create(0)
  await f.grant()
  const personal = await f.create(1)
  await f.grant()
  await f.switchTo(personal,phone)
  f.providers[0].connection.windows = [{label:'This week',usedPercent:98}]
  await f.tick()
  const personalView = await f.snapshot(phone)
  assert.equal(personalView.spaces.find(s=>s.id===company).count,1)
  assert.equal(personalView.insights.length,0)
  assert.equal(f.badge().count,1)
  assert.equal(f.requests.length,0)
  await f.switchTo(company)
  await f.grant(false)
  assert.equal(f.badge().count,0)
  assert.deepEqual((await f.snapshot(phone)).spaces.map(s=>s.id),[personal])
})

test('a damaged workspace directory or unavailable keychain leaves Geni offline without replacing saved data', async () => {
  for (const failure of ['locked', 'corrupt', 'unwritable']) {
    let writes = 0, created = 0
    const manager = await GeniSpaces.connect({
      read: async () => {
        if (failure === 'locked') throw new Error('read failed')
        return failure === 'corrupt' ? { items: [], revision: key(), defaults: [] } : null
      },
      provider: () => ({ identity: 'ok', connection: { available: true } }),
      write: () => { ++writes; throw new Error('write failed') },
      create: () => { ++created; throw new Error('should never open a store') },
      currentCall: () => undefined, changed() {}
    })
    assert.equal(created, 0)
    assert.equal(writes, Number(failure === 'unwritable'))
    assert.deepEqual(manager.badge(), { status: 'offline', count: 0 })
    assert.equal(manager.canUse(phone), false)
    assert.equal(manager.meetingContext, undefined)
    manager.notice()
    await manager.tick()
    await assert.rejects(manager.query({ op: 'snapshot' }), /encrypted storage/)
    await manager.dispose()
  }
})

test('a damaged store leaves other spaces usable and users can switch out of it', async t => {
  const f = await fixture(t)
  const work = await f.create(0)
  const personal = await f.create(1)
  await f.grant()
  const corrupt = { format: 3, activities: ['private'] }
  f.disk.set(personal, corrupt)
  await f.restart()
  assert.equal(f.canUse(), false)
  const view = await f.snapshot()
  assert.equal(view.setup.unreadable, true)
  assert.match(view.note, /encrypted storage/)
  assert.equal(view.enabled, false)
  assert.deepEqual(view.sessions, [])
  await assert.rejects(f.ask('HELLO'), /original AI sign-in|encrypted storage/)
  await f.switchTo(work)
  assert.equal((await f.snapshot()).setup.unreadable, false)
  await f.ask('What needs me?')
  assert.equal(f.requests.at(-1).id, accounts[0])
  assert.deepEqual(f.disk.get(personal), corrupt)
})

test('swapping the same two AI accounts between chat and background separates memory while a model change preserves it', () => {
  const sources = { work: 'company', home: 'personal' }
  const identify = source => [source, sources[source]]
  const route = (deep, background, model = 'one') => managerAccount(deep, { tasks: {
    deep: { sourceId: deep, model }, quick: { sourceId: deep }, vision: { sourceId: deep }, background: { sourceId: background }
  } }, identify)
  const work = route('work', 'home')
  assert.equal(work, route('work', 'home', 'another'))
  assert.notEqual(work, route('home', 'work'))
  assert.notEqual(work, route('work', 'work'))
  assert.equal(route('work', 'work'), managerAccount('work', undefined, identify))
  sources.home = 'new sign-in'
  assert.notEqual(work, route('work', 'home'))
})
