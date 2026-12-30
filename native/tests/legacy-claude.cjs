const assert = require('node:assert/strict')
const {execFileSync, spawn} = require('node:child_process')
const {createHash, randomUUID} = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const {setTimeout: delay} = require('node:timers/promises')

const windows = process.platform === 'win32'
const host = process.argv[2] ? path.resolve(process.argv[2])
  : path.join(__dirname, '..', 'target', 'debug', windows ? 'togle-native-host.exe' : 'togle-native-host')
const olderHost = process.argv[3] && path.resolve(process.argv[3])
// Windows can name this folder RUNNER~1. The host answers with its long name.
const tmp = fs.realpathSync.native(os.tmpdir())
const root = fs.mkdtempSync(path.join(tmp, 'togle-claude-copy-'))
const endpoint = windows ? 'togle-claude-copy-' + randomUUID() : path.join(root, 'ipc', 'host.sock')
const data = path.join(root, 'data')
const profile = 'claude-p-0123456789abcdef0123'
const home = path.join(data, 'claude', profile)
const project = path.join(root, 'project with spaces')
const thread = randomUUID()
const user = randomUUID()
const original = 'Keep the original company question exactly once.'
const terminal = path.join(root, windows ? 'claude-test.exe' : 'claude-test')
const env = {...process.env, TOGLE_NATIVE_DEV_DATA: data, TOGLE_NATIVE_CLAUDE: terminal,
  TOGLE_NATIVE_FIND_AGENTS: '0', TOGLE_NATIVE_SHARE_ALL: '0'}
const write = (target, value) => fs.writeFileSync(target, JSON.stringify(value))
const invoke = (program, ...args) => execFileSync(program, [endpoint, ...args], {
  cwd: root, env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: 12000,
})
const call = (...args) => invoke(host, ...args)
const retry = async check => {
  for (let i = 0; i < 100; i++) {
    const value = check()
    if (value) return value
    await delay(75)
  }
  assert.fail('Native host did not reach the expected state')
}

let processHost
async function start(program = host) {
  processHost = spawn(program, [endpoint, 'serve'], {cwd:root, env, stdio:'ignore',windowsHide:true})
  await retry(() => {
    try { invoke(program, 'status'); return true } catch { return false }
  })
}

async function stop(program = host) {
  if (!processHost || processHost.exitCode !== null) return
  const exited = new Promise(resolve => processHost.once('exit', resolve))
  invoke(program, 'shutdown')
  await exited
}

async function check() {
  fs.mkdirSync(home, {recursive:true, mode:0o700})
  fs.mkdirSync(project)
  execFileSync(process.env.RUSTC || 'rustc', ['--edition=2024', path.join(__dirname, 'terminal-agent.rs'), '-o', terminal], {windowsHide:true})
  write(path.join(home, 'togle-profile.json'), {provider:'claude', id:profile, name:'Company'})
  const status = path.join(home, 'fixture-status.json')
  const auth = {loggedIn:true, authMethod:'claude.ai', userUuid:'test-user', orgId:'company', configDirectory:home}
  write(status, {...auth, orgId:'personal'})
  const ownerTag = createHash('sha256').update(JSON.stringify(
    ['togle.signin.v1','claude','','test-user','company'],
  )).digest('hex').slice(0, 32)
  const owner = path.join(root, 'owner.json')
  write(owner, {format:'togle-legacy-claude-owner-1', profile, thread, tag:ownerTag})
  const transcript = path.join(root, thread + '.jsonl')
  const bytes = JSON.stringify({
    type:'user', uuid:user, parentUuid:null, sessionId:thread, cwd:project,
    message:{role:'user',content:original}, timestamp:new Date().toISOString(),
  }) + '\n'
  fs.writeFileSync(transcript, bytes)
  const photo = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
  const payload = path.join(root, 'archive-copy.json')
  const windowCopy = path.join(root, 'window-copy.json')
  write(windowCopy, {format:'togle-legacy-chat-window-1', source:{provider:'claude',profile,thread},
    draft:'My saved draft', draft_images:[{name:'Draft.png',data:photo}],
    unsent:[{text:'Do not resend this', receipt:'sending'}]})
  execFileSync(process.execPath, [path.resolve(__dirname, '../tools/export-legacy-conversation.cjs'),
    'claude',profile,transcript,payload,'--window-copy',windowCopy], {stdio:'pipe'})
  const {session} = JSON.parse(call('import-legacy-conversation', payload, '--apply'))
  const staged = path.join(data, 'claude-copy-sources', session + '.jsonl')
  const archive = path.join(data, 'imported-conversations', session + '.json')
  const untouched = fs.readFileSync(archive, 'utf8')
  const launches = () => fs.readdirSync(home).filter(file => /^fixture-\d+\.txt$/.test(file)).map(file =>
    fs.readFileSync(path.join(home, file), 'utf8').trimEnd().split(/\r?\n/))
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--preview')).applied, false)
  assert.equal(fs.existsSync(staged), false)
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--apply')).applied, true)
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--apply')).already_staged, true)
  assert.equal(fs.readFileSync(staged, 'utf8'), bytes)

  await start()
  const chat = () => JSON.parse(call('chat', session))
  const resume = () => call('resume-cli', session)
  const refuse = pattern => {
    assert.throws(resume, error => pattern.test(error.stderr.toString()))
    assert.equal(chat().disconnected, true)
    assert.equal(launches().length, 0)
  }
  assert.equal(chat().can_resume, true)
  refuse(/original verified Claude account/)
  assert.equal(fs.existsSync(path.join(home, 'projects')), false)
  write(status, {loggedIn:true, authMethod:'claude.ai', email:'example.invalid', configDirectory:home})
  refuse(/original verified Claude account/)
  write(status, auth)
  fs.appendFileSync(staged, 'changed')
  refuse(/changed|different|damaged|match/i)
  fs.writeFileSync(staged, bytes)
  // Only a terminal renderer can see that the CLI is ready. GitHub has none.
  const runs = count => retry(() => {
    const current = chat()
    const up = process.env.TOGLE_GHOSTTY_VT ? current.ready : !current.disconnected
    return up && launches().filter(lines => lines.length >= 3).length === count && current
  })
  resume()
  const connected = await runs(1)
  assert.deepEqual(connected.messages.map(row => row.id), [user])
  assert.equal(connected.draft.text, 'My saved draft')
  assert.deepEqual(connected.queued.map(row => [row.text,row.state]), [['Do not resend this','unconfirmed']])
  assert.deepEqual(connected.pending, [])
  assert.equal(connected.can_save_copied_images, true)
  const picture = path.join(root, 'recovered.png')
  call('save-copied-image', session, connected.draft.images[0].id, picture)
  assert.equal(fs.readFileSync(picture).toString('base64'), photo)
  const stopTerminal = async () => {
    call('stop', session)
    await retry(() => chat().disconnected)
  }
  await stopTerminal()
  await stop()
  await start()
  resume()
  await runs(2)
  assert.deepEqual(launches(), Array(2).fill([project, 'CLAUDE_CONFIG_DIR', '--resume ' + thread]))
  assert.deepEqual(chat().messages, connected.messages)
  assert.deepEqual(chat().draft, connected.draft)
  assert.deepEqual(chat().queued, connected.queued)
  await stopTerminal()
  assert.equal(fs.readFileSync(archive, 'utf8'), untouched)
  assert.equal(fs.readFileSync(transcript, 'utf8'), bytes)
  await stop()

  if (olderHost) {
    await start(olderHost)
    const rollback = JSON.parse(invoke(olderHost, 'chat', session))
    assert.deepEqual(rollback.messages, connected.messages)
    assert.deepEqual(rollback.draft, connected.draft)
    assert.deepEqual(rollback.queued, connected.queued)
    await stop(olderHost)
  }
  console.log('Copied Claude Code conversation verified across restart with its original workspace, Chat, image and unconfirmed send.')
}

check().catch(error => {
  console.error(error.stderr?.toString() || error)
  process.exitCode = 1
}).finally(async () => {
  if (processHost?.exitCode === null) {
    const exited = new Promise(resolve => processHost.once('exit', resolve))
    processHost.kill()
    await exited
  }
  const resolved = fs.realpathSync.native(root)
  assert.equal(path.dirname(resolved), tmp)
  assert(path.basename(resolved).startsWith('togle-claude-copy-'))
  fs.rmSync(resolved, {recursive:true, force:true})
})
