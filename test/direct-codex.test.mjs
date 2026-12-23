
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { DirectCodex, inspectCodex, permissionFlags, answerCodexQuestion } from './.build/togle.mjs'

const title = state => '\x1b]0;' + state + '\x07'
const clear = '\x1b[H\x1b[2J'
const rule = '─'.repeat(70)
const editor = (draft = '', activity = '') => clear + '\x1b[?2004h' +
  '\x1b[6;1H' + activity + '\x1b[8;1H' + rule + '\x1b[9;1H› ' +
  (draft || '\x1b[2mAsk Codex to do anything\x1b[0m') + '\x1b[10;1H' + rule +
  '\x1b[11;1H  model · folder\x1b[12;1H  ← for agents · ? for shortcuts\x1b[9;3H'
const question = clear + '\x1b[8;1H  Choose a project\r\n  › 1. Example\r\n    2. Other\r\n  enter to submit answer | esc to interrupt'
const until = async check => {
  for (let i = 0; i < 120; i++) { if (check()) return; await delay(10) }
  assert.ok(check(), 'expected terminal transition')
}

function setup(t, initial = title('Ready') + editor(), permissions = false, readQuestions) {
  let data, exit
  const writes = []
  const term = {
    cols: 70, rows: 12, pid: 900, onData: cb => { data = cb }, onExit: cb => { exit = cb },
    write: s => writes.push(s)
  }
  const task = new DirectCodex('one', 'Test', 'folder', term, () => {}, () => {}, 'instance', permissions, readQuestions)
  data(initial)
  t.after(() => exit({exitCode:0}))
  return { task, data, writes, exit }
}

const followup = { id: '["request_user_input_async","call_one",0]', title: 'Which project?', options: ['Personal', 'Company'] }
const queued = (draft = '', count = 1) => editor(draft, '\x1b[4;1H• Working (1m • esc to interrupt)\r\n• Queued follow-up inputs\r\n  ? ' +
  count + (count > 1 ? ' questions' : ' question') + '\r\n    shift+← to answer')
const selecting = clear + '\x1b[8;1H• Queued follow-up inputs\r\n  Which project?\r\n  › 1. Personal\r\n  enter submit   ctrl+] skip   shift+→ main prompt'

test('a live queued question wins over Working and sends just the selected answer to its Codex ID', async t => {
  let reads = 0
  const { task, data, writes } = setup(t, title('Working') + queued(), true, async count => {
    assert.equal(count, 1)
    reads++
    return [followup]
  })
  task.setYolo(() => true)
  await until(() => task.pending.length === 1)
  const [request] = task.pending
  assert.equal(task.state, 'waiting')
  assert.equal(request.kind, 'question')
  assert.equal(request.codexFollowup, true)
  assert.equal(request.id, request.codexInputId)
  assert.equal(request.questions[0].id, followup.id)
  assert.deepEqual(request.questions[0].options, followup.options)
  data(title('Working') + queued())
  await delay(60)
  assert.equal(task.state, 'waiting')
  assert.equal(reads, 1, 'progress repaints do not re-read the turn')
  assert.equal(writes.length, 0, 'YOLO never answers')
  const sent = task.reply(request.id, 'Company')
  await assert.rejects(task.reply(request.id, 'Personal'), /still receiving/)
  await until(() => writes.length === 1)
  assert.equal(writes[0], '\x1b[200~' + answerCodexQuestion(followup, 'Company').replaceAll('\n', '\r') + '\x1b[201~')
  data(queued('[Pasted text]'))
  await until(() => writes.length === 2)
  assert.equal(writes[1], '\r')
  data(editor())
  await sent
  await until(() => task.state === 'working' && !task.pending.length)
  await assert.rejects(task.reply(request.id, 'Personal'), /no longer available/)
  assert.equal(writes.length, 2)
})

test('an answer hides the CLI queue but keeps its verified sibling answerable in the same turn', async t => {
  const second = { id: '["request_user_input_async","call_one",1]', title: 'Where?', options: [] }
  let checked = 0
  const { task, data, writes } = setup(t, title('Working') + queued('', 2), false, async count => {
    if (count === 2) return [followup, second]
    checked++
    return [second]
  })
  await until(() => task.pending.length === 2)
  const [first, next] = task.pending
  const sending = task.reply(first.id, 'Company')
  await until(() => writes.length === 1)
  data(queued('pasted', 2))
  await until(() => writes.length === 2)
  data(editor('', '• Working (3s • esc to interrupt)'))
  await sending
  assert.equal(task.state, 'waiting')
  assert.deepEqual(task.pending, [next])
  const last = task.reply(next.id, 'Windows')
  await until(() => writes.length === 3)
  assert.equal(checked, 1, 'hidden prompts must be verified again')
  assert.equal(writes[2], '\x1b[200~' + answerCodexQuestion(second, 'Windows').replaceAll('\n', '\r') + '\x1b[201~')
  data(editor('pasted'))
  await until(() => writes.length === 4)
  data(editor())
  await last
  assert.equal(task.state, 'working')
  assert.equal(task.pending.length, 0)
})

test('only a live queue counts, and native answers, turn end and late reads cannot resurrect cards', async t => {
  let finish
  let reads = 0
  const { task, data, writes } = setup(t, title('Working') + editor(), false, async () => {
    reads++
    if (reads === 1) return new Promise(resolve => { finish = resolve })
    return [followup]
  })
  data(editor('', '\x1b[5;1H• Queued follow-up inputs\r\n  ↳ ? 1 question\r\n    shift+← edit last queued message'))
  await delay(65)
  assert.equal(reads, 0)
  assert.equal(task.state, 'working')
  data(queued())
  await until(() => !!finish)
  assert.equal(task.state, 'waiting', 'the status need not wait for a history read')
  data(editor())
  await until(() => task.state === 'working')
  finish([followup])
  await delay(30)
  assert.equal(task.pending.length, 0)
  data(queued('my terminal draft'))
  await until(() => task.pending.length === 1)
  const request = task.pending[0]
  await assert.rejects(task.reply(request.id, 'Company'), /already a draft/)
  assert.equal(task.pending[0].id, request.id, 'failed submission remains answerable')
  data(selecting)
  await until(() => task.state === 'waiting' && !task.pending.length)
  assert.equal(task.waitingFor, 'an answer')
  await assert.rejects(task.reply(request.id, 'Company'), /no longer available/)
  data(title('Ready') + editor())
  await until(() => task.state === 'idle')
  assert.deepEqual(writes, [])
})

test('a second question survives the first answer and a delayed history write', async t => {
  const second = { id: '["request_user_input_async","call_one",1]', title: 'Anything else?', options: [] }
  let reads = 0
  const { task, data } = setup(t, queued('', 2), false, async count => {
    if (++reads === 1) return []
    return count === 2 ? [followup, second] : [second]
  })
  await until(() => task.pending.length === 2)
  const first = task.pending[0].id
  data(queued())
  await until(() => task.pending.length === 1)
  assert.equal(task.pending[0].questions[0].text, second.title)
  assert.equal(task.state, 'waiting')
  await assert.rejects(task.reply(first, 'Personal'), /no longer available/)
  data(editor())
  await until(() => !task.pending.length && task.state === 'idle')
})

test('the direct Codex screen reports work, compaction, waiting and completion without a second live client', async t => {
  const { task, data, writes } = setup(t)
  await until(() => task.state === 'idle')
  data('\x1b]0;Wor')
  data('king\x07')
  await until(() => task.state === 'working')
  data(editor('', '• Compacting context (1m 31s • esc to interrupt)'))
  await delay(60)
  assert.equal(task.state, 'working')
  data(question)
  await until(() => task.state === 'waiting')
  assert.equal(task.waitingFor, 'an answer')
  await assert.rejects(task.send('wrong destination'), /answer in Terminal/)
  assert.deepEqual(writes, [])
  data(editor())
  await until(() => task.state === 'working')
  assert.equal(task.waitingFor, undefined)
  data(title('Ready'))
  await until(() => task.state === 'idle')
  data('\x1b[1;1HWorking on this file')
  await delay(60)
  assert.equal(task.state, 'idle')
})

test('split panes ignore remnants of wider dividers in xterm, both before and after a paste', () => {
  for (const draft of ['', 'fix this as well']) {
    const cols = 98
    const divider = '─'.repeat(cols) + ' '.repeat(8) + '─'.repeat(93)
    const rows = [divider, '› ' + (draft || 'Ask Codex to do anything'), divider, '  gpt-5.4 · folder', '  ← for agents']
    const buffer = {
      baseY: 0, cursorY: 1,
      getLine(index) {
        return rows[index] !== undefined ? {
          translateToString: (_, from, to) => rows[index].slice(from, to).trimEnd(),
          getCell: () => ({ isDim: () => !draft })
        } : undefined
      }
    }
    const screen = { cols, rows: rows.length, buffer: { active: buffer } }
    assert.equal(inspectCodex(screen).draft, draft ? 'filled' : 'empty')
    rows[2] = '─'.repeat(cols - 1) + 'x'
    assert.equal(inspectCodex(screen).draft, undefined, 'visible changes still invalidate the editor')
  }
})

// Codex 0.179 with a plain Windows terminal draws blank padding around a bold
// prompt and hides the shortcut row while text is being edited.
const plainEditor = (draft = '') => clear + '\x1b[?2004h\x1b[9;1H\x1b[1m›\x1b[0m ' +
  (draft || '\x1b[2mAsk Codex to do anything\x1b[0m') + '\x1b[11;1H  gpt-5.4 default · folder' +
  (draft ? '' : '\x1b[12;1H  ← for agents · ? for shortcuts') + '\x1b[9;' + (3 + draft.length) + 'H'

test('the borderless native Codex editor accepts one Chat paste and protects an existing draft', async t => {
  const { task, data, writes } = setup(t, title('Ready') + plainEditor('already typed'))
  await assert.rejects(task.send('go'), /already a draft/)
  assert.deepEqual(writes, [])
  data(plainEditor())
  const sent = task.send('two\nlines')
  await until(() => writes.length === 1)
  data(plainEditor('lines').replace('\x1b[9;1H', '\x1b[8;1H').replace(' lines', ' two\x1b[9;1H  lines'))
  await until(() => writes.length === 2)
  data(title('Working') + plainEditor())
  await sent
  assert.deepEqual(writes, ['\x1b[200~two\rlines\x1b[201~', '\r'])
})

test('a split-sized Codex terminal can wrap the folder onto a second footer line', async t => {
  const narrow = draft => plainEditor(draft).replaceAll('[9;', '[8;')
    .replace('[11;1H  gpt-5.4 default · folder', '[10;1H  gpt-5.4 default · long\x1b[11;1H  folder')
  const { task, data } = setup(t, narrow(''))
  assert.equal((await task.screenBuffer.inspect(inspectCodex)).draft, 'empty')
  data(narrow('a draft'))
  assert.equal((await task.screenBuffer.inspect(inspectCodex)).draft, 'filled')
})

test('terminal scrollback and pickers do not qualify as a borderless Codex editor', async t => {
  const { task, data } = setup(t)
  for (const screen of [
    plainEditor().replace('\x1b[1m', ''),
    plainEditor() + '\x1b[6;3H',
    plainEditor() + '\x1b[9;8H',
    plainEditor() + '\x1b[10;1H  /help\x1b[9;3H',
    plainEditor() + '\x1b[11;1H\x1b[J  enter to select · esc to cancel\x1b[9;3H'
  ]) {
    data(screen)
    assert.equal((await task.screenBuffer.inspect(inspectCodex)).draft, undefined)
  }
})

test('a Codex CLI without title support uses the progress line above the editor only', async t => {
  const { task, data } = setup(t, editor())
  await until(() => task.state === 'idle')
  data(editor('', '• Working (1m 40s • esc to interrupt)'))
  await until(() => task.state === 'working')
  data(editor())
  await until(() => task.state === 'idle')
})

test('Chat pastes even short Codex replies once and waits for the live turn before acknowledging', async t => {
  const { task, data, writes } = setup(t)
  await until(() => task.state === 'idle')
  let done = false
  const prompt = 'Check this screenshot\nC:\\Users\\dev\\pasted\\paste-20261220-060011.png'
  const sent = task.send(prompt).then(() => { done = true })
  await until(() => writes.length === 1)
  assert.equal(writes[0], '\x1b[200~' + prompt.replace('\n', '\r') + '\x1b[201~')
  await delay(180)
  assert.equal(writes.length, 1, 'slow paste does not get a premature Enter')
  data(editor('Check this screenshot'))
  await until(() => writes.length === 2)
  assert.equal(writes[1], '\r')
  data(editor())
  await delay(100)
  assert.equal(done, false)
  data(title('Working'))
  await sent
  assert.equal(task.state, 'working')
  const next = task.send('Also check mobile')
  await until(() => writes.length === 3)
  data(editor('Also check mobile'))
  await until(() => writes.length === 4)
  data(editor())
  await next
  assert.deepEqual(writes.slice(2), ['\x1b[200~Also check mobile\x1b[201~','\r'])
})

test('a draft, user keystroke, or intervening choice stops automatic Codex submission', async t => {
  const { task, data, writes } = setup(t, title('Ready') + editor('partial'))
  await assert.rejects(task.send('more'), /already a draft/)
  await assert.rejects(task.send('/resume'), /command/)
  assert.equal(writes.length, 0)
  data(editor())
  const first = task.send('first')
  await until(() => writes.length === 1)
  task.write('z')
  data(editor('firstz'))
  await assert.rejects(first, /prompt changed/)
  data(editor())
  const second = task.send('second')
  await until(() => writes.length === 3)
  data(question)
  await assert.rejects(second, /answer in Terminal/)
  assert.equal(writes.includes('\r'), false)
})

test('only a session-local, enabled, matching permission handler can be provisioned', () => {
  const entry = {
    key: 'C:\\<session-flags>\\config.toml:permission_request:0:0',
    source: 'sessionFlags', eventName: 'permissionRequest', handlerType: 'command', command: 'fixed callback',
    matcher: '^(Bash|apply_patch)$', timeoutSec: 3600, async: false, enabled: true, isManaged: false,
    trustStatus: 'untrusted', currentHash: 'sha256:' + 'b'.repeat(64)
  }
  const flags = (patch = {}, extra = [], errors = []) => permissionFlags(entry.command,
    { data: [{ hooks: [{...entry, ...patch}, ...extra], errors }] })
  assert.equal(flags().length, 4)
  assert.equal(flags({key: '/<session-flags>/config.toml:permission_request:0:0'})?.length, 4)
  assert.ok(flags().at(-1).includes(entry.currentHash))
  assert.deepEqual(flags({}, [{...entry, source: 'user', command: 'user-owned'}]), flags())
  for (const change of [{source: 'user'}, {isManaged: true}, {enabled: false}, {async: true}, {command: 'other'},
    {matcher: '.*'}, {eventName: 'stop'}, {key: '/home/me/config.toml:permission_request:0:0'},
    {trustStatus: 'modified'}, {currentHash: 'wrong'}, {timeoutSec: 1}]) assert.equal(flags(change), undefined)
  assert.equal(flags({}, [entry]), undefined)
  assert.equal(flags({}, [], ['managed hooks only']), undefined)
})

const approval = {
  hook_event_name: 'PermissionRequest', session_id: 'one', turn_id: 'turn', tool_name: 'Bash', cwd: 'project',
  tool_input: {command: 'npm run lint', description: 'Check this file', sandbox_permissions: 'require_escalated'}
}

test('Chat can approve or deny one live Codex request and never types approval keys', async t => {
  const {task, writes, exit} = setup(t, title('Working') + editor(), true)
  assert.equal(task.yolo.enabled, false)
  const gone = new AbortController()
  const accepted = task.permission(approval, gone.signal)
  const [first] = task.pending
  assert.equal(task.state, 'waiting')
  assert.ok(first.remoteApprovalId)
  assert.deepEqual([first.command, first.raw, first.folder, first.reason, first.offersAlways, first.terminalApproval],
    ['npm run lint', 'npm run lint', 'project', 'Check this file', false, true])
  await assert.rejects(task.send('another'), /pending request/)
  task.answer(first.id, 'allow-once')
  assert.deepEqual(await accepted, {behavior:'allow'})
  const denied = task.permission(approval, gone.signal)
  const [second] = task.pending
  assert.notEqual(first.remoteApprovalId, second.remoteApprovalId)
  task.answer(first.id, 'allow-once')
  assert.equal(task.pending.length, 1)
  task.answer(second.id, 'refuse')
  assert.equal((await denied).behavior, 'deny')
  const lost = task.permission(approval, gone.signal)
  gone.abort()
  assert.equal(await lost, null)
  assert.equal(task.pending.length, 0)
  const closing = task.permission(approval, new AbortController().signal)
  exit({exitCode:0})
  assert.equal(await closing, null)
  assert.equal(task.pending.length, 0)
  assert.deepEqual(writes, [])
})

test('direct YOLO is session-scoped, revocable and never inferred from terminal text', async t => {
  const {task, writes, data} = setup(t, title('Working') + editor(), true)
  const other = setup(t)
  const events = []
  task.on(e => events.push(e))
  const ask = (event = approval) => task.permission(event, new AbortController().signal)
  const pending = ask()
  let allowed = true
  task.setYolo(() => allowed)
  assert.equal((await pending).behavior, 'allow')
  assert.equal((await ask()).behavior, 'allow')
  assert.equal(events.filter(e => e.type === 'request-ended' && e.automatic).length, 2)
  assert.equal(other.task.yolo, undefined)
  assert.equal(await other.task.permission(approval, new AbortController().signal), null)
  for (const change of [{hook_event_name:'PreToolUse'}, {tool_name:'mcp__company__send'}, {tool_name:'request_user_input'},
    {tool_input:{}}, {tool_input:{command:'curl', network_approval:true}}, {session_id:'other'}, {agent_id:'subagent'}, {turn_id:''}])
    assert.equal(await ask({...approval, ...change}), null)
  data(clear + '\x1b[12;1Henter to confirm | esc to cancel')
  await until(() => task.waitingFor === 'approval')
  assert.deepEqual(writes, [])
  assert.equal(task.pending.length, 0)
  allowed = false
  const patch = '*** Begin Patch\n*** Delete File: example.ts\n*** End Patch'
  const edit = ask({...approval, tool_name: 'apply_patch', tool_input: {command:patch}})
  assert.equal(task.yolo.enabled, false)
  assert.equal(task.pending[0].raw, 'apply_patch\n' + patch)
  task.answer(task.pending[0].id, 'refuse')
  assert.equal((await edit).behavior, 'deny')
})

test('a locked or closed Codex session never reports a successful delivery', async t => {
  const { task, data, writes, exit } = setup(t, clear + '\x1b[12;1H r retry   f fork   ←/esc command center')
  await assert.rejects(task.send('one'))
  assert.equal(writes.length, 0)
  data(title('Ready') + editor())
  await until(() => task.state === 'idle')
  const sent = task.send('two')
  await until(() => writes.length === 1)
  exit({exitCode:0})
  await assert.rejects(sent, /closed/)
})
