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

async function withUpdatedFormats() {
  const formats = new Map()
  for (const name of ['claude', 'codex', 'hermes']) {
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
  codex.records.page.fields.data = ['data', 'results']
  codex.records.turn.fields.items = ['items', 'events']
  codex.records.item.fields.type = ['type', 'kind']
  codex.records.item.fields.text = ['text', 'body.content']
  codex.records.item.values.type.agentMessage.push('message_final')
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
          ['codexPage, codexState, codexReply', '../src/main/runners/session-formats/codex.ts'],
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
    { id: 'agent', kind: 'message_final', body: { content: 'New Codex answer' } }
  ] }], nextCursor: 'older' })
  assert.equal(page.next, 'older')
  const codex = client.codexEntries(page.items)
  const hermes = client.hermesEntries({ items: [
    { id: 1, timestamp: at / 1000, role: 'user', content: 'Old Hermes prompt' },
    { id: 2, timestamp: at / 1000, actor: 'agent', content: 'New Hermes answer', tool_calls: [
      { id: 'command', function: { name: 'local_exec', arguments: { command: 'echo example' } } }
    ] },
    { id: 3, timestamp: at / 1000, actor: 'tool', tool_call_id: 'command', content: '{"output":"example","exit_code":0}' }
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
      history: async () => ({ entries }),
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
