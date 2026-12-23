// What a host reports to the phones and computers of its group, over the Cloudflare test relay: the Codex choice a controller can
// answer, the conversations a phone or a computer reads (long replies, earlier messages, cursors, usage), and what stays out of a
// report (sessions outside the shared folder, terminal sessions Togle only watches, secrets).
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { Tasks, cloudflareWorld, memoryStore, observeNotes, shareFolder, signedIn, until } from './host-harness.mjs'
import { NO_GROUPS, PhoneMessageNotDispatched, ReportSessionChanged, decodeSessionReport, fillRecentReport, isSessionPage, isSessionPageQuery, shareTasks, taskReportTime } from './.build/togle.mjs'

/** What the agents of a beta host say about a conversation when a phone or a computer opens it. Tests replace what they check. */
const conversations = (tasks, extra = {}) => ({
  detail: async key => ({ task: tasks.tasks.find(item => item.key === key), log: [] }),
  history: async () => null,
  model: async () => null,
  usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
  limits: () => [],
  ...extra
})

test('earlier session pages accept file times from older hosts without relaxing report clocks', () => {
  const catalog = 'x'.repeat(43)
  const query = { kind: 'session-page', catalog }
  const [task] = shareTasks(new Tasks().tasks)
  const next = { key: task.key, updatedAt: Date.now() + 0.25 }
  const page = { ...query, tasks: [{ ...task, ...next }], next }
  assert.equal(isSessionPage(page, query), true)
  assert.equal(isSessionPageQuery({ ...query, after: next }), true)
  assert.equal(taskReportTime(next.updatedAt), false)
  assert.equal(isSessionPage(page, { ...query, after: next }), false)
  for (const updatedAt of [-1, NaN, Infinity, 8.64e15 + 1, '1']) {
    assert.equal(isSessionPageQuery({ ...query, after: { ...next, updatedAt } }), false)
  }
})

test('a busy host keeps pending decisions and active work ahead of newer idle sessions at the list limit', () => {
  const [waiting, working] = new Tasks().tasks
  const now = Date.now()
  const idle = Array.from({ length: 45 }, (_, index) => ({
    ...working, key: 'idle-' + index, state: 'idle', updatedAt: now - index
  }))
  const tasks = [...idle, { ...waiting, updatedAt: now - 8 * 86_400_000 }, { ...working, updatedAt: now - 1_000 }]
  const shared = shareTasks(tasks, now)
  assert.equal(shared.length, 40)
  assert.ok(shared.some(task => task.key === waiting.key))
  assert.ok(shared.some(task => task.key === working.key))
  assert.ok(!shared.some(task => task.key === 'idle-38'))
})

test('desktop session sharing follows the Agents list across projects and loads earlier sessions in bounded pages', { timeout: 20_000 }, async t => {
  const notes = observeNotes(t)
  const held = Promise.withResolvers()
  let holdFor
  let delayed
  const { device, add } = await cloudflareWorld(t, {
    deliver(box, forward, reply) {
      const note = notes(box)
      if (box.to === holdFor && note?.kind === 'phone-report' && note.report?.kind === 'session-page') {
        delayed = forward
        held.resolve()
      } else forward()
      reply()
    }
  })
  t.after(() => delayed?.())
  const tasks = new Tasks()
  const base = tasks.tasks[1]
  const at = Date.now()
  const earlier = Array.from({ length: 32 }, (_, index) => ({
    ...base, key: `claude:older-${index}`, id: `older-${index}`, folder: path.resolve('another-project'),
    // A saved Claude session gets the transcript's fractional file time. Include ties across the page boundary.
    state: 'idle', updatedAt: at - 15 * 86_400_000 - (index + 1) / 4
  }))
  const recent = [
    { ...base, folder: '' },
    { ...tasks.tasks[2], folder: path.resolve('another-project') }
  ]
  const hidden = ['archived', 'removed'].map(state => ({ ...base, key: `claude:${state}`, folder: path.resolve(state) }))
  tasks.tasks = [...recent, ...earlier, ...hidden]
  const visibility = { 'claude:archived': 'archived', 'claude:removed': 'removed' }
  tasks.groups = { get: () => ({ ...NO_GROUPS, visibility }) }
  tasks.status = async () => [{ runner: 'codex', name: 'Codex', installed: true }]
  tasks.phone = conversations(tasks, {
    history: async () => ({ entries: [{ id: 1, at, kind: 'agent', text: 'An earlier conversation' }] }),
    usage: async () => ({ kind: 'tokens', period: '7d', total: 34 }),
    limits: () => [{ label: 'Weekly', usedPercent: 17 }]
  })
  const host = await device('Sharing computer', 'computer', { account: signedIn('token-all-sessions'), tasks })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the sharing computer')
  const desktop = await device('Other computer')
  const phone = await device('Phone', 'phone')
  await add(host, desktop)
  await add(host, phone)
  const hostId = host.state().me.device
  const view = viewer => viewer.remoteTasks().find(report => report.device === hostId)
  assert.equal(host.state().sharedFolder, undefined)
  for (const viewer of [desktop, phone]) {
    await until(() => view(viewer)?.sessionCatalog?.more, 'the shared session catalog')
    assert.deepEqual(view(viewer).tasks.map(task => task.key), recent.map(task => task.key))
    await viewer.loadMoreSessions(hostId)
    assert.equal(view(viewer).tasks.length, recent.length + 30)
    assert.ok(view(viewer).tasks.slice(recent.length).every(task => Number.isSafeInteger(task.updatedAt)), 'older viewers accept the page')
    assert.equal(view(viewer).sessionCatalog.more, true)
  }
  const older = earlier[0].key
  assert.equal((await desktop.readSession(hostId, older)).activity[0].text, 'An earlier conversation')
  assert.equal((await phone.readPhoneReport(hostId, { kind: 'session', task: older })).activity[0].text, 'An earlier conversation')
  assert.equal(view(phone).agentUsage, true)
  assert.equal(view(phone).canAct, false)
  const usage = await phone.readPhoneReport(hostId, { kind: 'usage' })
  assert.equal(usage.agents.find(agent => agent.runner === 'codex').usage.limits[0].usedPercent, 17)
  await desktop.loadMoreSessions(hostId)
  assert.deepEqual(new Set(view(desktop).tasks.map(task => task.key)), new Set([...recent, ...earlier].map(task => task.key)))
  assert.equal(view(desktop).sessionCatalog.more, false)

  holdFor = phone.state().me.device
  const catalog = view(phone).sessionCatalog.id
  const loading = assert.rejects(phone.loadMoreSessions(hostId), /unavailable/i)
  await held.promise
  visibility[older] = 'archived'
  host.tasksChanged(true)
  await until(() => view(phone)?.sessionCatalog?.id !== catalog, 'the updated session list')
  await loading
  delayed()
  delayed = undefined
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: older }), /unavailable/i)
  assert.deepEqual(view(phone).tasks.map(task => task.key), recent.map(task => task.key))
  holdFor = undefined
  await phone.loadMoreSessions(hostId)
  assert.ok(!view(phone).tasks.some(task => task.key === older))
})

test('enabling one device on a paused desktop keeps the other devices view-only', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks()
  tasks.phone = conversations(tasks)
  tasks.phoneMessage = async () => 'sent'
  const store = memoryStore()
  const host = await device('Previously paused computer', 'computer', { account: signedIn('token-control-migration'), tasks, store })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the managing computer')
  const laptop = await device('Laptop')
  const spare = await device('Spare computer')
  await add(host, laptop, true)
  await add(host, spare, true)
  await host.setActOnThis(true)
  await host.setActOnThis(false)
  const setting = peer => host.state().devices.find(device => device.device === peer.state().me.device)
  assert.equal(setting(laptop).remoteControl, false)
  assert.equal(setting(spare).remoteControl, false)
  const laptopId = laptop.state().me.device
  await host.setChatAccess(laptopId, false)
  const write = store.write
  const blocked = t.mock.method(store, 'write', async (name, value) => {
    if (name === 'reach-control-access') throw new Error('Storage unavailable')
    await write(name, value)
  })
  await assert.rejects(host.setDeviceControl(laptopId, true), /Storage unavailable/)
  assert.equal(setting(laptop).remoteControl, false)
  assert.equal(setting(laptop).chatReplies, false)
  blocked.mock.restore()
  await host.setDeviceControl(laptopId, true)
  assert.equal(setting(laptop).remoteControl, true)
  assert.equal(setting(laptop).chatReplies, true)
  assert.equal(setting(spare).remoteControl, false)
  const id = host.state().me.device
  const task = tasks.tasks[0].key
  await until(() => laptop.remoteTasks().find(host => host.device === id)?.canAct, 'the new per-device grant')
  await until(() => spare.remoteTasks().some(host => host.device === id && host.online && host.canAct === false), 'the spare computer’s view-only report')
  await assert.rejects(spare.act(id, { what: 'stop', task }), /view.only/i)
  await laptop.act(id, { what: 'stop', task })
  assert.deepEqual(tasks.done, [['stop', task]])
  await host.setDeviceControl(laptopId, false)
  assert.equal(setting(laptop).remoteControl, false)
  assert.equal(setting(laptop).chatReplies, false)
  await until(() => laptop.remoteTasks().some(host => host.device === id && host.canAct === false), 'the revoked control grant')
})

test('paired computers control each other and phones can answer a current Codex choice in a visible session', async t => {
  const { device, add } = await cloudflareWorld(t)
  const tasks = new Tasks()
  const task = tasks.tasks[0]
  task.folder = path.resolve(task.folder)
  const [command] = task.pending
  const question = { id: 'rpc-1', kind: 'question', codexInputId: 'one-live-question', questions: [
    { id: 'color', text: 'Which color?', options: ['Blue', 'Green'], secret: false, free: false }
  ], offersAlways: false }
  task.pending = [question, command]
  tasks.tasks.push({ ...task, key: 'codex:archived', folder: path.join(task.folder, 'other'), pending: [question] })
  tasks.tasks.push({ ...task, key: 'codex:command', pending: [command] })
  tasks.groups = { get: () => ({ ...NO_GROUPS, visibility: { 'codex:archived': 'archived' } }) }
  const answerChoice = (owned, key, request, choice) => {
    const current = owned.tasks.find(item => item.key === key && item.pending.some(pending => pending.codexInputId === request))
    if (!current) throw new Error('That Codex question is no longer available.')
    owned.done.push([key, request, choice])
    current.pending = current.pending.filter(pending => pending.codexInputId !== request)
  }
  tasks.replyChoice = (...args) => answerChoice(tasks, ...args)
  // A beta host's agents always report their conversations, so a phone gets session summaries and the choices inside them.
  // (The old test ran a host whose agents had no `phone` reader: a phone was then shown only the Codex questions.)
  tasks.phone = conversations(tasks)
  const otherTasks = new Tasks()
  const otherTask = otherTasks.tasks[0]
  otherTask.folder = path.resolve(otherTask.folder)
  const otherQuestion = { ...question, codexInputId: 'other-live-question' }
  otherTask.pending = [otherQuestion]
  otherTasks.replyChoice = (...args) => answerChoice(otherTasks, ...args)
  otherTasks.phone = conversations(otherTasks)
  const host = await device('Pilot PC', 'computer', { account: signedIn('token-pilot'), tasks })
  await host.connectAccount()
  await until(() => host.state().standing === 'member', 'the pilot host')
  await shareFolder(host, task.folder)
  const other = await device('Other PC', 'computer', { tasks: otherTasks })
  await shareFolder(other, otherTask.folder)
  const spare = await device('Spare PC', 'computer', {})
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
  const visible = tasks.tasks.filter(item => item.key !== 'codex:archived').map(item => item.key)
  assert.deepEqual(tasksOn(phone, hostId).map(item => item.key), visible)
  assert.deepEqual(tasksOn(phone, hostId).find(item => item.key === task.key), {
    key: task.key, title: task.title, agent: 'Codex', folder: 'infra', state: 'waiting', line: '',
    pending: [request], mine: true, commandsRunning: false, updatedAt: task.updatedAt
  })
  assert.deepEqual(tasksOn(phone, hostId).find(item => item.key === 'codex:command').pending, [])
  assert.equal(report(phone, hostId).phoneReports, true, 'a beta host shares its conversations with phones')
  assert.equal(report(phone, hostId).canAct, true)
  for (const what of ['refuse', 'stop', 'end-commands', 'allow']) {
    // Stop is a Chat control of a phone, so it needs the Chat grant that this phone was not given.
    await assert.rejects(phone.act(hostId, { what, task: task.key, request: command.id }), what === 'stop' ? /turned off Chat replies/ : /only select an answer/)
  }
  assert.deepEqual(await until(() => requestOn(other, hostId)?.choices && requestOn(other, hostId), 'listed choices on the other computer'), request)
  assert.deepEqual(await until(() => requestOn(host, otherId)?.choices && requestOn(host, otherId), 'the first computer sees the other one’s question'), { ...request, id: otherQuestion.codexInputId })
  assert.equal(tasksOn(other, hostId).find(item => item.key === task.key).pending[1].command, command.command)
  assert.ok(!tasksOn(other, hostId).some(item => item.key === 'codex:archived'))
  const spareId = spare.state().me.device
  const spareReport = await until(() => report(other, spareId)?.online && report(other, spareId), 'a paired computer before its first task report')
  assert.equal(spareReport.at, 0)
  assert.deepEqual(spareReport.tasks, [])
  assert.equal(report(phone, spareId), undefined)
  const act = { what: 'reply-choice', task: task.key, request: request.id, choice: 1 }
  await until(() => phone.state().devices.some(device => device.device === spareId && device.online), 'the phone sees the spare computer')
  await assert.rejects(phone.act(spareId, act), /view-only access/)
  await spare.stop()
  await until(() => report(other, spareId)?.online === false, 'the spare computer stays in the list when offline')
  await assert.rejects(phone.act(otherId, act), /no longer available/)
  await host.setActOnThis(false)
  await assert.rejects(phone.act(hostId, act), /doesn’t take answers/)
  await assert.rejects(other.act(hostId, act), /doesn’t take answers/)
  // Changed: the phone keeps the summaries of the sessions (it reads them), but the question and the right to answer go.
  await until(() => report(phone, hostId)?.canAct === false && !requestOn(phone, hostId), 'the phone to lose the question')
  assert.deepEqual(tasksOn(phone, hostId).map(item => [item.key, item.pending]), visible.map(key => [key, []]))
  await until(() => report(other, hostId)?.canAct === false && !requestOn(other, hostId)?.choices, 'the other desktop sees view-only access')
  await host.setActOnThis(true)
  await until(() => requestOn(phone, hostId)?.choices && requestOn(other, hostId)?.choices, 'both controllers see the choices again')
  for (const choice of [-1, 2, 'Green']) await assert.rejects(other.act(hostId, { ...act, choice }), /Select one/)
  await assert.rejects(other.act(hostId, { ...act, task: 'codex:archived' }), /no longer available/)
  await assert.rejects(other.act(hostId, { ...act, request: question.id }), /no longer available/)
  assert.deepEqual(tasks.done, [])
  await other.act(hostId, act)
  await host.act(otherId, { ...act, request: otherQuestion.codexInputId, choice: 0 })
  // Changed: the answered session stays in the phone's list without its question.
  await until(() => !requestOn(phone, hostId), 'the answered question to disappear from the phone')
  await assert.rejects(phone.act(hostId, act), /no longer available/)
  assert.deepEqual(tasks.done, [[task.key, request.id, 1]])
  assert.deepEqual(otherTasks.done, [[otherTask.key, otherQuestion.codexInputId, 0]])
  assert.equal(host.state().acted[0].name, 'Other PC')
  assert.equal(other.state().acted[0].name, 'Pilot PC')

  const appSignIn = 'https://chatgpt.com/apps/slack/asdk_app_'+'a'.repeat(32)
  const fresh = { ...question, codexInputId:'fresh-question', appSignIn, questions:[
    {id:'sign-in',text:'Sign in to Slack on ChatGPT to use it in Codex.',options:['I’ve signed in','Skip'],secret:false,free:false}
  ] }
  task.yolo = {enabled:true,version:'yolo-on'}
  task.pending = [fresh, command]
  host.tasksChanged()
  await until(() => requestOn(phone, hostId)?.id === fresh.codexInputId && requestOn(other, hostId)?.id === fresh.codexInputId, 'the next question on both devices')
  for (const receiver of [phone,other]) {
    const prompt = requestOn(receiver,hostId)
    assert.equal(prompt.appSignIn,appSignIn)
    assert.deepEqual(prompt.choices,['I’ve signed in','Skip'])
    const mode = tasksOn(receiver,hostId).find(t=>t.key===task.key).yolo
    assert.equal(mode?.enabled,true)
    if (receiver===phone) assert.equal(mode.token,undefined,'no terminal grant for this phone')
  }
  assert.equal(tasks.done.length,1,'the sign-in stays open with YOLO on')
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

test('Linux phone reports are limited to managed sessions in the opted-in folder', async t => {
  // What the host sent to the others, by the number of the read it answers: the reports as they are sealed, before the phone's own
  // decoding. A host answers a read it refuses with a note that has no report. The phone's own Reach seals its notes with its own
  // copy of the channel, so only what the host and the computers send is seen here.
  const readNote = observeNotes(t)
  const replies = new Map()
  const { device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note?.kind === 'phone-report') replies.set(note.n, note.report)
      forward()
      reply()
    }
  })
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
    account: signedIn('token-reports'), tasks, store
  }
  const manager = await device('Managing computer', 'computer', { account: hostOptions.account })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the managing computer')
  const host = await device('Reports server', 'server', hostOptions)
  await add(manager, host)
  await host.setSharedFolder(task.folder)
  await host.setActOnThis(false)
  const phone = await device('Reports phone', 'phone')
  const laptop = await device('Reports laptop', 'computer')
  await add(manager, phone)
  await add(manager, laptop)
  await host.setControlAccess(phone.state().me.device, true)
  await host.setChatAccess(phone.state().me.device, true)
  const hostId = host.state().me.device
  const report = await until(() => phone.remoteTasks().find(peer => peer.phoneReports && peer.device === hostId), 'the phone’s report capability')
  assert.equal(report.canAct, false)
  // The phone's list does not carry the host's change-report flag: its own Reach says whether it asks for reports as changes.
  assert.equal(phone.queuesPhoneReports(hostId), true)
  assert.deepEqual(report.tasks.map(item => [item.key, item.line, item.pending]), [[task.key, '', []], [hermes.key, '', []]])
  const changedAt = task.updatedAt + 1
  task.updatedAt = changedAt
  host.tasksChanged()
  const streaming = setInterval(() => host.tasksChanged(), 80)
  try {
    await until(() => phone.remoteTasks().find(peer => peer.device === hostId)?.tasks
      .some(item => item.key === task.key && item.updatedAt === changedAt), 'session updates during continuous output', 3500)
  } finally { clearInterval(streaming) }
  const laptopView = await until(() => laptop.remoteTasks().find(peer => peer.device === hostId && peer.desktopReports), 'the laptop to receive the shared conversations')
  assert.equal(laptopView.phoneReports, undefined)
  assert.equal(laptopView.desktopReports, true, 'a beta host shares its conversations with computers too')
  // The plain reads below go through the phone's own `readPhoneReport`, so what is checked is what the phone shows. The reads made by
  // hand (`read`, sent with the phone's channel, answered by the host's note as it was sealed) are those the phone would not make:
  // sessions its list does not offer (the host's own refusal), and the cursors, tokens, older pages and queue tokens that its app
  // builds itself, where the wire report (positions, deltas, 'unchanged') is what the old test asserted.
  const send = (sender, n, query) => sender.send(hostId, { kind: 'phone-read', n, at: Date.now(), query })
  const read = async (n, query) => {
    await send(phone, n, query)
    await until(() => replies.has(n), `the report ${n}`)
    return replies.get(n)
  }
  assert.equal(await read('outside', { kind: 'session', task: outside.key }), undefined)
  assert.equal(await read('observed', { kind: 'session', task: observed.key }), undefined)
  // The phone's own checks stop these before they are sent.
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: outside.key }), /unavailable/)
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: observed.key }), /unavailable/)
  await send(laptop, 'computer', { kind: 'session', task: task.key })
  const result = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key })
  assert.equal(result.model, 'GPT 6.2 Sol · high · Fast')
  assert.deepEqual(result.activity, [
    { kind: 'you', text: 'Check the release' },
    { kind: 'work', text: '1 step: ran 1 command' },
    { kind: 'agent', text: 'A session token could expire. DB_PASSWORD=•••• REGION=eu' },
  ])
  assert.deepEqual(result.usage.readings, ['123 tokens'])
  assert.deepEqual((await phone.readPhoneReport(hostId, { kind: 'usage' })).agents, [], 'a phone reads usage only with its Usage grant')
  await host.setUsageAccess(phone.state().me.device, true)
  const measured = await phone.readPhoneReport(hostId, { kind: 'usage' })
  assert.deepEqual(measured.agents.map(agent => agent.runner), ['codex', 'hermes'])
  assert.deepEqual(measured.agents[0].usage.readings, ['567 tokens · Last 7 days'])
  assert.equal(measured.agents[0].usage.limits[0].usedPercent, 32)
  assert.match(measured.agents[1].usage.readings[0], /^OpenAI subscription · 456 tokens$/)
  assert.match(measured.agents[1].usage.readings[1], /^Kimi API · /)
  assert.deepEqual(details, [task.key], 'the computer’s read that is not a Chat read opened no conversation')
  assert.equal(replies.has('computer'), false, 'a computer gets no answer to a read that is not a Chat read')
  assert.deepEqual(meter, [['codex', task.id], ['codex', undefined], ['hermes', undefined]])
  const message = '## Results\n\n' + 'Each check passed. '.repeat(90).trimEnd()
  log.push({ id: 4, at, kind: 'agent', text: message })
  const chat = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' })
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
  const earlier = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key })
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

  const hermesChat = await phone.readPhoneReport(hostId, { kind: 'session', task: hermes.key, view: 'chat' })
  assert.deepEqual(hermesChat.activity, [
    { ...hermesPrompt, id: 101, delivery: 'delivered' },
    hermesReply,
  ])
  hermesHistory = []
  const startingHermes = await phone.readPhoneReport(hostId, { kind: 'session', task: hermes.key, view: 'chat' })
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
  const forwarding = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' })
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
  await host.stop()
  await until(() => !phone.state().devices.find(item => item.device === hostId)?.online, 'the host to disconnect')
  const restarted = await device('Reports server', 'server', hostOptions)
  assert.equal(restarted.state().me.device, hostId)
  await until(() => phone.remoteTasks().some(peer => peer.device === hostId && peer.online && peer.canAct), 'the restarted host')
  assert.equal(await phone.act(hostId, messageAct), 'queued')
  await assert.rejects(phone.act(hostId, uncertain), /Delivery could not be confirmed/)
  await assert.rejects(phone.act(hostId, { ...messageAct, id: 'd'.repeat(24), createdAt: Date.now() - 2 * 86_400_000 }), /too old to retry/)
  assert.equal(messages.length, 3)
})

test('opening another remote Chat can finish while the previous conversation is still loading', async t => {
  // The reports the host sealed for each reader, in the order it sent them. A reader sends its reads by hand so that a read can be
  // held at the host: the reply to each is read from the host's own notes.
  const readNote = observeNotes(t)
  const sent = []
  const { device, add } = await cloudflareWorld(t, {
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note?.kind === 'phone-report') sent.push({ to: box.to, n: note.n, report: note.report })
      forward()
      reply()
    }
  })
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
  const host = await device('Chat host', 'computer', { account: signedIn('token-chat-reads'), tasks })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the Chat host')
  await shareFolder(host, earlier.folder)
  const hostId = host.state().me.device

  for (const role of ['computer', 'phone']) {
    await t.test(role, async t => {
      const reader = await device('Chat reader', role)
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
      const readerId = reader.state().me.device
      const answers = () => sent.filter(answer => answer.to === readerId)
      const replies = { has: n => answers().some(answer => answer.n === n), get: n => answers().find(answer => answer.n === n)?.report,
        keys: () => answers().map(answer => answer.n) }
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
      assert.deepEqual(replies.keys(), ['opened', 'earlier', 'earlier-again'])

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
  const { device, add } = await cloudflareWorld(t)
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
  t.after(() => release.resolve())
  tasks.phone = {
    detail: async () => ({ task, log: [{ id: 1, kind: 'agent', at, text: 'Short live copy' }] }),
    history: async () => { start.resolve(); await release.promise; return { entries: saved } },
    usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
    model: async () => null,
    limits: () => [],
  }
  const host = await device('Chat history host', 'computer', {
    account: signedIn('token-reports'), tasks
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the Chat history host')
  await shareFolder(host, task.folder)
  const phone = await device('Android reader', 'phone')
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

test('Linux terminal history and agent usage are explicit read-only grants for phones', async t => {
  const { device, add } = await cloudflareWorld(t)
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
  t.after(() => release.resolve())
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
  const manager = await device('Managing computer', 'computer', { account: signedIn('token-beta') })
  await manager.connectAccount()
  await until(() => manager.state().connection === 'on', 'the managing computer')
  const host = await device('Linux sharing host', 'server', { tasks })
  await add(manager, host)
  await host.setSharedFolder(folder)
  const phone = await device('View-only Android reader', 'phone')
  await add(manager, phone)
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
  assert.deepEqual(report.agents[0].usage.measured, {kind:'tokens',period:'7d',total:34}, 'an authorized phone can add the exact measurement')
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

  assert.equal(host.state().sharedFolder, folder)
  assert.deepEqual(snapshot().tasks, [])
  await host.setSharedFolder(folder, { includeSubfolders: true, includeTerminal: true, includeTerminalHistory: true })
  const observed = await until(() => snapshot()?.tasks[0], 'the observed session')
  assert.deepEqual(snapshot().tasks.map(item => item.key), [task.key, nested.key])
  assert.equal(observed.canRead, true)
  assert.equal(observed.canSend, undefined)
  const chat = await phone.readPhoneReport(hostId, { kind: 'session', task: task.key, view: 'chat' })
  assert.equal(chat.activity[0].text, 'Saved terminal reply')
  assert.deepEqual(chat.usage.readings, ['12 tokens'])
  assert.deepEqual(chat.usage.limits, [])
  await host.setSharedFolder(folder)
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
  const visibility = { [outside.key]: 'archived', [observed.key]: 'removed' }
  tasks.groups = { get: () => ({ ...NO_GROUPS, visibility }) }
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
  // What goes between the host and the reading desktop, as the devices sealed it: the reports the host sent (by the number of the
  // read they answer, and the last one about this task) and the last question the desktop asked about this task.
  const readNote = observeNotes(t)
  const replies = new Map()
  let readerId, reportOnWire, queryOnWire
  // The hosted relay refuses a device that was removed from its group; this one does the same for the devices named here.
  const removed = new Set()
  const { relay, device, add } = await cloudflareWorld(t, {
    decline: member => removed.has(member.device) ? { error: 'This device was removed.' } : undefined,
    deliver: (box, forward, reply) => {
      const note = readNote(box)
      if (note?.kind === 'phone-report' && box.to === readerId) {
        replies.set(note.n, note.report)
        if (note.report?.task === task.key) reportOnWire = note.report
      }
      if (note?.kind === 'phone-read' && box.from === readerId && note.query?.task === task.key) queryOnWire = note.query
      forward()
      reply()
    }
  })
  const host = await device('Desktop reports host', 'computer', {
    account: signedIn('token-desktop-reports'), tasks
  })
  await host.connectAccount()
  await until(() => host.state().connection === 'on', 'the desktop report host')
  await host.setSharedFolder(task.folder)
  await host.setActOnThis(false)
  const other = await device('Desktop report reader', 'computer', { timing: () => {} })
  readerId = other.state().me.device
  const phone = await device('Phone reader', 'phone')
  await add(host, other)
  await add(host, phone)
  const hostId = host.state().me.device
  const shared = await until(() => other.remoteTasks().find(peer => peer.device === hostId && peer.desktopReports), 'the shared desktop session')
  assert.equal(shared.canAct, false)
  assert.equal(shared.phoneReports, undefined)
  // Both devices can read the visible conversation. Reads for archived and removed sessions fail on the client and host.
  await until(() => phone.remoteTasks().find(peer => peer.device === hostId)?.phoneReports, 'the phone to receive the shared sessions')
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: observed.key }), /unavailable/)
  await assert.rejects(phone.readPhoneReport(hostId, { kind: 'session', task: outside.key }), /unavailable/)
  await assert.rejects(other.readSession(hostId, observed.key), /not sharing/)
  await assert.rejects(other.readSession(hostId, outside.key), /not sharing/)
  // The host refuses them too when a read is made by hand (the computer's own check is skipped): it answers with no report.
  for (const [n, key] of [['hand-observed', observed.key], ['hand-outside', outside.key]]) {
    await other.send(hostId, { kind: 'phone-read', n, at: Date.now(), query: { kind: 'session', task: key, view: 'chat' } })
    await until(() => replies.has(n), `the host's answer to ${n}`)
    assert.equal(replies.get(n), undefined)
  }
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
  const original = log.slice()
  log.splice(1, 2, { ...log[2], text: 'Updated layout check' }, { id: 4, at, kind: 'agent', text: 'Ready for review' })
  const reading = Promise.withResolvers(), reply = Promise.withResolvers()
  t.after(() => reply.resolve())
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
  await until(() => !host.reporting.has(`${other.state().me.device}:session`), 'the host to finish the previous reply')
  await other.send(hostId, { kind: 'phone-read', n: nonce, at: Date.now(), query: { kind: 'session', task: task.key, view: 'chat' } })
  const legacy = await until(() => replies.get(nonce), 'the reply to a desktop without long replies')
  assert.equal(legacy.history.cursor, undefined)
  assert.ok(legacy.activity.every(entry => entry.text.length <= 6_000))
  assert.ok(legacy.activity.at(-1).text.endsWith(nextStep), 'an older desktop still gets the next step')
  nonce = 'legacy-desktop-cursor'
  await other.send(hostId, { kind: 'phone-read', n: nonce, at: Date.now(), query: { kind: 'session', task: task.key, view: 'chat', since } })
  const legacyDelta = await until(() => replies.get(nonce), 'the reply to a desktop using string cursors')
  assert.equal(legacyDelta.history.delta, true)
  assert.ok(legacyDelta.history.cursor.every(entry => typeof entry === 'string'))
  assert.equal(legacyDelta.history.token, undefined)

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
  // The host checks current visibility even while the reader still has the previous session list.
  visibility[task.key] = 'archived'
  await assert.rejects(other.readSession(hostId, task.key), /conversation is unavailable/)
  assert.equal(details.length, readsBeforeScopeChange)
  removed.add(readerId)
  await host.remove(readerId)
  assert.equal(host.state().devices.some(item => item.device === readerId), false)
  await until(() => !relay.members.has(readerId), 'the relay to disconnect the removed reader')
  // Changed: the hosted relay tells the removed device on its open connection and closes it, so the reader is not set to 'removed'
  // by a note: it is refused for good and shows why, and from then on it reads nothing.
  await until(() => other.state().problem === 'The managing computer removed this device.' && other.state().link === 'refused', 'the reader to be told it was removed')
  await assert.rejects(other.readSession(hostId, task.key), /not sharing/)
})
