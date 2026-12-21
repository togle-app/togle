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
const tmp = fs.realpathSync(os.tmpdir())
const root = fs.mkdtempSync(path.join(tmp, 'togle-claude-copy-'))
const endpoint = windows ? 'togle-claude-copy-' + randomUUID() : path.join(root, 'ipc', 'host.sock')
const data = path.join(root, 'data')
const profile = 'claude-p-0123456789abcdef0123'
const home = path.join(data, 'claude', profile)
const project = path.join(root, 'project with spaces')
const thread = randomUUID()
const user = randomUUID()
const original = 'Keep the original company question exactly once.'
const adapter = path.join(root, windows ? 'adapter.cmd' : 'adapter')
const adapterErrors = path.join(root, 'adapter.stderr')
const harness = path.resolve(__dirname, 'acp-fixture.cjs')
const encodeCmd = file => '"' + file + '"'
const encodeSh = file => "'" + file.replaceAll("'", "'\\''") + "'"
const env = {...process.env, TOGLE_NATIVE_DEV_DATA: data, TOGLE_NATIVE_CLAUDE: process.execPath,
  TOGLE_NATIVE_CLAUDE_ACP: adapter, TOGLE_ACP_FIXTURE_PROFILE: 'claude', TOGLE_ACP_COPY_FIXTURE: '1'}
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
  const quote = windows ? encodeCmd : encodeSh
  const launch = `${quote(process.execPath)} ${quote(harness)} 2>>${quote(adapterErrors)}`
  const script = windows ? `@echo off\r\n${launch}\r\n` : `#!/bin/sh\nexec ${launch}\n`
  fs.writeFileSync(adapter, script, {mode:0o700})
  write(path.join(home, 'togle-profile.json'), {provider:'claude', id:profile, name:'Company'})
  const status = path.join(home, 'fixture-status.json')
  fs.writeFileSync(path.join(home, 'auth'), [
    "const assert = require('node:assert/strict')",
    "assert.deepEqual(process.argv.slice(2), ['status', '--json'])",
    "assert.equal(require('node:path').resolve(process.env.CLAUDE_CONFIG_DIR), process.cwd())",
    "console.log(require('node:fs').readFileSync('fixture-status.json', 'utf8'))",
  ].join('\n'))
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
  const ledger = path.join(project, 'acp-restores.jsonl')
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--preview')).applied, false)
  assert.equal(fs.existsSync(staged), false)
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--apply')).applied, true)
  assert.equal(JSON.parse(call('stage-legacy-claude', session, owner, transcript, '--apply')).already_staged, true)
  assert.equal(fs.readFileSync(staged, 'utf8'), bytes)

  await start()
  const chat = () => JSON.parse(call('chat', session))
  const resume = () => call('resume-acp', session)
  const failed = () => { const current = chat(); return current.disconnected && current }
  assert.equal(chat().can_resume, true)
  resume()
  assert.match((await retry(failed)).notice, /original verified Claude account/)
  assert.equal(fs.existsSync(path.join(home, 'projects')), false)
  assert.equal(fs.existsSync(ledger), false)
  write(status, {loggedIn:true, authMethod:'claude.ai', email:'example.invalid', configDirectory:home})
  resume()
  assert.match((await retry(failed)).notice, /original verified Claude account/)
  assert.equal(fs.existsSync(ledger), false)
  write(status, auth)
  fs.writeFileSync(path.join(home, 'omit-replay'), '')
  resume()
  assert.match((await retry(failed)).notice, /did not replay/)
  fs.unlinkSync(path.join(home, 'omit-replay'))
  resume()
  const connected = await retry(() => {
    const current = chat()
    return current.ready && current
  })
  assert.deepEqual(connected.messages.map(row => row.id), [user])
  assert.equal(connected.draft.text, 'My saved draft')
  assert.deepEqual(connected.queued.map(row => [row.text,row.state]), [['Do not resend this','unconfirmed']])
  assert.deepEqual(connected.pending, [])
  assert.equal(connected.can_save_copied_images, true)
  const picture = path.join(root, 'recovered.png')
  call('save-copied-image', session, connected.draft.images[0].id, picture)
  assert.equal(fs.readFileSync(picture).toString('base64'), photo)
  await stop()
  await start()
  resume()
  await retry(() => chat().ready)
  const restores = fs.readFileSync(ledger,'utf8').trim().split('\n').map(line => JSON.parse(line))
  assert.deepEqual(restores.map(row => [row.method,row.sessionId]), Array(3).fill(['session/load',thread]))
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
  if (fs.existsSync(adapterErrors)) {
    const stderr = fs.readFileSync(adapterErrors, 'utf8').trim()
    if (stderr) console.error('Claude fixture adapter stderr:\n' + stderr)
  }
  process.exitCode = 1
}).finally(async () => {
  if (processHost?.exitCode === null) {
    const exited = new Promise(resolve => processHost.once('exit', resolve))
    processHost.kill()
    await exited
  }
  const resolved = fs.realpathSync(root)
  assert.equal(path.dirname(resolved), tmp)
  assert(path.basename(resolved).startsWith('togle-claude-copy-'))
  fs.rmSync(resolved, {recursive:true, force:true})
})
