import assert from 'node:assert/strict'
import { test } from 'node:test'
import { workDir, call, completed, say, sse } from './helpers.mjs'
import electron from './electron.mjs'

workDir('geni-tools')
const { readSetting, settingPatch, geniSpeakers, speakerReview, GeniWorkspace, deviceReview, makeTools, GENI_OPERATIONS: operations, relevantOperations, ChatGPTProvider, CompatProvider, updateSettings } = await import('./.build/togle.mjs')
const names = Object.keys(operations)
const idOf = name => name.replaceAll('.', '_')

function setup(extra = {}) {
  const pending = { id: 'real-request', text: 'Run checks', kind: 'command', canDecide: true, canRefuse: true }
  const session = { id: 'local-id', key: 'key', version: '0123456789abcdef', agent: 'Codex', runner: 'codex', host: 'Desk', device: 'local',
    title: 'Release', line: 'Checking release', status: 'Running', state: 'working', project: 'App', online: true, send: true, stop: true,
    requests: [pending], yolo: { change: true, enabled: false } }
  const worker = { id: 'local/codex', name: 'Codex', host: 'Desk', device: 'local', runner: 'codex', online: true,
    start: true, auto: true, folder: 'App', windows: [], busy: 0, usage: { kind: 'tokens', total: 500 } }
  const view = { host: 'Desk', zone: 'Europe/Berlin', now: Date.parse('2026-05-26T18:15:00Z'), sessions: [session], workers: [worker],
    reserve: 10, connection: { tokens: {}, available: true, windows: [] }, calendars: [{ id: 'google', connected: true }],
    events: [{ id: 'e', version: 2, title: 'Team', minutes: 60, start: Date.parse('2026-05-28T18:00:00Z'), sources: [session.id], calendar: 'google', guests: [] }],
    activity: [], insights: [], todos: [{ line: 1, text: 'Publish' }], schedules: [{ id: 'j', version: 3, call: { kind: 'custom' } }],
    runs: [{ id: 'r', title: 'Mail', findings: [{ title: 'Deadline', next: 'Review' }] }], skills: [{ id: 's', key: 'test', instructions: 'Example', version: 1 }] }
  const nativeReads = []
  return { view, allowed: view.sessions, prompt: { text: 'What is new?', mode: 'agents' }, phone: false,
    workspace: { thread: async () => ({ rows: [] }), sessionUsage: async () => worker.usage }, check() {}, proposals: [], sources: new Set(),
    prep: () => [], nativeReads, native: async (name, fields) => { nativeReads.push({ name, fields }); return { name } }, ...extra }
}
function invoke(ctx, name, args) {
  const tool = makeTools(ctx, [name]).find(t => t.name === idOf(name))
  assert.ok(tool, name)
  return tool.run(args)
}

test('all operations are discoverable in the right mode, with strict individual schemas and no host-bound version inputs', () => {
  const manager = setup()
  const live = setup({ prompt: { text: '', mode: 'meeting', live: 'live' } })
  const catalog = new Map([...makeTools(manager, names), ...makeTools(live, names)].map(t => [t.name, t]))
  assert.ok(names.length >= 285)
  assert.equal(catalog.size, names.length)
  for (const name of names) {
    const ctx = operations[name][0] === 'Meeting' || ['voice.rename', 'voice.merge'].includes(name) ? live : manager
    const item = catalog.get(idOf(name))
    assert.ok(item, name)
    assert.ok(relevantOperations(name, ctx).includes(name), 'discovery for ' + name)
    assert.equal(item.parameters.type, 'object')
    assert.equal(item.parameters.additionalProperties, false)
    if (name !== 'device.update') assert.equal(item.parameters.properties.version, undefined, name)
    assert.equal(item.parameters.properties.revision, undefined, name)
    assert.equal(item.parameters.properties.listRevision, undefined, name)
    for (const field of item.parameters.required) assert.ok(Object.hasOwn(item.parameters.properties, field))
  }
  assert.equal(catalog.get('meeting_answerNotice').parameters.properties.choice.type, 'string')
  assert.equal(catalog.get('session_choose').parameters.properties.choice.type, 'integer')
  assert.equal(catalog.get('device_update').parameters.properties.version.type, 'string')
})

test('discovery is scoped, bounded and has no execution side effects', async () => {
  const ctx = setup({ phone: true })
  const tools = makeTools(ctx)
  assert.ok(tools.length <= 20)
  const search = tools.find(t => t.name === 'geni_find')
  assert.ok(!tools.some(t => t.name === 'calendar_sync'))
  await search.run({ query: 'calendar.sync' })
  assert.ok(tools.some(t => t.name === 'calendar_sync'))
  for (const name of ['device.invite', 'agent.signIn', 'meeting.transcript', 'geni.phones', 'call.read', 'dictation.history', 'settings.read']) {
    await search.run({ query: name })
    assert.ok(!tools.some(t => t.name === idOf(name)), name)
  }
  assert.ok(tools.length <= 36)
  assert.deepEqual(ctx.nativeReads, [])
  assert.deepEqual(ctx.proposals, [])
  assert.equal(JSON.parse(await invoke(ctx, 'session.usage', { id: 'S1' })).total, 500)
  const prep = setup({ prompt: { text: '', mode: 'meeting', event: 'e' } })
  const scoped = makeTools(prep, names).map(t => t.name)
  for (const key of ['session_stop', 'devices_list', 'event_create', 'meeting_transcript', 'events_list', 'agentCall_create']) assert.ok(!scoped.includes(key))
  assert.match(await invoke(prep, 'event.edit', { id: 'other' }), /unavailable/i)
  assert.deepEqual(prep.proposals, [])
})

test('command and request selection binds exactly one current permission, and deduplicates repeated suggestions', async () => {
  const ctx = setup()
  const fields = { id: 'S1', allow: true }
  await invoke(ctx, 'session.decide', fields)
  await invoke(ctx, 'session.decide', { ...fields, request: 'Q1' })
  assert.deepEqual(ctx.proposals, [{ kind: 'session', decision: { id: 'local-id', version: '0123456789abcdef', request: 'real-request', action: 'decide', allow: true } }])
  ctx.allowed[0].requests.push({ id: 'another', kind: 'command', canDecide: true })
  for (const args of [fields, { ...fields, request: 'Q9' }, { ...fields, request: 'Q2', version: 'forged' },
    { ...fields, allow: 'true' }, { ...fields, request: 'Q2', extra: 1 }]) {
    assert.match(await invoke(ctx, 'session.decide', args), /unavailable/i)
  }
  await invoke(ctx, 'session.decide', { ...fields, request: 'Q2' })
  assert.equal(ctx.proposals[1].decision.request, 'another')
  assert.deepEqual(ctx.nativeReads, [])
})

test('scheduled work and calendar changes preserve the requested desktop, sessions, time and guest review', async () => {
  const ctx = setup()
  const when = { day: '2026-06-02', time: '09:15' }
  const fixed = { host: 'Desk', runner: 'codex' }
  await invoke(ctx, 'schedule.create', { kind: 'release', weekdays: true, ...when, ...fixed, sources: 'S1' })
  const { call } = ctx.proposals[0]
  assert.equal(call.timing, 'weekdays')
  assert.equal(call.when, Date.parse('2026-06-02T07:15:00Z'))
  assert.equal(call.target, 'local/codex')
  assert.deepEqual(call.sources, ['local-id'])
  await invoke(ctx, 'schedule.create', { kind: 'custom', ...fixed, time: '09:30', text: 'Review the release notes.' })
  assert.equal(ctx.proposals[1].call.when, Date.parse('2026-05-27T07:30:00Z'))
  assert.equal(ctx.proposals[1].call.instructions, 'Review the release notes.')
  await invoke(ctx, 'event.create', { title: 'Review', ...when, minutes: 45, calendar: 'google', guests: 'a@example.com, b@example.com' })
  assert.deepEqual(ctx.proposals[2].draft, { title: 'Review', minutes: 45, start: call.when, calendar: 'google', guests: ['a@example.com', 'b@example.com'] })
  await invoke(ctx, 'event.edit', { id: 'e', ...when })
  assert.equal(ctx.proposals[3].version, 2)
  assert.equal(ctx.proposals[3].draft.title, 'Team')
  assert.equal(ctx.proposals[3].draft.start, call.when)
  assert.match(await invoke(ctx, 'schedule.create', { kind: 'inbox', ...fixed }), /unavailable/)
  assert.match(await invoke(ctx, 'schedule.create', { day: '2026-03-29', time: '02:30' }), /unavailable/)
  assert.match(await invoke(ctx, 'schedule.create', { sources: 'S1,S9' }), /unavailable/)
  assert.equal(ctx.proposals.length, 4)
})

test('meeting reads use the active call and resolve only its linked sessions', async () => {
  const ctx = setup({ prompt: { mode: 'meeting', live: 'private' } })
  assert.deepEqual(JSON.parse(await invoke(ctx, 'meeting.agents', { callId: 'current' })).map(s => s.id), ['S1'])
  await invoke(ctx, 'meeting.lastShared', { id: 'S1', callId: 'current' })
  assert.match(await invoke(ctx, 'meeting.lastShared', { id: 'S1', callId: 'different' }), /unavailable/)
  assert.match(await invoke(ctx, 'meeting.lastShared', { id: 'S2', callId: 'current' }), /unavailable/)
  assert.deepEqual(ctx.nativeReads, [{ name: 'meeting.lastShared', fields: { id: 'local-id', callId: 'private' } }])
  ctx.turns = ['first', 'second', 'third']
  assert.match(await invoke(ctx, 'meeting.mark', { turn: 'T2', enabled: true }), /Proposed/)
  assert.equal(ctx.proposals.at(-1).fields.turn, 'second')
  assert.match(await invoke(ctx, 'meeting.mark', { turn: 'T9', enabled: true }), /unavailable/)
  await invoke(ctx, 'meeting.mark', { turn: 'latest', enabled: false })
  assert.equal(ctx.proposals.at(-1).fields.turn, 'third')
})

test('ChatGPT shows a discovered operation only in the next request, retaining the original permissions', async () => {
  const ctx = setup()
  const provider = new ChatGPTProvider({ getAccess: async () => ({ accessToken: 'test', accountId: 'stub' }) })
  const sent = []
  const rounds = [call(1, 'geni_find', { query: 'shortcut.answer' }), call(2, 'shortcut_answer', { choice: 'keep' }), say('Review the shortcut.')]
  electron.net.fetch = async (url, init) => {
    if (String(url).includes('/models')) return Response.json({ models: [] })
    sent.push(JSON.parse(init.body).tools[0].tools.map(t => t.name))
    return sse(...rounds.shift(), completed)
  }
  await provider.stream({ system: 'S', user: 'Check shortcuts', lane: 'deep', tools: makeTools(ctx), maxToolRounds: 3 },
    { signal: new AbortController().signal, onDelta() {} })
  assert.ok(!sent[0].includes('shortcut_answer'))
  assert.ok(sent[1].includes('shortcut_answer'))
  assert.deepEqual(ctx.proposals, [{ kind: 'native', operation: 'shortcut.answer', fields: { choice: 'keep' } }])
})

test('compatible API providers can discover and invoke scoped tools in the same turn', async () => {
  const ctx = setup()
  await updateSettings({ compat: { baseUrl: 'http://localhost:1111/v1', model: 'local-model' } })
  const provider = new CompatProvider()
  const ask = (name, args) => ({ choices: [{ delta: { tool_calls: [{ index: 0, id: name, function: { name, arguments: JSON.stringify(args) } }] } }] })
  const rounds = [ask('geni_find', { query: 'dictation.status' }), ask('dictation_status', {}), { choices: [{ delta: { content: 'Read.' } }] }]
  const sent = []
  electron.net.fetch = async (_, init) => {
    sent.push(JSON.parse(init.body).tools.map(t => t.function.name))
    return sse(rounds.shift())
  }
  await provider.stream({ system: 'S', user: 'Check dictation', lane: 'deep', tools: makeTools(ctx), maxToolRounds: 3 },
    { signal: new AbortController().signal, onDelta() {} })
  assert.ok(!sent[0].includes('dictation_status'))
  assert.ok(sent[1].includes('dictation_status'))
  assert.deepEqual(ctx.nativeReads, [{ name: 'dictation.status', fields: {} }])
})

test('desktop device reviews freeze one target, access, offer and removal dependencies', async () => {
  const target = { device: 'mac', name: 'Work Mac', role: 'computer', online: true, remoteControl: true,
    notifications: false, phoneAccess: [{device: 'phone', access: 'view'}], alsoRemoves: ['phone'] }
  const phone = { device: 'phone', name: 'Pocket', role: 'phone', remoteControl: false, chatReplies: false }
  const server = { device: 'work', name: 'Linux', role: 'server', online: true,
    update: { phase: 'available', available: '2.4', canUpdate: true } }
  const state = { available: true, devices: [target, phone, server], standing: 'member', link: 'member',
    connection: 'on', actOnThis: true, terminalPeers: [], me: { device: 'home', name: 'Studio' }, canManageDevices: true }
  const writes = []
  const api = { reachState: async () => structuredClone(state) }
  for (const op of ['ControlAccess', 'TerminalAccess', 'Remove', 'HostUpdate', 'HostPhoneAccess', 'DeviceNotifications'])
    api['reach' + op] = async (...args) => { writes.push([op, ...args]) }
  const review = (op, fields = {}) => deviceReview(api, 'device.' + op, { host: target.name, ...fields })
  const control = await review('controlAccess', { host: phone.name, allow: true })
  const notification = await review('notifications', { enabled: true })
  const remove = await review('remove')
  assert.match(remove.detail, /Pocket/)
  assert.equal(writes.length, 0, 'a suggestion and preview have no side effects')
  await control.run()
  await notification.run()
  assert.deepEqual(writes, [['ControlAccess', 'phone', true], ['DeviceNotifications', 'mac', true]])
  target.alsoRemoves = []
  await assert.rejects(remove.run(), /changed/)
  const grant = await review('terminalAccess', { allow: true })
  target.device = 'a-different-computer'
  await assert.rejects(grant.run(), /changed/)
  target.device = 'mac'
  phone.name = target.name
  await assert.rejects(review('terminalAccess', { allow: true }), /single paired/)
  phone.name = 'Pocket'
  const access = await review('phoneAccess', { phone: 'Pocket', allow: true })
  target.online = false
  await assert.rejects(access.run(), /changed/)
  target.online = true
  target.phoneAccess[0].access = 'chat'
  await assert.rejects(access.run(), /changed/)
  await assert.rejects(review('update', { host: server.name, mode: 'now', version: '2.3' }), /available/)
  const offer = await review('update', { host: server.name, mode: 'when-idle', version: '2.4' })
  server.update.available = '2.5'
  await assert.rejects(offer.run(), /changed/)
  assert.equal(writes.length, 2)
})

test('earlier messages use the real remote cursor and stay bound to this turn, session and change cutoff', async () => {
  const reads = []
  const chat = { readSession: async (device, task, older) => {
    reads.push({ device, task, older })
    return { task, history: { session: 'only-on-host', recorded: true, ...(older ? { before: older.before } : { earlier: 'opaque' }) },
      activity: older ? [{ kind: 'agent', text: 'stale', at: 19 }, { kind: 'you', text: 'first', at: 31 }] :
        Array.from({ length: 13 }, (_, i) => ({ kind: 'agent', text: 'response ' + i, at: i + 40 })) }
  } }
  const ctx = setup({ workspace: new GeniWorkspace({}, () => chat, () => ({})) })
  Object.assign(ctx.allowed[0], { device: 'laptop', read: true })
  ctx.allowed.push({ ...ctx.allowed[0], id: 'different', key: 'other' })
  const tools = makeTools(ctx, ['session.read', 'session.changes'])
  const first = JSON.parse(await tools[1].run({ id: 'S1', since: 30 }))
  assert.equal(first.messages.length, 8)
  assert.equal(first.messages.at(-1).text, 'response 12')
  assert.doesNotMatch(JSON.stringify(first), /only-on-host|opaque/)
  const before = first.earlier
  assert.match(await tools[0].run({ id: 'S2', before }), /unavailable/)
  assert.match(await invoke(ctx, 'session.read', { id: 'S1', before }), /unavailable/)
  const second = JSON.parse(await tools[0].run({ id: 'S1', before }))
  assert.equal(second.messages.length, 5)
  assert.equal(reads.length, 1, 'no additional reads for the rest of a cached page')
  const last = JSON.parse(await tools[0].run({ id: 'S1', before: second.earlier }))
  assert.deepEqual(reads[1].older, { session: 'only-on-host', recorded: true, before: 'opaque' })
  assert.deepEqual(last.messages.map(m => m.text), ['first'])
  assert.equal(last.earlier, undefined)
})

test('local history keeps the conversation id, skips pending input and does not hide the latest answer behind a long message', async () => {
  const reads = []
  const hub = { managedView: () => ({ sessionId: 'real' }), history: async (...args) => {
    reads.push(args)
    if (args[3]) return { entries: [{ kind: 'you', text: 'Initial prompt' }], before: args[3] }
    return { entries: [...Array.from({ length: 9 }, () => ({ kind: 'agent', text: 'a'.repeat(4000) })),
      { kind: 'agent', text: 'Latest answer' }, { kind: 'you', queued: true, text: 'Pending prompt' }], earlier: 'private' }
  } }
  const ctx = setup({ workspace: new GeniWorkspace(hub, () => undefined, () => ({})) })
  ctx.allowed[0].read = true
  const [tool] = makeTools(ctx, ['session.read'])
  let page = JSON.parse(await tool.run({ id: 'S1', limit: 12 }))
  assert.equal(page.messages.at(-1).text, 'Latest answer')
  assert.equal(page.messages[0].clipped, true)
  let total = page.messages.length
  while (page.earlier) {
    page = JSON.parse(await tool.run({ id: 'S1', before: page.earlier }))
    total += page.messages.length
  }
  assert.equal(total, 11)
  assert.deepEqual(reads, [['key', false, 'real', undefined], ['key', true, 'real', 'private']])
})

test('speaker metadata stays scoped to the meeting and omits conversation, samples and recognition data', async () => {
  const call = { transcript: [
    { speaker: 'them', voiceId: 'a', voiceName: 'Ari', text: 'Private question', voiceIdentityId: 'remembered-person' },
    { speaker: 'me', text: 'Private reply' },
    { speaker: 'them', voiceId: 'b', text: 'Private response' }
  ], confirm: { until: 5, voices: [{ id: 'a', guess: 'Pat', said: 'Private greeting', clip: 'clip' }] } }
  const rows = geniSpeakers(call, 4)
  assert.equal(rows.length, 2)
  assert.deepEqual(rows[0], { id: 'a', label: 'Ari', pending: true, clip: 'clip' })
  assert.doesNotMatch(JSON.stringify(rows), /Private|Pat|remembered-person/)
  assert.equal(geniSpeakers(call, 5)[0].clip, undefined)
  const ctx = setup({ prompt: { mode: 'meeting', live: 'active', text: 'Identify the speakers' } })
  await invoke(ctx, 'speaker.list', { callId: 'elsewhere' })
  assert.equal(ctx.nativeReads.length, 0)
  await invoke(ctx, 'speaker.list', { callId: 'current' })
  assert.deepEqual(ctx.nativeReads[0], { name: 'speaker.list', fields: { callId: 'active', current: true } })
  await invoke(ctx, 'voice.rename', { voice: 'a', name: 'Amal' })
  assert.equal(ctx.proposals[0].fields.callId, 'active')
  assert.equal(makeTools(setup({ phone: true }), ['speaker.list', 'voice.rename']).length, 0)
})

test('speaker reviews recheck the actual people and expire with the clip or meeting', async () => {
  const calls = []
  const call = { status: 'ended', id: 'saved', title: 'Weekly', transcript: [
    { speaker: 'them', voiceId: 'a', voiceName: 'Ari' }, { speaker: 'them', voiceId: 'b', voiceName: 'Sam' }
  ], confirm: { until: Date.now() + 60_000, voices: [{ id: 'b', clip: 'c' }] } }
  const person = { id: 'memory', name: 'Ari', updatedAt: 60 }
  const api = {
    callSession: async () => call, rememberedVoices: async () => [person],
    currentCall: async () => ({ key: 'live', session: { status: 'live' }, transcript: call.transcript }),
    confirmSound: async (...args) => { calls.push(args); return new Float32Array([0.5]) },
    mergeCallSpeakers: async (...args) => calls.push(args), renameVoice: async (...args) => calls.push(args),
    forgetVoice: async (...args) => calls.push(args)
  }
  const plan = (op, fields) => speakerReview(api, op, { callId: 'saved', ...fields }, 'live', pcm => calls.push(pcm[0]))
  const merge = await plan('speaker.merge', { from: 'a', into: 'b' })
  assert.match(merge.detail, /Weekly\nMerge Ari into Sam/)
  call.transcript[0].voiceName = 'Pat'
  await assert.rejects(merge.run(), /changed/)
  const remove = await plan('voice.forget', { identity: 'memory' })
  person.updatedAt++
  await assert.rejects(remove.run(), /changed/)
  await assert.rejects(plan('voice.rename', { callId: 'old', voice: 'a', name: 'Alex' }), /changed/)
  const listen = await plan('speaker.sample', { clip: 'c' })
  assert.deepEqual(calls, [])
  await listen.run()
  assert.deepEqual(calls, [['saved', 'c'], 0.5])
  call.confirm.until = 0
  await assert.rejects(listen.run(), /changed/)
  const rename = await plan('voice.rename', { callId: 'live', voice: 'a', name: 'Alex' })
  await rename.run()
  assert.deepEqual(calls.at(-1), ['a', 'Alex', undefined])
})

test('long session lists return complete, searchable pages with stable references and turn-local cursors', async () => {
  const ctx = setup()
  const first = ctx.allowed[0]
  for (let i = 1; i < 73; i++) ctx.allowed.push({ ...first, id: 'other-' + i, title: (i === 72 ? 'Billing' : 'Tests') + ' ' + i + ' x'.repeat(80) })
  const [list] = makeTools(ctx, ['sessions.list'])
  const page = JSON.parse(await list.run({}))
  assert.equal(page.matches, 73)
  assert.ok(page.sessions.length >= 8 && page.sessions.length <= 16)
  assert.ok(page.next)
  assert.match(await invoke(ctx, 'sessions.list', { cursor: page.next }), /unavailable/)
  assert.match(await list.run({ cursor: page.next, query: 'Tests' }), /unavailable/)
  const next = JSON.parse(await list.run({ cursor: page.next }))
  assert.equal(next.sessions[0].id, 'S' + (page.sessions.length + 1))
  const hit = JSON.parse(await list.run({ query: 'DESK billing codex', status: 'working' }))
  assert.equal(hit.matches, 1)
  assert.equal(hit.sessions[0].id, 'S73')
  assert.equal(JSON.parse(await list.run({ query: 'billing', host: 'Others' })).matches, 0)
  assert.equal(ctx.proposals.length, 0)
  assert.deepEqual(ctx.nativeReads, [])
})

test('earlier-session reads keep the exact device, catalog and search across remote pages, excluding unrelated hosts', async () => {
  const ctx = setup()
  const local = ctx.allowed[0]
  const other = { ...local, host: 'Work', device: 'work1', id: 'task-b', title: 'Fix currency rounding' }
  const catalog = { host: 'Work', device: 'work1', version: 'snapshot' }
  let page = 0
  ctx.catalog = { available: () => page ? [] : [catalog], older: async c => {
    assert.deepEqual(c, catalog)
    page++
    return [local, { ...other, id: 'unrelated', device: 'work2' }, other, { ...other, title: 'New task', id: 'extra' }]
  } }
  ctx.allowed = [local]
  const [list, more, status] = makeTools(ctx, ['sessions.list', 'sessions.page', 'session.status'])
  const result = JSON.parse(await list.run({ host: 'work', query: 'currency' }))
  assert.equal(result.matches, 0)
  const token = result.older[0]
  assert.match(await more.run({ ...token, host: 'Elsewhere' }), /unavailable/)
  assert.equal(page, 0)
  const matches = JSON.parse(await more.run(token))
  assert.deepEqual(matches.sessions.map(s => s.id), ['S2'])
  assert.match(await more.run(token), /unavailable/)
  assert.equal(page, 1)
  assert.equal(JSON.parse(await status.run({ id: 'S1' })).title, 'Release')
  assert.equal(JSON.parse(await status.run({ id: 'S2' })).title, other.title)
  assert.match(await status.run({ id: 'unrelated' }), /unavailable/)
  const peer = { device: 'work1', name: 'Work', online: true, desktopReports: true, sessionCatalog: { id: 'snapshot', more: true } }
  const reach = { remoteTasks: () => [peer], loadMoreSessions: async d => {
    assert.equal(d, 'work1')
    page++
    peer.sessionCatalog.id = 'changed'
  } }
  const workspace = new GeniWorkspace({}, () => reach, () => ({}))
  assert.deepEqual(workspace.catalogs(), [catalog])
  await assert.rejects(workspace.loadCatalog(catalog), /permissions changed/)
  await assert.rejects(workspace.loadCatalog(catalog), /permissions changed/)
  assert.equal(page, 2)
  peer.online = false
  assert.deepEqual(workspace.catalogs(), [])
})

test('settings are explicit projections and supported single-field writes can be read back', () => {
  const settings = { tasks: { view: 'session', folder: 'PRIVATE' }, dictation: { showBar: false, accountId: 'PRIVATE', microphoneId: 'PRIVATE' },
    meetings: { notice: true, introSeen: true }, assist: { names: 'PRIVATE', context: 'PRIVATE', rememberCalls: false },
    transcription: {}, microphone: {}, updates: {}, appearance: { theme: 'light' }, window: {}, hotkeys: { show: 'F8' },
    addedAgents: ['PRIVATE'], compat: { baseUrl: 'PRIVATE' } }
  for (const field of ['dictation', 'tasks', 'assist', 'meetings']) assert.doesNotMatch(JSON.stringify(readSetting(settings, field)), /PRIVATE/)
  for (const field of ['dictation.accountId', 'dictation.microphoneId', 'compat', 'addedAgents', 'assist.names', 'assist.context',
    'meetings.introSeen', '__proto__', 'window.constructor', 'tasks.view.length', 'hotkeys.__proto__']) {
    assert.equal(readSetting(settings, field), undefined, field)
    assert.equal(settingPatch(field, 'true'), undefined, field)
  }
  assert.equal(readSetting(settings, 'appearance.theme'), 'light')
  assert.equal(readSetting(settings, 'dictation.showBar'), false)
  for (const [field, value] of [['tasks.view', 'cards'], ['appearance.theme', 'dark'], ['meetings.notice', 'false'], ['dictation.showBar', 'true']]) {
    const patch = settingPatch(field, value)
    assert.equal(Object.keys(patch).length, 1)
    assert.equal(String(readSetting({ ...settings, ...patch }, field)), value)
  }
})

test('browser proposals require the exact secure address from the user, never a worker or generated address', async () => {
  const ctx = setup({ prompt: { text: 'Open https://example.org/help for me', mode: 'agents' } })
  for (const link of ['https://example.org', 'https://example.org/help?q=extra', 'https://other.example', 'file:///local', 'http://example.org/help']) {
    assert.match(await invoke(ctx, 'app.openLink', { link }), /unavailable/)
  }
  assert.equal(ctx.proposals.length, 0)
  assert.match(await invoke(ctx, 'app.openLink', { link: 'https://example.org/help' }), /review/)
  assert.equal(ctx.proposals[0].fields.link, 'https://example.org/help')
})

test('meeting recording references cannot cross calls, turns or phones and expose metadata only', async () => {
  const names = ['call.recordings', 'call.playRecording', 'call.deleteRecording']
  const other = { call: 'elsewhere', title: 'Private interview', at: 200, duration: 6000, id: 'other' }
  const clip = { ...other, call: 'my-call', title: 'Planning', id: 'opaque', key: 'sensitive', audio: 'raw audio' }
  const ctx = setup({ prompt: { mode: 'meeting', after: 'my-call', text: 'Play the recording.' }, native: async () => [clip, other] })
  const [list, play, remove] = makeTools(ctx, names)
  assert.match(await list.run({ callId: 'elsewhere' }), /unavailable/)
  assert.match(await remove.run({ recording: 'opaque' }), /unavailable/)
  const result = JSON.parse(await list.run({}))
  assert.deepEqual(result.items, [{ recording: 'R1', title: 'Planning', at: 200, seconds: 6 }])
  assert.match(await play.run({ recording: 'R1' }), /review/)
  assert.deepEqual(ctx.proposals[0].fields, { recording: clip.id, callId: clip.call })
  assert.match(await invoke(ctx, 'call.deleteRecording', { recording: 'R1' }), /unavailable/)
  assert.equal(makeTools(setup({ phone: true }), names).length, 0)
  assert.equal(makeTools(setup({ prompt: { mode: 'meeting', live: 'my-call' } }), names).length, 0)
})

test('memory, skills and rescheduling are reviewable on phones, context access is still checked first', async () => {
  const ctx = setup({phone:true})
  ctx.view.schedules[0].due = ctx.view.now + 86_400_000
  ctx.view.memory = { enabled:true, notes:[{id:'w',area:'agents',text:'Group by project',version:2},
    {id:'m',area:'meeting',text:'Speaking style',version:1}], habits:[] }
  const list = await invoke(ctx, 'preferences.list', {})
  assert.match(list, /Group by project/)
  assert.doesNotMatch(list, /Speaking style/)
  await invoke(ctx, 'schedule.edit', {id:'j', day:'2026-05-28', time:'09:30', weekdays:true})
  const {commonReview} = await import('./.build/togle.mjs')
  const action = commonReview(ctx.view, ctx.proposals[0])
  assert.deepEqual(action.route.value.edit, {id:'j',version:3})
  assert.equal(action.route.value.call.when, Date.parse('2026-05-28T07:30Z'))
  assert.equal(action.route.value.call.timing, 'weekdays')
  await invoke(ctx, 'preference.forget', {id:'w'})
  assert.equal(commonReview(ctx.view,ctx.proposals[1]).route.value.version,2)
  assert.equal(ctx.view.memory.notes.length,2)
  await invoke(ctx, 'preference.forget', {id:'m'})
  assert.equal(ctx.proposals.length,2)
  await invoke(ctx, 'skill.create', {title:'Review',text:'Summarize the decisions'})
  assert.equal(commonReview(ctx.view,ctx.proposals[2]).route.value.instructions,'Summarize the decisions')
  assert.equal(ctx.view.skills.length, 1)
  const meeting = setup({prompt:{mode:'meeting',event:'e'},preferredReads:['dictation.history','todo.list']})
  assert.ok(!relevantOperations('todo list and dictation history',meeting).includes('todo.list'))
})
