// Conversations that a person had with Claude Code, Codex and Hermes before
// Togle. The home folder, its accounts and every word in it are made up.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdir, readFile, realpath, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { directLine } from './paired-continuation.mjs'

const words = 'Go on with it'
const answer = 'CLI received ' + words

// The host gets this home in place of the person's own. The test stands for
// the editor that has one of the conversations open.
export function madeUpHome({builder, folder, agent, env}) {
  const home = JSON.parse(execFileSync(builder, [folder, agent, String(process.pid)], {windowsHide: true, encoding: 'utf8'}))
  for (const name of home.unset) delete env[name]
  Object.assign(env, home.env)
  return home
}

const made = (home, key) => home.sessions.find(row => row.key === key)
const newest = home => [...home.sessions].sort((a, b) => b.updated_at - a.updated_at)
// A paired device gets the conversations of a week. Togle never ran one of
// these, so none has stopped.
const shared = home => newest(home).filter(row => row.this_week)
  .map(({key, title, account}) => [title, account, 'idle', key === 'editor'])

function conversations(client, home) {
  const list = async () => (await client.call('list')).data
  const row = async (key, snapshot) => {
    const rows = (snapshot ?? await list()).filter(row => row.label === made(home, key).title)
    assert.equal(rows.length, 1, made(home, key).title + ' is listed once')
    return rows[0]
  }
  const trace = async pid => (await readFile(path.join(home.notes, `fixture-${pid}.txt`), 'utf8')).trimEnd().split(/\r?\n/)
  return {list, row, trace}
}

async function grant(client, device) {
  for (const access of ['chat', 'terminal']) {
    const saved = await client.call('set_device_' + access, {device, enabled: true})
    assert.equal(saved.result, 'device_setup', JSON.stringify(saved))
  }
}

// The agent of the account runs in the folder of the project, once, and goes
// on with the same conversation.
export async function continued({client, home, key, id, until}) {
  const {row, trace} = conversations(client, home)
  const master = await until(async () => {
    const now = await row(key)
    return !now.ended && now
  }, made(home, key).title + ' at its CLI prompt')
  assert.equal(master.id, id)
  assert.equal(master.outside, undefined)
  const [folder, account, args] = await until(async () => {
    const lines = await trace(master.pid).catch(() => [])
    return lines.length >= 3 && lines
  }, 'the agent of ' + made(home, key).title)
  assert.equal(await realpath(folder), await realpath(made(home, key).folder))
  const {provider, thread, account: name} = made(home, key)
  const variable = {claude: 'CLAUDE_CONFIG_DIR', codex: 'CODEX_HOME', hermes: 'HERMES_HOME'}[provider]
  // Claude Code and Codex find their ordinary folder without help.
  if (name === 'Default' && provider !== 'hermes') assert.equal(account, variable + ' is not set')
  else assert(account.startsWith(variable + '=') && account.endsWith(path.basename(made(home, key).home)), account)
  assert.equal(args, {claude: `--resume ${thread}`,
    codex: `--no-daemon --sandbox danger-full-access --ask-for-approval on-request resume ${thread}`,
    hermes: `--tui --resume ${thread} --no-restore-cwd`}[provider])
  return {pid: master.pid, said: async () => (await trace(master.pid)).slice(3)}
}

export async function checkFound({client, home, until}) {
  const {list} = conversations(client, home)
  const rows = await until(async () => {
    const found = await list()
    return found.length && found
  }, 'the conversations that the agents keep')
  assert.deepEqual(rows.map(({label, cli, outside}) => [label, cli.provider, cli.name, outside]),
    newest(home).map(({key, title, provider, account}) => [title, provider, account, key === 'editor' ? 'window' : 'saved']))
  const {data: setup} = await client.call('local_setup')
  for (const {provider, executable} of setup.agents) {
    assert.equal(path.basename(executable, path.extname(executable)), provider)
    assert.equal(path.dirname(executable), path.resolve(home.bin))
  }
  assert.equal(setup.profiles.length, home.accounts.length)
  console.log('The host found three programs, five accounts and eight conversations by itself.')
}

// Exercise the same review and copy requests as desktop Settings. The source
// is a disposable Electron-format checklist alongside the made-up profiles.
export async function checkPreviousTasks({client, home}) {
  const config = process.platform === 'darwin'
    ? path.join(home.env.HOME, 'Library/Application Support') : home.env.APPDATA
  const previous = path.join(config, 'togle-dev')
  assert(previous.startsWith(home.root + path.sep))
  await mkdir(previous, {recursive: true})
  const file = path.join(previous, 'to-do.md')
  const original = [
    '# To do',
    '- [ ] Fence <!-- togle:task=codex:' + made(home, 'codex').thread + ' --> <!-- togle:id=0123456789abcdef0123456789abcdef -->',
    '- [x] Garden <!-- togle:task=claude:' + made(home, 'garden').thread + ' -->',
    '- [ ] Review <!-- togle:task=codex-p-1234567890abcdefabcd:' + made(home, 'codex').thread + ' -->',
    ''
  ].join('\r\n')
  await writeFile(file, original, {flag: 'wx'})
  const check = async review => {
    const answer = await client.call('previous_tasks', {review})
    assert.equal(answer.result, 'previous_tasks', JSON.stringify(answer))
    return answer.data
  }
  const preview = await check()
  assert.deepEqual([preview.new, preview.existing, preview.linked, preview.missing, preview.applied], [3, 0, 2, 1, false])
  assert.equal((await client.call('tasks')).data.length, 0)
  await writeFile(file, original.replace('Fence', 'A revised task'))
  assert.equal((await client.call('previous_tasks', {review: preview.review})).result, 'error')
  assert.equal((await client.call('tasks')).data.length, 0)
  await writeFile(file, original)
  const copy = await check((await check()).review)
  assert.equal(copy.applied, true)
  assert.equal(await readFile(file, 'utf8'), original)
  const tasks = (await client.call('tasks')).data
  const {row} = conversations(client, home)
  for (const [key, title, done] of [['codex', 'Fence', false], ['garden', 'Garden', true]]) {
    const task = tasks.find(task => task.title === title)
    assert.equal(task.done, done)
    assert.deepEqual(task.sessions, [(await row(key)).id])
  }
  assert.equal(tasks.find(task => task.title === 'Review').sessions?.length ?? 0, 0)
  assert.equal((await check()).new, 0)
  console.log('Desktop task migration copied three tasks once, preserved completed work and matched only the original provider and account.')
}

// The manager of the group reads another computer of the same person, and
// continues a conversation there.
export async function checkFoundOnComputer({owner, peer, peerId, hostId, home, until, stopFixture}) {
  const result = ticket => until(async () => {
    const reply = await owner.call('device_read', {ticket})
    return reply.result !== 'device_read_pending' && reply
  }, 'the answer of the paired computer')
  const read = async task => {
    const started = await owner.call('start_device_read', {device: peerId, ...(task ? {task, rich_chat: true} : {})})
    assert.equal(started.result, 'device_read_ticket', JSON.stringify(started))
    const reply = await result(started.data)
    assert.equal(reply.result, task ? 'paired_chat' : 'device_sessions', JSON.stringify(reply))
    return reply.data
  }
  await grant(peer, hostId)
  const rows = await read()
  assert.deepEqual(rows.map(row => [row.title, row.profile_label, row.state, row.elsewhere === true]), shared(home))
  const older = made(home, 'old')
  assert(!rows.some(row => row.title === older.title))
  const history = async page => {
    const query = await owner.call('start_device_history', {device: peerId, window: {page}})
    assert.equal(query.result, 'device_read_ticket', JSON.stringify(query))
    const list = await result(query.data)
    assert.equal(list.result, 'paired_sessions', JSON.stringify(list))
    return list.data
  }
  const first = await history(0)
  assert.deepEqual(first.history, {page: 0, more: true})
  const page = await history(1)
  assert.deepEqual(page.history, {page: 1, more: false})
  const old = page.sessions.find(row => row.title === older.title)
  assert(old, 'the requested older conversation is in its own device list')
  assert.deepEqual((await read(old.key)).messages.map(row => row.text), older.texts)
  assert(!(await read()).some(row => row.title === older.title), 'the recent list stays recent')
  console.log('The managing computer opened a conversation older than one week on demand and returned to the recent list.')
  const task = key => rows.find(row => row.title === made(home, key).title).key
  for (const key of ['editor', 'gone']) assert(!(await read(task(key))).continuation, key)
  const saved = await read(task('hermes'))
  assert.deepEqual(saved.messages.map(row => row.text), made(home, 'hermes').texts)
  assert.equal(saved.state, 'idle')
  assert(saved.continuation && !saved.can_send && !saved.terminal)
  const act = await owner.call('start_device_chat_action', {device: peerId, task: task('hermes'),
    request: {kind: 'continue', offer: saved.continuation}})
  assert.equal(act.result, 'device_chat_ticket', JSON.stringify(act))
  const answer = await result(act.data.ticket)
  assert.equal(answer.result, 'ok', JSON.stringify(answer))
  const id = Number(task('hermes'))
  await continued({client: peer, home, key: 'hermes', id, until})
  const running = await until(async () => {
    const now = await read(task('hermes'))
    return now.can_send && now
  }, 'the running conversation on the managing computer')
  assert(running.terminal && !running.continuation)
  await stopFixture(peer, id)
  console.log('The managing computer listed the same conversations of a paired computer and continued one of Hermes there.')
}

export async function checkFoundOnPhone({client, phone, guest, device, home, until, stopFixture}) {
  const {list, row} = conversations(client, home)
  const count = (await list()).length
  const line = directLine({phone, guest, until})
  try {
    await phone.wantTasks(guest, {})
    const {tasks} = await until(() => line.tasks()?.tasks && line.tasks(), 'the conversations on the paired phone')
    assert.deepEqual(tasks.map(row => [row.title, row.nativeProfileLabel, row.state, row.nativeElsewhere === true]), shared(home))
    // A local IPC connection has one in-flight request. Resolve every title
    // against the same response so a refresh cannot change the mapping.
    const snapshot = await list()
    const keys = {}
    for (const {key} of home.sessions) keys[key] = (await row(key, snapshot)).id
    const read = async (key, query = {}) => (await line.request({kind: 'phone-read', query: {kind: 'session',
      task: String(keys[key]), view: 'chat', native_history: true, native_drafts: true, native_continue: true, ...query}})).report
    const said = report => report.activity.map(row => row.text)
    // Without a grant a phone reads and nothing else.
    const before = await read('garden')
    assert.deepEqual(said(before), made(home, 'garden').texts)
    assert.equal(before.state, 'idle')
    assert(!before.canSend && !before.native_continue)

    await grant(client, device)
    let page = await read('long')
    const all = said(page)
    let pages = 1
    while (page.earlier) {
      page = await read('long', {before: page.earlier})
      assert(page.activity.length)
      all.unshift(...said(page))
      pages += 1
    }
    assert(pages > 3)
    assert.deepEqual(all, made(home, 'long').texts)
    for (const key of ['editor', 'gone']) assert.equal((await read(key)).native_continue, undefined, key)
    for (const key of ['garden', 'codex']) {
      const {native_continue: offer, native_terminal: terminal} = await read(key)
      assert(offer && !terminal, 'a saved conversation offers Continue')
      const act = () => line.request({kind: 'act', act: {what: 'continue-cli', task: String(keys[key]), ...offer}})
      const [one, two] = await Promise.all([act(), act()])
      assert.deepEqual([one.ok, two.ok].sort(), [false, true], one.message ?? two.message)
      const agent = await continued({client, home, key, id: keys[key], until})
      await until(async () => (await client.call('codex_chat', {session: keys[key]})).data.ready, 'the prompt of ' + key)
      assert.equal(await phone.act(guest, {what: 'send-message', task: String(keys[key]),
        id: randomUUID().replaceAll('-', '').slice(0, 24), createdAt: Date.now(), text: words}), 'sent')
      const now = await until(async () => {
        const report = await read(key)
        return report.activity.at(-1).text === answer && report
      }, 'the answer in the same conversation')
      assert.deepEqual(said(now), [...made(home, key).texts, words, answer])
      assert(now.canSend && !now.native_continue)
      assert.deepEqual(await agent.said(), [words])
      await stopFixture(client, keys[key])
      await until(async () => {
        const saved = await row(key)
        return saved.ended && saved.can_resume && !saved.outside
      }, 'the saved session of Togle')
    }
    assert.equal((await list()).length, count)
  } finally {
    line.close()
  }
  console.log('A paired phone read a week of conversations from outside Togle, a long one to its start, and continued one of Claude Code and one of Codex.')
}

export async function checkFoundOnAndroid({app, client, device, host, home, until, stopFixture, replyBox}) {
  const {adb, labels, named, tapLabel, tapEditor, tapReply, tapControlForSession, openSessions, seeSession, seeLabel, seeSummary, type, capture} = app
  const title = key => made(home, key).title
  const {row} = conversations(client, home)
  await grant(client, device)
  const listed = () => {
    const rows = labels()
    return home.sessions.filter(({title}) => rows.some(row => row.includes(`="${title}, `))).map(row => row.key)
  }
  // A person with many conversations looks for one by a word of its title.
  const search = async word => {
    await tapEditor('Search projects or sessions')
    await delay(300)
    type(word)
  }
  const show = async (key, word) => {
    await search(word)
    await until(() => listed().join() === key, 'only the conversation with ' + word, 20)
    await tapControlForSession(title(key))
  }
  const back = async () => {
    await tapLabel('Back to list')
    await until(() => seeLabel('New session'), 'the list of sessions', 15)
    if (seeLabel('Clear search')) await tapLabel('Clear search')
    await until(() => !seeLabel('Clear search'), 'every conversation', 15)
  }
  const thisWeek = home.sessions.filter(row => row.this_week).map(row => row.key)
  await openSessions()
  await until(() => listed().join() === thisWeek.join(), 'the conversations of a week', 40)
  capture('android-found-list.png')
  await search('winter')
  await until(() => seeLabel('No matching sessions'), 'an answer for an older conversation', 15)
  await tapLabel('Clear search')
  await tapLabel('Older sessions')
  await until(() => seeSession(title('old')), 'the older sessions of this device', 25)
  capture('android-older-session.png')
  await tapLabel('Newer sessions')
  await until(() => listed().join() === thisWeek.join(), 'only the recent conversations again', 25)
  await show('studio', 'rye')
  await until(() => seeLabel('Saved conversation') && seeSummary(made(home, 'studio').texts.at(-1)), 'a saved conversation', 25)
  assert(seeSummary(`Continue this session on ${host} to reply here.`) && !seeLabel(replyBox))
  capture('android-found-saved.png')
  const {id} = await row('studio')
  await tapLabel('Continue session')
  const agent = await continued({client, home, key: 'studio', id, until})
  await until(() => seeLabel(replyBox) && !seeLabel('Continue session'), 'the reply box of the same conversation', 25)
  await tapReply()
  type(words)
  await tapLabel('Send message')
  await until(async () => (await agent.said()).includes(words) && seeSummary(answer), 'the answer on the phone', 25)
  assert.deepEqual(await agent.said(), [words])
  capture('android-found-continued.png')
  await stopFixture(client, id)
  await back()

  await show('editor', 'roses')
  await until(() => seeLabel('Read-only conversation'), 'a conversation that an editor has open', 25)
  assert(seeSummary(`It runs in its own window on ${host}, where it is answered.`))
  assert(!seeLabel('Continue session') && !seeLabel(replyBox))
  capture('android-found-editor.png')
  await back()

  await show('long', 'catalogue')
  const long = made(home, 'long').texts
  await until(() => seeSummary(long.at(-1)), 'the end of a long conversation', 25)
  // Android also names what lies above the part that shows. The page is at its
  // start when a swipe no longer moves the link there.
  const bounds = attributes => attributes?.match(/bounds="\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]"/)?.slice(1).map(Number)
  const [, , width, height] = bounds(labels()[0])
  const middle = String(Math.floor(width / 2))
  let place
  for (let swipe = 0; ; swipe += 1) {
    assert(swipe < 40, 'The start of the loaded part never shows')
    const now = bounds(labels().find(row => named(row, 'Show earlier messages')))
    if (now?.[1] > 0 && now.join() === place?.join()) break
    place = now
    adb('shell', 'input', 'swipe', middle, String(Math.floor(height * .3)), middle, String(Math.floor(height * .7)), '120')
    await delay(700)
  }
  // One answer to a phone holds 24 messages.
  assert(seeSummary(long.at(-24)) && !seeSummary(long.at(-25)))
  await tapLabel('Show earlier messages')
  await until(() => seeSummary(long.at(-25)), 'the part before it', 25)
  capture('android-found-earlier.png')
  await back()
  console.log('The phone listed a week of conversations from outside Togle, continued one, left the one in an editor alone and read an earlier part of a long one.')
}
