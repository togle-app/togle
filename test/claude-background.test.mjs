// Claude Code's background sessions: how Togle starts them, opens their screen, hears what they ask, stops them, and finds
// them again after it quit. A stand-in for Claude Code (fake-claude-bg.mjs) answers the commands as Claude Code 2.1.323 does
// on this computer; what it does is described at its top.
import assert from 'node:assert/strict'
import { execFile, execFileSync, spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { after, test } from 'node:test'
import { workDir } from './helpers.mjs'
workDir('claude-background')
const T = await import('./.build/togle.mjs')

const fakeBg = path.join(import.meta.dirname, 'fake-claude-bg.mjs')
const hookOf = settings => JSON.parse(readFileSync(settings, 'utf8')).hooks.PermissionRequest[0].hooks[0]
const urlOf = settings => {
  const hook = hookOf(settings)
  return hook.url ?? hook.args.at(-1)
}
const made = []
const homes = []
const scratch = () => {
  // The folder as the system names it: on a Mac the temporary folder is /var/folders/..., which is a link to /private/var/folders/..., and a program
  // started in it says the second when it is asked where it is.
  const dir = realpathSync(mkdtempSync(path.join(os.tmpdir(), 'togle-claude-bg-')))
  made.push(dir)
  return dir
}
after(() => {
  for (const home of homes) {
    try {
      execFileSync(process.execPath, [fakeBg, '__killall'], { env: { ...process.env, FAKE_CLAUDE_HOME: home } })
    } catch {
      // Nothing to end.
    }
  }
  for (const dir of made) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
})

const alive = (pid) => {
  if (!pid) return false
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
// A whole run starts many programs at once, and a wait that is long enough alone has run out under that load.
const until = async (check, what, ms = 30_000) => {
  const start = Date.now()
  while (Date.now() - start < ms) {
    const value = await check()
    if (value) return value
    await sleep(25)
  }
  assert.fail(`timed out waiting for ${what}`)
}
const strip = (text) => text.replace(/\x1b\[[0-9;?<>=]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)/g, '').replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, '')

/** Claude Code as the tests have it: a backend over the stand-in, its state folder, what its screens printed, and a kept folder. */
function claude(options = {}) {
  const home = options.home ?? scratch()
  if (!homes.includes(home)) homes.push(home)
  const keep = options.keep ?? scratch()
  const chunks = []
  const backend = new T.ClaudeBackend({
    command: [process.execPath, fakeBg],
    env: { ...process.env, FAKE_CLAUDE_HOME: home, ...(options.env ?? {}) },
    stored: async () => [],
    told: (chunk) => chunks.push(chunk),
    keep,
    every: { busy: 100, idle: 300 },
    said: async () => '',
    input: async session => {
      const files = readdirSync(path.join(home, 'jobs')).filter(name => name.endsWith('.json'))
      const matching = files.map(file => job(home, file.slice(0, -5))).find(row => row.sessionId === session)
      return { queued: [], said: matching?.heard ?? [] }
    },
    ...(options.backend ?? {})
  })
  return { backend, home, keep, chunks, text: (key) => strip(chunks.filter((chunk) => chunk.key === key).map((chunk) => chunk.data).join('')).replace(/\s+/g, ' ') }
}
/** The fake writes a job file in place, so a read in the middle of a write is cut short: look again until it parses. */
const job = (home, id) => {
  const file = path.join(home, 'jobs', `${id}.json`)
  for (let attempt = 0; ; attempt++) {
    try { return JSON.parse(readFileSync(file, 'utf8')) }
    catch (error) {
      if (!(error instanceof SyntaxError) || attempt >= 50) throw error
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20)
    }
  }
}
const watch = (task) => {
  const events = []
  task.on((event) => events.push(event))
  return events
}
const type = (task, words) => task.terminal.write(`${words}\r`)

test('a confirmed remote handoff keeps the saved Claude conversation and requires local approvals', {
  skip: process.platform !== 'linux', timeout: 45_000
}, async () => {
  const folder = scratch()
  const saved = { id: '8df56bf8-bf58-4814-aa5f-684efa9d755c', title: 'Disposable terminal session', cwd: folder, updatedAt: Date.now() }
  const { backend, home, chunks } = claude({ backend: { stored: async () => [saved], written: async () => saved.updatedAt } })
  const original = spawn(process.execPath, ['-e', `
    process.title = 'claude'
    const helper = require('node:child_process').spawn(process.execPath, ['-e', 'process.stdin.resume()'], { stdio: ['pipe', 'ignore', 'ignore'] })
    helper.on('error', () => process.exit(1))
    setInterval(() => {}, 1000)
  `], { cwd: folder, stdio: 'ignore' })
  const registry = path.join(home, 'interactive.json')
  const writeRegistry = (status) => writeFileSync(registry, JSON.stringify([{ sessionId: saved.id, cwd: folder, pid: original.pid, status }]))
  const closed = new Promise(resolve => original.once('exit', (_code, signal) => {
    writeFileSync(registry, '[]')
    resolve(signal)
  }))
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  try {
    writeRegistry('idle')
    const task = await until(async () => {
      const view = (await hub.list()).find(item => item.id === saved.id)
      return view && T.claudeHandoffOffer(view)?.token ? view : undefined
    }, 'the disposable terminal to be identified')
    const { token } = T.claudeHandoffOffer(task)
    await assert.rejects(hub.takeOverFromDevice(task, token, () => false), { message: 'Sharing access changed.' })
    assert.equal(alive(original.pid), true)
    writeRegistry('busy')
    await assert.rejects(hub.takeOverFromDevice(task, token, () => true), /session changed/)
    assert.equal(alive(original.pid), true)
    const working = await until(async () => {
      const view = (await hub.list()).find(item => item.id === saved.id)
      return view?.state === 'working' ? view : undefined
    }, 'the current turn')
    const interrupt = T.claudeHandoffOffer(working)
    assert.equal(interrupt.interrupts, true)
    assert.ok(interrupt.token && interrupt.token !== token)
    assert.equal(T.claudeHandoffOffer({ ...working, updatedAt: working.updatedAt + 1 }).token, interrupt.token)
    await hub.takeOverFromDevice(working, interrupt.token, () => true)
    assert.equal(await closed, 'SIGTERM')
    const adopted = (await hub.detail(task.key)).task
    assert.equal(adopted.id, saved.id)
    assert.equal(adopted.mine, true)
    const resumed = job(home, adopted.job)
    assert.equal(resumed.sessionId, saved.id)
    assert.deepEqual(resumed.args.slice(-2), ['--permission-mode', 'default'])
    assert.ok(JSON.parse(readFileSync(resumed.settings, 'utf8')).permissions.ask.includes('Bash'))
    await hub.sendFromPhone(task.key, 'continue this conversation')
    await until(() => strip(chunks.map(chunk => chunk.data).join('')).includes('fine, continue this conversation'),
      'the resumed session to receive the reply', 5_000)
  } finally {
    original.kill()
    await hub.dispose()
  }
})

test('remote handoff recognizes a native Claude background worker with a rewritten process title', { skip: process.platform !== 'linux' }, async () => {
  const folder = scratch()
  const versions = path.join(folder, 'claude', 'versions')
  mkdirSync(versions, { recursive: true })
  const binary = path.join(versions, '2.1.333')
  copyFileSync(process.execPath, binary)
  const info = { runner: 'claude', id: '720db2c5-4a89-4d90-8e77-2da692d4d994', folder,
    job: '720db2c5', state: 'idle', updatedAt: Date.now() }
  for (const executable of [binary, process.execPath]) {
    const proc = spawn(executable, ['-e', "process.title='claude bg-spare'; console.log('ready'); setInterval(()=>{}, 10_000)"], { cwd: folder })
    try {
      await new Promise((resolve, reject) => {
        proc.stdout.once('data', resolve)
        proc.once('error', reject)
        proc.once('exit', code => reject(new Error('Worker exited with ' + code)))
      })
      const offer = T.claudeHandoffOffer({ ...info, jobPid: proc.pid })
      if (executable === binary) {
        assert.equal(offer?.kind, 'background')
        assert.ok(offer.token)
      } else assert.equal(offer, undefined)
    } finally {
      proc.kill()
      if (proc.exitCode === null && proc.signalCode === null) await new Promise(resolve => proc.once('exit', resolve))
    }
  }
})

test('remote handoff resumes saved, idle and working background Claude sessions', {
  skip: process.platform !== 'linux', timeout: 45_000
}, async () => {
  const folder = scratch()
  const saved = { id: '720db2c5-4a89-4d90-8e77-2da692d4d994', title: 'Saved conversation', cwd: folder, updatedAt: Date.now() }
  const external = claude()
  const existing = await external.backend.start({ folder, prompt: '' })
  const stopped = await external.backend.start({ folder, prompt: '' })
  const running = await external.backend.start({ folder, prompt: 'long' })
  await until(() => job(external.home, running.screen.job).status === 'busy', 'the background turn to start')
  await connected(stopped)
  await external.backend.close()
  execFileSync(process.execPath, [fakeBg, 'stop', stopped.screen.job], { env: { ...process.env, FAKE_CLAUDE_HOME: external.home } })
  await until(() => !alive(job(external.home, stopped.screen.job).pid), 'the stopped Claude worker to exit')
  const idlePid = job(external.home, existing.screen.job).pid
  const { backend, home } = claude({
    home: external.home,
    env: { FAKE_CLAUDE_SAVED_OPTIONS: '1' },
    backend: { stored: async () => [
      saved,
      { ...saved, id: existing.id, title: 'Idle background conversation' },
      { ...saved, id: stopped.id, title: 'Stopped background conversation' },
      { ...saved, id: running.id, title: 'Working background conversation' }
    ] }
  })
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  try {
    const savedTask = (await hub.list()).find(task => task.id === saved.id)
    const continuation = T.claudeHandoffOffer(savedTask)
    assert.equal(continuation.kind, 'saved')
    await hub.takeOverFromDevice(savedTask, continuation.token, () => true)
    const first = (await hub.detail(savedTask.key)).task
    assert.equal(first.mine, true)
    assert.ok(JSON.parse(readFileSync(job(home, first.job).settings, 'utf8')).permissions.ask.includes('Bash'))

    const stoppedTask = (await hub.list()).find(task => task.id === stopped.id)
    const stoppedOffer = T.claudeHandoffOffer(stoppedTask)
    assert.equal(stoppedOffer.kind, 'saved')
    assert.equal(stoppedOffer.needsTerminal, true)
    assert.deepEqual(await backend.handoffOffer(stoppedTask, true), stoppedOffer)
    await assert.rejects(hub.takeOverFromDevice(stoppedTask, stoppedOffer.token, () => true, true), /session changed/)
    await hub.takeOverFromDevice(stoppedTask, stoppedOffer.token, () => true)
    assert.equal((await hub.detail(stoppedTask.key)).task.job, stopped.screen.job)
    await until(() => alive(job(home, stopped.screen.job).pid), 'the original stopped job to resume')

    const background = (await hub.list()).find(task => task.id === existing.id)
    const offer = T.claudeHandoffOffer(background)
    assert.equal(offer.kind, 'background')
    assert.ok(offer.token)
    const workingOffer = T.claudeHandoffOffer({ ...background, state: 'working' })
    assert.equal(workingOffer?.interrupts, true)
    assert.ok(workingOffer?.token && workingOffer.token !== offer.token)
    assert.deepEqual(T.claudeHandoffOffer({ ...background, shells: [{ id: 'build', label: 'Test command' }] }), { kind: 'background', needsTerminal: true })
    await hub.takeOverFromDevice(background, offer.token, () => true)
    const resumed = (await hub.detail(background.key)).task
    assert.equal(resumed.id, existing.id)
    assert.equal(resumed.mine, true)
    assert.equal(job(home, resumed.job).pid, idlePid, 'the existing idle worker keeps running')
    assert.equal(resumed.yolo, undefined, 'Togle approval controls require its own permission hook')

    const active = (await hub.list()).find(task => task.id === running.id)
    const interrupted = T.claudeHandoffOffer(active)
    assert.equal(active.state, 'working')
    assert.equal(interrupted.interrupts, true)
    await hub.takeOverFromDevice(active, interrupted.token, () => true)
    assert.equal((await hub.detail(active.key)).task.mine, true)
    assert.equal(readdirSync(path.join(home, 'jobs')).length, 4, 'all handoffs kept the original session')
  } finally {
    await hub.dispose()
  }
})

test('phone continuation reopens a stopped Togle Claude job with its original settings and Chat', {
  timeout: 45_000
}, async () => {
  const folder = scratch()
  const saved = { id: '5ba73016-141f-4dab-9679-f72dfec697ab', title: 'Saved Togle conversation', cwd: folder, updatedAt: Date.now() }
  const flags = ['--model', 'sonnet', '--permission-mode', 'default']
  const first = claude({ backend: { stored: async () => [saved] } })
  const original = await first.backend.resume(saved.id, { folder, asks: true, flags })
  const jobId = original.screen.job
  await connected(original)
  await first.backend.close()
  const { home, keep } = first
  const settings = job(home, jobId).settings
  execFileSync(process.execPath, [fakeBg, 'stop', jobId], { env: { ...process.env, FAKE_CLAUDE_HOME: home } })
  await until(() => !alive(job(home, jobId).pid), 'the original worker to exit')

  const configDir = scratch()
  const jobsFolder = path.join(configDir, 'jobs')
  const stateFile = path.join(jobsFolder, jobId, 'state.json')
  mkdirSync(path.dirname(stateFile), { recursive: true })
  const writeState = options => writeFileSync(stateFile, JSON.stringify({
    sessionId: saved.id, resumeSessionId: saved.id, cwd: folder, state: 'stopped', respawnFlags: ['--settings', settings, ...options]
  }))
  writeState(flags)
  const checking = Promise.withResolvers(), release = Promise.withResolvers()
  let pause = true
  const { backend } = claude({ home, keep, env: { FAKE_CLAUDE_SAVED_OPTIONS: '1', CLAUDE_CONFIG_DIR: configDir }, backend: {
    stored: async () => [saved], written: async () => {
      if (pause) {
        checking.resolve()
        await release.promise
      }
      return saved.updatedAt
    }
  } })
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  try {
    const task = (await hub.list()).find(item => item.id === saved.id)
    assert.equal(task.mine, false)
    assert.equal(task.job, jobId)
    const desktop = await hub.handoffOffer(task, false)
    assert.equal(desktop.needsTerminal, true)
    const phone = await hub.handoffOffer(task, true)
    assert.deepEqual(phone, { kind: 'saved', token: desktop.token })
    const resume = hub.takeOverFromDevice(task, phone.token, () => true, true)
    const refused = assert.rejects(resume, /session changed/)
    await Promise.race([checking.promise, resume])
    writeState(['--permission-mode', 'bypassPermissions'])
    release.resolve()
    await refused
    assert.equal(alive(job(home, jobId).pid), false)
    assert.equal((await hub.handoffOffer(task, true)).needsTerminal, true)

    pause = false
    writeState(flags)
    await hub.takeOverFromDevice(task, phone.token, () => true, true)
    const continued = (await hub.detail(task.key)).task
    assert.equal(continued.mine, true)
    assert.equal(continued.id, task.id)
    assert.equal(continued.job, jobId)
    await until(() => alive(job(home, jobId).pid), 'the original worker to resume')
    await hub.sendFromPhone(task.key, 'reply from the phone')
    assert.ok(job(home, jobId).heard.includes('reply from the phone'))
    assert.deepEqual(job(home, jobId).args.slice(-flags.length), flags)
    assert.deepEqual(readdirSync(path.join(home, 'jobs')), [`${jobId}.json`])
  } finally {
    release.resolve()
    await hub.dispose()
  }
})

/**
 * Waits until the task's screen is connected to the session. The screen's own program (`claude attach`) takes a moment to start and look at the session; one
 * that looks after the session was ended finds it stopped and brings it back, as Claude Code does when a stopped session is opened. So a test that ends a
 * session right after starting it waits for this first.
 */
const connected = (task) => until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
/** Another program on the session, as a second window is: it connects to the session's own port. */
async function another(home, id) {
  const socket = net.connect(job(home, id).port, '127.0.0.1')
  await new Promise((resolve, reject) => { socket.once('connect', resolve); socket.once('error', reject) })
  socket.on('error', () => undefined)
  return socket
}

// ---- The hook server ----

test('the hook server answers a task that Claude Code asks about, and only that task', { timeout: 30_000 }, async () => {
  const hooks = new T.HookServer()
  const seen = []
  const target = { permission: async (event) => (event.tool_name === 'Bash' ? { behavior: 'allow' } : event.tool_name === 'Write' ? { behavior: 'deny', message: 'No.' } : null) }
  try {
    const { key, settings } = await hooks.attach(target, true)
    const config = JSON.parse(readFileSync(settings, 'utf8'))
    const url = config.hooks.PermissionRequest[0].hooks[0].url
    assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\/hook\/[0-9a-f]{32}\/[0-9a-f]{16}\/permission$/)
    assert.equal(config.hooks.PermissionRequest[0].hooks[0].type, 'http')
    assert.deepEqual(Object.keys(config.hooks), ['PermissionRequest'], 'only the permission hook: Claude Code prints an error under every turn for one whose address is dead')
    assert.equal(config.showTurnDuration, false)
    assert.equal(config.spinnerTipsEnabled, false)
    assert.deepEqual(config.permissions.ask, ['Bash', 'PowerShell', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit'], 'with asks, every command and edit stops for the person')
    assert.deepEqual(config.worktree, { bgIsolation: 'none' }, 'the task changes files in its own folder: left alone, Claude Code refuses a background session every change there until it has moved into a copy of the project')
    const post = (to, body = {}, method = 'POST') => fetch(to, { method, headers: { 'content-type': 'application/json' }, body: method === 'POST' ? JSON.stringify(body) : undefined })
    const allowed = await post(url, { tool_name: 'Bash', tool_input: { command: 'ls' } })
    assert.deepEqual(await allowed.json(), { hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: { behavior: 'allow' } } })
    const denied = await post(url, { tool_name: 'Write' })
    assert.deepEqual((await denied.json()).hookSpecificOutput.decision, { behavior: 'deny', message: 'No.' })
    const none = await post(url, { tool_name: 'Read' })
    assert.equal(none.status, 200)
    assert.equal(await none.text(), '', 'no decision leaves the choice to Claude Code')
    assert.equal((await post(url.replace(/\/hook\/[0-9a-f]{32}\//, '/hook/' + '0'.repeat(32) + '/'))).status, 404, 'a wrong secret is not heard')
    assert.equal((await post(url.replace(key, 'f'.repeat(16)))).status, 404, 'an unknown task is not heard')
    assert.equal((await post(url.replace('/permission', '/stop'))).status, 404, 'the end of a turn is not told: only permission is')
    assert.equal((await post(url, {}, 'GET')).status, 404)
    assert.equal((await fetch(url, { method: 'POST', body: 'not json' })).status, 400)
    // The call ends when the caller goes away, and the task is told.
    target.permission = async (event, gone) => {
      seen.push(gone)
      await new Promise((resolve) => gone.addEventListener('abort', resolve, { once: true }))
      return { behavior: 'allow' }
    }
    const caller = new AbortController()
    const pending = fetch(url, { method: 'POST', body: JSON.stringify({ tool_name: 'Bash' }), signal: caller.signal }).catch(() => null)
    await until(() => seen.length === 1, 'the request to arrive')
    caller.abort()
    await pending
    await until(() => seen[0].aborted, 'the request to be told the caller went away')
  } finally {
    await hooks.close()
  }
})

test('without a folder to keep things in, the settings are temporary; a task that is gone for good loses its file', { timeout: 30_000 }, async () => {
  const hooks = new T.HookServer()
  const { key, settings } = await hooks.attach({ permission: async () => ({ behavior: 'allow' }) }, false)
  const url = urlOf(settings)
  assert.equal(JSON.parse(readFileSync(settings, 'utf8')).permissions, undefined, 'without asks the person\'s own rules stand')
  assert.equal((await fetch(url, { method: 'POST', body: '{}' })).status, 200)
  hooks.detach(key)
  assert.equal(existsSync(settings), true, 'a task that is only not heard keeps its file: its session may be opened again')
  assert.equal((await fetch(url, { method: 'POST', body: '{}' })).status, 404)
  await hooks.forget(key)
  assert.equal(existsSync(settings), false)
  await hooks.attach({ permission: async () => null }, false)
  await hooks.close()
  assert.equal(existsSync(path.dirname(settings)), false, 'the temporary folder goes when the server closes')
})

test('with a folder to keep things in, the address and the settings stay from one run to the next', { timeout: 30_000 }, async () => {
  const keep = scratch()
  const first = new T.HookServer(keep)
  const a = await first.attach({ permission: async () => null }, false)
  const url = urlOf(a.settings)
  await first.close()
  assert.equal(existsSync(a.settings), true, 'closing the server does not take the settings of a task that goes on')
  assert.ok(existsSync(path.join(keep, 'address.json')))
  const second = new T.HookServer(keep)
  try {
    const b = await second.attach({ permission: async () => ({ behavior: 'allow' }) }, false, a.key)
    assert.equal(b.key, a.key, 'the same task key')
    assert.equal(b.settings, a.settings)
    assert.equal(urlOf(b.settings), url, 'the same address, so a session that kept the old one is heard again')
    assert.equal(second.portMoved, false)
    assert.equal((await fetch(url, { method: 'POST', body: '{}' })).status, 200)
    await assert.rejects(() => second.attach({ permission: async () => null }, false, '../etc/passwd'), /not a task key/)
  } finally {
    await second.close()
  }
})

test('when the port of the last run is taken, the address moves, and the settings written now carry it', { timeout: 30_000 }, async () => {
  const keep = scratch()
  const first = new T.HookServer(keep)
  const a = await first.attach({ permission: async () => null }, false)
  const old = new URL(urlOf(a.settings))
  await first.close()
  const squatter = net.createServer()
  await new Promise((resolve) => squatter.listen(Number(old.port), '127.0.0.1', resolve))
  const second = new T.HookServer(keep)
  try {
    const b = await second.attach({ permission: async () => null }, false, a.key)
    const now = new URL(urlOf(b.settings))
    assert.notEqual(now.port, old.port)
    assert.equal(second.portMoved, true, 'a task still running from before cannot be heard')
    assert.equal(now.pathname, old.pathname.replace(/\/[0-9a-f]{16}\/permission$/, `/${a.key}/permission`), 'the secret stays')
  } finally {
    squatter.close()
    await second.close()
  }
})

test('a previous profile callback requires its original address and an available port', async () => {
  const keep = scratch()
  const first = new T.HookServer(keep)
  const second = new T.HookServer(keep)
  const target = { permission: async () => null }
  try {
    const { key, settings } = await first.attach(target, false)
    const addressFile = path.join(keep, 'address.json')
    const address = readFileSync(addressFile, 'utf8')
    const original = readFileSync(settings, 'utf8')
    assert.equal(await second.reconnect(key, target), false, 'the old server still owns its address')
    assert.equal(readFileSync(addressFile, 'utf8'), address)
    await first.close()
    const changed = JSON.parse(original)
    const unrelated = 'http://127.0.0.1:9/permission'
    changed.hooks.PermissionRequest[0].hooks = [{ type: 'http', url: unrelated }]
    writeFileSync(settings, JSON.stringify(changed))
    assert.equal(await second.reconnect(key, target), false, 'a settings file pointing to another callback cannot be claimed')
    writeFileSync(settings, original)
    assert.equal(await second.reconnect(key, target), true)
    assert.equal(await second.reconnect(key, { permission: async () => ({ behavior: 'allow' }) }), false, 'a second registration cannot replace the live callback')
    assert.equal(readFileSync(addressFile, 'utf8'), address)
    assert.equal(readFileSync(settings, 'utf8'), original)
  } finally {
    await second.close()
    await first.close()
  }
})

test('when the server closes, each request that waits ends with no decision and its task is told', { timeout: 30_000 }, async () => {
  const hooks = new T.HookServer()
  let gone
  const { settings } = await hooks.attach({ permission: (event, signal) => new Promise((resolve) => { gone = signal; signal.addEventListener('abort', () => resolve({ behavior: 'allow' })) }) }, false)
  const url = urlOf(settings)
  const request = fetch(url, { method: 'POST', body: JSON.stringify({ tool_name: 'Bash' }) })
  await until(() => gone, 'the request to arrive')
  await hooks.close()
  const answer = await request
  assert.equal(answer.status, 200)
  assert.equal(await answer.text(), '', 'no decision: Claude Code asks on its own screen')
  assert.equal(gone.aborted, true)
})

// ---- Starting a task ----

test('a task starts in the background with a hook of its own, its words after --, and its screen open', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, home, keep, text } = claude()
  try {
    assert.equal((await backend.detect()).installed, true)
    const task = await backend.start({ folder: dir, prompt: '--help me. say ok', title: 'Port "the" settings & screen', asks: true })
    assert.equal(task.runner, 'claude')
    assert.equal(task.title, 'Port "the" settings & screen')
    assert.match(task.screen.job, /^[0-9a-f]{8}$/)
    assert.equal(task.screen.line, `claude attach ${task.screen.job}`)
    const record = job(home, task.screen.job)
    assert.equal(record.cwd, dir, 'in the task folder')
    assert.deepEqual(record.args.slice(0, 1), ['--settings'])
    assert.equal(record.args[2], '--name=Port "the" settings & screen', 'the name as one argument')
    assert.deepEqual(record.args.slice(3), ['--', '--help me. say ok'], 'the words go after --, so they are never read as flags')
    assert.ok(record.settings.startsWith(path.join(keep, 'hooks')), 'the settings are in the kept folder')
    const config = JSON.parse(readFileSync(record.settings, 'utf8'))
    assert.deepEqual(config.permissions.ask.slice(0, 2), ['Bash', 'PowerShell'], 'asks was asked for')
    assert.equal(task.state === 'working' || task.state === 'idle', true)
    assert.ok(task.terminal, 'its screen is open here')
    assert.equal(task.screen.open, true)
    assert.ok(task.screen.screenId)
    const key = `claude:${task.id}`
    await until(() => text(key).includes('fine, --help me. say ok'), 'the session to answer on its screen')
    await until(() => task.state === 'idle', 'the turn to end', 15_000)
  } finally {
    await backend.close()
  }
})

test('a task started without asks leaves the person\'s own rules alone', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: dir, prompt: '', title: 'Own rules' })
    assert.equal(JSON.parse(readFileSync(job(home, task.screen.job).settings, 'utf8')).permissions, undefined)
    assert.equal(task.state, 'idle', 'nothing was asked of it yet')
  } finally {
    await backend.close()
  }
})

test('a saved Linux job retains its approval settings when its worker temporarily cannot be verified', { timeout: 40_000 }, async () => {
  const jobsFolder = scratch()
  let isolated = true
  const { backend, home } = claude({ backend: { jobsFolder, ownsProcess: async () => isolated } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Saved session', asks: true })
    const folder = path.join(jobsFolder, task.screen.job)
    mkdirSync(folder)
    writeFileSync(path.join(folder, 'state.json'), JSON.stringify({ sessionId: task.id }))
    const { settings } = job(home, task.screen.job)
    const approval = readFileSync(settings, 'utf8')
    const events = watch(task)
    isolated = false
    await until(() => events.some(event => event.type === 'ended'), 'the unverified worker to be released')
    isolated = true
    const adopted = []
    const adopt = restored => adopted.push(restored)
    await Promise.all([backend.restore(adopt), backend.restore(adopt)])
    assert.deepEqual(adopted.map(task => task.id), [task.id], 'one handle receives approvals after overlapping restores')
    assert.equal(readFileSync(settings, 'utf8'), approval)
    assert.equal(adopted[0].supportsYolo, true)
  } finally {
    await backend.close()
  }
})

test('Chat reopens the same Claude session after its launch failed for missing approval settings', { timeout: 40_000 }, async () => {
  const home = scratch()
  const keep = scratch()
  const folder = scratch()
  const jobsFolder = scratch()
  const first = claude({ home, keep, backend: { jobsFolder } })
  const original = await first.backend.start({ folder, prompt: '', title: 'Saved session', asks: true })
  const id = original.id
  const jobId = original.screen.job
  const { settings } = job(home, jobId)
  await first.backend.close()
  rmSync(path.join(keep, 'jobs.json'))
  rmSync(settings)
  mkdirSync(path.join(jobsFolder, jobId))
  const detail = 'exit 1 before init — Error: Settings file not found: ' + settings
  writeFileSync(path.join(jobsFolder, jobId, 'state.json'), JSON.stringify({
    sessionId: id, resumeSessionId: id, cwd: folder, state: 'failed', detail,
    respawnFlags: ['--settings', settings, '--permission-mode', 'default']
  }))

  const { backend } = claude({ home, keep, backend: { jobsFolder } })
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  const key = 'claude:' + id
  try {
    // The old worker still has its settings in memory. Once it exits, Togle must recover them for the next reply.
    await hub.open(key)
    execFileSync(process.execPath, [fakeBg, 'stop', jobId], { env: { ...process.env, FAKE_CLAUDE_HOME: home } })
    writeFileSync(path.join(home, 'jobs', jobId + '.json'), JSON.stringify({ ...job(home, jobId), state: 'failed', detail }))
    await until(async () => {
      const { task } = await hub.detail(key)
      return task.state === 'failed' && !task.terminal
    }, 'the saved task to report its failed launch')
    assert.equal(await hub.sendFromPhone(key, 'resume the saved conversation'), 'sent')
    assert.equal(job(home, jobId).sessionId, id)
    assert.equal(job(home, jobId).heard.filter(words => words === 'resume the saved conversation').length, 1)
    assert.ok(JSON.parse(readFileSync(settings, 'utf8')).permissions.ask.includes('Bash'))
    assert.equal(JSON.parse(readFileSync(path.join(keep, 'jobs.json'), 'utf8')).jobs[0].id, id)
  } finally {
    await hub.dispose()
  }
})

test('a task changes files in the folder it was started in: its settings tell Claude Code not to move it into a copy of the project', { timeout: 60_000 }, async () => {
  const where = (file) => JSON.parse(readFileSync(file, 'utf8')).worktree
  const home = scratch()
  const keep = scratch()
  const dir = scratch()
  const id = 'abcdef12-0000-4000-8000-000000000031'
  const a = claude({ home, keep, backend: { stored: async () => [{ id, title: 'From a terminal', cwd: dir, updatedAt: 5 }] } })
  let settings
  try {
    // A task started here.
    const started = await a.backend.start({ folder: scratch(), prompt: '', title: 'Started here' })
    settings = job(home, started.screen.job).settings
    assert.deepEqual(where(settings), { bgIsolation: 'none' })
    // A conversation from a terminal that goes on in the background, which is what Take over does: it wrote in that folder a moment before.
    const taken = await a.backend.resume(id, { folder: dir })
    assert.deepEqual(job(home, taken.screen.job).args.slice(0, 2), ['--resume', id])
    assert.deepEqual(where(job(home, taken.screen.job).settings), { bgIsolation: 'none' })
  } finally {
    await a.backend.close()
  }
  // A task from a Togle before this had no such line in its file. The next run writes the file again, at the same address,
  // and the session reads it the next time it is opened from a stop.
  const before = JSON.parse(readFileSync(settings, 'utf8'))
  writeFileSync(settings, JSON.stringify({ hooks: before.hooks }))
  assert.equal(where(settings), undefined)
  const b = claude({ home, keep })
  try {
    await b.backend.restore(() => undefined)
    assert.deepEqual(where(settings), { bgIsolation: 'none' })
    assert.deepEqual(JSON.parse(readFileSync(settings, 'utf8')).hooks, before.hooks, 'and it is heard at the address it had')
  } finally {
    await b.backend.close()
  }
})

test('a one-session folder approval starts the saved draft in that same Claude launch', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, keep, home } = claude({ env: { FAKE_UNTRUSTED: 'session-only' } })
  const launches = []
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0,
    started: (task, _request, remote, reviewed) => launches.push({ key: task.key, remote, reviewed }) })
  const draft = { runner: 'claude', folder: dir, prompt: 'Read my note\n\nAttached files:\n' + JSON.stringify([path.join(dir, 'note.html')]) }
  try {
    await assert.rejects(() => hub.reviewClaudeFolder(draft), /Start a Claude Code task/)
    await assert.rejects(() => hub.start(draft), /Review this folder in Claude Code/)
    assert.deepEqual(readdirSync(path.join(keep, 'hooks')), [], 'the settings made for it are gone')
    const first = await hub.reviewClaudeFolder(draft)
    await until(() => hub.terminalRead(first).text.includes('for this session only'), 'the native trust question')
    assert.ok(!hub.terminalRead(first).text.includes('Read my note'))
    const declined = assert.rejects(hub.reviewedClaudeStart(first), /did not start this task/)
    hub.terminalWrite(first, 'n')
    await declined
    assert.deepEqual(readdirSync(path.join(home, 'jobs')), [])
    await assert.rejects(() => hub.start(draft), /Review this folder in Claude Code/)
    const approved = await hub.reviewClaudeFolder(draft)
    const started = hub.reviewedClaudeStart(approved)
    await until(() => hub.terminalRead(approved).text.includes('for this session only'), 'the native trust question again')
    hub.terminalWrite(approved, 'y')
    const actual = await started
    const jobs = readdirSync(path.join(home, 'jobs')).filter(name => name.endsWith('.json'))
    assert.equal(jobs.length, 1)
    const launched = job(home, jobs[0].slice(0, -5))
    assert.deepEqual(launched.args.slice(launched.args.indexOf('--') + 1), [draft.prompt])
    assert.equal(launched.args.includes('--session-id'), false)
    assert.equal(actual.id, launched.sessionId)
    assert.deepEqual(launches, [{ key: actual.key, remote: false, reviewed: true }])
    assert.equal(existsSync(path.join(home, 'trusted-folder')), false)
  } finally {
    await hub.dispose()
  }
})

test('a remote review uses the native trust prompt and checks access before opening it', { timeout: 40_000 }, async () => {
  const folder = scratch()
  const { backend, home } = claude({ env: { FAKE_UNTRUSTED: '1' } })
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  const draft = { runner: 'claude', folder, prompt: 'Read my draft' }
  const allow = () => undefined
  let review
  try {
    await assert.rejects(() => hub.start(draft, allow), /Review this folder in Claude Code/)
    await assert.rejects(() => hub.reviewClaudeFolder(draft), /Start a Claude Code task/)
    await assert.rejects(() => hub.reviewRemoteClaudeFolder(folder, () => { throw new Error('Terminal access ended') }), /Terminal access ended/)
    review = await hub.reviewRemoteClaudeFolder(folder, allow)
    await until(() => review.read().text.includes('Trust this folder?'), 'the remote native trust prompt')
    assert.ok(!review.read().text.includes(draft.prompt))
    review.write('y')
    await until(() => review.read().text.includes('Folder approved'), 'Claude Code to persist its decision')
    review.close()
    review = undefined
    await hub.start(draft, allow)
    assert.equal(readdirSync(path.join(home, 'jobs')).filter(name => name.endsWith('.json')).length, 1)
  } finally {
    review?.close()
    await hub.dispose()
  }
})

test('words too long for a command line are not started with', async () => {
  const { backend } = claude()
  try {
    await assert.rejects(() => backend.start({ folder: scratch(), prompt: 'x'.repeat(20_001), title: 'Long' }), /too long/)
  } finally {
    await backend.close()
  }
})

// ---- What a session asks ----

test('a command that asks is a request in Togle, answered once, and what the person answers reaches the session', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, text } = claude()
  try {
    const task = await backend.start({ folder: dir, prompt: '', title: 'Asks' })
    const events = watch(task)
    const key = `claude:${task.id}`
    type(task, 'run a')
    await until(() => task.pending.length === 1, 'the request')
    assert.equal(task.state, 'waiting')
    assert.equal(task.pending[0].kind, 'command')
    assert.equal(task.pending[0].command, 'echo x > a.txt')
    const approvalId = task.pending[0].remoteApprovalId
    assert.match(approvalId, /^[0-9a-f-]{36}$/)
    task.answer(task.pending[0].id, 'allow-once')
    await until(() => text(key).includes('ran a'), 'the command to run')
    await until(() => task.pending.length === 0 && task.state === 'idle', 'the turn to end')
    type(task, 'run b')
    await until(() => task.pending.length === 1, 'the second request')
    assert.notEqual(task.pending[0].remoteApprovalId, approvalId, 'each Claude approval is bound to a new instance')
    task.answer(task.pending[0].id, 'refuse')
    await until(() => text(key).includes('refused b'), 'the refusal to reach it')
    assert.deepEqual(events.filter((event) => event.type === 'request-ended').map((event) => event.outcome), ['allowed', 'refused'])
  } finally {
    await backend.close()
  }
})

test('a question is answered in words, with the choices the agent gave', { timeout: 40_000 }, async () => {
  const { backend, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Asks a question' })
    const key = `claude:${task.id}`
    type(task, 'question')
    await until(() => task.pending.length === 1, 'the question')
    const [request] = task.pending
    assert.equal(request.kind, 'question')
    assert.deepEqual(request.questions[0].options, ['red', 'blue'])
    task.reply(request.id, 'blue')
    await until(() => text(key).includes('answered blue'), 'the answer to reach it')
  } finally {
    await backend.close()
  }
})

test('a plan to approve is shown whole, with two answers and room for words, and what is answered reaches Claude Code', { timeout: 40_000 }, async () => {
  const { backend, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Plans' })
    const key = `claude:${task.id}`
    for (const [answer, shown] of [['Approve the plan', 'plan approved'], ['Keep planning', 'plan sent back: The person wants the plan changed'], ['Add a test first', 'plan sent back: The person asked for changes to the plan: Add a test first']]) {
      type(task, 'plan')
      await until(() => task.pending.length === 1, 'the plan')
      const [request] = task.pending
      assert.equal(request.kind, 'question')
      assert.equal(request.questions[0].text, '1. Do A\n2. Do B', 'the plan itself, whole')
      assert.deepEqual(request.questions[0].options, ['Approve the plan', 'Keep planning'])
      assert.equal(request.questions[0].free, true)
      task.reply(request.id, answer)
      await until(() => text(key).includes(shown), `"${shown}" to reach it`)
      await until(() => task.state === 'idle' && task.pending.length === 0, 'the turn to end')
    }
  } finally {
    await backend.close()
  }
})

test('a command answered on the screen is no longer asked in Togle, once the program says it waits no more', { timeout: 40_000 }, async () => {
  // The list reads what the session says 700 ms after it is asked, as it does when a slow runner starts the program late.
  const { backend, text } = claude({ env: { FAKE_CLAUDE_AGENTS_MS: '700' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Answered here' })
    const key = `claude:${task.id}`
    // The card goes only when the list was seen to say the program waits while the card was there, and then says it waits no more. The answer
    // is typed once the list has said the first (a fixed wait of 500 ms was too short when the list came late: the card stayed for good).
    const seen = task.seen.bind(task)
    let saidWaiting = false
    task.seen = (row) => { if (row?.status === 'waiting' && task.pending.length) saidWaiting = true; return seen(row) }
    type(task, 'run c')
    await until(() => task.pending.length === 1, 'the request')
    await until(() => saidWaiting, 'the list to say the program waits')
    type(task, 'y')
    await until(() => task.pending.length === 0, 'the card to go', 15_000)
    assert.ok(text(key).includes('ran c (answered here)'))
  } finally {
    await backend.close()
  }
})

test('what is asked while the screen is closed shows as a request, and is answered from Togle', { timeout: 40_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Screen closed' })
    const key = `claude:${task.id}`
    await task.screen.hide()
    assert.equal(task.terminal, undefined)
    const other = await another(home, task.screen.job)
    other.write('run d\r')
    await until(() => task.pending.length === 1, 'the request while the screen is closed')
    task.answer(task.pending[0].id, 'allow-once')
    await until(() => task.state === 'idle', 'the turn to end')
    other.destroy()
    // The screen the person opens next shows what was said meanwhile.
    await task.screen.show()
    await until(() => text(key).includes('ran d'), 'the screen to show what happened')
  } finally {
    await backend.close()
  }
})

test('a session that waits with no request of Togle\'s own says what it waits for, and is answered on its screen', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, home } = claude()
  try {
    // Started by the person in their own terminal: it has no hook of Togle's.
    const out = execFileSync(process.execPath, [fakeBg, '--bg', '--name=theirs'], { cwd: dir, env: { ...process.env, FAKE_CLAUDE_HOME: home }, encoding: 'utf8' })
    const theirs = /backgrounded · ([0-9a-f]{8})/.exec(out)[1]
    const row = (await backend.list()).find((task) => task.job === theirs)
    assert.ok(row, 'it is listed, with the id its screen opens with')
    assert.equal(row.pid, undefined, 'a session in the background has no program of its own to take over')
    const task = await backend.resume(row.id, { folder: dir, job: theirs })
    assert.equal(task.title, 'theirs')
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen here to be connected')
    const other = await another(home, theirs)
    other.write('run e\r')
    await until(() => task.state === 'waiting' && task.waitingFor, 'the list to say it waits')
    assert.equal(task.waitingFor, 'permission prompt')
    assert.equal(task.pending.length, 0, 'Togle has no request to show for it')
    other.destroy()
  } finally {
    await backend.close()
  }
})

// ---- The screen ----

test('the screen closes and opens again, a new one each time, and the task goes on', { timeout: 40_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Screens' })
    const key = `claude:${task.id}`
    const events = watch(task)
    const first = task.screen.screenId
    type(task, 'before')
    await until(() => text(key).includes('fine, before'), 'the first words')
    const pid = job(home, task.screen.job).pid
    await task.screen.hide()
    assert.equal(task.terminal, undefined)
    assert.equal(task.screen.open, false)
    assert.equal(alive(pid), true, 'the session goes on when its screen closes')
    await task.screen.show()
    assert.notEqual(task.screen.screenId, first)
    assert.equal(job(home, task.screen.job).pid, pid, 'the same session')
    assert.ok(events.some((event) => event.type === 'screen' && event.shown === false) && events.some((event) => event.type === 'screen' && event.shown === true))
    await until(() => task.terminal.read().text.includes('fine, before'), 'what was said to show on the new screen')
  } finally {
    await backend.close()
  }
})

test('a reply from the cards view is typed in with Enter, and opens a closed screen out of sight', { timeout: 40_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Replies' })
    const key = `claude:${task.id}`
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    await task.send('first reply')
    await until(() => text(key).includes('fine, first reply'), 'the reply to be answered')
    assert.equal(task.state, 'working', 'it works from the reply, before the list says so')
    // A second task, whose screen is closed: the reply opens it again.
    const other = await backend.start({ folder: scratch(), prompt: '', title: 'Closed' })
    const otherKey = `claude:${other.id}`
    await until(() => other.terminal.read().text.includes('fake claude ready'), 'the second screen to be connected')
    await other.screen.hide()
    assert.equal(other.terminal, undefined)
    const pid = job(home, other.screen.job).pid
    await other.send('while closed')
    assert.ok(other.terminal, 'the reply opened its screen')
    assert.equal(job(home, other.screen.job).pid, pid, 'the same session')
    await until(() => text(otherKey).includes('fine, while closed'), 'the reply to be answered on the screen that opened')
  } finally {
    await backend.close()
  }
})

test('a short Claude chat reply waits for Enter readiness and a repeated reply needs new confirmation', { timeout: 20_000 }, async () => {
  const { backend, home } = claude({ env: { FAKE_CLAUDE_SUBMIT_AFTER_MS: '460', FAKE_CLAUDE_DELAY_ECHO_MS: '520', FAKE_CLAUDE_DROP_AFTER: '1' } })
  const hub = new T.RunnerHub({ backends: [backend], changed: () => undefined, cacheMs: 0 })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Slow terminal reply' })
    await connected(task)
    const key = `claude:${task.id}`
    await hub.open(key)
    assert.equal(await hub.sendFromPhone(key, 'ok'), 'sent')
    assert.deepEqual(job(home, task.screen.job).heard, ['ok'])
    await assert.rejects(() => hub.sendFromPhone(key, 'ok'), /did not confirm the reply/)
    assert.deepEqual(job(home, task.screen.job).heard, ['ok'], 'stale transcript text cannot confirm another send')
    assert.deepEqual((await hub.detail(key)).log.filter(entry => entry.text === 'ok').map(entry => entry.delivery), ['delivered'])
  } finally {
    await hub.dispose()
  }
})

for (const editor of ['slow', 'miss', 'approval', 'editing', 'draft', 'picker', 'delayed']) {
  test(`Claude chat delivery (${editor}) never retypes a draft or answers a different prompt`, { timeout: 25_000 }, async () => {
    const { backend, home } = claude({ env: { FAKE_CLAUDE_EDITOR: editor, FAKE_CLAUDE_SUBMIT_AFTER_MS: editor === 'slow' ? '700' : '0' } })
    try {
      const task = await backend.start({ folder: scratch(), prompt: '', title: 'Reply' })
      const id = task.screen.job
      await connected(task)
      const words = 'Review the changes in the latest revision.\nInclude the test results in your reply.\nKeep the response short and clear.'
      const sent = task.send(words)
      if (editor === 'draft' || editor === 'picker') {
        await assert.rejects(sent, editor === 'draft' ? /already a draft/ : /did not confirm/)
        assert.equal(job(home, id).enters ?? 0, 0)
        if (editor === 'draft') assert.equal(job(home, id).pastes ?? 0, 0)
      } else if (editor === 'editing' || editor === 'approval') {
        const rejected = assert.rejects(sent, /did not confirm the reply/)
        await until(() => job(home, id).enters, 'first Enter')
        // Even a key that leaves the text unchanged cancels any automatic follow-up.
        if (editor === 'editing') task.terminal.write('\x1b[D')
        await rejected
        assert.equal(job(home, id).enters, 1)
        assert.deepEqual(job(home, id).heard ?? [], [])
      } else {
        await sent
        const record = job(home, id)
        assert.deepEqual(record.heard, [words])
        assert.equal(record.pastes, 1)
        assert.equal(record.enters, editor === 'miss' ? 2 : 1)
      }
    } finally {
      await backend.close()
    }
  })
}

test('a named Claude composer recovers a missed Enter and protects an existing draft', { timeout: 25_000 }, async () => {
  const { backend, home } = claude({ env: { FAKE_CLAUDE_EDITOR: 'named' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Check both repositories' })
    const id = task.screen.job
    await connected(task)
    const words = 'Continue improving the interface.'
    await task.send(words)
    assert.deepEqual(job(home, id).heard, [words], 'the draft is submitted exactly once')
    assert.equal(job(home, id).enters, 2, 'the same unchanged draft gets one more Enter')
    task.terminal.write('A draft typed in Terminal')
    await until(() => task.terminal.read().text.includes('A draft typed in Terminal'), 'the existing draft to appear')
    await assert.rejects(task.send('A different reply'), /already a draft/)
    assert.equal(job(home, id).enters, 2, 'Chat leaves the existing draft alone')
    assert.deepEqual(job(home, id).heard, [words])
  } finally {
    await backend.close()
  }
})

test('Claude Chat sends a literal final backslash in a short reply and a pasted multiline reply', { timeout: 25_000 }, async () => {
  const { backend, home } = claude({ env: { FAKE_CLAUDE_EDITOR: 'backslash' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Reply with a backslash' })
    const id = task.screen.job
    await connected(task)
    const short = 'The reply ends with a backslash\\'
    const multiline = 'Keep this line break.\\\nKeep the directory spelling C:\\example\\'
    await task.send(short)
    assert.deepEqual(job(home, id).heard, [short])
    await task.send(multiline)
    assert.deepEqual(job(home, id).heard, [short, multiline])
    assert.equal(job(home, id).enters, 2)
    assert.equal(job(home, id).pastes, 1)
  } finally {
    await backend.close()
  }
})

// A reply as long as Chat's own can be (about 5,400 characters in four paragraphs: far more than one read of 1,024 bytes holds).
const paragraphOf = (n) => `Paragraph ${n}: ${'the quick brown fox jumps over the lazy dog. '.repeat(30).trim()}`
const longReply = [1, 2, 3, 4].map(paragraphOf).join('\n\n')

test('a long reply from the cards view reaches the session as one paste with its paragraphs, a short one is typed, and a screen that did not ask for pastes is typed to as one line', { timeout: 90_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Long reply' })
    const jobId = task.screen.job
    await until(() => task.terminal.read().text.includes('\x1b[?2004h'), 'the screen to ask for pastes')
    await connected(task)
    await task.send(longReply)
    await until(() => job(home, jobId).lastHeard === longReply, 'the whole reply to be heard, its paragraphs and all')
    assert.equal(job(home, jobId).pastes, 1, 'as one paste')
    await task.send('a short reply')
    await until(() => job(home, jobId).lastHeard === 'a short reply', 'the short reply to be heard')
    assert.equal(job(home, jobId).pastes, 1, 'typed: no second paste')
  } finally {
    await backend.close()
  }
  // A program that does not ask for pastes is typed to as one line, however long the reply.
  const other = claude({ env: { FAKE_CLAUDE_NO_PASTE: '1' } })
  try {
    const task = await other.backend.start({ folder: scratch(), prompt: '', title: 'No pastes' })
    const jobId = task.screen.job
    await connected(task)
    await task.send(longReply)
    await until(() => job(other.home, jobId).lastHeard === longReply.replace(/\s*\n+\s*/g, ' '), 'the reply to be heard as one line')
    assert.ok(!job(other.home, jobId).pastes, 'no paste')
  } finally {
    await other.backend.close()
  }
})

test('a reply with a line break that starts as a command of its own is still refused, long or short, and nothing of it is pasted', { timeout: 40_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Long command' })
    const jobId = task.screen.job
    await connected(task)
    await assert.rejects(() => task.send(`/model\n${longReply}`), /command is typed on the agent/)
    await sleep(300)
    assert.ok(!job(home, jobId).pastes && !job(home, jobId).lastHeard, 'nothing reached the session')
  } finally {
    await backend.close()
  }
})

test('Take back of a long message empties the prompt with keys written in small pieces, a moment apart, and all of them reach the session', { timeout: 60_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'Long take back' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    await connected(task)
    const writes = []
    const screen = task.terminal
    const write = screen.write.bind(screen)
    screen.write = (data) => { writes.push(data); write(data) }
    const words = [longReply]
    const read = async () => ({ queued: job(home, jobId).ups ? [] : words, said: ['Fix it'] })
    assert.deepEqual(await task.takeBackQueue(read), words)
    const keys = T.clearKeys(words)
    assert.ok(keys.length > 200, 'a reply like this has many keys to press')
    assert.equal(writes[0], '\x1b[A', 'the Up arrow, in a write of its own')
    assert.equal(writes.slice(1).join(''), keys, 'then every key, in order')
    assert.ok(writes.slice(1).every((piece) => piece.length <= 30), 'none of the writes holds more than a few keys: a long run of them is taken as pasted text')
    assert.ok(writes.length > 5)
    const count = (key) => keys.split(key).length - 1
    await until(() => job(home, jobId).kills === count('\x0b'), 'every key to reach the session', 20_000)
    const seen = job(home, jobId)
    assert.equal(seen.homes, count('\x01'))
    assert.equal(seen.backspaces, count('\x7f'))
    assert.equal(seen.escapes, undefined, 'no Esc')
    assert.equal(task.state, 'working', 'the turn goes on')
  } finally {
    await backend.close()
  }
})

test('a reply is refused while the session asks, and when it is a command of the agent’s own', { timeout: 40_000 }, async () => {
  const { backend, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Refused' })
    const key = `claude:${task.id}`
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    await assert.rejects(() => task.send('/model'), /command is typed on the agent/)
    await assert.rejects(() => task.send('!ls'), /command is typed on the agent/)
    type(task, 'question')
    await until(() => task.pending.length === 1, 'the question to be asked')
    await assert.rejects(() => task.send('red'), /waits for you on its screen/, 'a line typed then would answer the question on its screen')
    task.reply(task.pending[0].id, 'red')
    await until(() => task.pending.length === 0, 'the question to be answered')
    await until(() => task.state === 'idle', 'the turn to end', 20_000)
    await task.send('now')
    await until(() => text(key).includes('fine, now'), 'the words to be typed and answered')
  } finally {
    await backend.close()
  }
})

test('words sent while the session only works are typed at once, as on its screen: its own queue takes them', { timeout: 40_000 }, async () => {
  const { backend, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Busy' })
    const key = `claude:${task.id}`
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    type(task, 'slow')
    await until(() => task.state === 'working', 'the turn to be at work')
    // Not refused, not waiting: typed on the screen while it works, and answered when the turn gets to it.
    await task.send('also this')
    assert.equal(task.state, 'working')
    await until(() => text(key).includes('fine, also this'), 'the queued words to be taken in and answered', 20_000)
  } finally {
    await backend.close()
  }
})

test('a screen opened in another window closes this one, which says so, and the task stays', { timeout: 40_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Taken' })
    const events = watch(task)
    // The screen here connects a moment after it was started: the other window comes after it, as the test is about.
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen here to be connected')
    const other = await another(home, task.screen.job)
    await until(() => !task.screen.open, 'the screen here to close')
    assert.equal(task.screen.closed, 'It is open in another window.')
    assert.equal(events.some((event) => event.type === 'ended'), false)
    assert.ok(alive(job(home, task.screen.job).pid))
    other.destroy()
    await task.screen.show()
    assert.equal(task.screen.closed, undefined, 'opened here again, it is not closed any more')
  } finally {
    await backend.close()
  }
})

test('a screen that cannot open says why, and the task goes on', { timeout: 40_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Settings gone' })
    // The screen is connected before the session is ended: a screen that connects after it brings the session back (on a slow runner it did).
    await connected(task)
    await task.endCommands()
    // The session was given a settings file, and a stopped one reads it once more when it comes back.
    rmSync(job(home, task.screen.job).settings, { force: true })
    await task.screen.show()
    await until(() => !task.screen.open, 'the screen to close')
    assert.match(task.screen.closed, /Settings file not found/)
  } finally {
    await backend.close()
  }
})

test('"/clear" goes on in another session, and the task keeps its id and is not listed twice', { timeout: 40_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Cleared' })
    const id = task.id
    const events = watch(task)
    type(task, 'clear')
    await until(() => task.screen.session() !== id, 'the session to change')
    assert.equal(task.id, id)
    assert.equal(task.screen.session(), job(home, task.screen.job).sessionId)
    assert.ok(events.some((event) => event.type === 'cleared'))
    const listed = (await backend.list()).filter((row) => row.job === task.screen.job)
    assert.equal(listed.length, 1)
    assert.equal(listed[0].id, id)
  } finally {
    await backend.close()
  }
})

// ---- Stopping, and coming back ----

test('Stop is Esc on the session\'s screen: the turn ends, the program and its conversation go on, and a reply goes into the same session', { timeout: 60_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Stop is Esc' })
    const key = `claude:${task.id}`
    const jobId = task.screen.job
    const pid = job(home, jobId).pid
    const sessionId = job(home, jobId).sessionId
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    type(task, 'long')
    await until(() => task.state === 'working', 'the turn to be at work')
    await task.stop()
    await until(() => task.state === 'idle', 'the turn to end')
    assert.equal(job(home, jobId).escapes, 1, 'one Esc reached the session')
    assert.equal(alive(pid), true, 'the same program runs')
    assert.equal(job(home, jobId).sessionId, sessionId, 'the same session and conversation')
    assert.equal(job(home, jobId).state, undefined, 'the session was not ended: `claude stop` was not run')
    assert.equal(task.screen.open, true, 'its screen is still open')
    assert.ok(text(key).includes('Interrupted'), 'the screen shows that the turn was interrupted')
    // A reply after it goes into the same session, which takes it as a new turn.
    await task.send('again')
    await until(() => text(key).includes('fine, again'), 'the reply to be answered')
    assert.equal(job(home, jobId).sessionId, sessionId)
  } finally {
    await backend.close()
  }
})

test('Stop on a closed screen opens it out of sight and presses Esc once it takes keys: a key before that is lost', { timeout: 60_000 }, async () => {
  // The stand-in loses what a screen is given in its first 1.2 seconds, as Claude Code does (0.3 s lost, 1.5 s taken); Stop waits 2 s.
  const { backend, home } = claude({ env: { FAKE_CLAUDE_READY_MS: '1200' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'Closed and stopped' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    await task.screen.hide()
    assert.equal(task.terminal, undefined)
    await task.stop()
    assert.ok(task.terminal, 'Stop opened its screen')
    await until(() => task.state === 'idle', 'the turn to end')
    assert.equal(job(home, jobId).escapes, 1, 'the Esc was taken, not lost')
    assert.equal(alive(job(home, jobId).pid), true, 'the session goes on')
  } finally {
    await backend.close()
  }
})

// A prompt as Claude Code 2.1.328 edits it (tried on a prompt of three lines): Ctrl+A goes to the start of its line, Ctrl+K takes the rest of the line
// away, and Backspace takes the character before the cursor away (at the start of a line, the break before it, which joins it to the line above).
const editedBy = (prompt, keys) => {
  const lines = prompt.split('\n')
  let row = lines.length - 1
  let col = lines[row].length
  for (const key of keys) {
    if (key === '\x01') col = 0
    else if (key === '\x0b') lines[row] = lines[row].slice(0, col)
    else if (key === '\x7f') {
      if (col > 0) { lines[row] = lines[row].slice(0, col - 1) + lines[row].slice(col); col-- }
      else if (row > 0) { col = lines[row - 1].length; lines[row - 1] += lines[row]; lines.splice(row, 1); row-- }
    }
  }
  return lines.join('\n')
}

test('the keys that empty the prompt after the queue was given back empty it: one message, several, with lines of their own, long ones; and do nothing more to an empty one', () => {
  for (const words of [['one'], ['first queued', 'second queued'], ['a\nb\nc', 'd'], ['x'.repeat(300)], ['x'.repeat(100) + '\n' + 'y'.repeat(100), 'z']]) {
    assert.equal(editedBy(words.join('\n'), T.clearKeys(words)), '', JSON.stringify(words).slice(0, 50))
  }
  assert.equal(editedBy('', T.clearKeys(['one'])), '', 'an empty prompt stays empty')
  // Ctrl+C and Esc would stop the turn that is running: neither is among the keys.
  assert.equal(/[\x03\x1b]/.test(T.clearKeys(['one', 'two'])), false)
})

test('Take back presses the Up arrow once on a screen that was closed, once it takes keys, and empties the prompt a line at a time, without stopping the turn', { timeout: 60_000 }, async () => {
  // The stand-in loses what a screen is given in its first 1.2 seconds, as Claude Code does; the keys wait for 2 s.
  const { backend, home } = claude({ env: { FAKE_CLAUDE_READY_MS: '1200' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'Take back' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    await task.screen.hide()
    assert.equal(task.terminal, undefined)
    const words = ['first queued', 'second queued\nwith two lines']
    // The record: the queue as it is when the screen takes keys, and empty once the arrow reached the session (what it shows when the arrow gave it back).
    const read = async () => ({ queued: job(home, jobId).ups ? [] : words, said: ['Fix it'] })
    assert.deepEqual(await task.takeBackQueue(read), words, 'the words came back, in the order they were queued')
    assert.ok(task.terminal, 'its screen was opened out of sight')
    const keys = T.clearKeys(words)
    const count = (key) => keys.split(key).length - 1
    await until(() => job(home, jobId).kills === count('\x0b'), 'the prompt to be emptied')
    const seen = job(home, jobId)
    assert.equal(seen.ups, 1, 'the Up arrow was pressed once, and taken')
    assert.equal(seen.homes, count('\x01'))
    assert.equal(seen.backspaces, count('\x7f'))
    assert.equal(seen.escapes, undefined, 'no Esc')
    assert.equal(seen.downs, 0, 'and no Down: the arrow did give the queue back')
    assert.equal(task.state, 'working', 'the turn goes on')
    assert.equal(alive(seen.pid), true)
  } finally {
    await backend.close()
  }
})

test('Take back that the record does not confirm puts back what the arrow did and says nothing was changed: the prompt is not emptied, it may hold what a person typed', { timeout: 60_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'Not given back' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    // The record still shows the queue after the arrow: the turn had taken it in already, or the key was lost.
    await assert.rejects(task.takeBackQueue(async () => ({ queued: ['one'], said: [] })), /did not give its queue back/)
    await until(() => job(home, jobId).downs === 1, 'Down to reach the session')
    await sleep(300)
    const seen = job(home, jobId)
    assert.equal(seen.ups, 1, 'the arrow was pressed once')
    assert.equal(seen.downs, 1, 'and Down put back what it did (an earlier prompt, or the cursor)')
    assert.ok(!seen.kills && !seen.backspaces, 'nothing was cleared')
    assert.equal(task.state, 'working', 'the turn goes on')
  } finally {
    await backend.close()
  }
})

test('Take back returns only words that came back: what the turn took in meanwhile is in the conversation, not in the box; with nothing queued nothing is pressed', { timeout: 60_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'Taken in' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    // Nothing waits: the arrow is not pressed.
    assert.deepEqual(await task.takeBackQueue(async () => ({ queued: [], said: ['Fix it'] })), [])
    await sleep(300)
    assert.equal(job(home, jobId).ups, undefined, 'no key was pressed')
    // Two wait; by the time the arrow reaches it the turn has taken "One" in (it is said now), and "Two" came back.
    const read = async () => (job(home, jobId).ups ? { queued: [], said: ['Fix it', 'One'] } : { queued: ['One', 'Two'], said: ['Fix it'] })
    assert.deepEqual(await task.takeBackQueue(read), ['Two'])
    const kills = T.clearKeys(['One', 'Two']).split('\x0b').length - 1
    await until(() => job(home, jobId).kills === kills, 'the prompt to be emptied, for what was queued when the arrow was pressed')
  } finally {
    await backend.close()
  }
})

test('Take back presses nothing while a question or a permission waits on the screen: the arrow would move its choice', { timeout: 60_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Waiting' })
    const jobId = task.screen.job
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    type(task, 'run a')
    await until(() => task.pending.length === 1, 'the request')
    await assert.rejects(task.takeBackQueue(async () => ({ queued: ['one'], said: [] })), /waits for you on its screen/)
    await sleep(300)
    assert.equal(job(home, jobId).ups, undefined, 'no key was pressed')
    assert.equal(job(home, jobId).kills, undefined)
    task.answer(task.pending[0].id, 'allow-once')
  } finally {
    await backend.close()
  }
})

test('Stop pressed twice presses Esc once, and presses none for a session that is not at work: two Esc close together open the rewind menu, which takes the next words', { timeout: 60_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Careful' })
    const key = `claude:${task.id}`
    const jobId = task.screen.job
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    type(task, 'long')
    await until(() => task.state === 'working', 'the turn to be at work')
    await Promise.all([task.stop(), task.stop()])
    await until(() => task.state === 'idle', 'the turn to end')
    assert.equal(job(home, jobId).escapes, 1, 'two presses, one Esc')
    // Idle: nothing is pressed (on a prompt with words in it, Esc asks to clear them).
    await task.stop()
    await sleep(300)
    assert.equal(job(home, jobId).escapes, 1, 'nothing at work, nothing pressed')
    assert.equal(text(key).includes('Rewind menu'), false, 'the rewind menu did not open')
    await task.send('still here')
    await until(() => text(key).includes('fine, still here'), 'the next words to be taken as a message')
  } finally {
    await backend.close()
  }
})

test('Stop where the screen cannot be used ends the session instead, and opening it brings it back', { timeout: 60_000 }, async () => {
  const { backend, home } = claude({ env: { FAKE_ATTACH_FAILS: '1' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'long', title: 'No screen' })
    const jobId = task.screen.job
    await until(() => task.state === 'working', 'the turn to be at work')
    const pid = job(home, jobId).pid
    await task.stop()
    await until(() => !alive(pid), 'the program to end')
    // The task hears of it a moment after the program is gone (it is told by the list or the file, not by the program).
    await until(() => task.state === 'stopped', 'the task to say it stopped')
    assert.equal(job(home, jobId).escapes, undefined, 'no Esc could reach it')
  } finally {
    await backend.close()
  }
})

test('End it ends the session and closes its screen; opening it brings the same session back', { timeout: 60_000 }, async () => {
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'End it' })
    const id = task.id
    const sessionId = job(home, task.screen.job).sessionId
    const pid = job(home, task.screen.job).pid
    await connected(task)
    await task.endCommands()
    await until(() => !alive(pid), 'the program to end')
    await until(() => task.state === 'stopped', 'the task to say it stopped')
    assert.equal(task.screen.open, false, 'its screen was a client of the session that is gone')
    assert.equal(task.pending.length, 0)
    const again = await backend.resume(id, { folder: task.folder, job: task.screen.job })
    assert.equal(again, task, 'the same task')
    await until(() => alive(job(home, task.screen.job).pid), 'the session to come back')
    assert.equal(job(home, task.screen.job).sessionId, sessionId, 'the same session and conversation')
    assert.equal(task.screen.open, true)
    await until(() => task.state === 'idle', 'the list to say it is running')
  } finally {
    await backend.close()
  }
})

test('a task that has done nothing for a day is put to rest: its program ends, it stays Done and waits for nothing, and opening it brings the same session back', { timeout: 60_000 }, async () => {
  // A day is 600 milliseconds here, and the session's file says it was written long ago.
  const { backend, home } = claude({ backend: { restMs: 600, written: async () => 1, every: { busy: 100, idle: 100 } } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Rest' })
    const id = task.id
    const sessionId = job(home, task.screen.job).sessionId
    const pid = job(home, task.screen.job).pid
    await sleep(1500)
    assert.ok(alive(pid), 'a session with a screen of Togle open on it is left alone')
    await task.screen.hide()
    await until(() => !alive(pid), 'the program to end once its screen was closed and a day had passed')
    // The list says it has no program and was stopped: for a task at rest that is still Done, not a task that waits for the person.
    await until(() => job(home, task.screen.job).pid === undefined, 'the session to say it has no program')
    await sleep(600)
    assert.equal(task.state, 'idle', 'at rest, it is Done')
    assert.equal(T.needsYou({ state: task.state, mine: true, terminal: !!task.terminal }), false, 'and it waits for nothing')
    assert.equal(task.pending.length, 0)
    assert.equal((await backend.list()).find((row) => row.id === id)?.state, 'idle', 'the list says Done too')
    // Opening it, from either view, brings the same session back.
    const again = await backend.resume(id, { folder: task.folder, job: task.screen.job })
    assert.equal(again, task, 'the same task')
    await until(() => alive(job(home, task.screen.job).pid), 'the session to come back')
    assert.equal(job(home, task.screen.job).sessionId, sessionId, 'the same session and conversation')
    assert.equal(task.screen.open, true)
    await sleep(1200)
    assert.ok(alive(job(home, task.screen.job).pid), 'not put to rest again while its screen is open')
    // A reply from the Chat view brings a task at rest back too, and the words reach it.
    await task.screen.hide()
    await until(() => !alive(job(home, task.screen.job).pid), 'it to rest again')
    await task.send('hello again')
    await until(() => alive(job(home, task.screen.job).pid), 'the session to come back for the reply')
    assert.equal(job(home, task.screen.job).sessionId, sessionId, 'the same session again')
  } finally {
    await backend.close()
  }
})

test('a task with a command still running in the background says so, tells the window when that changes, and is not put to rest', { timeout: 60_000 }, async () => {
  // Claude Code's own folder, apart from the stand-in's: a job's state file lists what it started.
  const config = scratch()
  const { backend, home } = claude({ env: { CLAUDE_CONFIG_DIR: config }, backend: { restMs: 600, written: async () => 1, every: { busy: 100, idle: 100 } } })
  const state = (job, fan) => { mkdirSync(path.join(config, 'jobs', job), { recursive: true }); writeFileSync(path.join(config, 'jobs', job, 'state.json'), JSON.stringify({ state: 'done', tempo: 'idle', fan })) }
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Shell' })
    const pid = job(home, task.screen.job).pid
    const events = watch(task)
    await connected(task)
    assert.deepEqual([...task.shells], [], 'nothing runs in the background')
    // A command it started runs: said by the task and the list, and the window is told.
    state(task.screen.job, [{ id: 'b0000001', kind: 'shell', label: 'npm run dev', startedAt: Date.now() }])
    await task.screen.hide()
    await until(() => task.shells.length === 1, 'the task to say what runs')
    assert.equal(task.shells[0].label, 'npm run dev')
    assert.ok(events.some((event) => event.type === 'shells'), 'the window is told, with no change of state')
    assert.deepEqual((await backend.list()).find((row) => row.id === task.id)?.shells?.map((item) => item.label), ['npm run dev'], 'the list says it too')
    // More than a quiet day (600 ms here) with the command running: its program, and the command with it, is left alone.
    await sleep(2000)
    assert.ok(alive(pid), 'a task with a command running is not put to rest')
    // The command ended: nothing runs, and the quiet day counts.
    state(task.screen.job, [])
    await until(() => task.shells.length === 0, 'the task to say nothing runs')
    await until(() => !alive(pid), 'the program to end once nothing ran and a day had passed')
  } finally {
    await backend.close()
  }
})

test('a task that waits on a monitor is working, says what for, and is not put to rest; when the monitor is done it is idle', { timeout: 60_000 }, async () => {
  // Claude Code's own folder, apart from the stand-in's: a job's state file lists what it started, monitors among it.
  const config = scratch()
  const { backend, home } = claude({ env: { CLAUDE_CONFIG_DIR: config }, backend: { restMs: 600, written: async () => 1, every: { busy: 100, idle: 100 } } })
  const state = (job, fan) => { mkdirSync(path.join(config, 'jobs', job), { recursive: true }); writeFileSync(path.join(config, 'jobs', job, 'state.json'), JSON.stringify({ state: 'done', tempo: 'idle', fan })) }
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Waits' })
    const pid = job(home, task.screen.job).pid
    const events = watch(task)
    // The screen is connected before it is let go of: a screen that connects late is what restarted an ended session on a slow runner.
    await connected(task)
    await task.screen.hide()
    await until(() => task.state === 'idle', 'the session to be idle')
    assert.deepEqual([...task.monitors], [], 'nothing is watched')
    // A monitor it started runs, and its turn is over: it goes on by itself when the monitor says something, so it is not idle.
    state(task.screen.job, [{ id: 'bmon00001', kind: 'monitor', label: 'Watch the macOS and Ubuntu CI runs', startedAt: Date.now() }])
    await until(() => task.monitors.length === 1, 'the task to say what it waits on')
    assert.equal(task.monitors[0].label, 'Watch the macOS and Ubuntu CI runs')
    assert.equal(task.state, 'working', 'waiting on a monitor is working')
    assert.ok(events.some((event) => event.type === 'shells'), 'the window is told')
    const listed = (await backend.list()).find((row) => row.id === task.id)
    assert.deepEqual([listed?.state, listed?.monitors?.map((item) => item.label)], ['working', ['Watch the macOS and Ubuntu CI runs']], 'the list says it too')
    // Its turn is over, so there is no turn for Stop to end: nothing is pressed (Esc would do nothing), and the program and the monitor go on.
    assert.equal(task.turnOver, true, 'only the monitor keeps it working')
    assert.equal(listed?.turnOver, true, 'the list says that too')
    await task.stop()
    // (The stand-in records a key a moment after it is written: a key that was pressed is seen by now.)
    await sleep(1500)
    assert.equal(job(home, task.screen.job).escapes, undefined, 'no Esc was pressed')
    assert.equal(task.state, 'working', 'still waiting on the monitor')
    // More than a quiet day (600 ms here) with the monitor watching: its program, and the monitor with it, is left alone.
    await sleep(2000)
    assert.ok(alive(pid), 'a task that waits on a monitor is not put to rest')
    assert.equal(task.state, 'working')
    // The monitor is done: it waits on nothing, and is idle again.
    state(task.screen.job, [])
    await until(() => task.monitors.length === 0 && task.state === 'idle', 'the task to be idle once the monitor is done')
    assert.equal(task.turnOver, false)
  } finally {
    await backend.close()
  }
})

test('a turn that runs while a monitor watches is stopped by Esc as any; after it only the monitor keeps the task working', { timeout: 60_000 }, async () => {
  const config = scratch()
  const { backend, home } = claude({ env: { CLAUDE_CONFIG_DIR: config }, backend: { restMs: 600_000, written: async () => 1, every: { busy: 100, idle: 100 } } })
  const state = (job, fan, tempo) => { mkdirSync(path.join(config, 'jobs', job), { recursive: true }); writeFileSync(path.join(config, 'jobs', job, 'state.json'), JSON.stringify({ state: 'working', tempo, fan })) }
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Stop with a monitor' })
    const jobId = task.screen.job
    const pid = job(home, jobId).pid
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    state(jobId, [{ id: 'bmon00001', kind: 'monitor', label: 'Watch the CI runs', startedAt: Date.now() }], 'active')
    type(task, 'long')
    await until(() => task.state === 'working' && task.monitors.length === 1 && !task.turnOver, 'a turn at work with a monitor beside it')
    const events = watch(task)
    // A turn runs: Stop ends it, as it ends any (Esc on its screen), and the monitor goes on.
    await task.stop()
    await until(() => task.turnOver, 'the turn to end, and only the monitor to keep the task working')
    assert.ok(events.some(event => event.type === 'shells'), 'the ended turn updates its status even with the same monitor')
    assert.equal(job(home, jobId).escapes, 1, 'one Esc reached the session')
    assert.equal(task.state, 'working', 'it still waits on the monitor')
    assert.equal(alive(pid), true, 'the same program runs')
    // Stop again, after the time two presses of Esc must be apart (2 s): no turn runs, so nothing is pressed.
    await sleep(2300)
    await task.stop()
    await sleep(1500)
    assert.equal(job(home, jobId).escapes, 1, 'no second Esc')
  } finally {
    await backend.close()
  }
})

test('a task that waits, was written lately, or that the person has open in their own terminal is not put to rest', { timeout: 90_000 }, async () => {
  let lately = true
  const { backend, home } = claude({ backend: { restMs: 400, written: async () => (lately ? Date.now() : 1), every: { busy: 100, idle: 100 } } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Quiet' })
    const pid = () => job(home, task.screen.job).pid
    type(task, 'run a')
    await until(() => task.pending.length === 1, 'the request')
    await task.screen.hide()
    await sleep(1500)
    assert.ok(alive(pid()), 'a task that waits for the person is left alone')
    task.answer(task.pending[0].id, 'allow-once')
    await until(() => task.pending.length === 0 && task.state === 'idle', 'the turn to end')
    await sleep(1500)
    assert.ok(alive(pid()), 'a session written lately is left alone, however long Togle has watched')
    // The person has it open in a terminal of their own.
    lately = false
    const own = spawn(process.execPath, [fakeBg, 'attach', task.screen.job], { env: { ...process.env, FAKE_CLAUDE_HOME: home }, stdio: ['pipe', 'ignore', 'ignore'], windowsHide: true })
    try {
      await sleep(2500)
      assert.ok(alive(pid()), 'a session the person has open in their own terminal is left alone')
    } finally {
      own.kill()
    }
    await until(() => !alive(pid()), 'the program to end once nothing had it open', 20_000)
    assert.equal(task.state === 'stopped', false, 'it is not a task the person stopped')
  } finally {
    await backend.close()
  }
})

test('a restart of Togle does not start the quiet day again: a session quiet since before it is put to rest as soon as it is seen', { timeout: 60_000 }, async () => {
  // A day is 3 seconds here. The first Togle starts a session and lets go of its screen; the next starts after the day has passed.
  const first = claude({ backend: { restMs: 3_000, written: async () => 1, every: { busy: 100, idle: 100 } } })
  let pid
  try {
    const task = await first.backend.start({ folder: scratch(), prompt: '', title: 'Before' })
    pid = job(first.home, task.screen.job).pid
    await task.screen.hide()
  } finally {
    // Closing Togle leaves the session running.
    await first.backend.close()
  }
  assert.ok(alive(pid), 'it goes on without Togle')
  await sleep(3_300)
  const next = claude({ home: first.home, keep: first.keep, backend: { restMs: 3_000, written: async () => 1, every: { busy: 100, idle: 100 } } })
  try {
    const taken = []
    await next.backend.restore((task) => taken.push(task))
    assert.equal(taken.length, 1, 'the new Togle took the session up')
    // Counted from when it was last seen to work (never, by this Togle), when it started and when its file was written: all over
    // a day ago, so it rests at once, and not another day after this Togle started.
    await until(() => !alive(pid), 'the session to be put to rest', 2_000)
    await until(() => taken[0].state === 'idle', 'it to stay Done')
  } finally {
    await next.backend.close()
  }
})

test('a request that waits when the task is stopped is not answered by Togle: Esc declines the question on the screen, and the session goes on', { timeout: 40_000 }, async () => {
  const { backend, home, text } = claude()
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Stop with a request' })
    const key = `claude:${task.id}`
    await until(() => task.terminal.read().text.includes('fake claude ready'), 'the screen to be connected')
    type(task, 'run f')
    await until(() => task.pending.length === 1, 'the request')
    await task.stop()
    assert.equal(task.pending.length, 0, 'the card is gone: nothing of Togle\'s answers it')
    await until(() => text(key).includes('refused f'), 'the question to be declined on its screen')
    assert.equal(job(home, task.screen.job).escapes, 1)
    await until(() => task.state === 'idle', 'the turn to end')
  } finally {
    await backend.close()
  }
})

test('the end of a turn is told with what the session said last, before the task is done', { timeout: 40_000 }, async () => {
  // The list reads what the session says 700 ms after it is asked, as it does when a slow runner starts the program late.
  const { backend } = claude({ env: { FAKE_CLAUDE_AGENTS_MS: '700' }, backend: { said: async () => 'Added the column. The tests pass.' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Says' })
    const events = watch(task)
    const seen = task.seen.bind(task)
    let saidWaiting = false
    task.seen = (row) => { if (row?.status === 'waiting' && task.pending.length) saidWaiting = true; return seen(row) }
    type(task, 'run g')
    await until(() => task.pending.length === 1, 'the request')
    // Answered once the list has said the program waits: a task answered before that falls back to the state the list last gave (idle) at once,
    // before its words are fetched (a fixed wait of 400 ms was too short when the list came late).
    await until(() => saidWaiting, 'the list to say the program waits')
    task.answer(task.pending[0].id, 'allow-once')
    await until(() => task.state === 'idle' && events.some((event) => event.type === 'message'), 'the turn to end with its words')
    assert.deepEqual(events.filter((event) => event.type === 'message').map((event) => event.text), ['Added the column. The tests pass.'])
    const at = (type) => events.findIndex((event) => event.type === type)
    assert.ok(at('message') < events.findLastIndex((event) => event.type === 'state' && event.state === 'idle'), 'the words come before done')
  } finally {
    await backend.close()
  }
})

test('a card answered before the list has seen the turn work does not show the task idle: it works on, and is done after its words', { timeout: 40_000 }, async () => {
  // The list reads what the session says 700 ms after it is asked, so the card is answered while the list still says idle.
  const { backend } = claude({ env: { FAKE_CLAUDE_AGENTS_MS: '700' }, backend: { said: async () => 'Added the column. The tests pass.' } })
  try {
    const task = await backend.start({ folder: scratch(), prompt: '', title: 'Quick' })
    const events = watch(task)
    type(task, 'run g')
    await until(() => task.pending.length === 1, 'the request')
    task.answer(task.pending[0].id, 'allow-once')
    await until(() => task.state === 'idle' && events.some((event) => event.type === 'message'), 'the turn to end with its words')
    const order = events.map((event) => (event.type === 'state' ? `state:${event.state}` : event.type))
    const ended = order.indexOf('request-ended')
    assert.ok(ended >= 0, 'the card ended')
    // What it shows after the Allow is Working (the agent goes on with the command), and Idle comes only after the words.
    assert.equal(order[ended + 1], 'state:working', 'after the Allow it is working: ' + JSON.stringify(order))
    assert.ok(order.indexOf('message') < order.lastIndexOf('state:idle'), 'the words come before done: ' + JSON.stringify(order))
  } finally {
    await backend.close()
  }
})

// ---- Quitting Togle, and the next run ----

test('quitting Togle leaves the session running, and a new Togle takes it up and hears it ask', { timeout: 60_000 }, async () => {
  const dir = scratch()
  const home = scratch()
  const keep = scratch()
  const a = claude({ home, keep })
  const task = await a.backend.start({ folder: dir, prompt: '', title: 'Outlives Togle' })
  const jobId = task.screen.job
  const pid = job(home, jobId).pid
  const settings = job(home, jobId).settings
  const url = urlOf(settings)
  type(task, 'run h')
  await until(() => task.pending.length === 1, 'the request')
  await a.backend.close()
  assert.equal(task.pending.length, 0, 'what waited is left to the session\'s own screen')
  assert.equal(alive(pid), true, 'the session goes on')
  assert.equal(existsSync(settings), true)
  assert.ok(JSON.parse(readFileSync(path.join(keep, 'jobs.json'), 'utf8')).jobs.some((known) => known.job === jobId))
  // The next run: the same address, the same task.
  const b = claude({ home, keep })
  const adopted = []
  try {
    await b.backend.restore((handle) => adopted.push(handle))
    assert.equal(adopted.length, 1)
    const back = adopted[0]
    assert.equal(back.screen.job, jobId)
    assert.equal(back.id, task.id)
    assert.equal(back.title, 'Outlives Togle')
    assert.equal(back.terminal, undefined, 'its screen is not open until someone looks')
    assert.equal(urlOf(settings), url, 'the address did not change')
    // The session that asked before Togle quit asks again, and is heard at the address it kept.
    const other = await another(home, jobId)
    other.write('y\r')
    other.write('run i\r')
    await until(() => back.pending.length === 1 && back.pending[0].command === 'echo x > i.txt', 'a request after the restart')
    back.answer(back.pending[0].id, 'allow-once')
    await until(() => back.state === 'idle', 'the turn to end')
    other.destroy()
  } finally {
    await b.backend.close()
  }
})

test('a new Togle profile can receive approvals for an existing Claude job without restarting it', { timeout: 40_000 }, async () => {
  const original = claude({ keep: path.join(scratch(), 'claude') })
  const folder = scratch()
  const task = await original.backend.start({ folder, prompt: '', title: 'From an earlier Togle profile' })
  const jobId = task.screen.job
  const native = job(original.home, jobId)
  // Older Togle profiles used the HTTP form of the same permission callback.
  const config = JSON.parse(readFileSync(native.settings, 'utf8'))
  config.hooks.PermissionRequest[0].hooks = [{ type: 'http', url: urlOf(native.settings), timeout: 3600 }]
  writeFileSync(native.settings, JSON.stringify(config))
  const settings = readFileSync(native.settings, 'utf8')
  const address = readFileSync(path.join(original.keep, 'address.json'), 'utf8')
  const jobsFolder = scratch()
  mkdirSync(path.join(jobsFolder, jobId))
  writeFileSync(path.join(jobsFolder, jobId, 'state.json'), JSON.stringify({
    sessionId: task.id, cwd: folder, respawnFlags: ['--settings', native.settings],
    tempo: 'idle', fan: [{ kind: 'monitor', label: 'Watch the build' }]
  }))
  await original.backend.close()

  const current = claude({ home: original.home, backend: { jobsFolder } })
  const restarted = claude({ home: original.home, keep: current.keep, backend: { jobsFolder } })
  try {
    const resumed = await current.backend.resume(task.id)
    assert.equal(resumed.screen.job, jobId)
    assert.equal(job(original.home, jobId).pid, native.pid)
    assert.equal(resumed.monitors.length, 1, 'the monitor keeps running')
    assert.equal(resumed.yolo?.enabled, false, 'opening the old session leaves YOLO off')
    const ask = session => fetch(urlOf(native.settings), {
      method: 'POST', body: JSON.stringify({ session_id: session, tool_name: 'Bash', tool_input: { command: 'echo ready' } }),
      signal: AbortSignal.timeout(5_000)
    })
    assert.equal(await (await ask('another-session')).text(), '', 'the previous callback cannot answer for a different session')
    assert.equal(resumed.pending.length, 0)
    const pending = ask(task.id).then(response => response.json())
    await until(() => resumed.pending.length === 1, 'the approval to arrive in the new profile')
    resumed.setYolo(() => true)
    assert.equal((await pending).hookSpecificOutput.decision.behavior, 'allow')
    assert.equal(readFileSync(native.settings, 'utf8'), settings)
    assert.equal(readFileSync(path.join(original.keep, 'address.json'), 'utf8'), address)

    await current.backend.close()
    const adopted = []
    await restarted.backend.restore(handle => adopted.push(handle))
    assert.equal(adopted.length, 1, 'Togle restores the session after restarting')
    assert.equal(adopted[0].yolo?.enabled, false, 'the runtime approval setting resets on restart')
    assert.equal(job(original.home, jobId).pid, native.pid)
  } finally {
    await restarted.backend.close()
    await current.backend.close()
  }
})

test('a remote Claude screen starts at the viewer size before producing output', { timeout: 40_000 }, async () => {
  const folder = scratch()
  const { backend } = claude({ env: { FAKE_ATTACH_SIZE: '1' } })
  const hub = new T.RunnerHub({ backends: [backend], changed() {} })
  try {
    const task = await hub.start({ runner: 'claude', folder, title: 'Remote screen', prompt: 'Show a test output.' })
    await hub.close(task.key)
    const terminal = await hub.acquireRemoteTerminal(task.key, folder, { cols: 91, rows: 27 })
    try {
      const drawn = await until(() => strip(terminal.read().text).match(/Attached at [^\r\n]+/)?.[0], 'the initial screen size')
      assert.equal(drawn, 'Attached at 91x27')
    } finally {
      terminal.close()
    }
  } finally {
    await hub.dispose()
  }
})

test('an approval waiting across a host restart reaches the restored Claude job', { timeout: 40_000 }, async () => {
  const folder = scratch()
  const { backend: first, home, keep } = claude()
  const original = await first.start({ folder, title: 'Check a worktree', prompt: '', asks: true })
  const other = await first.start({ folder, title: 'Check another worktree', prompt: '', asks: true })
  const command = 'cd other-worktree && git status --short'
  const request = task => {
    const settings = job(home, task.screen.job).settings
    const hook = hookOf(settings)
    const event = { session_id: task.id, cwd: folder, tool_name: 'Bash', tool_input: { command } }
    assert.equal(hook.type, 'command', 'Claude can retry the callback during a restart')
    return new Promise((resolve, reject) => {
      const child = execFile(hook.command, hook.args, { timeout: 10_000 }, (error, stdout) => {
        if (error) reject(new Error('The approval callback exited with code ' + error.code))
        else resolve(JSON.parse(stdout))
      })
      child.stdin.end(JSON.stringify(event))
    })
  }
  const allow = { hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: { behavior: 'allow' } } }
  let restored
  try {
    const waiting = request(original)
    waiting.catch(() => {})
    await until(() => original.pending[0]?.command === command, 'the pending worktree approval')
    await first.close()

    const arriving = request(other)
    arriving.catch(() => {})
    const { backend } = claude({ home, keep })
    restored = backend
    const task = await backend.resume(original.id)
    const second = await backend.resume(other.id)
    await until(() => task.pending[0]?.command === command, 'the worktree approval after restart')
    await until(() => second.pending[0]?.command === command, 'the approval first sent while offline')
    task.setYolo(() => true)
    second.setYolo(() => true)
    assert.deepEqual(await arriving, allow)
    assert.deepEqual(await waiting, allow)
  } finally {
    await restored?.close()
    await first.close()
  }
})

test('opening a known Claude job restores YOLO approval even when startup restoration was missed', { timeout: 40_000 }, async () => {
  const folder = scratch()
  const { backend: first, home, keep } = claude()
  const session = await first.start({ folder, title: 'Approval test', prompt: '', asks: true })
  const settings = job(home, session.screen.job).settings
  const url = urlOf(settings)
  await first.close()
  const { backend } = claude({ home, keep })
  try {
    const task = await backend.resume(session.id)
    assert.equal(task.id, session.id)
    assert.equal(task.yolo?.enabled, false)
    const approval = (tool_name, tool_input) => fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ session_id: task.id, tool_name, tool_input }), signal: AbortSignal.timeout(5_000) }).then(reply => reply.json())
    const command = 'printf ready\nprintf finished'
    const monitor = { command, description: 'Watch the build' }
    const pending = approval('Monitor', monitor)
    await until(() => task.pending.length === 1, 'a pending Monitor approval')
    const shareRequest = (approve = true) => T.shareTask({ key: `claude:${task.id}`, title: task.title, folder, agent: 'Claude Code', state: 'waiting',
      line: '', pending: [...task.pending], mine: true, screen: true }, false, false,
    { device: 'controller', revision: 1, approve, yolo: true }).pending[0]
    const shared = shareRequest()
    assert.equal(shared.command, command, 'Chat can show the complete monitor command')
    assert.match(shared.approval, /^[\w-]{43}$/, 'Chat can approve the Monitor request')
    const decision = { hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: { behavior: 'allow' } } }
    task.answer(task.pending[0].id, 'allow-once')
    assert.deepEqual(await pending, decision)
    const connector = 'mcp__claude_ai_Atlassian__addCommentToJiraIssue'
    const argumentsToReview = { cloudId: 'example.test', issueIdOrKey: 'DEMO-17', contentFormat: 'markdown',
      commentBody: 'The test build passed.\n\nPlease review the changes before merging.' }
    const connectorDecision = updatedInput => ({ hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: { behavior: 'allow', updatedInput } } })
    for (const [tool, input] of [[connector, argumentsToReview], ['mcp__example-search__listResources', { command: 'list', options: { filter: 'project  name' } }]]) {
      const connectorPending = approval(tool, input)
      await until(() => task.pending.length === 1, 'a pending connector approval')
      const connectorReview = shareRequest()
      const connectorPreview = shareRequest(false)
      task.answer(task.pending[0].id, 'allow-once')
      assert.deepEqual(await connectorPending, connectorDecision(input))
      assert.equal(connectorReview.connector, tool)
      assert.equal(connectorReview.command, `${tool}\n${JSON.stringify(input)}`, 'Chat can show the tool and every argument')
      assert.match(connectorReview.approval, /^[\w-]{43}$/, 'Chat can approve the connector request with Terminal access')
      assert.equal(connectorPreview.command, tool)
      assert.equal(connectorPreview.approval, undefined)
    }
    for (const args of [{ options: { apiKey: 'example credential' } }, { filter: 'x'.repeat(8_000) }]) {
      const privateRequest = approval(connector, args)
      await until(() => task.pending.length === 1, 'a connector request that cannot be reviewed remotely')
      const preview = shareRequest()
      task.answer(task.pending[0].id, 'refuse')
      assert.equal((await privateRequest).hookSpecificOutput.decision.behavior, 'deny')
      assert.equal(preview.command, connector)
      assert.equal(preview.approval, undefined)
    }
    const beforeYolo = approval(connector, {})
    await until(() => task.pending.length === 1, 'a connector request to be waiting when YOLO is enabled')
    let allowed = true
    task.setYolo(() => allowed)
    assert.deepEqual(await beforeYolo, connectorDecision({}))
    const exposed = []
    const stopWatching = task.on(event => { if (event.type === 'request') exposed.push(task.pending.map(request => request.kind)) })
    assert.deepEqual(await approval('Monitor', monitor), decision)
    assert.deepEqual(await approval('PowerShell', { command: 'Write-Output ready' }), decision)
    assert.deepEqual(await approval('Edit', { file_path: path.join(folder, 'fixture.txt') }), decision)
    assert.deepEqual(await approval(connector, argumentsToReview), connectorDecision(argumentsToReview))
    assert.ok(exposed.length >= 4 && exposed.every(requests => requests.length === 0), 'automatic approvals are logged without appearing as pending')
    stopWatching()
    const watch = approval('Monitor', { url: 'wss://example.test/events', description: 'Watch the event stream' })
    await until(() => task.pending.length === 1, 'a Monitor without a shell command to wait for explicit approval')
    assert.equal(task.pending[0].remoteApprovalId, undefined)
    task.answer(task.pending[0].id, 'refuse')
    assert.equal((await watch).hookSpecificOutput.decision.behavior, 'deny')
    const questions = [{ question: 'Which theme?', options: [{ label: 'Light' }, { label: 'Dark' }] }]
    const choice = approval('AskUserQuestion', { questions })
    await until(() => task.pending[0]?.kind === 'question', 'the question to wait for the user while YOLO is enabled')
    assert.deepEqual(task.pending[0].questions[0].options, ['Light', 'Dark'])
    task.reply(task.pending[0].id, 'Dark')
    assert.deepEqual(await choice, { hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: {
      behavior: 'allow', updatedInput: { questions, answers: { 'Which theme?': 'Dark' } }
    } } })
    allowed = false
    assert.equal(task.yolo.enabled, false)
    const manual = approval('Bash', { command: 'printf confirmed' })
    await until(() => task.pending.length === 1, 'a manual approval after revocation')
    task.answer(task.pending[0].id, 'allow-once')
    assert.deepEqual(await manual, decision)
  } finally {
    await backend.close()
  }
})

test('Claude file and web tools support YOLO and one-time Chat approval', { timeout: 40_000 }, async () => {
  const folder = scratch()
  const file = path.join(scratch(), 'received-attachments', 'image.png')
  const { backend, home } = claude()
  const task = await backend.start({ folder, title: 'Read an attachment', prompt: '', asks: true })
  const settings = job(home, task.screen.job).settings
  const url = urlOf(settings)
  const approval = (tool_name, tool_input) => fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ session_id: task.id, cwd: folder, hook_event_name: 'PermissionRequest', tool_name, tool_input }),
    signal: AbortSignal.timeout(5_000) }).then(reply => reply.json())
  const allow = { hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: { behavior: 'allow' } } }
  const search = { query: 'Example API docs', allowed_domains: ['example.test'] }
  const webFetch = { url: 'https://example.test/reference', prompt: 'Read the reference' }
  let allowed = true
  try {
    task.setYolo(() => allowed)
    const pendingWhenLogged = []
    const unsubscribe = task.on(event => {
      if (event.type === 'request') pendingWhenLogged.push(task.pending.length)
    })
    assert.deepEqual(await approval('Read', { file_path: file }), allow)
    assert.deepEqual(await approval('Grep', { pattern: 'test', path: path.dirname(file) }), allow)
    assert.deepEqual(await approval('Glob', { pattern: '*.png', path: path.dirname(file) }), allow)
    assert.deepEqual(await approval('WebSearch', search), allow)
    assert.deepEqual(await approval('WebFetch', webFetch), allow)
    assert.deepEqual(pendingWhenLogged, [0, 0, 0, 0, 0])
    unsubscribe()

    allowed = false
    for (const [tool, input] of [['Read', { file_path: file, offset: 1, limit: 2 }], ['WebSearch', search]]) {
      const manual = approval(tool, input)
      await until(() => task.pending.length === 1, tool + ' to wait after YOLO permission is revoked')
      const view = { key: 'claude:' + task.id, title: task.title, folder, agent: 'Claude Code', state: 'waiting',
        line: '', pending: [...task.pending], mine: true, screen: true }
      const scope = { device: 'controller', revision: 1, approve: true, yolo: true }
      const [review] = T.shareTask(view, false, false, scope).pending
      assert.equal(review.command, tool + '\n' + JSON.stringify(input))
      assert.match(review.approval, /^[\w-]{43}$/)
      assert.equal(T.shareTask(view, false, false, { ...scope, approve: false }).pending[0].approval, undefined)
      task.answer(task.pending[0].id, 'allow-once')
      assert.deepEqual(await manual, allow)
    }

    const waiting = approval('WebSearch', search)
    await until(() => task.pending.length === 1, 'the next WebSearch request to wait before enabling YOLO')
    allowed = true
    task.setYolo(() => allowed)
    assert.deepEqual(await waiting, allow)
    assert.deepEqual(task.pending, [])
  } finally {
    await backend.close()
  }
})

test('a task that was removed meanwhile is forgotten, with its settings', { timeout: 40_000 }, async () => {
  const home = scratch()
  const keep = scratch()
  const a = claude({ home, keep })
  const task = await a.backend.start({ folder: scratch(), prompt: '', title: 'Removed' })
  const settings = job(home, task.screen.job).settings
  await a.backend.close()
  execFileSync(process.execPath, [fakeBg, '__killall'], { env: { ...process.env, FAKE_CLAUDE_HOME: home } })
  await sleep(200)
  rmSync(path.join(home, 'jobs', `${task.screen.job}.json`))
  const b = claude({ home, keep })
  try {
    await b.backend.restore(() => assert.fail('nothing is running'))
    assert.deepEqual(JSON.parse(readFileSync(path.join(keep, 'jobs.json'), 'utf8')).jobs, [])
    assert.equal(existsSync(settings), false)
  } finally {
    await b.backend.close()
  }
})

test('a task of Togle\'s that the person opens in their own terminal later is Togle\'s again', { timeout: 60_000 }, async () => {
  const home = scratch()
  const keep = scratch()
  const a = claude({ home, keep })
  const task = await a.backend.start({ folder: scratch(), prompt: '', title: 'Comes back' })
  const jobId = task.screen.job
  await connected(task)
  await task.endCommands()
  await a.backend.close()
  const b = claude({ home, keep })
  const adopted = []
  let person
  try {
    await b.backend.restore((handle) => adopted.push(handle))
    assert.equal(adopted.length, 0, 'it is stopped: nothing to take up yet')
    // `claude attach` in the person's own terminal brings it back.
    person = spawn(process.execPath, [fakeBg, 'attach', jobId], { env: { ...process.env, FAKE_CLAUDE_HOME: home }, stdio: ['pipe', 'pipe', 'pipe'] })
    await until(() => adopted.length === 1, 'Togle to take the session up again', 15_000)
    assert.equal(adopted[0].screen.job, jobId)
    assert.equal(adopted[0].id, task.id)
  } finally {
    person?.kill()
    await b.backend.close()
  }
})

// ---- The list ----

test('the list says which sessions are in the background, and gives a program only to those in a terminal', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const sessionId = 'aaaa1111-0000-4000-8000-000000000001'
  const { backend, home } = claude({ backend: { stored: async () => [{ id: sessionId, title: 'Kept on disk', cwd: dir, updatedAt: 1000 }] } })
  try {
    writeFileSync(path.join(home, 'interactive.json'), JSON.stringify([{ pid: process.pid, sessionId: 'bbbb2222-0000-4000-8000-000000000002', cwd: dir, name: 'bbbb2222' }]))
    const task = await backend.start({ folder: dir, prompt: '', title: 'In the background' })
    const rows = await backend.list()
    const background = rows.find((row) => row.id === task.id)
    assert.equal(background.job, task.screen.job)
    assert.equal(background.pid, undefined)
    assert.equal(background.title, 'In the background')
    const terminal = rows.find((row) => row.id === 'bbbb2222-0000-4000-8000-000000000002')
    assert.equal(terminal.pid, process.pid, 'a program in a terminal can be taken over')
    assert.equal(terminal.job, undefined)
    assert.equal(terminal.title, path.basename(dir), 'a name that is only its id is no name')
    assert.equal(rows.find((row) => row.id === sessionId).title, 'Kept on disk')
  } finally {
    await backend.close()
  }
})

// ---- Opening what the list shows ----

test('a session kept on disk goes to the background as the same session, with the flags it had', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const id = 'abcdef12-0000-4000-8000-000000000003'
  const { backend, home } = claude({ backend: { stored: async () => [{ id, title: 'Old conversation', cwd: dir, updatedAt: 5 }] } })
  try {
    const task = await backend.resume(id, { folder: dir, flags: ['--model', 'haiku', '--permission-mode', 'plan'] })
    assert.equal(task.id, id)
    assert.equal(task.title, 'Old conversation')
    const record = job(home, task.screen.job)
    assert.equal(record.sessionId, id)
    assert.deepEqual(record.args.slice(0, 2), ['--resume', id])
    assert.deepEqual(record.args.slice(-4), ['--model', 'haiku', '--permission-mode', 'plan'])
    assert.ok(task.terminal, 'its screen is open')
  } finally {
    await backend.close()
  }
})

test('a session already in the background has its screen opened, never a copy started', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const { backend, home } = claude()
  try {
    const first = await backend.start({ folder: dir, prompt: '', title: 'One' })
    await first.screen.hide()
    const opened = await backend.resume(first.id, { folder: dir })
    assert.equal(opened, first)
    assert.equal(readdirSync(path.join(home, 'jobs')).length, 1, 'no second session')
    assert.equal(first.screen.open, true)
  } finally {
    await backend.close()
  }
})

test('a copy Claude Code starts instead of going on is ended, and the open fails in words', { timeout: 40_000 }, async () => {
  const dir = scratch()
  // The list does not show the running session, so Togle tries to start it: Claude Code says it already runs.
  const real = claude()
  const task = await real.backend.start({ folder: dir, prompt: '', title: 'Original' })
  const hidden = claude({ home: real.home, backend: { live: async () => [], stored: async () => [{ id: task.id, title: 'Original', cwd: dir, updatedAt: 1 }] } })
  try {
    await assert.rejects(() => hidden.backend.resume(task.id, { folder: dir }), /could not reopen the original conversation/)
    await sleep(2500)
    assert.deepEqual(readdirSync(path.join(real.home, 'jobs')), [`${task.screen.job}.json`], 'the copy is gone')
    assert.ok(alive(job(real.home, task.screen.job).pid), 'the original goes on')
  } finally {
    await hidden.backend.close()
    await real.backend.close()
  }
})

test('a conversation still open in a terminal is not started a second time', { timeout: 40_000 }, async () => {
  const dir = scratch()
  const id = 'cccc3333-0000-4000-8000-000000000004'
  const { backend, home } = claude({ backend: { stored: async () => [{ id, title: 'Open elsewhere', cwd: dir, updatedAt: 1 }] } })
  try {
    writeFileSync(path.join(home, 'interactive.json'), JSON.stringify([{ pid: process.pid, sessionId: id, cwd: dir }]))
    await assert.rejects(() => backend.resume(id, { folder: dir }), /still open in a terminal/)
    assert.equal(readdirSync(path.join(home, 'jobs')).length, 0)
  } finally {
    await backend.close()
  }
})

test('a session a terminal has open and a stopped background session that has it are one task, taken over from the terminal, and opened after', { timeout: 60_000 }, async () => {
  const dir = scratch()
  const { backend, home } = claude()
  try {
    const task = await backend.start({ folder: dir, prompt: '', title: 'Both' })
    await connected(task)
    await task.endCommands()
    await until(() => !alive(job(home, task.screen.job).pid), 'the session to end')
    writeFileSync(path.join(home, 'interactive.json'), JSON.stringify([{ pid: process.pid, sessionId: task.id, cwd: dir }]))
    // The list is reused for a moment: wait until it has seen the program.
    await until(async () => (await backend.list()).find((row) => row.id === task.id)?.pid === process.pid, 'the list to show the program in the terminal')
    const rows = (await backend.list()).filter((row) => row.id === task.id)
    assert.equal(rows.length, 1, 'one task')
    assert.equal(rows[0].pid, process.pid, 'the program in the terminal is the one to take over')
    assert.equal(rows[0].job, task.screen.job, 'and the background session is the one that opens after')
    // Opened while that program runs, it would split the conversation: refused, and nothing is started.
    await assert.rejects(() => backend.resume(task.id, { folder: dir, job: task.screen.job }), /still open in a terminal/)
    await assert.rejects(() => task.screen.show(), /still open in a terminal/)
    assert.match(task.screen.closed, /still open in a terminal/, 'and the task says why its screen is closed')
    assert.equal(alive(job(home, task.screen.job).pid), false, 'the stopped session stays stopped')
    // The program was ended (the hub does that first): now it opens, as the same session.
    writeFileSync(path.join(home, 'interactive.json'), '[]')
    const again = await backend.resume(task.id, { folder: dir, job: task.screen.job })
    assert.equal(again, task)
    await until(() => alive(job(home, task.screen.job).pid), 'the session to come back')
    assert.equal(job(home, task.screen.job).sessionId, task.id)
  } finally {
    await backend.close()
  }
})

test('the stopped job from a continued interactive Claude session is hidden without losing separate conversations', async () => {
  const home = scratch()
  const folder = scratch()
  const project = path.join(home, 'projects', 'project')
  mkdirSync(project, { recursive: true })
  const id = (short) => `${short}-0000-4000-8000-000000000000`
  const current = id('12345678')
  const make = (short, resumed, { lineage = true, words = false, pid } = {}) => {
    const sessionId = id(short)
    const state = pid ? 'blocked' : 'stopped'
    const jobDir = path.join(home, 'jobs', short)
    mkdirSync(jobDir, { recursive: true })
    writeFileSync(path.join(jobDir, 'state.json'), JSON.stringify({ sessionId, resumeSessionId: resumed, state, interactiveLineage: lineage }))
    const lines = [{ type: 'agent-name', sessionId, agentName: 'Accessibility' }, { type: 'ai-title', sessionId, aiTitle: 'Accessibility' }]
    if (words) lines.push({ type: 'user', sessionId, cwd: folder, message: { role: 'user', content: 'Review the other project' } })
    writeFileSync(path.join(project, sessionId + '.jsonl'), lines.map(line => JSON.stringify(line)).join('\n') + '\n')
    return { id: short, sessionId, name: 'Accessibility', cwd: folder, kind: 'background', state, ...(pid ? { pid, status: 'waiting' } : {}) }
  }
  const rows = [
    make('11223344', current),
    make('12345678', current, { pid: process.pid }),
    make('55667788', current, { words: true }),
    make('aabbccdd', current, { lineage: false }),
    make('12341234', id('00110011'))
  ]
  const { backend } = claude({ env: { CLAUDE_CONFIG_DIR: home }, backend: { live: async () => rows } })
  try {
    const listed = await backend.list()
    assert.deepEqual(listed.map(row => row.id).sort(), rows.slice(1).map(row => row.sessionId).sort())
    assert.equal(listed.find(row => row.id === current)?.state, 'waiting')
    assert.ok(existsSync(path.join(project, id('11223344') + '.jsonl')), 'the Claude record stays on disk')
  } finally { await backend.close() }
})

test('a session that was removed is gone when it is opened', async () => {
  const { backend } = claude()
  try {
    await assert.rejects(() => backend.resume('dddd4444-0000-4000-8000-000000000005', { job: 'dddd4444' }), /gone/)
  } finally {
    await backend.close()
  }
})

// ---- What is read from the session's file, and from the list ----

test('what a session said last is the text of its last answer, without secrets, and nothing when it said none', async () => {
  const config = scratch()
  const id = 'eeee5555-0000-4000-8000-000000000006'
  const folder = path.join(config, 'projects', 'proj')
  mkdirSync(folder, { recursive: true })
  const line = (value) => JSON.stringify(value)
  writeFileSync(
    path.join(folder, `${id}.jsonl`),
    [
      line({ type: 'user', message: { role: 'user', content: 'do it' }, cwd: '/x', sessionId: id }),
      line({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: 'First, a plan.' }] } }),
      line({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: 'Checking the result.' }, { type: 'tool_use', id: 't', name: 'Bash', input: {} }] } }),
      line({ type: 'user', message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 't', content: 'ok' }] } }),
      line({ type: 'assistant', isSidechain: true, message: { role: 'assistant', content: [{ type: 'text', text: 'A helper said this.' }] } })
    ].join('\n') + '\n'
  )
  const before = process.env.CLAUDE_CONFIG_DIR
  process.env.CLAUDE_CONFIG_DIR = config
  try {
    assert.equal(await T.claudeLastSaid(id), '', 'text before a tool call is a progress update, even if the turn stops there')
    writeFileSync(path.join(folder, id + '.jsonl'), line({
      type: 'assistant', message: { role: 'assistant', stop_reason: 'end_turn', content: [
        { type: 'text', text: 'Done. The key is sk-ant-abcdefghijklmnopqrstuvwxyz0123456789 and it is out.' }
      ] }
    }) + '\n', { flag: 'a' })
    const said = await T.claudeLastSaid(id)
    assert.match(said, /^Done\. The key is \[secret removed\] and it is out\.$/)
    writeFileSync(path.join(folder, id + '.jsonl'), line({ type: 'user', message: { content: 'Run the next check.' } }) + '\n', { flag: 'a' })
    assert.equal(await T.claudeLastSaid(id), '', 'a new unanswered prompt has no completion excerpt from the previous turn')
    assert.equal(await T.claudeLastSaid('ffff6666-0000-4000-8000-000000000007'), '', 'a session with no file said nothing')
  } finally {
    if (before === undefined) delete process.env.CLAUDE_CONFIG_DIR
    else process.env.CLAUDE_CONFIG_DIR = before
  }
})

test('a row of the list is read as it is, and a session in the background is one with an id of its own', () => {
  const row = T.rowOf({ pid: 12, id: 'a1b2c3d4', cwd: '/w', kind: 'background', startedAt: 5, sessionId: 'a1b2c3d4-0000', name: 'n', status: 'waiting', state: 'blocked', waitingFor: 'permission prompt', extra: 'ignored' })
  assert.deepEqual(row, { id: 'a1b2c3d4', sessionId: 'a1b2c3d4-0000', cwd: '/w', kind: 'background', status: 'waiting', state: 'blocked', pid: 12, name: 'n', waitingFor: 'permission prompt', startedAt: 5 })
  assert.equal(T.isJob(row), true)
  assert.equal(T.isJob(T.rowOf({ pid: 3, kind: 'interactive', sessionId: 'x' })), false)
  assert.equal(T.isJob({ kind: 'background' }), false, 'without the id its screen opens with it is not one Togle can open')
  assert.equal(T.isJob({ kind: 'background', id: '--help' }), false, 'an id that is not eight hex characters is never put in a command')
})

test('a session id that is not a UUID is not put in a command, where it could be read as a flag', async () => {
  const { backend } = claude({ backend: { stored: async () => [{ id: '--help', title: 'Odd', cwd: scratch(), updatedAt: 1 }] } })
  try {
    await assert.rejects(() => backend.resume('--help', {}), /not a session Claude Code knows/)
  } finally {
    await backend.close()
  }
})

test('a session is working, waiting or idle by its program and its status, and stopped without a program', () => {
  const state = T.stateOfJob
  assert.equal(state({ pid: 1, status: 'busy', state: 'working' }), 'working')
  assert.equal(state({ pid: 1, status: 'waiting', state: 'blocked' }), 'waiting')
  assert.equal(state({ pid: 1, status: 'idle', state: 'blocked' }), 'idle', '"blocked" is how a session that waits for its first message is listed')
  assert.equal(state({ pid: 1, status: 'idle', state: 'working' }), 'idle', 'and "working" is still said a moment after an interrupt')
  assert.equal(state({ state: 'done' }), 'idle')
  assert.equal(state({ state: 'stopped' }), 'stopped')
  assert.equal(state({ state: 'done' }, true), 'stopped', 'a session the person stopped')
  assert.equal(state({ state: 'failed' }), 'failed')
})

test('the flags that decide what a Claude Code does are read from the command line it ran under, and nothing else', () => {
  const flags = T.carriedFlags
  assert.deepEqual(flags('claude --model opus --permission-mode plan'), ['--model', 'opus', '--permission-mode', 'plan'])
  assert.deepEqual(flags('claude --model=sonnet[1m] --effort high --dangerously-skip-permissions'), ['--model', 'sonnet[1m]', '--effort', 'high', '--dangerously-skip-permissions'])
  assert.deepEqual(flags('"C:\\Program Files\\claude.exe" --resume 123 --add-dir ..\\x --model "a b"'), [], 'a name with a space, a folder, an id: not taken')
  assert.deepEqual(flags('claude'), [])
})
