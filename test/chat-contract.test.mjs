import assert from 'node:assert/strict'
import { mkdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { test } from 'node:test'
import { sharedSession } from './chat-fixture.mjs'
import { workDir } from './helpers.mjs'

const root = workDir('chat-contract')
process.env.CLAUDE_CONFIG_DIR = path.join(root, '.claude')
const T = await import('./.build/togle.mjs')
const at = Date.parse('2026-11-19T14:00:00Z')
const prompt = 'Review the release notes'
const next = 'Next: confirm the new wording.'
const parts = [{ type: 'text', text: 'Checked both.' }, { type: 'reasoning', text: 'private scratch work' }, { type: 'output_text', text: next }]

let index = 0
test('only Codex requests for human input count as Waiting', () => {
  const active = (...activeFlags) => T.codexState({ type: 'active', activeFlags })
  assert.equal(active('waitingOnUserInput'), 'waiting')
  assert.equal(active('workingOnTools', 'waitingOnApproval'), 'waiting')
  assert.equal(active('workingOnTools'), 'working')
  assert.equal(active(null, { type: 'background' }), 'working')
  assert.equal(active(), 'working')
})

async function claude(rows) {
  const sessionId = 'aaaaaaaa-bbbb-4ccc-8ddd-' + String(++index).padStart(12, '0')
  const dir = path.join(process.env.CLAUDE_CONFIG_DIR, 'projects', 'example')
  mkdirSync(dir, { recursive: true })
  writeFileSync(path.join(dir, sessionId + '.jsonl'), rows.map(row =>
    JSON.stringify({ sessionId, cwd: dir, timestamp: new Date(at).toISOString(), ...row })).join('\n') + '\n')
  return (await T.claudeConversation(sessionId)).entries
}

const readers = {
  claude: content => claude([
    { type: 'user', message: { content: prompt } },
    { type: 'assistant', message: { content } }
  ]),
  codex: content => T.codexEntries([{ id: 'turn', startedAt: at / 1000, items: [
    { type: 'userMessage', id: 'u', content: [{ type: 'text', text: prompt }] },
    { type: 'agentMessage', id: 'a', ...(typeof content === 'string' ? { text: content } : { content }) }
  ] }]),
  hermes: content => T.hermesEntries({ messages: [
    { role: 'user', id: 1, timestamp: at / 1000, content: prompt },
    { role: 'assistant', id: 2, timestamp: at / 1000, content }
  ] })
}

async function remote(runner, entries, desktop = false, picture = () => 'p'.repeat(43)) {
  const { task, source, query } = sharedSession(runner, entries)
  const { report } = await T.phoneReport(source, [task], query, false, false, false, desktop, [], picture)
  const decoded = desktop ? T.decodeSessionReport(report, task.key, null) : T.decodePhoneReport(report, query, null)
  assert.ok(decoded, `valid ${desktop ? 'desktop' : 'phone'} Chat report`)
  return decoded.activity
}

test('one live update per turn across agent formats, with only the answer retained', async () => {
  const ask = { type: 'user', message: { role: 'user', content: prompt } }
  const reply = (content, stop_reason = null) => ({ type: 'assistant', message: { role: 'assistant', content, stop_reason } })
  const claudeRows = [ask, reply('First update'), reply([{ type: 'tool_use', id: 'a', name: 'Read', input: { file_path: 'a.md' } }]),
    reply([{ type: 'text', text: 'Second update' }, { type: 'tool_use', id: 'b', name: 'Bash', input: { command: 'ls' } }], 'tool_use')]
  const codexRows = [{ type: 'userMessage', id: 'u', content: [{ type: 'text', text: prompt }] },
    { type: 'agentMessage', id: 'a', phase: 'commentary', text: 'First update' },
    { type: 'agentMessage', id: 'b', phase: 'commentary', content: [{ type: 'output_text', text: 'Second update' }] },
    { type: 'commandExecution', id: 'c', command: 'ls', status: 'completed' }]
  const hermesRows = [{ role: 'user', content: prompt },
    { role: 'assistant', content: 'First update', finish_reason: 'tool_calls' },
    { role: 'assistant', content: 'Second update', tool_calls: [{ id: 'a', function: { name: 'terminal', arguments: { command: 'ls' } } }] }]
  const answer = 'The release notes are ready.'
  const history = (entries, active) => T.chatHistory({ entries, more: true, earlier: 'previous' }, active)
  for (const [running, completed] of [
    [await claude(claudeRows), await claude([...claudeRows, reply(answer, 'end_turn')])],
    [T.codexEntries([{ items: codexRows }]), T.codexEntries([{ items: [...codexRows,
      { id: 'z', type: 'agentMessage', phase: 'final_answer', text: answer }] }])],
    [T.hermesEntries({ messages: hermesRows }), T.hermesEntries({ messages: [...hermesRows, { role: 'assistant', content: answer }] })]
  ]) {
    const open = history(running, true)
    assert.equal(open.progress, 'Second update')
    assert.ok(open.entries.some(row => row.kind === 'command'))
    assert.deepEqual(open.entries.filter(row => row.kind === 'agent'), [])
    assert.equal(open.earlier, 'previous')
    assert.equal(history(running, false).progress, undefined)
    assert.equal(history(running, false).entries.some(e => e.kind === 'agent'), false)
    assert.equal(history([...running, { kind: 'you', text: 'Next turn' }], true).progress, undefined)
    for (const active of [true, false]) {
      const finished = history(completed, active)
      assert.equal(finished.progress, undefined)
      assert.deepEqual(finished.entries.filter(row => row.kind === 'agent').map(row => row.text), [answer])
      assert.doesNotMatch(JSON.stringify(finished), /First update|Second update/)
    }
    assert.equal(history(running, true).progress, 'Second update', 'projecting a page does not mutate the native cache')
  }
})

test('unfinished Claude text remains tentative, and structured Codex questions are not commentary', async () => {
  const raw = { entries: await claude([{ type: 'assistant', message: { content: 'One more check', stop_reason: null } }]), more: false }
  assert.equal(T.chatHistory(raw, true).progress, 'One more check')
  assert.deepEqual(T.chatHistory(raw, true).entries, [])
  assert.equal(T.chatHistory(raw, false).entries[0].text, 'One more check')
  assert.equal(T.chatHistory(raw, false).entries[0].phase, undefined)
  const question = { id: 'q', type: 'agentMessage', phase: 'commentary', text: 'Which project?', questions: [{ title: 'Which project?' }] }
  const next = T.chatHistory({ entries: T.codexEntries([{ items: [question] }]), more: false }, true)
  assert.equal(next.entries[0].text, question.text)
  assert.equal(next.progress, undefined)
})

test('desktop and phone carry live text outside the cursor, including a status-only refresh and completion', async () => {
  const entries = [{ id: 4, kind: 'you', text: 'Review', at }]
  for (const desktop of [false, true]) {
    const { task, source, query } = sharedSession('codex', entries)
    task.state = 'working'
    let progress = 'Checking\n  the text'
    source.history = async () => ({ entries, progress })
    const read = async request => (await T.phoneReport(source, [task], request, false, false, false, desktop)).report
    const first = await read(query)
    assert.equal(first.progress, 'Checking the text')
    assert.deepEqual(first.activity.map(row => row.text), ['Review'])
    const { session, recorded, cursor } = first.history
    const since = { session, recorded, entries: cursor }
    progress = 'Checking links'
    const refresh = await read({ ...query, since })
    assert.deepEqual(refresh.activity, [])
    assert.deepEqual(refresh.history.cursor, cursor)
    const decoded = desktop ? T.decodeSessionReport(refresh, task.key, since)
      : T.decodePhoneReport(refresh, { ...query, since }, since)
    assert.equal(T.fillRecentReport(decoded, first).progress, 'Checking links')
    task.state = 'idle'
    const ended = await read({ ...query, since })
    assert.equal(T.fillRecentReport(ended, first).progress, undefined)
    assert.ok(!T.decodeSessionReport({ ...first, progress: 'x'.repeat(T.CHAT_PROGRESS_CHARS + 1) }, task.key, null))
    assert.ok(!T.decodeSessionReport({ ...first, progress: {} }, task.key, null))
  }
  assert.ok(T.chatProgress('x'.repeat(900)).length <= T.CHAT_PROGRESS_CHARS)
  assert.doesNotMatch(T.chatProgress('OPENAI_API_KEY=sk-1234567890abcdefghijklmnopqrstuvwxyz'), /1234567890/)
})

test('showing the latest Chat page never visits older turns or splits a work summary', async () => {
  const rows = Array.from({ length: 4000 }, (_, id) => ({
    id, at: at + id, kind: ['you', 'command', 'command', 'agent'][id % 4], text: String(id)
  }))
  let oldReads = 0
  const log = new Proxy(rows, { get(target, key) {
    if (typeof key === 'string' && /^\d+$/.test(key) && Number(key) < rows.length - 40) ++oldReads
    return Reflect.get(target, key)
  } })
  for (const desktop of [false, true]) {
    const page = await remote('claude', log, desktop)
    assert.equal(page.length, 24)
    assert.equal(page[0].id, 3968)
    assert.equal(page[1].id, 3969)
    assert.equal(page.at(-2).text, '2 steps: ran 2 commands')
    assert.equal(page.at(-1).id, 3999)
    assert.equal(oldReads, 0)
  }
})

test('desktop and phone change a pending command summary only as its approval and result arrive', async () => {
  const command = 'printf hello'
  const promptRow = { type: 'user', message: { content: prompt } }
  const tool = { type: 'assistant', message: { content: [
    { type: 'tool_use', name: 'Bash', id: 'command', input: { command } }
  ] } }
  const waiting = await claude([promptRow, tool])
  const result = (content, is_error = false) => ({
    type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 'command', content, is_error }] }
  })
  const finished = await claude([promptRow, tool, result('hello')])
  const refused = await claude([promptRow, tool, result('User rejected tool use.', true)])
  for (const desktop of [false, true]) {
    const { task, source, query } = sharedSession('claude', waiting)
    let entries = waiting
    source.history = async () => ({ entries })
    task.state = 'waiting'
    task.pending = [{ id: 'approval', kind: 'command', command, offersAlways: false }]
    const read = async (since = null) => {
      const { report } = await T.phoneReport(source, [task], { ...query, since }, false, false, false, desktop)
      return report
    }
    const pending = await read()
    assert.equal(pending.activity.at(-1).text, '1 step: waiting for approval')
    assert.equal(waiting.at(-1).status, 'running', 'the projection does not mutate the parsed transcript')
    task.pending = []
    task.state = 'working'
    const approved = await read({ session: pending.history.session, recorded: true, entries: pending.history.cursor })
    assert.equal(approved.history.delta, true)
    assert.equal(approved.activity.at(-1).id, pending.activity.at(-1).id)
    assert.equal(approved.activity.at(-1).text, '1 step: command result pending')
    entries = finished
    assert.equal((await read()).activity.at(-1).text, '1 step: ran 1 command')
    entries = refused
    assert.equal((await read()).activity.at(-1).text, '1 step: 1 refused')
  }
})

test('a Chat message registers only its visible pictures with the host', async () => {
  const images = Array.from({ length: 100 }, (_, n) => 'image:7#' + n)
  const registered = []
  const page = await remote('claude', [{ id: 7, at, kind: 'you', text: '', images }], false, source => {
    registered.push(source.value)
    return 'p'.repeat(43)
  })
  assert.equal(page[0].attachments.length, 8)
  assert.deepEqual(registered, images.slice(0, 8))
})

test('a long turn keeps a bounded prompt on phone and desktop without changing the history cursor', async () => {
  const question = { kind: 'you', id: 1, at, text: 'Review\n\npassword=do-not-copy ' + 'word '.repeat(40) + '\n\nAttached files\n/private/folder/team.png' }
  const entries = [question, ...Array.from({ length: 30 }, (_, i) =>
    ({ id: i + 2, at: at + i + 1, kind: 'agent', text: 'Part ' + i }))]
  for (const desktop of [false, true]) {
    const { task, source, query } = sharedSession('codex', entries)
    const read = async q => (await T.phoneReport(source, [task], q, false, false, false, desktop)).report
    const latest = await read(query)
    const decoded = desktop ? T.decodeSessionReport(latest, task.key, null) : T.decodePhoneReport(latest, query, null)
    assert.equal(decoded.activity.length, 24)
    assert.equal(decoded.history.cursor.length, 24)
    assert.equal(decoded.prompt.delivery, 'delivered')
    assert.equal(decoded.prompt.at, at)
    assert.match(decoded.prompt.text, /^Review password=.*…$/)
    assert.doesNotMatch(decoded.prompt.text, /do-not-copy|private|team.png/)
    assert.ok(decoded.prompt.text.length <= 104)
    const { session, recorded, earlier, cursor } = decoded.history
    const refresh = await read({ ...query, since: { session, recorded, entries: cursor } })
    assert.equal(refresh.activity.length, 0)
    assert.deepEqual(refresh.prompt, decoded.prompt)
    const older = { session, recorded, before: earlier }
    const previous = await read({ kind: 'session', task: task.key, view: 'chat', older })
    assert.equal(previous.prompt, undefined)
    assert.deepEqual([...previous.activity, ...decoded.activity].map(row => row.id), entries.map(row => row.id))
    assert.equal((await read({ kind: 'session', task: task.key })).prompt, undefined)
    assert.equal(T.decodeSessionReport({ ...latest, prompt: { ...latest.prompt, text: 'x'.repeat(105) } }, task.key, null), undefined)
    assert.equal(T.decodePhoneReport({ ...latest, prompt: { ...latest.prompt, delivery: 'queued' } }, query, null), undefined)
  }
  question.text = 'Question\n\nAttached files\n/private/folder/team.png'
  const { task, source, query } = sharedSession('codex', entries)
  const read = async () => (await T.phoneReport(source, [task], query)).report
  assert.equal((await read()).prompt.text, 'Question')
  question.text = 'Replying to “' + 'Previous answer. '.repeat(25) + '”: Please check the change.'
  assert.equal((await read()).prompt.text, 'Please check the change.')
  question.text = 'Attached files\n/private/folder/team.png'
  assert.equal((await read()).prompt, undefined)
  entries.push({ kind: 'you', text: 'A new prompt', id: 32, at: at + 50 })
  assert.equal((await read()).prompt, undefined)
})

test('Show earlier looks near the latest page even when new messages arrive', async () => {
  const rows = Array.from({ length: 4000 }, (_, id) => ({ id, at: at + id, kind: 'agent', text: String(id) }))
  let reads = 0
  const first = rows[0]
  Object.defineProperty(rows, 0, { get() { ++reads; return first } })
  const { task, source, query } = sharedSession('codex', rows)
  const { report: { history } } = await T.phoneReport(source, [task], query)
  const older = { session: history.session, recorded: true, before: history.earlier }
  rows.push({ id: 4000, at: at + 4000, kind: 'agent', text: 'new' })
  const { report } = await T.phoneReport(source, [task], { ...query, older })
  assert.equal(report.activity[0].id, 3952)
  assert.equal(report.activity.at(-1).id, 3975)
  assert.equal(reads, 0)
})

for (const [runner, read] of Object.entries(readers)) {
  test(`${runner} keeps plain answers and ordered visible blocks for local and remote Chat`, async () => {
    for (const content of [next, parts]) {
      const local = await read(content)
      assert.equal(local[0].kind, 'you')
      assert.equal(local[0].text, prompt)
      const expected = typeof content === 'string' ? next : 'Checked both. ' + next
      const replies = rows => rows.filter(e => e.kind === 'agent').map(e => e.text).join(' ').replace(/\s+/g, ' ')
      assert.equal(replies(local), expected)
      const phone = await remote(runner, local)
      assert.deepEqual(await remote(runner, local, true), phone)
      assert.equal(replies(phone), expected)
      assert.doesNotMatch(JSON.stringify(phone), /private scratch/)
    }
  })

  test(`${runner} keeps the end of a long answer through both Chat size limits`, async () => {
    const words = 'Findings\n' + '✅ found 🔍\n'.repeat(3000) + next
    const local = await read(runner === 'claude' ? [{ type: 'text', text: words }] : words)
    for (const [entry, limit] of [[local.at(-1), 20_000], [(await remote(runner, local)).at(-1), 18_000]]) {
      assert.ok(entry.text.length <= limit)
      assert.ok(entry.text.startsWith('Findings'))
      assert.ok(entry.text.includes('…'))
      assert.ok(entry.text.endsWith(next))
      assert.equal(entry.text.isWellFormed(), true)
    }
  })
}

test('Claude preserves a picture-only human turn without promoting internal messages', async () => {
  const picture = { type: 'image', source: { type: 'base64', media_type: 'image/png', data: 'cGljdHVyZSBieXRlcw==' } }
  const rows = await claude([
    { type: 'user', message: { content: prompt } },
    { type: 'user', message: { content: [picture] }, isMeta: true },
    { type: 'user', message: { content: [picture] }, isSidechain: true },
    { type: 'user', message: { content: [picture] } }
  ])
  assert.equal(rows.length, 2)
  assert.equal(rows[1].kind, 'you')
  assert.equal(rows[1].images.length, 1)
  assert.ok(!JSON.stringify(rows).includes(picture.source.data))
})

test('a picture-only prompt is valid on both clients and a missing picture is not an empty message', async () => {
  const rows = [{ id: 7, at, kind: 'you', text: '', images: ['image:7#0'] }]
  const desktop = await remote('claude', rows, true)
  assert.equal(desktop[0].attachments[0].picture, 'p'.repeat(43))
  assert.deepEqual(await remote('claude', rows), desktop)
  const query = { kind: 'session', task: 'claude:a', view: 'chat', pictures: true }
  for (const attachments of [undefined, [], [{ name: 'image', picture: 'invalid' }]]) {
    const report = { kind: 'session', task: query.task, usage: { readings: [], limits: [] }, activity: [{ kind: 'you', text: '', attachments }] }
    assert.equal(T.decodePhoneReport(report, query), undefined)
  }
})
