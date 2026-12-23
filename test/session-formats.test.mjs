import assert from 'node:assert/strict'
import { mkdtemp, mkdir, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { rolldown } from 'rolldown'

const source = relative => fileURLToPath(new URL(relative, import.meta.url)).replaceAll('\\', '/')
const formatDirectory = source('../src/main/runners/session-formats/')
const entry = '\0session-formats-test'
const at = 1_750_000_000_000
const providers = ['claude', 'codex', 'hermes']

// Catch a typo in a rarely used format before it ships, even if the current fixture
// does not exercise that field. Include the exact JSON location in the error.
for (const provider of providers) test(`${provider} maps unambiguous names and readable fields`, async () => {
  const format = JSON.parse(await readFile(formatDirectory + provider + '.json', 'utf8'))
  const names = (groups, where) => {
    const seen = new Set()
    for (const [kind, aliases] of Object.entries(groups)) {
      assert.ok(Array.isArray(aliases) && aliases.length, `${where}.${kind}`)
      for (const alias of aliases) {
        assert.ok(typeof alias === 'string' && alias.trim(), `${where}.${kind}`)
        assert.ok(!seen.has(alias), `${where} repeats ${alias}`)
        seen.add(alias)
      }
    }
  }
  for (const [key, { fields, values }] of Object.entries(format.records)) {
    const where = `${provider}.records.${key}`
    for (const [name, paths] of Object.entries(fields)) {
      const list = Array.isArray(paths) ? paths : [paths]
      assert.ok(list.length && list.every(p => typeof p === 'string' && p.split('.').every(part => part.trim())),
        `${where}.fields.${name}`)
      assert.equal(new Set(list).size, list.length, `${where}.fields.${name} repeats a path`)
    }
    for (const [field, groups] of Object.entries(values ?? {})) {
      assert.ok(Object.hasOwn(fields, field), `${where}.values.${field} has no field`)
      names(groups, `${where}.values.${field}`)
    }
  }
  if (format.notifications) names(format.notifications, `${provider}.notifications`)
})

async function withUpdatedFormats() {
  const formats = new Map()
  for (const name of providers) {
    const file = formatDirectory + name + '.json'
    formats.set(file, JSON.parse(await readFile(file, 'utf8')))
  }
  const claude = formats.get(formatDirectory + 'claude.json')
  claude.storage.projectDirectories.unshift('transcripts-v2')
  claude.titles.customFields.unshift('newTitle')
  claude.records.row.fields.type = ['type', 'event']
  claude.records.row.fields.message = ['message', 'payload']
  claude.records.row.fields.isSidechain = ['isSidechain', 'flags.internal']
  claude.records.row.values.type.assistant.push('reply_ready')
  claude.records.message.fields.content = ['content', 'parts']
  claude.records.block.fields.type = ['type', 'kind']
  claude.records.block.fields.text = ['text', 'value']
  claude.records.block.values.type.text.push('words')

  const codex = formats.get(formatDirectory + 'codex.json')
  codex.notifications.itemCompleted.push('entry/finalized')
  codex.records.notification.fields.threadId = ['threadId', 'session.key']
  codex.records.turnItem.fields.item = ['item', 'payload.row']
  codex.records.threadStatus.values.type.active.push('running')
  codex.records.page.fields.data = ['data', 'results']
  codex.records.turn.fields.items = ['items', 'events']
  codex.records.item.fields.type = ['type', 'kind']
  codex.records.item.fields.text = ['text', 'body.content']
  codex.records.item.values.type.agentMessage.push('message_final')
  codex.records.item.fields.phase = ['phase', 'body.phase']
  codex.records.item.values.phase.progress.push('status_update')
  codex.listing.waitingOnQuestion.push('needsDecision')
  codex.records.contentPart.fields.text = ['text', 'payload.body']
  codex.records.contentPart.values.type.text.push('answer_fragment')

  const hermes = formats.get(formatDirectory + 'hermes.json')
  hermes.records.session.fields.messages = ['messages', 'items']
  hermes.records.row.fields.role = ['role', 'actor']
  hermes.records.row.values.role.assistant.push('agent')
  hermes.tools.run.push('local_exec')
  hermes.titleMarkers.waiting.push('Please decide')

  const bundle = await rolldown({
    input: 'session-formats-test',
    platform: 'node',
    resolve: { alias: { '@shared': source('../src/shared') } },
    plugins: [{
      name: 'fixture-session-formats',
      resolveId(id) {
        if (id === 'session-formats-test') return entry
      },
      load(id) {
        if (id === entry) return [
          ['claudeSessions, claudeConversation', '../src/main/runners/claude-sessions.ts'],
          ['claudeUsageFiles', '../src/main/runners/transcript-usage.ts'],
          ['codexEntries', '../src/main/runners/codex-history.ts'],
          ['chatHistory', '../src/main/runners/history-turns.ts'],
          ['codexPage, codexState, codexReply, codexNotification', '../src/main/runners/session-formats/codex.ts'],
          ['markerOf', '../src/main/runners/session-formats/hermes.ts'],
          ['hermesEntries', '../src/main/runners/hermes-history.ts'],
          ['phoneReport', '../src/main/reach/phone-report.ts'],
          ['decodeSessionReport, decodePhoneReport', '../src/shared/phone-report.ts']
        ].map(([names, file]) => `export { ${names} } from ${JSON.stringify(source(file))}`).join('\n')
        const format = formats.get(id.replaceAll('\\', '/'))
        if (format) return { code: JSON.stringify(format), moduleType: 'json' }
      }
    }]
  })
  try {
    const { output: [chunk] } = await bundle.generate({ format: 'esm' })
    return await import('data:text/javascript;base64,' + Buffer.from(chunk.code).toString('base64'))
  } finally {
    await bundle.close()
  }
}

test('JSON-only format updates reach desktop and phone Chat alongside older session data', async t => {
  const base = await realpath(os.tmpdir())
  const home = await mkdtemp(path.join(base, 'togle-session-formats-'))
  const previous = process.env.CLAUDE_CONFIG_DIR
  process.env.CLAUDE_CONFIG_DIR = home
  t.after(async () => {
    if (previous === undefined) delete process.env.CLAUDE_CONFIG_DIR
    else process.env.CLAUDE_CONFIG_DIR = previous
    const resolved = await realpath(home)
    assert.equal(path.dirname(resolved), base)
    assert.ok(path.basename(resolved).startsWith('togle-session-formats-'))
    await rm(resolved, { recursive: true })
  })

  const client = await withUpdatedFormats()
  const update = client.codexNotification
  const changed = update('entry/finalized', { session: { key: 'thread' },
    payload: { row: { kind: 'message_final', body: { content: 'A live message' } } } })
  assert.equal(changed.kind, 'itemCompleted')
  assert.equal(changed.threadId, 'thread')
  assert.equal(changed.item.type, 'agentMessage')
  assert.equal(client.codexReply(changed.item), 'A live message')
  const old = update('item/completed', { threadId: 'thread', item: { type: 'agentMessage', text: 'Original' } })
  assert.equal(old.kind, changed.kind)
  assert.equal(client.codexReply(old.item), 'Original')
  const event = (method, fields) => update(method, { threadId: 'thread', ...fields })
  assert.equal(client.codexState(event('thread/status/changed', { status: { type: 'running' } }).status), 'working')
  assert.equal(event('thread/name/updated', { threadName: 'New title' }).name, 'New title')
  assert.equal(event('thread/settings/updated', { threadSettings: { serviceTier: null } }).serviceTier, null)
  assert.equal(event('turn/started', { turn: { id: 't' } }).turn.id, 't')
  assert.equal(event('turn/completed', { turn: { id: 't', status: 'completed' } }).kind, 'turnCompleted')
  assert.equal(event('item/started', { item: { type: 'commandExecution', id: 'x' } }).kind, 'itemStarted')
  assert.equal(event('serverRequest/resolved', { requestId: 0 }).requestId, 0)
  assert.equal(event('serverRequest/resolved', { requestId: 'answer' }).requestId, 'answer')
  assert.equal(event('serverRequest/resolved', { requestId: {} }), undefined)
  assert.equal(event('thread/status/changed', { status: { type: 'unknown' } }), undefined)
  assert.equal(event('not/a/notification', { item: old.item }), undefined)
  assert.equal(event('item/completed', { item: { type: 'opaque', text: 'internal' } }), undefined)
  assert.equal(update('entry/finalized', { item: old.item }), undefined)
  assert.equal(event('turn/completed', { turn: {} }), undefined)
  assert.equal(client.codexReply({ content: [{ type: 'answer_fragment', payload: { body: 'A new format' } }] }), 'A new format')
  assert.equal(client.codexState({ type: 'active', activeFlags: ['needsDecision'] }), 'waiting')
  assert.equal(client.markerOf('Please decide on the proposal'), 'waiting')
  assert.equal(client.markerOf('⚠ Approval'), 'waiting')
  assert.equal(client.markerOf('Notes about ⚠ Approval'), undefined)
  const sessionId = 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeee1'
  const legacyId = 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeee2'
  const project = path.join(home, 'transcripts-v2', 'project')
  const legacyProject = path.join(home, 'projects', 'project')
  await mkdir(project, { recursive: true })
  await mkdir(legacyProject, { recursive: true })
  await writeFile(path.join(legacyProject, legacyId + '.jsonl'), JSON.stringify({
    type: 'user', sessionId: legacyId, cwd: legacyProject, message: { content: 'An earlier session' },
    timestamp: new Date(at).toISOString()
  }) + '\n')
  await writeFile(path.join(project, sessionId + '.jsonl'), [
    { type: 'user', sessionId, cwd: project, message: { content: 'Old Claude prompt' } },
    { event: 'reply_ready', payload: { parts: [{ kind: 'words', value: 'New Claude answer' }] } },
    { event: 'reply_ready', flags: { internal: true }, payload: { parts: [{ kind: 'words', value: 'Helper output' }] } },
    { type: 'custom-title', customTitle: 'Earlier title' },
    { event: 'rename', newTitle: 'Recorded title' }
  ].map(row => JSON.stringify({ timestamp: new Date(at).toISOString(), ...row })).join('\n') + '\n')
  const listed = await client.claudeSessions()
  const current = listed.find(session => session.id === sessionId)
  assert.equal(current?.title, 'Recorded title')
  assert.equal(current?.cwd, project)
  assert.equal(listed.find(session => session.id === legacyId)?.title, 'An earlier session')
  assert.equal((await client.claudeConversation(legacyId))?.entries[0]?.text, 'An earlier session')
  assert.deepEqual((await client.claudeUsageFiles([home])).map(({ id }) => id).sort(), [sessionId, legacyId])
  const claude = await client.claudeConversation(sessionId)
  assert.deepEqual(claude?.entries.map(({ kind, text }) => ({ kind, text })), [
    { kind: 'you', text: 'Old Claude prompt' }, { kind: 'agent', text: 'New Claude answer' }
  ])

  const page = client.codexPage({ results: [{ id: 'turn', startedAt: at / 1000, events: [
    { id: 'you', type: 'userMessage', content: [{ type: 'text', text: 'Old Codex prompt' }] },
    { id: 'progress', kind: 'message_final', body: { phase: 'status_update', content: 'Looking up the answer' } },
    { id: 'agent', kind: 'message_final', body: { content: 'New Codex answer' } }
  ] }], nextCursor: 'older' })
  assert.equal(page.next, 'older')
  const codex = client.codexEntries(page.items)
  assert.equal(client.chatHistory({ entries: codex.slice(0, -1), more: false }, true).progress, 'Looking up the answer')
  const hermes = client.hermesEntries({ items: [
    { id: 1, timestamp: at / 1000, role: 'user', content: 'Old Hermes prompt' },
    { id: 2, timestamp: at / 1000, actor: 'agent', content: 'Checking the example', tool_calls: [
      { id: 'command', function: { name: 'local_exec', arguments: { command: 'echo example' } } }
    ] },
    { id: 3, timestamp: at / 1000, actor: 'tool', tool_call_id: 'command', content: '{"output":"example","exit_code":0}' },
    { id: 4, timestamp: at / 1000, actor: 'agent', content: 'New Hermes answer' }
  ] })
  assert.equal(hermes.find(row => row.kind === 'command')?.status, 'finished')

  for (const [runner, label, entries] of [
    ['claude', 'Claude', claude.entries],
    ['codex', 'Codex', codex],
    ['hermes', 'Hermes', hermes]
  ]) {
    const task = { key: runner + ':' + sessionId, id: sessionId, runner, agent: label, folder: project,
      title: 'Format fixture', state: 'idle', mine: true, commandsRunning: false, pending: [], updatedAt: at }
    const source = {
      detail: async () => ({ task, log: [] }),
      history: async () => client.chatHistory({ entries, more: false }, false),
      model: async () => null,
      usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }),
      limits: () => []
    }
    const query = { kind: 'session', task: task.key, view: 'chat', since: null, longReplies: true, cursorToken: true }
    const phone = (await client.phoneReport(source, [task], query)).report
    const desktop = (await client.phoneReport(source, [task], query, false, false, false, true)).report
    assert.equal(phone.history.recorded, true)
    assert.deepEqual(client.decodePhoneReport(JSON.parse(JSON.stringify(phone)), query, null), phone)
    assert.ok(client.decodeSessionReport(desktop, task.key, null))
    assert.deepEqual(phone.activity, desktop.activity)
    assert.deepEqual(phone.activity.filter(row => row.kind !== 'work').map(row => [row.kind, row.text]),
      [['you', `Old ${label} prompt`], ['agent', `New ${label} answer`]])
  }
})
