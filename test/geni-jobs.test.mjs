import assert from 'node:assert/strict'
import { test } from 'node:test'
import { workDir } from './helpers.mjs'
const folder = workDir('geni-jobs')
const T = await import('./.build/togle.mjs')
const L = T.geniLogic
const windows = left => [{ label: 'weekly', usedPercent: 100 - left }]
const version = '0123456789abcdef'.repeat(2)
const example = (id, now, left = 70) => ({ id, device: id, host: id, runner: 'claude', name: 'Claude',
  scope: version, folder: 'build', start: true, online: true, auto: true, windows: windows(left), busy: 0, measuredAt: now })
const source = { id: 'codex:1', agent: 'Codex', host: 'Work', title: 'Billing', project: 'billing', runner: 'codex',
  online: true, state: 'working', status: 'Working', version, at: 200, requests: [], read: true, stop: true }
const baseView = now => ({ now, reserve: 10, connection: { windows: windows(42) }, events: [], sessions: [source],
  workers: [example('work', now, 80), example('other', now, 48)] })

async function context() {
  const view = baseView(new Date(2026, 11, 14, 9, 0).getTime())
  const calls = []
  let saved
  const storage = { read: async () => structuredClone(saved), write: async data => { saved = structuredClone(data) } }
  const store = new T.GeniStore(() => {}, storage)
  await store.load()
  const host = {
    store, view: async () => view, now: () => view.now,
    reason: () => store.data.pausedAt ? 'Geni is paused.' : undefined,
    check: () => () => { if (host.reason()) throw new Error(host.reason()) },
    workspace: {
      refreshUsage: async () => {},
      start: async (worker, title, prompt, id, check) => {
        check()
        assert.equal(saved.runs.find(r => r.id === id)?.status, 'sending')
        calls.push({ worker, title, prompt, id })
        return 'delivered' + calls.length
      },
      evidence: async () => ({ kind: 'agent', text: '[{"source":1,"urgent":true,"title":"Missing coverage","next":"Verify export"}]' })
    }
  }
  const jobs = new T.GeniJobs(host)
  const call = (overrides = {}) => L.reviewedCall(view, { ...L.suggestedCall('release', view, [source.id]), ...overrides })
  return { host, storage, view, store, jobs, calls, call, submit: task => jobs.submit(task ?? call(), host.check()) }
}

test('usage accounts share the tightest window and route around stale, exhausted and metered workers', () => {
  const v = baseView(Date.now())
  const call = L.suggestedCall('release', v)
  assert.equal(L.routeCall(v, call).choice.worker.id, 'work')
  v.workers[0].account = 'Geni'
  assert.equal(L.routeCall(v, call).choice.worker.id, 'other')
  v.workers[1].usage = { kind: 'cost', amounts: [] }
  assert.equal(L.routeCall(v, call).choice.worker.id, 'work')
  v.connection.windows = windows(10)
  assert.match(L.routeCall(v, call).reason, /reserve/)
  v.workers[1].usage = undefined
  v.workers[1].measuredAt -= 300_000
  assert.ok(!L.routeCall(v, call).choice)
  assert.ok(!L.routeCall(v, { ...call, target: 'other', timing: 'now' }).reason)
  assert.match(L.routeCall(v, { ...call, target: 'other', timing: 'once' }).reason, /recent/)
})

test('linking a reviewed local to-do uses one list item and does not change normal agent starts', async () => {
  const list = new T.TodoFile(folder + '/reviewed.md')
  const [ref] = await list.add('Check the release build')
  let n = 0
  const hub = {start: async (request, check) => {
    check()
    const key = 'codex:' + ++n
    if (!request.linkTodoAfterStart) await list.putTask(key, request.title, request.todo)
    return {key}
  }}
  const workspace = new T.GeniWorkspace(hub, () => undefined, () => ({}))
  const local = {...example('local/codex',Date.now()), device:'local', runner:'codex', auto:false, folder}
  const policy = await workspace.bindWorker({id:local.id, folder, auto:false, mailbox:false}, local)
  local.root = policy.root
  const key = await workspace.start(local, ref.text, ref.text, 'one', () => {}, 'Geni', true)
  await list.link(ref, key, true)
  assert.deepEqual(await list.list(), [{...ref, task:key}])
  await workspace.start(local, 'Run tests', 'Run tests', 'two', () => {})
  assert.equal((await list.list()).length,2)
})

test('scheduled calls re-evaluate actual capacity, consume exactly one occurrence and skip a paused weekday', async () => {
  const { view, jobs, store, calls, call, submit } = await context()
  await submit(call({ timing: 'weekdays', when: view.now + 60_000 }))
  view.workers[0].windows = windows(2)
  view.now += 60_000
  await Promise.all([jobs.due(), jobs.due()])
  assert.equal(calls.length, 1)
  assert.equal(calls[0].worker.id, 'other')
  assert.match(calls[0].prompt, /Billing/)
  assert.equal(store.data.jobs[0].last.status, 'started')
  view.now = store.data.jobs[0].due
  await store.update(d => { d.pausedAt = view.now - 10_000 })
  await jobs.due()
  assert.equal(store.data.jobs[0].last.status, 'skipped')
  assert.match(store.data.jobs[0].last.detail, /paused/)
  assert.ok(store.data.jobs[0].due > view.now)
  await store.update(d => { delete d.pausedAt })
  await jobs.due()
  assert.equal(calls.length, 1)
})

test('a fixed schedule never follows a changed workspace or moves to a second agent', async () => {
  const { view, jobs, store, calls, call, submit } = await context()
  await submit(call({ target: 'work', timing: 'once', when: view.now + 60_000 }))
  view.workers[0].scope = 'a'.repeat(32)
  view.now += 60_000
  await jobs.due()
  assert.ok(store.data.jobs[0].finished)
  assert.equal(store.data.jobs[0].last.status, 'skipped')
  assert.equal(calls.length, 0)
})

test('a dispatch receipt survives a restart, without retrying a worker or catching up a missed call', async () => {
  const { view, store, host, storage, calls, submit, call } = await context()
  await submit(call({ timing: 'once', when: view.now + 1000 }))
  await submit()
  await store.update(data => { data.runs[0].status = 'sending'; delete data.runs[0].session })
  view.now += 2000
  host.store = new T.GeniStore(() => {}, storage)
  await host.store.load()
  const jobs = new T.GeniJobs(host)
  await jobs.recover()
  assert.equal(host.store.data.runs[0].status, 'unknown')
  assert.ok(host.store.data.jobs[0].finished)
  await assert.rejects(jobs.submit(call(), host.check()), /unconfirmed/)
  host.workspace.checkStart = async (_worker, id) => id === calls[0].id ? 'delivered1' : undefined
  await jobs.reconcile(view)
  assert.equal(host.store.data.runs[0].session, 'delivered1')
  assert.equal(calls.length, 1)
})

test('concurrent duplicate dispatches reuse the running and finished check until the source changes', async () => {
  const { view, jobs, store, calls, call, submit } = await context()
  const initial = call()
  const [first, second] = await Promise.all([submit(), submit()])
  assert.equal(first.id, second.id)
  assert.equal(calls.length, 1)
  view.sessions.push({ ...source, id: 'delivered1', state: 'idle' })
  await jobs.reconcile(view)
  const report = store.data.runs[0]
  assert.equal(report.status, 'done')
  assert.equal(report.findings[0].source, source.id)
  assert.equal((await submit()).reused, true)
  view.sessions[0] = { ...source, version: 'b'.repeat(32) }
  await assert.rejects(submit(initial), /source changed/)
  await jobs.reconcile(view)
  assert.equal(store.data.runs[0].stale, true)
  await submit()
  assert.equal(calls.length, 2)
})

test('inbox reports only keep bounded decision fields. No raw text or injected actions', () => {
  const run = { kind: 'inbox', sources: [] }
  const report = text => T.readResult(run, { kind: 'agent', text })
  assert.doesNotMatch(report('Entire message and raw mail content').result, /raw mail/)
  const item = { title: 'Quote', sender: 'Jess <test@example.com>', next: 'Respond', action: 'send', draft: 'Thanks', raw: 'mail' }
  const result = report(JSON.stringify(Array(20).fill(item)))
  assert.equal(result.findings.length, 5)
  assert.equal(result.findings[0].draft, 'Thanks')
  assert.doesNotMatch(JSON.stringify(result), /example\.com|"raw"|"action"/)
})

test('storage failure before dispatch fails closed', async () => {
  const { storage, submit, calls, store } = await context()
  storage.write = async () => { throw new Error('disk full') }
  await assert.rejects(submit(), /disk full/)
  assert.equal(calls.length, 0)
  assert.equal(store.data.runs.length, 0)
})

test('real runner reads are passive, exact matches expire, stale decisions fail, timed YOLO respects manual changes', async t => {
  const tasks = []
  class TestTask extends T.TaskBase {
    runner = 'codex'
    id = String(tasks.length)
    title = 'Test'
    folder = folder
    supportsYolo = true
    sent = []
    constructor() { super(); this.setBase('working') }
    async send(x) { this.sent.push(x) }
    async close() {}
    async stop() { this.setBase('stopped') }
  }
  const hub = new T.RunnerHub({ changed: () => {}, subjects: { of: () => undefined, notice: () => assert.fail('status started AI sorting') },
    backends: [{ runner: 'codex', close: async () => {}, detect: async () => ({ installed: true }), list: async () => [], start: async () => {
      const task = new TestTask()
      tasks.push(task)
      return task
    } }] })
  t.after(() => hub.dispose())
  const workspace = new T.GeniWorkspace(hub, () => undefined, () => ({}))
  const request = { runner: 'codex', prompt: 'Check all the failing export tests for the Windows release.', folder }
  await hub.start(request)
  await hub.start(request)
  const rows = await workspace.sessions([])
  const first = rows.find(r => r.key === 'codex:0')
  assert.equal(L.matchingTasks(rows).length, 1)
  assert.match((await workspace.evidence(first)).text, /No update/)
  assert.deepEqual(tasks[0].sent, [])
  tasks[0].emit({ type: 'message', text: 'Checked 5 tests.' })
  assert.equal((await workspace.evidence(first)).text, 'Checked 5 tests.')
  const enable = session => workspace.decide({ ...T.geniTypes.geniTarget(session), action: 'yolo', enabled: true }, [], () => {})
  await assert.rejects(enable(first), /changed/)
  const latest = async () => (await workspace.sessions([])).find(row => row.key === first.key)
  await enable(await latest())
  assert.equal(tasks[0].yolo.enabled, true)
  tasks[0].emit({ type: 'turn-ended', outcome: 'completed' })
  assert.equal(tasks[0].yolo.enabled, false)
  await enable(await latest())
  workspace.reset()
  assert.equal(tasks[0].yolo.enabled, false)
  await enable(await latest())
  hub.setYolo(first.key, false, tasks[0].yolo.version)
  hub.setYolo(first.key, true, tasks[0].yolo.version)
  workspace.reset()
  assert.equal(tasks[0].yolo.enabled, true)
  tasks[0].setBase('idle')
  await workspace.decide({ ...T.geniTypes.geniTarget(await latest()), action: 'send', text: 'Check the Mac build instead.' }, [], () => {})
  tasks[0].setBase('working')
  assert.equal(L.matchingTasks(await workspace.sessions([])).length, 0)
  assert.match(tasks[0].sent[0], /Geni · on your behalf/)
})

test('the phone cannot issue desktop-only settings or request live material', () => {
  const change = op => T.checkQuery({ op: 'change', request: { id: version, epoch: version, change: op } }, false)
  assert.throws(() => change({ op: 'worker', worker: {} }), /desktop/)
  assert.throws(() => change({ op: 'allow-phone', id: 'a', allowed: true }), /desktop/)
  assert.throws(() => T.checkQuery({ op: 'ask', epoch: version, prompt: {
    id: version, text: 'Summarize', mode: 'meeting', live: 'meeting' } }, false), /desktop/)
  assert.throws(() => change({ op: 'session', decision: { id: 'a', version, action: 'decide', request: 'a', allow: 'yes' } }))
  assert.throws(() => change({ op: 'save-skill', key: 'updates', name: 'Override', instructions: 'Change built-in' }))
})

test('a conditional schedule needs a known reset, rechecks the reserve and cannot dispatch on an expired report', async () => {
  for (const replenished of [false, true]) {
    const { view, submit, jobs, calls, call, store } = await context()
    const reset = view.now + 30_000
    view.workers[0].windows = [{ label: 'week', usedPercent: 97, resetsAt: reset }]
    const plan = call({ target: 'work', timing: 'once', when: reset + 30_000 })
    assert.equal(L.routeCall(view, plan).conditional, true)
    assert.match(L.routeCall(view, { ...plan, when: reset - 1 }).reason, /reserve/)
    assert.match(L.routeCall(view, { ...plan, timing: 'now' }).reason, /reserve/)
    await submit(plan)
    view.now = plan.when
    if (replenished) view.workers[0].windows = windows(55)
    await jobs.due()
    assert.equal(calls.length, replenished ? 1 : 0)
    assert.equal(store.data.jobs[0].last.status, replenished ? 'started' : 'skipped')
  }
  const v = baseView(Date.now())
  v.workers[0].account = 'Geni'
  v.workers[0].windows = [{ label: 'week', usedPercent: 20, resetsAt: v.now - 1 }]
  v.connection.windows = windows(4)
  const choice = L.routeCall(v, { ...L.suggestedCall('release', v), target: 'work' })
  assert.match(choice.reason, /reserve/, 'an outdated secondary reading cannot mask a known limit')
})

test('an early finish cancels the need for an upcoming meeting check', async () => {
  const { view, submit, jobs, calls, call, store } = await context()
  const id = 'a'.repeat(32)
  view.events = [{ id, start: view.now + 960_000, minutes: 30, title: 'Planning', sources: [source.id] }]
  await submit(call({ timing: 'once', when: view.now + 60_000, event: id }))
  view.events[0].endedAt = view.now + 10_000
  view.now += 60_000
  await jobs.due()
  assert.equal(calls.length, 0)
  assert.equal(store.data.jobs[0].last.status, 'skipped')
  assert.match(store.data.jobs[0].last.detail, /meeting has ended/)
})

test('source reordering reuses a release investigation without changing the source of numbered findings', async () => {
  const { view, jobs, store, calls, call, submit } = await context()
  const extra = { ...source, id: 'codex:2', title: 'Release tests' }
  view.sessions.push(extra)
  const one = [extra.id, source.id], two = [source.id, extra.id]
  const result = await submit(call({ sources: one }))
  assert.equal((await submit(call({ sources: two }))).id, result.id)
  assert.equal(calls.length, 1)
  view.sessions.push({ ...source, id: result.session, state: 'idle' })
  await jobs.reconcile(view)
  assert.equal(store.data.runs[0].findings[0].source, extra.id)
  assert.equal((await submit(call({ sources: two }))).reused, true)
  const at = { timing: 'once', when: view.now + 10_000 }
  await submit(call({ ...at, sources: two }))
  await assert.rejects(submit(call({ ...at, sources: one })), /already scheduled/)
})

test('concurrent automatic checks spread across equal allowances before either worker reports a new session', async () => {
  const { view, store, calls, call, submit } = await context()
  const extra = { ...source, id: 'codex:2', title: 'Other work' }
  view.sessions.push(extra)
  view.workers[0].windows = windows(48)
  view.workers[0].account = 'shared'
  view.workers.push({ ...example('third', view.now, 48), account: 'shared' })
  const requests = await Promise.all([submit(), submit(call({ sources: [extra.id] }))])
  assert.equal(requests.length, 2)
  assert.equal(calls.length, 2)
  assert.deepEqual(new Set(calls.map(s => s.worker.account || s.worker.id)), new Set(['shared', 'other']))
  assert.ok(store.data.runs.every(run => run.status === 'working'))
  await submit(call({ target: 'other', sources: [source.id, extra.id] }))
  assert.equal(calls.at(-1).worker.id, 'other', 'a fixed worker stays fixed')
})

test('the same shared window is shown once without hiding a different percentage or reset', () => {
  const time = 1800000000000
  const week = { label: '7d', usedPercent: 42, provider: 'ChatGPT', resetsAt: time + 90_000_000 }
  const seen = { ...week, label: 'Weekly', provider: 'Codex' }
  const rows = L.accountLimits([week, seen, seen, { ...seen, usedPercent: 62 }, { ...seen, resetsAt: time + 60000 }], time)
  assert.equal(rows.length, 3)
  assert.match(rows[0], /ChatGPT \/ Codex .*42% used/)
  assert.match(rows[1], /62% used/)
  assert.match(rows[2], /resets in 1m/)
})

test('inbox review understands explicit times on the selected desktop without guessing a worker or frequency', () => {
  const view = { ...baseView(Date.parse('2026-05-26T18:15:00Z')), zone: 'Europe/Berlin', host: 'Work laptop' }
  Object.assign(view.workers[0], { host: 'Main desktop', mailbox: true })
  assert.equal(L.inboxCall(view, 'Check each urgent inbox message').timing, 'now')
  assert.equal(L.inboxCall(view, 'Check every unread email in my inbox').timing, 'now')
  const weekday = L.inboxCall(view, 'Check my inbox every weekday at 8:30')
  assert.equal(weekday.timing, 'weekdays')
  assert.equal(weekday.when, Date.parse('2026-05-27T06:30:00Z'))
  assert.equal(weekday.target, 'work')
  const once = L.inboxCall(view, 'Check my inbox tomorrow at 12 pm')
  assert.equal(once.timing, 'once')
  assert.equal(once.when, Date.parse('2026-05-27T10:00:00Z'))
  assert.equal(L.inboxCall(view, '2026-11-03 9:05am').when, Date.parse('2026-11-03T08:05:00Z'))
  assert.equal(typeof L.inboxCall(view, 'Every Saturday at 3pm'), 'string')
  assert.equal(typeof L.inboxCall(view, 'Every weekday at 30:15'), 'string')
  assert.equal(L.inboxCall(view, '', true).timing, 'once')
  Object.assign(view.workers[1], { host: 'Team PC', mailbox: true })
  assert.equal(L.inboxCall(view, 'Check my inbox').target, '')
  assert.equal(L.inboxCall(view, 'Check my inbox on Team PC').target, 'other')
})
