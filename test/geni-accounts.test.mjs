import path from 'node:path'
import { execFileSync } from 'node:child_process'
import { promises as fs } from 'node:fs'
import { hostTaskRecords, CodexBackend, RunnerProfiles, profiled, profileEnv, profileCommand, claudeLastSaid, claudeConversation } from './.build/togle.mjs'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { workDir } from './helpers.mjs'
import { habits, initialData, accountOf, GeniWorkspace, GeniJobs, GeniStore, RunnerHub, TaskBase, geniLogic as G, geniTypes as T } from './.build/togle.mjs'

const folder = workDir('geni-accounts')
const claude = orgId => accountOf('claude', { loggedIn: true, authMethod: 'claude.ai',
  orgId, accountUuid: 'user-1', email: 'same@example.com' })
const windows = left => [{ label: 'Weekly', usedPercent: 100 - left }]

test('renaming a profile keeps its running backend and folder binding', async () => {
  let disk
  const profiles = new RunnerProfiles(folder, null, data => { disk = structuredClone(data) })
  profiles.register(async () => {})
  const added = await profiles.add('codex', 'Account 2')
  const other = await profiles.add('codex', 'Personal')
  const backend = profiled({ runner: 'codex' }, added)
  const { directory, id } = added
  profiles.setDefault(folder, 'codex', id)
  await profiles.rename(id, 'Work')
  assert.equal(backend.name, 'Codex · Work')
  assert.equal(backend.profile, 'Work')
  assert.equal(backend.runner, id)
  assert.equal(added.directory, directory)
  assert.equal(profiles.preferred(folder, 'codex'), id)
  await assert.rejects(profiles.rename(id, 'personal'), /taken/)
  await assert.rejects(profiles.rename(other.id, 'Bad\nlabel'))
  await assert.rejects(profiles.rename('codex', 'work'), /taken/)
  await assert.rejects(profiles.rename('custom-runner', 'Default'))
  const restored = new RunnerProfiles(folder, disk, () => {})
  assert.deepEqual(restored.list.map(p => p.name), ['Work', 'Personal'])
})

test('default CLI labels persist separately from profiles, sign-in tags and project preferences', async () => {
  let disk
  const profiles = new RunnerProfiles(folder, {profiles: [], origins: {}, projects: {}}, data => { disk = structuredClone(data) })
  profiles.register(async () => {})
  assert.equal(profiles.defaultName('codex'), undefined)
  const second = await profiles.add('codex', 'Company')
  assert.equal(profiles.defaultName('codex'), 'Default')
  profiles.remember('codex:one', 'a'.repeat(32))
  profiles.setDefault(folder, 'codex', 'codex')
  const before = structuredClone(disk)
  await profiles.rename('codex', '  Personal  ')
  assert.deepEqual(disk, { ...before, defaultNames: {codex:'Personal'} })
  await assert.rejects(profiles.add('codex', 'PERSONAL'), /taken/)
  await assert.rejects(profiles.rename(second.id, 'personal'), /taken/)
  await assert.rejects(profiles.rename('codex', 'Company'), /taken/)
  await assert.rejects(profiles.rename('codex', 'Bad\u202elabel'))
  await profiles.rename('claude', 'Personal')
  const restored = new RunnerProfiles(folder, disk, () => {})
  assert.equal(restored.defaultName('claude'), 'Personal')
  assert.equal(restored.defaultName('codex'), 'Personal')
  assert.equal(restored.defaultName(second.id), undefined)
  assert.equal(restored.get('codex:one'), 'a'.repeat(32))
  assert.equal(restored.preferred(folder, 'codex'), 'codex')
  await restored.rename('codex', 'Account 2')
  assert.equal(restored.defaultName('codex'), 'Account 2')
  let checks = 0
  await assert.rejects(profiles.rename('codex', 'Other', () => ++checks === 1), /Access changed/)
  assert.equal(disk.defaultNames.codex, 'Personal')
  assert.equal(profiles.defaultName('codex'), 'Personal')
})

test('agent profiles roll back if the device grant changes or registration fails', async () => {
  let disk
  let allowed = true
  const profiles = new RunnerProfiles(folder, null, async next => {
    disk = structuredClone(next)
    if (next.profiles.length === 2) allowed = false
  })
  let added = 0
  profiles.register(async () => { added++ })
  const first = await profiles.add('codex', 'Original')
  await assert.rejects(profiles.add('codex', 'Second', undefined, () => allowed), /Access changed/)
  assert.equal(added, 1)
  assert.deepEqual(profiles.list, [first])
  assert.deepEqual(disk.profiles, [first])
  profiles.register(async () => { throw new Error('Could not open sandbox') })
  await assert.rejects(profiles.add('claude', 'Second'), /sandbox/)
  assert.deepEqual(new RunnerProfiles(folder, disk, () => {}).list, [first])
})

test('only approved non-secret status fields can establish an account, including the organization', () => {
  assert.notEqual(claude('work').tag, claude('personal').tag)
  assert.equal(claude('work').state, 'verified')
  assert.equal(accountOf('codex', { type: 'chatgpt', email: 'same@example.com' }).state, 'observed')
  assert.equal(accountOf('codex', { type: 'apiKey', email: 'same@example.com' }).state, 'unknown')
  assert.equal(accountOf('claude', { loggedIn: false }).state, 'signed-out')
  assert.doesNotMatch(JSON.stringify(claude('work')), /user-1|work|example.com/)
  assert.deepEqual(claude('work'), accountOf('claude', { loggedIn: true, authMethod: 'claude.ai',
    orgId: 'work', accountUuid: 'user-1', displayName: 'renamed' }))
})

test('one workspace can have independent limits, same-plan devices count once and manual links are explicit', () => {
  const now = Date.now()
  const worker = (runner, device, left, login) => ({
    id: T.geniWorkerId(device, runner), runner, device, name: runner, host: device, login, account: 'Work',
    start: true, online: true, auto: true, confirmed: true, measuredAt: now, windows: windows(left), busy: 0
  })
  const a = worker('claude', 'A', 8, claude('work'))
  const b = worker('codex', 'A', 70, accountOf('codex', { type: 'chatgpt', email: 'same@example.com' }))
  const c = worker('claude', 'B', 12, claude('work'))
  const measure = () => G.capacities({ workers: [a,b,c], reserve: 10, now, connection: { windows: [] } })
  assert.deepEqual(measure().map(r => r.left), [70, 8, 8])
  assert.deepEqual(measure().map(r => r.automatic), [true, false, false])
  a.login = b.login
  assert.deepEqual(measure().map(r => r.left), [70, 12, 8], 'same email does not imply billing')
  a.pool = b.pool = 'one-plan'
  assert.deepEqual(measure().map(r => r.left), [12, 8, 8])
})

async function fixture(t) {
  let login = claude('work')
  let now = Date.now()
  const requests = []
  class Task extends TaskBase {
    runner = 'claude'
    id = 'inbox'
    folder = folder
    title = 'Example'
    constructor() { super(); this.setBase('idle') }
    async send(text) { requests.push(text) }
    async close() {}
  }
  const backend = { runner: 'claude', account: async () => login, detect: async () => ({ installed: true }),
    list: async () => [], usage: async () => ({ kind: 'tokens', total: 30, period: '7d' }),
    start: async request => { requests.push(request.prompt); return new Task() }, close: async () => {} }
  const hub = new RunnerHub({ backends: [backend], changed() {} })
  t.after(() => hub.dispose())
  const ws = new GeniWorkspace(hub, () => undefined, () => ({}), () => now)
  hub.limits = () => windows(70)
  hub.limitsAt = () => now
  await ws.refreshUsage(true)
  const origin = (await ws.workers([], []))[0]
  const policy = await ws.bindWorker({ id: origin.id, account: 'Work', login: origin.login.tag,
    folder, mailbox: true, auto: false }, origin)
  const view = async () => ({ workers: await ws.workers([], [policy]), sessions: [], now, events: [], reserve: 10,
    connection: { windows: [] } })
  const store = new GeniStore(() => {}, { read: async () => null, write: async () => {} })
  await store.load()
  const jobs = new GeniJobs({ store, workspace: ws, view, now: () => now, reason: () => undefined, check: () => () => {} })
  const before = await view()
  const call = G.reviewedCall(before, { ...G.suggestedCall('inbox', before), target: origin.id, timing: 'once', when: now + 60_000 })
  return { before, jobs, view, ws, hub, store, call, requests,
    advance: () => { now += 60_000 }, switchTo: next => { login = next } }
}

for (const condition of ['same account', 'another organization', 'signed out', 'unknown']) {
  test('scheduled company inbox rechecks the actual sign-in at dispatch · ' + condition, async t => {
    const f = await fixture(t)
    await f.jobs.submit(f.call, () => {})
    if (condition === 'another organization') f.switchTo(claude('personal'))
    if (condition === 'signed out') f.switchTo({ state: 'signed-out' })
    if (condition === 'unknown') f.switchTo({ state: 'unknown' })
    f.advance()
    await f.jobs.due()
    const same = condition === 'same account'
    assert.equal(f.store.data.jobs[0].last.status, same ? 'started' : 'skipped')
    assert.equal(f.requests.length, same ? 1 : 0)
    assert.equal((await f.view()).workers[0].mailbox, same)
  })
}

test('a switch after review and a switch during a task block starts and new messages', async t => {
  const f = await fixture(t)
  const worker = f.before.workers[0]
  f.switchTo(claude('personal'))
  await assert.rejects(f.ws.start(worker, 'Check', 'Company only', 'a', () => {}), /account changed/)
  assert.deepEqual(f.requests, [])
  f.switchTo(claude('work'))
  const key = await f.ws.start(worker, 'Check', 'Approved', 'b', () => {})
  f.switchTo(claude('personal'))
  await assert.rejects(f.hub.sendFromPhone(key, 'Company only'), /account changed/)
  assert.equal(f.requests.length, 1)
  assert.ok(f.hub.managedView(key).accountChanged)
})

test('a work and personal profile can have identical native IDs without sharing history, output, or task keys', async t => {
  let disk
  const profiles = new RunnerProfiles(folder, null, next => { disk = structuredClone(next) })
  const hub = new RunnerHub({ backends: [], changed() {}, accounts: profiles })
  t.after(() => hub.dispose())
  const id = '11111111-aaaa-4000-8000-112233445566'
  class Task extends TaskBase {
    runner = 'claude'
    id = id
    folder = folder
    title = 'Native ID collision'
    constructor() { super(); this.setBase('idle') }
    async send() {}
    async close() {}
  }
  const backends = []
  profiles.register(async (p, add) => {
    if (!add) return hub.removeBackend(p.id)
    const backend = profiled({ runner: 'claude', detect: async () => ({ installed: true }),
      account: async () => claude(p.name), list: async () => [], history: claudeConversation,
      modelOf: claudeLastSaid, start: async () => new Task(), close: async () => {} }, p)
    backends.push(backend)
    hub.addBackend(backend)
  })
  const rows = []
  for (const name of ['Work', 'Home']) {
    const p = await profiles.add('claude', name)
    assert.equal(profileEnv(p).CLAUDE_CONFIG_DIR, p.directory)
    const project = path.join(p.directory, 'projects', 'same')
    await fs.mkdir(project, { recursive: true })
    const assistant = { type: 'assistant', sessionId: id, message: { role: 'assistant', content: [{ type: 'text', text: name }] } }
    await fs.writeFile(path.join(project, id + '.jsonl'), JSON.stringify(assistant) + '\n')
    rows.push(await hub.start({ runner: p.id, folder, prompt: 'Summarize' }))
    assert.equal(rows.at(-1).key, p.id + ':' + id)
  }
  for (let i = 0; i < 3; i++) {
    assert.deepEqual(await Promise.all(backends.map(b => b.modelOf(id))), ['Work', 'Home'])
    const histories = (await Promise.all(backends.map(b => b.history(id)))).map(x => JSON.stringify(x))
    assert.match(histories[0], /Work/); assert.doesNotMatch(histories[0], /Home/)
    assert.match(histories[1], /Home/); assert.doesNotMatch(histories[1], /Work/)
  }
  assert.equal((await hub.list('managed')).length, 2)
  const [work] = profiles.list
  assert.notEqual(rows[0].origin, rows[1].origin)
  await assert.rejects(profiles.add('claude', 'Duplicate', work.directory), /already used/)
  profiles.setDefault(folder, 'claude', work.id)
  const restored = new RunnerProfiles(folder, disk, () => {})
  assert.equal(restored.preferred(folder, 'claude'), work.id)
  assert.equal(restored.get(rows[0].key), rows[0].origin)
  await profiles.remove(work.id)
  assert.equal(profiles.preferred(folder, 'claude'), undefined)
  assert.equal(hub.has(work.id), false)
  assert.ok((await fs.stat(work.directory)).isDirectory())
})

test('a dedicated Codex profile has its own home and cannot inherit another agent’s billing override', async () => {
  const profiles = new RunnerProfiles(folder, null, () => {})
  profiles.register(async () => {})
  const p = await profiles.add('codex', 'Work')
  const env = profileEnv(p)
  assert.equal(env.CODEX_HOME, p.directory)
  assert.equal(env.CLAUDE_CONFIG_DIR, undefined)
  assert.ok(!Object.keys(env).some(k => /^(ANTHROPIC_|OPENAI_)/i.test(k)))
})

test('the schedule learns from completed manual checks across weekdays and rechecks timing, access and duplicates', () => {
  const data = initialData()
  const worker = { id: 'local/claude', name: 'Work', host: 'Laptop', scope: 'a'.repeat(32), mailbox: true,
    windows: windows(72), online: true, start: true, confirmed: true, folder, busy: 0, login: claude('work') }
  const at = day => Date.UTC(2026,11,day,7,58)
  const view = { now: at(16), zone: 'Europe/Berlin', enabled: true, workers: [worker], events: [], sessions: [],
    connection: { tools: true, windows: [] }, reserve: 10, schedules: data.jobs }
  worker.measuredAt = view.now
  const run = (day, extra = {}) => habits.learnRun(data, { account: 'work', scope: worker.scope, kind: 'inbox',
    at: at(day), id: 'run'+day, sources: [], worker: worker.id, status: 'done', findings: [], ...extra }, at(day)+45_000)
  const draft = () => habits.memoryView(data, 'work', view).habits.find(h => h.action?.kind === 'call')
  run(12) // Saturday
  run(13) // Sunday
  run(14)
  run(14, { id: 'same-day' })
  run(15)
  run(16, { job: 'scheduled' })
  run(16, { status: 'failed' })
  run(16, { stale: true })
  assert.equal(draft(), undefined)
  run(16)
  const suggestion = draft()
  assert.equal(suggestion.action.call.target, worker.id)
  assert.equal(suggestion.action.call.timing, 'weekdays')
  assert.equal(suggestion.action.call.when, Date.UTC(2026,11,17,8,0))
  assert.equal(suggestion.action.call.scopes[worker.id], worker.scope)
  assert.equal(data.jobs.length, 0)
  assert.deepEqual(habits.memoryView(data, 'other', view).habits, [])
  worker.accountChanged = true
  assert.equal(draft(), undefined)
  worker.accountChanged = false
  worker.windows = windows(2)
  assert.equal(draft(), undefined)
  worker.windows = windows(80)
  const job = {id:'weekday', version:2, due:suggestion.action.call.when, call:suggestion.action.call}
  data.jobs.push(job)
  assert.equal(draft(), undefined)
  job.due += 60 * 60_000
  assert.deepEqual(draft().action.edit, {id:'weekday',version:2})
  assert.equal(draft().action.call.when,suggestion.action.call.when)
  job.editable = false
  assert.equal(draft(), undefined)
  job.editable = true
  job.paused = true
  assert.equal(draft(), undefined)
  job.paused = false
  habits.scheduleReviewed(data,'work',job.call,view.now)
  data.jobs.splice(0)
  assert.equal(draft(), undefined, 'removing a schedule must not immediately recreate its suggestion')
})

test('moving a scheduled job rechecks its scope, keeps its id, respects pause and rejects old edits', async t => {
  const { jobs, call, store, requests } = await fixture(t)
  const saved = await jobs.submit(call, () => {})
  await jobs.change(saved.id, 1, 'pause', () => {})
  const edit = {id: saved.id, version: store.data.jobs[0].version}
  const next = { ...call, when: call.when + 60_000 }
  await jobs.submit(next, () => {}, undefined, edit)
  await assert.rejects(jobs.submit(call, () => {}, undefined, edit), /schedule changed/i)
  assert.equal(store.data.jobs.length, 1)
  assert.equal(store.data.jobs[0].id, saved.id)
  assert.equal(store.data.jobs[0].due, next.when)
  assert.equal(store.data.jobs[0].paused, true)
  assert.deepEqual(requests, [])
})

test('Geni only drafts an intact, read-oriented recurring report with the same worker and never schedules by itself', () => {
  const data = initialData()
  const worker = { id:'local/codex', name:'Review', host:'PC', scope:'a'.repeat(32), windows:windows(60),
    online:true, start:true, confirmed:true, folder, busy:0, login:claude('work') }
  const at = day => Date.UTC(2026,11,day,7,58)
  const view = {now:at(16), zone:'Europe/Berlin', enabled:true, workers:[worker], events:[], sessions:[],
    connection:{tools:true, windows:[]}, reserve:10, schedules:data.jobs}
  worker.measuredAt = view.now
  const repeat = (title, completeTitle = true) => {
    for (const day of [14,15,16]) {
      const run = {account:'work', scope:worker.scope, kind:'custom', at:at(day), id:'run'+data.runs.length,
        worker:worker.id, title, completeTitle, sources:[], status:'done'}
      data.runs.push(run)
      habits.learnRun(data,run,at(day)+100)
    }
  }
  const actions = () => habits.memoryView(data,'work',view).habits.filter(h=>h.action)
  repeat('Review the package status', false)
  repeat('Review the packages and deploy')
  repeat('Check the work inbox')
  repeat('Check https://example.test/summary')
  assert.deepEqual(actions(), [])
  const message = 'Summarize unresolved design feedback'
  repeat(message)
  assert.equal(actions()[0].action.call.instructions,message)
  assert.equal(actions()[0].action.call.timing,'weekdays')
  assert.equal(data.jobs.length,0)
  assert.ok(!JSON.stringify(data.learning).includes(message))
  data.runs = []
  assert.deepEqual(actions(), [])
})

test('two Codex sign-ins use private app servers and see different conversations even with identical thread IDs', async t => {
  const root = path.join(folder, 'codex-accounts')
  await fs.mkdir(root, {recursive:true})
  const fake = path.join(import.meta.dirname,'fake-codex.mjs')
  const profiles = ['Work','Home'].map((name,i) => ({name, directory:path.join(root,name), agent:'codex', id:'codex-p-'+String(i+1).repeat(20)}))
  const backends = profiles.map(p => profiled(new CodexBackend({
    env:{...profileEnv(p), FAKE_PROFILE:p.name, FAKE_HOME:p.directory, FAKE_DAEMON_FAILS:'shared daemon is forbidden',
      FAKE_DAEMON_FILE:path.join(root,'daemon.json')},
    command:[process.execPath,fake], isolated:true, told:()=>assert.fail('no shared screen')
  }),p))
  const hub = new RunnerHub({backends, changed(){}})
  t.after(()=>hub.dispose())
  const tasks = []
  for (const [i,p] of profiles.entries()) {
    assert.equal(backends[i].screens,false)
    assert.equal((await hub.readAccount(p.id,true)).state,'verified')
    tasks.push(await hub.start({runner:p.id,folder, prompt:'quick '+p.name, title:p.name+' discussion'}))
  }
  assert.equal(tasks[0].id,tasks[1].id)
  assert.notEqual(tasks[0].key,tasks[1].key)
  assert.notEqual(tasks[0].origin,tasks[1].origin)
  for (const [i,p] of profiles.entries()) {
    const listed = await backends[i].list()
    assert.equal(listed.find(item=>item.id===tasks[i].id)?.title, p.name+' discussion')
    assert.ok(listed.every(row=>row.runner===p.id))
    assert.equal(tasks[i].screen,undefined)
  }
  assert.equal((await fs.readdir(root)).includes('daemon.json'),false)
})

test('headless workers remember which sign-in started an older session after restart', async () => {
  let saved = {titles:[],records:[]}
  const storage = {read:async()=>structuredClone(saved),write:async(_file,data)=>{saved=structuredClone(data)}}
  const key = 'codex:private-company-session'
  const first = await hostTaskRecords(storage)
  assert.equal(first.accounts.get(key),undefined)
  first.accounts.remember(key,claude('work').tag)
  first.accounts.remember(key,claude('personal').tag)
  await first.flush()
  assert.ok(!JSON.stringify(saved).includes(key))
  const next = await hostTaskRecords(storage)
  assert.equal(next.accounts.get(key),claude('work').tag)
  assert.equal(next.accounts.get('codex:another'),undefined)
})

test('unreadable profile metadata cannot become a writable replacement, a started task keeps its binding if the disk fails', () => {
  const agent = { id: 'claude-p-' + '0'.repeat(20), agent: 'claude', name: 'Work', directory: folder }
  const valid = { profiles: [agent], origins: {}, projects: {} }
  let writes = 0, failed = 0
  const write = () => { ++writes; throw new Error('disk unavailable') }
  for (const saved of [{}, { ...valid, origins: [] }, { ...valid, projects: { bad: 'codex' } },
    { ...valid, profiles: [agent, agent] }, { ...valid, profiles: [{ ...agent, id: '../work' }] },
    { ...valid, profiles: [{ ...agent, directory: '../folder' }] }])
    assert.throws(() => new RunnerProfiles(folder, saved, write), /saved agent profiles/)
  assert.equal(writes, 0)
  const profiles = new RunnerProfiles(folder, valid, write, () => { ++failed })
  profiles.remember('started', claude('work').tag)
  profiles.remember('started', claude('personal').tag)
  assert.equal(profiles.get('started'), claude('work').tag)
  profiles.setDefault(folder, agent.agent, agent.id)
  assert.equal(failed, 2)
})

test('a queued reply to a legacy session binds the reviewed sign-in through a later account switch', async t => {
  let login = { state: 'unknown' }
  const sent = []
  class Busy extends TaskBase {
    runner = 'claude'
    id = 'older'
    folder = folder
    title = 'Legacy'
    screen = { session: () => this.id, job: 'local', show: async () => {}, hide: async () => {} }
    constructor() { super(); this.setBase('working') }
    async send(text) { sent.push(text) }
    async close() {}
  }
  const task = new Busy()
  const hub = new RunnerHub({ changed() {}, backends: [{ runner: 'claude', name: 'Claude', account: async () => login,
    list: async () => [], start: async () => task, close: async () => {} }] })
  t.after(() => hub.dispose())
  const { key } = await hub.start({ runner: 'claude', folder, prompt: 'Summarize' })
  assert.equal(hub.managedView(key).origin, undefined)
  login = claude('work')
  assert.equal(await hub.sendFromPhone(key, 'Work only', undefined, login.tag), 'queued')
  assert.equal(hub.managedView(key).origin, login.tag)
  login = claude('personal')
  task.setBase('idle')
  await assert.rejects(hub.held(key, 'send'), /account changed/)
  assert.deepEqual(sent, [])
  assert.deepEqual(hub.phoneQueue(key).messages, ['Work only'])
  login = claude('work')
  await hub.held(key, 'send')
  assert.deepEqual(sent, ['Work only'])
})

test('the terminal handoff uses the isolated profile even in a shell with provider overrides', () => {
  const profile = { agent: 'claude', directory: "Work's folder" }
  const shell = { ...process.env, ANTHROPIC_API_KEY: 'test-only', CLAUDE_CONFIG_DIR: 'previous' }
  const posix = profileCommand(profile, 'claude attach session', false)
  assert.match(posix, /^env -u ANTHROPIC_API_KEY /)
  assert.ok(posix.endsWith("CLAUDE_CONFIG_DIR='Work'\"'\"'s folder' claude attach session"))
  if (process.platform !== 'win32') {
    const text = profileCommand(profile, 'printenv CLAUDE_CONFIG_DIR', false)
    assert.equal(execFileSync('sh', ['-c', text], { env: shell, encoding: 'utf8' }).trim(), profile.directory)
    return
  }
  const command = profileCommand(profile, "if ($env:ANTHROPIC_API_KEY -or $env:CLAUDE_CONFIG_DIR -ne 'Work''s folder') { throw 'wrong profile' }")
  assert.doesNotMatch(command, /test-only/)
  const verify = command + "; if ($env:ANTHROPIC_API_KEY -ne 'test-only' -or $env:CLAUDE_CONFIG_DIR -ne 'previous') { exit 2 }"
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', "$ErrorActionPreference = 'Stop'; " + verify],
    { env: shell, windowsHide: true, stdio: 'pipe' })
})
