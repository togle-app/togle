import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { after, test } from 'node:test'
import WebSocket from 'ws'
import { workDir } from './helpers.mjs'
workDir('runners')
const T = await import('./.build/togle.mjs')
const fake = path.join(import.meta.dirname, 'fake-codex.mjs')

// The folders the tests work in, taken away when they are done; and the shared servers the stand-in for Codex started.
const made = []
const daemons = []

test('Linux recognizes the default Codex daemon on both sides of the managed-daemon flag change', () => {
  const command = ['/home/test/.codex/app-server-daemon/codex', 'app-server', '--listen', 'unix://']
  assert.equal(T.isCodexUnixDaemon(command), true)
  assert.equal(T.isCodexUnixDaemon([...command, '--managed-daemon']), true)
  assert.equal(T.isCodexUnixDaemon(command.slice(0, 2).concat('--listen=unix://')), true)
  assert.equal(T.isCodexUnixDaemon([...command.slice(0, -1), 'unix:///tmp/another.sock']), false)
  assert.equal(T.isCodexUnixDaemon([command[0], 'app-server', 'proxy']), false)
  assert.equal(T.isCodexUnixDaemon(['/bin/sh', '-c', command.join(' ')]), false)
})
const scratch = () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'togle-runners-'))
  made.push(dir)
  return dir
}
after(() => {
  for (const file of daemons) {
    try {
      execFileSync(process.execPath, [fake, 'app-server', 'daemon', 'stop'], { env: { ...process.env, FAKE_DAEMON_FILE: file } })
    } catch {
      // Nothing to stop.
    }
  }
  // A screen's console can hold its folder for a while after the screen ended: a folder that stays is only left in the temporary folder.
  for (const dir of made) {
    try {
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
    } catch {
      // Left for the system's own cleaning.
    }
  }
})

const alive = (pid) => {
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}
const until = async (check, what, ms = 8000) => {
  const start = Date.now()
  while (Date.now() - start < ms) {
    const value = await check()
    if (value) return value
    await new Promise((r) => setTimeout(r, 25))
  }
  assert.fail(`timed out waiting for ${what}`)
}
const watch = (task) => {
  const events = []
  task.on((event) => events.push(event))
  return events
}
/**
 * Codex as the tests have it: a backend over the stand-in, whose shared server is kept in a file of its own (`daemonFile`), and
 * what its screens printed (`chunks`). A second backend over the same file (`options.daemonFile`) is another Togle on that server.
 */
const codex = (env = {}, options = {}) => {
  const daemonFile = options.daemonFile ?? path.join(scratch(), 'daemon.json')
  if (!daemons.includes(daemonFile)) daemons.push(daemonFile)
  const chunks = []
  const backend = new T.CodexBackend({
    command: [process.execPath, fake],
    env: { ...process.env, FAKE_DAEMON_FILE: daemonFile, ...env },
    told: (chunk) => chunks.push(chunk),
    serverPid: async () => {
      try {
        return JSON.parse(readFileSync(daemonFile, 'utf8')).pid
      } catch {
        return null
      }
    },
    retryMs: 150,
    ...(options.backend ?? {})
  })
  return Object.assign(backend, { daemonFile, chunks })
}
const strip = (text) => text.replace(/\x1b\[[0-9;?<>=]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)/g, '').replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, '')
const screenText = (backend, task) => strip(backend.chunks.filter((chunk) => chunk.key === `codex:${task.id}`).map((chunk) => chunk.data).join('')).replace(/\s+/g, ' ')

test('desktop Codex opens the saved thread and a second profile starts in its own primary terminal', { timeout: 35_000 }, async t => {
  const folder = scratch()
  const profile = { id: 'codex-p-' + 'd'.repeat(20), name: 'Account 2', agent: 'codex', directory: scratch() }
  // Deliberately reuse the native ID across accounts to catch routing by ID alone.
  const id = '01a1d400-0000-7000-8000-000000000001'
  const chunks = []
  const told = chunk => chunks.push(chunk)
  const make = (home, name, output, saved = false) => codex({
    FAKE_DAEMON_FAILS: 'shared server unavailable', CODEX_HOME: home, FAKE_HOME: home, FAKE_PROFILE: name,
    ...(saved ? { FAKE_SAVED_CODEX: JSON.stringify({ id, folder, updatedAt: Math.floor(Date.now() / 1000) }) } : {})
  }, { backend: { isolated: true, directTerminal: true, told: output } })
  const first = make(scratch(), 'default', told, true)
  const second = make(profile.directory, 'second', T.profileOutput(profile.id, told))
  const hub = new T.RunnerHub({ backends: [first, T.profiled(second, profile)], changed() {}, shellOutput: told })
  t.after(() => hub.dispose())
  const saved = await hub.open('codex:' + id)
  const started = await hub.start({ runner: profile.id, folder, prompt: 'Check the folder' })
  assert.equal(started.key, profile.id + ':' + id)
  for (const [view, name] of [[saved, 'default'], [started, 'second']]) {
    assert.equal(view.screen, true)
    assert.equal(view.terminal, true)
    assert.equal(view.folderTerminal, undefined)
    assert.equal(view.job, id)
    assert.ok(view.screenId)
    const marker = 'CODEX ' + name + ' ' + id
    await until(() => strip(hub.terminalRead(view.key).text).includes(marker), marker)
    await until(() => chunks.some(c => c.key === view.key && c.screen === view.screenId), 'output for ' + view.key)
    assert.equal((await hub.open(view.key)).screenId, view.screenId)
  }
  assert.notEqual(saved.screenId, started.screenId)
  assert.ok(!existsSync(first.daemonFile) && !existsSync(second.daemonFile))
  await until(() => strip(hub.terminalRead(started.key).text).includes('Received Check the folder'), 'the first prompt')
  assert.ok(!strip(hub.terminalRead(saved.key).text).includes('Check the folder'))
  await hub.send(saved.key, 'Continue the saved task')
  await until(() => strip(hub.terminalRead(saved.key).text).includes('Received Continue the saved task'), 'the saved session reply')
  assert.ok(!strip(hub.terminalRead(started.key).text).includes('Continue the saved task'))
})

/** Another client of the shared server, as a second window of Codex is: it speaks to the server's own port. */
async function otherClient(daemonFile) {
  const { port } = JSON.parse(readFileSync(daemonFile, 'utf8'))
  const socket = new WebSocket(`ws://127.0.0.1:${port}`)
  const got = { requests: [], notes: [] }
  const waiting = new Map()
  let next = 1
  socket.on('message', (data) => {
    const message = JSON.parse(String(data))
    if (message.method === undefined) waiting.get(message.id)?.(message)
    else if (message.id !== undefined) got.requests.push(message)
    else got.notes.push(message)
  })
  await new Promise((resolve, reject) => {
    socket.once('open', resolve)
    socket.once('error', reject)
  })
  const call = (method, params = {}) =>
    new Promise((resolve) => {
      const id = next++
      waiting.set(id, resolve)
      socket.send(JSON.stringify({ id, method, params }))
    })
  await call('initialize', { clientInfo: { name: 'test', title: 'test', version: '0' } })
  socket.send(JSON.stringify({ method: 'initialized' }))
  return { call, got, answer: (request, result) => socket.send(JSON.stringify({ id: request.id, result })), close: () => socket.close() }
}
const answersIn = (file) => (existsSync(file) ? readFileSync(file, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : [])

// ---- reading a shell command ----

test('a command wrapped by PowerShell, bash or cmd is read as the script it runs', () => {
  assert.equal(T.unwrapShell(`"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -Command 'Set-Content -Path a.txt -Value x'`), 'Set-Content -Path a.txt -Value x')
  assert.equal(T.unwrapShell(`powershell.exe -NoProfile -Command "Get-ChildItem -Force"`), 'Get-ChildItem -Force')
  assert.equal(T.unwrapShell(`"C:\\Program Files\\PowerShell\\7\\pwsh.exe" -NoLogo -NoProfile -ExecutionPolicy Bypass -Command 'Write-Output ''hi'''`), `Write-Output 'hi'`)
  assert.equal(T.unwrapShell(`/bin/bash -lc "npm test && echo done"`), 'npm test && echo done')
  assert.equal(T.unwrapShell(`bash -c 'git status'`), 'git status')
  assert.equal(T.unwrapShell(`cmd.exe /c dir /b`), 'dir /b')
  assert.equal(T.unwrapShell('  git status  '), 'git status', 'a command that is not wrapped is only trimmed')
  assert.equal(T.unwrapShell(''), '')
})

// ---- finding what an agent started ----

const table = [
  { pid: 1, ppid: 0, command: 'system' },
  { pid: 10, ppid: 1, command: 'codex app-server' },
  { pid: 11, ppid: 10, command: 'powershell -Command Start-Sleep -Seconds 45; Set-Content a.txt' },
  { pid: 12, ppid: 11, command: 'conhost Start-Sleep -Seconds 45; Set-Content a.txt' },
  { pid: 13, ppid: 10, command: 'codex-command-runner' },
  { pid: 20, ppid: 1, command: 'powershell -Command Start-Sleep -Seconds 45; Set-Content a.txt' }
]
test('what an agent started is found below it, and a command by the words it was started with', () => {
  assert.deepEqual(T.descendantsOf(table, 10).map((p) => p.pid).sort((a, b) => a - b), [11, 12, 13])
  assert.deepEqual(T.matching(table, 10, 'Start-Sleep -Seconds 45').map((p) => p.pid), [11], 'only the outermost; what it started goes down with it')
  assert.deepEqual(T.matching(table, 10, 'no such command'), [])
  assert.deepEqual(T.matching(table, 10, '  '), [], 'an empty search finds nothing, so it can never end everything')
  assert.deepEqual(T.matching(table, 999, 'Start-Sleep'), [], 'a program that is not running has nothing below it')
})

test('the real process list holds this test and its parent, and a program and what it started can be ended', { timeout: 60_000 }, async () => {
  const all = await T.listProcesses()
  const me = all.find((p) => p.pid === process.pid)
  assert.ok(me, 'this process is listed')
  assert.ok(me.ppid > 0)
  // Windows PowerShell's default output encoding can turn curly quotes
  // into unescaped JSON delimiters and lose non-Latin project names.
  const marker = `togle-test-${Date.now()}` + (process.platform === 'win32' ? '-“Résumé”-東京' : '')
  const child = spawn(process.execPath, ['-e', `setTimeout(() => {}, 60000) /* ${marker} */`], { stdio: 'ignore', windowsHide: true })
  try {
    await until(async () => T.matching(await T.listProcesses(), process.pid, marker).length === 1, 'the child to be found by its command line')
    assert.equal(await T.endCommandsMatching(process.pid, marker), 1)
    await until(() => !alive(child.pid), 'the child to end')
    assert.equal(await T.endCommandsMatching(process.pid, marker), 0, 'nothing is left to end')
  } finally {
    child.kill()
  }
})

// ---- Codex ----

for (const browser of [false, true]) test('a logout and different sign-in in another Codex terminal · ' + (browser ? 'pending browser' : 'idle chat'), { timeout: 30_000 }, async t => {
  const handlers = new Map()
  const backend = codex({ FAKE_DEVICE_LOGIN: 'switch', ...(browser ? { FAKE_ABANDONED_BROWSER: '1' } : {}) },
    { backend: { accountChanged: () => { void hub.readAccount('codex', true) } } })
  const hub = T.registerRunners({
    handle: (channel, handler) => handlers.set(channel, handler), send() {}, titles: new Map(), version: '1',
    backends: [backend],
    loginProfile: (profile, done, cancel, selected) => T.loginToProfile(selected, profile, done, async () => {}, cancel)
  })
  t.after(() => hub.dispose())
  const { key } = await hub.start({ runner: 'codex', folder: scratch(), prompt: 'Check this folder' })
  await until(() => hub.managedView(key)?.state === 'idle', 'the first turn to finish')
  const old = hub.managedView(key).origin
  assert.ok(old)
  const terminal = await otherClient(backend.daemonFile)
  t.after(() => terminal.close())
  assert.deepEqual((await terminal.call('account/logout')).result, {})
  await until(() => hub.currentLogin('codex')?.state === 'signed-out', 'the terminal logout')
  assert.equal(hub.managedView(key).accountChanged, true)
  if (browser) {
    await handlers.get('runners:sign-in')('codex', { profile: 'default' })
    assert.equal((await handlers.get('runners:status')())[0].signingIn, true)
  }
  // The terminal sends a completion for its own login but no account/updated
  // event after logging in, and there is no failed turn.
  assert.ok((await terminal.call('account/login/start', { type: 'chatgptDeviceCode' })).result.loginId)
  const next = await until(() => hub.currentLogin('codex')?.tag, 'the terminal sign-in')
  assert.notEqual(old, next)
  assert.equal(hub.managedView(key).accountChanged, true)
  await assert.rejects(hub.send(key, 'blocked'), /account changed/)
  assert.equal(await hub.continueCodexSession(key, next, async () => true), true)
  assert.equal(hub.managedView(key).origin, next)
  assert.equal(hub.managedView(key).accountChanged, undefined)
  assert.deepEqual((await hub.detail(key, 'report')).log.filter(row => row.kind === 'you').map(row => row.text), ['Check this folder'])
  if (browser) {
    await until(() => hub.idleForRestart(), 'an abandoned browser attempt to be retired')
    await terminal.call('account/logout')
    await until(() => hub.currentLogin('codex')?.state === 'signed-out', 'another logout')
    const [status] = await handlers.get('runners:status')()
    assert.equal(status.signingIn, undefined)
    assert.equal(status.signInFailed, undefined)
  }
})

test('a browser launch failure is private and retrying an isolated Codex profile leaves the default account alone', { timeout: 30_000 }, async t => {
  const folder = scratch()
  const profile = { id:'codex-p-' + 'd'.repeat(20), name:'Second', agent:'codex', directory:folder }
  const shared = codex({ FAKE_DEVICE_LOGIN:'same' }, { backend:{ isolated:true } })
  const separate = T.profiled(codex({ FAKE_DEVICE_LOGIN:'switch', CODEX_HOME:folder }, { backend:{ isolated:true } }), profile)
  const hub = new T.RunnerHub({ backends:[shared, separate], changed() {} })
  t.after(() => hub.dispose())
  const first = await hub.readAccount('codex', true)
  const {key} = await hub.start({runner:profile.id, folder, prompt:'First signed-out task'})
  await until(() => hub.managedView(key)?.signedOut, 'profile to need a login')
  assert.equal(hub.managedView(key).origin, first.tag)
  await assert.rejects(T.loginToProfile(hub, profile, () => assert.fail('no browser opened'),
    async url => { throw new Error('sensitive browser error ' + url) }), error => {
      assert.match(error.message, /Could not open Codex sign-in/)
      assert.doesNotMatch(error.message, /sensitive|authorize|code_challenge/)
      return true
    })
  const done = Promise.withResolvers()
  await T.loginToProfile(hub, profile, done.resolve, async url => { assert.ok(T.codexCallback(url)) })
  assert.equal(await done.promise, true)
  const next = hub.currentLogin(profile.id).tag
  assert.ok(next && next !== first.tag)
  assert.equal(await hub.continueCodexSession(key, next, async (_, name) => name === 'personal@example.test'), true)
  assert.equal(hub.managedView(key).origin, next)
  assert.deepEqual(await hub.readAccount('codex', true), first)
  assert.equal(hub.idleForRestart(), true)
})

for (const mode of ['same', 'switch', 'history', 'failed']) test('desktop ChatGPT browser login on the task server · ' + mode, { timeout: 30_000 }, async t => {
  const folder = scratch()
  const saved = { id: 'a1234567-1234-4000-8000-112233445566', folder, updatedAt: Math.floor(Date.now() / 1000) }
  const handlers = new Map(), urls = [], confirmations = []
  let hub, disk, consent = false
  const profiles = new T.RunnerProfiles(folder, null, data => { disk = structuredClone(data) })
  const backend = codex({ FAKE_DEVICE_LOGIN: mode, ...(mode === 'history' ? { FAKE_SAVED_CODEX: JSON.stringify(saved) } : {}) },
    { backend: { accountChanged: () => { void hub.readAccount('codex', true) } } })
  hub = T.registerRunners({
    handle: (channel, handler) => handlers.set(channel, handler), send() {}, titles: new Map(), version: '1',
    backends: [backend], profiles,
    loginProfile: (profile, done, cancel, selected) => T.loginToProfile(selected, profile, done, async url => { urls.push(url) }, cancel),
    confirmCodexSwitch: async (title, account) => { confirmations.push([title, account]); return consent }
  })
  t.after(() => hub.dispose())
  const status = async () => (await handlers.get('runners:status')())[0]
  const start = () => handlers.get('runners:sign-in')('codex', { profile: 'default' })
  let key
  if (mode === 'history') {
    key = 'codex:' + saved.id
    profiles.remember(key, 'a'.repeat(32))
  } else if (mode !== 'failed') {
    key = (await hub.start({runner:'codex', folder, prompt:'First signed-out task'})).key
    await until(() => hub.managedView(key)?.signedOut, 'sign-out on the running task')
  }
  const old = profiles.get(key || 'unused')
  profiles.remember('codex:another', 'a'.repeat(32))
  assert.equal((await handlers.get('runners:status')(folder, 'codex'))[0].login.state, 'signed-out')
  assert.equal(await start(), 'codex')
  assert.equal(T.codexCallback(urls[0])?.port, 1455)
  assert.equal(urls.length, 1)
  if (mode === 'failed') {
    await until(async () => (await status()).signInFailed, 'a visible failure')
    assert.equal((await status()).signingIn, undefined)
    assert.doesNotMatch(JSON.stringify(await status()), /sensitive|authUrl|loginId/)
    await start()
    await handlers.get('runners:cancel-codex-sign-in')('codex')
    await until(() => hub.idleForRestart(), 'cancel releases the login')
    assert.equal((await status()).signingIn, undefined)
    assert.equal((await status()).signInFailed, undefined)
    return
  }
  // No second CLI, manual account probe, or restart after browser approval.
  const target = await until(async () => (await status()).login?.tag, 'confirmed app-server sign-in')
  const task = async () => (await hub.detail(key, 'report')).task
  const words = async () => (await hub.detail(key, 'report')).log.filter(row => row.kind === 'you').map(row => row.text)
  const before = mode === 'history' ? [] : ['First signed-out task']
  assert.deepEqual(await words(), before)
  if (mode === 'same') {
    assert.equal(target, old)
    assert.equal((await task()).accountChanged, undefined)
    assert.deepEqual(confirmations, [])
  } else {
    assert.notEqual(target, old)
    assert.equal((await task()).accountChanged, true)
    if (mode === 'history') await assert.rejects(hub.open(key), /account changed/)
    else await assert.rejects(hub.send(key, 'Do not send this'), /account changed/)
    const change = handlers.get('runners:continue-codex')
    assert.equal(await change(key, target), false)
    assert.equal(profiles.get(key), old)
    assert.equal((await task()).mine, mode !== 'history')
    assert.equal(confirmations[0][1], 'personal@example.test')
    consent = true
    assert.equal(await change(key, target), true)
    assert.equal(profiles.get(key), target)
    assert.equal(profiles.get('codex:another'), 'a'.repeat(32))
    assert.equal(new T.RunnerProfiles(folder, disk, () => {}).get(key), target)
    await assert.rejects(hub.sendFromPhone(key, 'Reviewed on the old account', undefined, old), /account changed/)
    await assert.rejects(change(key, target), /account changed/)
    assert.doesNotMatch(JSON.stringify([disk, await hub.detail(key), await status()]), /@example|code_challenge|authUrl|loginId/)
  }
  assert.equal((await task()).key, key)
  assert.equal((await task()).mine, true)
  assert.equal((await task()).signedOut, undefined)
  assert.equal((await task()).accountChanged, undefined)
  assert.deepEqual(await words(), before, 'neither login nor confirmation sends a turn')
  await hub.send(key, 'Reviewed next message')
  await until(async () => (await hub.detail(key, 'report')).log.some(row => row.kind === 'agent'), 'same thread to answer')
  assert.deepEqual(await words(), [...before, 'Reviewed next message'])
})

for (const mode of ['signed-out', 'same', 'switch', 'terminal']) test('Codex logs in on its shared server after a failed turn · ' + mode, { timeout: 30_000 }, async t => {
  const backend = codex({ FAKE_DEVICE_LOGIN: mode })
  const hub = new T.RunnerHub({ backends: [backend], changed() {} })
  t.after(() => hub.dispose())
  const { key } = await hub.start({ runner: 'codex', folder: scratch(), prompt: 'First signed-out task' })
  const report = () => hub.detail(key, 'report')
  await until(async () => (await report()).task.signedOut, 'the failed sign-in')
  assert.equal((await hub.readAccount('codex', true)).state, 'signed-out')
  assert.equal(T.shareTask((await report()).task, false, true).signedOut, true)
  const controller = new AbortController()
  const challenge = mode === 'terminal' ? await backend.codexLogin(controller.signal, 'device') : await hub.codexLogin('codex', controller.signal)
  assert.equal(challenge.userCode, 'DEMO-1234')
  if (mode !== 'terminal') assert.equal(hub.idleForRestart(), false, 'wait for the browser before restarting the VPS')
  assert.equal(await challenge.completed, true)
  if (mode === 'terminal') {
    assert.equal(hub.currentLogin('codex').state, 'signed-out')
    await hub.readAccount('codex', true)
  }
  assert.equal(hub.idleForRestart(), true)
  const { task, log } = await report()
  assert.deepEqual(log.filter(message => message.kind === 'you').map(row => row.text), ['First signed-out task'])
  assert.ok(!JSON.stringify({ task, log }).includes(challenge.userCode))
  const current = hub.currentLogin('codex')
  assert.equal(current.state, 'observed')
  await assert.rejects(hub.codexLogin('codex', controller.signal), /device sign-in/)
  if (mode === 'switch') {
    assert.equal(task.accountChanged, true)
    assert.notEqual(task.origin, current.tag)
    assert.equal(T.shareTask(task, false, true).canSend, undefined)
    await assert.rejects(hub.send(key, 'Reviewed retry'), /account changed/)
  } else {
    assert.equal(task.signedOut, undefined)
    assert.equal(task.origin, current.tag)
    assert.equal(T.shareTask(task, false, true).canSend, true)
    assert.equal(await hub.sendFromPhone(key, 'Reviewed retry', undefined, current.tag), 'sent')
    await until(async () => (await report()).log.some(row => row.kind === 'agent'), 'Codex to answer on the original thread')
  }
})

test('live Codex uses the same phase mapping as saved turns', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    const events = watch(task)
    await until(() => events.some(event => event.type === 'turn-ended'), 'the setup turn')
    events.length = 0
    await task.send('show updates')
    await until(() => events.some(event => event.type === 'turn-ended'), 'the final answer')
    assert.deepEqual(events.filter(event => event.type === 'progress' || event.type === 'message'), [
      { type: 'progress', text: 'First update' },
      { type: 'progress', text: 'Last update' },
      { type: 'message', text: 'Final response' }
    ])
  } finally { await backend.close() }
})

test('Codex starts a task with its own approval policy, names it, and answers a plain turn', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    assert.deepEqual(await backend.detect().then((d) => d.installed), true)
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok', title: 'Port the settings screen', asks: true })
    const events = watch(task)
    assert.equal(task.runner, 'codex')
    assert.ok(task.id)
    assert.equal(task.title, 'Port the settings screen')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ok'])
    assert.equal(task.state, 'idle')
  } finally {
    await backend.close()
  }
})

test('a turn that ends before the answer to starting it is read leaves the task done, not working', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'quick', asks: true })
    const events = watch(task)
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    await new Promise((r) => setTimeout(r, 100))
    assert.equal(task.state, 'idle')
    await task.send('say ok')
    await until(() => events.filter((e) => e.type === 'turn-ended').length === 2, 'the next turn to end')
    assert.equal(task.state, 'idle')
  } finally {
    await backend.close()
  }
})

test('replayed Codex updates leave the newest turn active and preserve distinct messages with the same text', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    const events = watch(task)
    await until(() => events.some(e => e.type === 'turn-ended'), 'the setup turn to end')
    events.length = 0
    task.turnStarted({ id: 'first' })
    task.turnCompleted({ id: 'first', status: 'completed' })
    task.turnStarted({ id: 'second' })
    task.turnCompleted({ id: 'first', status: 'failed', error: { message: 'late failure' } })
    assert.equal(task.state, 'working')
    task.turnStarted({ id: 'first' })
    task.turnCompleted({ id: 'unrelated', status: 'failed', error: { message: 'unrelated failure' } })
    assert.equal(task.state, 'working')
    for (const id of ['a', 'a', 'b']) task.itemCompleted({ id, type: 'agentMessage', text: 'Done' }, 'second')
    task.turnCompleted({ id: 'second', status: 'completed' })
    task.turnStarted({ id: 'first' })
    task.turnCompleted({ id: 'second', status: 'completed' })
    assert.equal(task.state, 'idle')
    assert.equal(events.filter(e => e.type === 'error').length, 0)
    assert.equal(events.filter(e => e.type === 'turn-ended').length, 2)
    assert.deepEqual(events.filter(e => e.type === 'message').map(e => e.text), ['Done', 'Done'])
    task.turnStarted({ id: 'third' })
    task.itemCompleted({ id: 'a', type: 'agentMessage', text: 'Done' }, 'third')
    assert.equal(events.filter(e => e.type === 'message').length, 3)
  } finally {
    await backend.close()
  }
})

test('a delayed Codex thread read cannot restore the commands or turn of an older session snapshot', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    const events = watch(task)
    await until(() => events.some(e => e.type === 'turn-ended'), 'the setup turn to end')
    const peer = task.server.peer
    const request = peer.request
    const read = Promise.withResolvers()
    const start = Promise.withResolvers()
    const controls = []
    peer.request = (method, args) => {
      if (method === 'thread/read') return read.promise
      if (method === 'turn/start' && args.input[0].text === 'Start again') return start.promise
      controls.push([method, args.expectedTurnId])
      return Promise.resolve({})
    }
    try {
      const learning = task.learn()
      task.turnStarted({ id: 'live' })
      read.resolve({ thread: { turns: [{ id: 'older', status: 'inProgress', items: [
        { id: 'old', type: 'commandExecution', command: 'checking', status: 'inProgress' }
      ] }] } })
      await learning
      await task.send('One more thing')
      assert.deepEqual(controls, [['turn/steer', 'live']])
      assert.equal(events.filter(e => e.type === 'command').length, 0)
      task.turnCompleted({ id: 'live', status: 'completed' })
      const sending = task.send('Start again')
      task.turnStarted({ id: 'newer' })
      start.resolve({ turn: { id: 'late' } })
      await sending
      await task.send('Continue')
      assert.deepEqual(controls[1], ['turn/steer', 'newer'])
    } finally {
      peer.request = request
    }
  } finally {
    await backend.close()
  }
})

test('a command waits as a request, shows its script, and runs once allowed', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run note', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    assert.equal(request.kind, 'command')
    assert.equal(request.command, 'Set-Content -Path note.txt -Value x', 'read as the script, not the PowerShell wrapping')
    assert.match(request.raw, /powershell\.exe" -Command '/)
    assert.equal(request.offersAlways, true)
    assert.equal(task.state, 'waiting')
    task.answer(request.id, 'allow-once')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => e.status), ['started', 'finished'])
    assert.deepEqual(events.find((e) => e.type === 'request-ended'), { type: 'request-ended', id: request.id, outcome: 'allowed' })
    assert.equal(task.pending.length, 0)
    assert.equal(task.state, 'idle')
  } finally {
    await backend.close()
  }
})

test('always, for Codex, keeps the rule it proposed: the button says what commands it covers', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run note', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    assert.equal(request.always, 'Always allow commands that start with Set-Content')
    task.answer(request.id, 'allow-always')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['kept the rule Set-Content'], 'Codex got the rule it proposed, as it proposed it')
    assert.deepEqual(events.find((e) => e.type === 'request-ended'), { type: 'request-ended', id: request.id, outcome: 'always' })
  } finally {
    await backend.close()
  }
})

test('a refused command is declined and the agent goes on', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run other', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    task.answer(request.id, 'refuse')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => e.status), ['started', 'declined'])
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['it was refused'])
  } finally {
    await backend.close()
  }
})

test('an answer is taken once, and a question is not answered with Allow', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'ask', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the question to wait')
    assert.equal(request.kind, 'question')
    assert.deepEqual(request.questions, [{ id: 'which', text: 'Which pricing table?', options: ['Two plans'], free: true, secret: false }])
    task.answer(request.id, 'allow-once')
    assert.equal(task.pending.length, 1, 'Allow does not answer a question')
    task.reply(request.id, 'the one with three plans')
    task.reply(request.id, 'again')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['you said the one with three plans'])
    assert.equal(events.filter((e) => e.type === 'request-ended').length, 1, 'the second answer does nothing')
  } finally {
    await backend.close()
  }
})

test('YOLO handles ordinary commands and leaves sign-in to a single explicit decision on Chat or Terminal', {timeout:30000}, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = codex({FAKE_CALLS:calls})
  const hub = new T.RunnerHub({backends:[backend], changed(){}})
  let other
  try {
    const {key} = await hub.start({runner:'codex',folder:scratch(),prompt:'run focused',asks:true})
    const read = async () => (await hub.detail(key)).task
    const initial = await until(async () => { const t = await read(); if(t.pending.length) return t }, 'initial command')
    hub.setYolo(key,true,initial.yolo.version)
    await until(async () => (await read()).state === 'idle','eligible command handled')
    assert.equal(answersIn(calls).length,1)
    await hub.send(key,'connect notion')
    const waiting = await until(async () => { const t = await read(); if(t.pending.length) return t }, 'app sign-in')
    assert.equal(waiting.yolo.enabled,true)
    const request = T.answerableQuestion(waiting)
    assert.match(request.appSignIn,/^https:\/\/chatgpt\.com\/apps\/notion\//)
    assert.equal(request.question,'Sign in to Notion on ChatGPT to use it in Codex.')
    assert.deepEqual(request.choices,['I’ve signed in','Skip'])
    const shared = T.shareTask(waiting,true)
    assert.deepEqual(shared.pending[0],request)
    const oversized = {...shared, pending:[{kind:'command',id:'big',command:'x'.repeat(180*1024)},request]}
    const packed = T.prepareTaskReport({tasks:[oversized]})
    assert.deepEqual(packed.report.tasks[0].pending,[request],'a large task list keeps the sign-in choices')
    assert.ok(Buffer.byteLength(packed.snapshot)<160*1024)
    assert.deepEqual(T.sharePhoneSummaries([waiting],true)[0].pending[0],request)
    assert.doesNotMatch(JSON.stringify(T.shareTask(waiting,false)),/asdk_app_|example\.invalid|do-not-forward/)
    assert.doesNotMatch(JSON.stringify(waiting),/example\.invalid|do-not-forward/)
    assert.throws(() => hub.reply(key,waiting.pending[0].id,'an unrelated draft'),/sign-in choices/)
    assert.equal(answersIn(calls).length,1,'opening the request or having YOLO on cannot answer')
    hub.replyChoice(key,request.id,0)
    assert.throws(() => hub.replyChoice(key,request.id,0),/no longer/)
    await until(async () => (await read()).state === 'idle','confirmed')
    assert.deepEqual(answersIn(calls).at(-1).result,{action:'accept',content:null,_meta:null})
    await hub.send(key,'connect google-calendar')
    const skip = await until(async () => T.answerableQuestion(await read()),'a second connector')
    assert.match(skip.question,/Google Calendar/)
    assert.notEqual(skip.id,request.id)
    hub.replyChoice(key,skip.id,1)
    await until(async () => (await read()).state === 'idle','declined')
    assert.equal(answersIn(calls).at(-1).result.action,'decline')
    other = await otherClient(backend.daemonFile)
    await other.call('thread/resume', {threadId:waiting.id})
    for (const name of ['slack','form','other','unsafe']) {
      const previous = other.got.requests.length
      const count = answersIn(calls).length
      await hub.send(key,'connect ' + name)
      const shown = await until(() => other.got.requests[previous],'request on original screen')
      const task = await until(async () => { const t = await read(); if(t.state === 'waiting') return t },'actionable prompt without server flag')
      if (name === 'slack') assert.match(T.answerableQuestion(task).question,/Slack/)
      else {
        assert.deepEqual(task.pending,[])
        assert.equal(task.waitingFor,'your input')
        assert.doesNotMatch(JSON.stringify(task),/example\.invalid|do-not-forward|asdk_app_/)
      }
      other.answer(shown,{action:'cancel',content:null,_meta:null})
      await until(async () => (await read()).state === 'idle','original screen cleared the wait')
      assert.equal((await read()).waitingFor,undefined)
      assert.equal(answersIn(calls).length,count+1,'only Terminal submitted a decision')
    }
  } finally {
    other?.close()
    await hub.dispose()
  }
})

test('isolated Codex separates tool review, browser sign-in, and unsupported requests under YOLO', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = codex({ FAKE_CALLS: calls }, { backend: { isolated: true } })
  const hub = new T.RunnerHub({ backends: [backend], changed() {} })
  try {
    const { key } = await hub.start({runner:'codex', folder:scratch(), prompt:'say ok', asks:true})
    const read = async () => (await hub.detail(key)).task
    const idle = () => until(async () => { const t = await read(); if (t.state === 'idle') return t }, 'finished')
    const waiting = () => until(async () => { const t = await read(); if (t.state === 'waiting') return t }, 'waiting')
    hub.setYolo(key, true, (await idle()).yolo.version)
    await hub.send(key, 'review integration')
    const approval = await waiting()
    assert.ok(approval.yolo.enabled)
    assert.ok(!approval.screen)
    const [request] = approval.pending
    assert.equal(request?.connector,'mcp__example__search')
    assert.equal(request.command,'mcp__example__search\n{"query":"project"}')
    assert.equal(answersIn(calls).length,0)
    const [review] = T.sharePhoneSummaries([approval],true,true,{device:'phone',revision:1})[0].pending
    assert.ok(review.approval)
    assert.equal(review.command, request.command)
    assert.throws(() => hub.answer(key,request.id,'allow-always'), /once/)
    hub.answer(key,request.id,'allow-once')
    const login = await until(async () => T.answerableQuestion(await read()), 'second prompt for sign-in')
    assert.match(login.appSignIn,/^https:\/\/chatgpt\.com\/apps\/slack\//)
    assert.deepEqual(answersIn(calls).map(r => r.result),[{action:'accept',content:{},_meta:null}])
    hub.replyChoice(key, login.id, 1)
    await idle()
    assert.equal(answersIn(calls).at(-1).result.action,'decline')

    for (const prompt of ['connect form','connect unsafe','connect other','review fields','new permissions']) {
      const count = answersIn(calls).length
      await hub.send(key, prompt)
      const task = await waiting()
      const q = T.answerableQuestion(task)
      assert.deepEqual(q?.choices, ['Decline request'], prompt)
      assert.equal(q.appSignIn, undefined)
      assert.throws(() => hub.reply(key,task.pending[0].id,'another draft'), /decline button/)
      assert.doesNotMatch(JSON.stringify(task.pending), /https:|example\.invalid|do-not-forward|Open Terminal/)
      assert.equal(answersIn(calls).length, count)
      hub.replyChoice(key, q.id, 0)
      assert.equal((await idle()).yolo.enabled,true)
      assert.deepEqual(answersIn(calls).at(-1).result, prompt === 'new permissions'
        ? {permissions:{},scope:'turn'} : {action:'decline',content:null,_meta:null})
    }
  } finally {
    await hub.dispose()
  }
})

test('joining a Codex thread discards prompts resolved by Terminal or a completed turn before adoption', {timeout:30000}, async () => {
  for (const resolved of ['terminal','turn']) {
    const calls = path.join(scratch(),'calls.jsonl')
    const backend = codex({FAKE_CALLS:calls,FAKE_EARLY_RESOLVED:resolved})
    try {
      const task = await backend.start({folder:scratch(),prompt:'say ok',asks:true})
      await until(() => task.state === 'idle' || task.state === 'waiting','connection settled')
      assert.deepEqual(task.pending, [], resolved)
      assert.equal(task.state,'idle')
      assert.equal(answersIn(calls).length,0)
      task.turnCompleted({id:'late',status:'interrupted'})
      task.turnStarted({id:'new'})
      const answer = task.asked('mcpServer/elicitation/request',{
        threadId:task.id,turnId:'late',serverName:'codex_apps',mode:'url',elicitationId:'codex_apps_auth_tool',
        url:'https://chatgpt.com/apps/slack/asdk_app_test'
      },'stale')
      assert.deepEqual(task.pending,[])
      assert.equal(typeof await answer,'symbol')
    } finally {
      await backend.close()
    }
  }
})

test('connector sign-in cannot promote terminal text or an arbitrary URL to a trusted action', () => {
  const url = 'https://chatgpt.com/apps/slack/asdk_app_' + 'a'.repeat(32)
  assert.equal(T.connectorSignIn(url).app,'Slack')
  for (const bad of [null,{},url + '?code=a',url + '\n',url + '#help',url + '/..',
    url.replace('chatgpt.com','chatgpt.com@evil.example'),url.replace('https','http'),
    url.replace('slack','notion%2F..'),url.replace('/apps/','/login/'), url + '/more',
    'https://chatgpt.com.evil.example/apps/slack/a','file:///tmp/local']) assert.equal(T.connectorSignIn(bad),undefined)
})

test('a phone choice resolves the live Codex input with isBlocking false once and the same thread continues', { timeout: 30_000 }, async () => {
  const hub = new T.RunnerHub({ backends: [codex()], changed() {} })
  try {
    const { key } = await hub.start({ runner: 'codex', folder: scratch(), prompt: 'ask pilot color', asks: true })
    const snapshot = await until(async () => (await hub.list()).find(task => task.key === key && task.pending.length), 'the Codex question')
    const request = T.answerableQuestion(snapshot)
    assert.equal(request.question, 'Which pilot color should I report?')
    assert.deepEqual(request.choices, ['Blue', 'Green'])
    assert.notEqual(request.id, snapshot.pending[0].id)
    for (const index of [-1, 2, 0.5, 'Green']) assert.throws(() => hub.replyChoice(key, request.id, index), /Select one/)
    assert.throws(() => hub.replyChoice(key, snapshot.pending[0].id, 0), /no longer available/)
    hub.replyChoice(key, request.id, 1)
    assert.throws(() => hub.replyChoice(key, request.id, 1), /no longer available/)
    await until(async () => (await hub.detail(key)).log.some(item => item.kind === 'agent' && item.text === 'you said Green'), 'Codex to continue with the selected text')
  } finally {
    await hub.dispose()
  }
})

test('an edit waits with the files it changes', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'edit page', asks: true })
    const request = await until(() => task.pending[0], 'the edit to wait')
    assert.equal(request.kind, 'edit')
    assert.equal(request.files.length, 1)
    assert.match(request.files[0], /page\.txt$/)
    assert.equal(request.offersAlways, false)
    task.answer(request.id, 'refuse')
    await until(() => task.pending.length === 0, 'the edit to be answered')
  } finally {
    await backend.close()
  }
})

test('Stop ends the turn and refuses what waits, and the command already running needs a second press', { timeout: 60_000 }, async () => {
  const dir = scratch()
  const pidFile = path.join(dir, 'pid')
  const backend = codex({ FAKE_PID_FILE: pidFile })
  try {
    const task = await backend.start({ folder: dir, prompt: 'sleep', asks: true })
    const events = watch(task)
    const childPid = Number(await until(() => existsSync(pidFile) && readFileSync(pidFile, 'utf8'), 'the long command to start'))
    await until(() => task.state === 'working', 'the task to work')
    assert.ok(alive(childPid))
    await task.stop()
    assert.equal(task.state, 'stopped')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.find((e) => e.type === 'turn-ended'), { type: 'turn-ended', outcome: 'interrupted', error: null })
    assert.ok(alive(childPid), 'the first press leaves the running command alone, as Codex does')
    assert.equal(await task.endCommands(), 1, 'the second press finds the command by what it was started with')
    await until(() => !alive(childPid), 'the command to end')
    assert.equal(task.state, 'stopped', 'a stopped task stays stopped when its status settles')
    assert.equal(await task.endCommands(), 0)
  } finally {
    await backend.close()
  }
})

test('a turn that begins after Stop is a new one: the task works again and ends as any other', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    await until(() => task.state === 'idle', 'the first turn to end')
    task.turnStarted({ id: 'turn-a' })
    await task.stop()
    assert.equal(task.state, 'stopped')
    // The turn Stop interrupted can be told as started after Stop was pressed: that is not a new turn.
    task.turnStarted({ id: 'turn-a' })
    assert.equal(task.state, 'stopped')
    // What the server says when the person types on the screen again.
    task.turnStarted({ id: 'turn-b' })
    assert.equal(task.state, 'working')
    task.turnCompleted({ id: 'turn-b', status: 'completed' })
    assert.equal(task.state, 'idle', 'not stopped for good')
  } finally {
    await backend.close()
  }
})

test('Stop with a request open refuses it, so the agent cannot be answered afterwards', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run late', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    await task.stop()
    assert.equal(task.pending.length, 0)
    assert.deepEqual(events.find((e) => e.type === 'request-ended'), { type: 'request-ended', id: request.id, outcome: 'cancelled' })
    task.answer(request.id, 'allow-once')
    assert.ok(!events.some((e) => e.type === 'command' && e.status === 'finished'), 'a late Allow runs nothing')
  } finally {
    await backend.close()
  }
})

test('a task that was started earlier is listed and picked up again, and a reply continues it', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const listed = await backend.list()
    const old = listed.find((t) => t.id === 'old1')
    assert.deepEqual({ ...old, updatedAt: undefined }, { id: 'old1', runner: 'codex', title: 'Fix the login redirect', folder: 'C:\\work\\site', state: 'idle', updatedAt: undefined })
    assert.equal(old.updatedAt, 1793852778 * 1000)
    const task = await backend.resume('old1', { asks: true })
    assert.equal(task.id, 'old1')
    assert.equal(task.title, 'Fix the login redirect')
    const events = watch(task)
    await task.send('say ok')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.equal((await backend.list()).find((t) => t.id === 'old1').state, 'idle')
    await task.close()
    assert.ok(events.some((e) => e.type === 'ended' && e.reason === 'closed'))
  } finally {
    await backend.close()
  }
})

test('when the shared server goes away, its tasks are let go of, and what they waited for is cancelled without an answer', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = codex({ FAKE_CALLS: calls })
  const task = await backend.start({ folder: os.tmpdir(), prompt: 'run gone', asks: true })
  const events = watch(task)
  await until(() => task.pending[0], 'the command to wait')
  execFileSync(process.execPath, [fake, 'app-server', 'daemon', 'stop'], { env: { ...process.env, FAKE_DAEMON_FILE: backend.daemonFile } })
  await until(() => events.some((e) => e.type === 'ended'), 'the task to be let go of', 10_000)
  assert.equal(task.pending.length, 0)
  assert.deepEqual(events.find((e) => e.type === 'ended'), { type: 'ended', reason: 'closed' }, 'the server going away says nothing of the thread: it is not a failure of the task')
  assert.equal(task.state, 'idle')
  assert.deepEqual(answersIn(calls), [], 'nothing was answered for a question the server can no longer hold')
  await backend.close()
})

// ---- Codex: the shared server, the screen, and a second client ----

test('listing never starts the shared server; starting a task does, and a failure to start says why', { timeout: 30_000 }, async () => {
  const listing = codex()
  try {
    const rows = await listing.list()
    assert.ok(rows.some((row) => row.id === 'old1'), 'the threads are listed from a server of Codex’s own while none is shared')
    assert.ok(rows.every((row) => !row.job), 'none of them runs in the background')
    assert.equal(existsSync(listing.daemonFile), false, 'asking for the list started nothing')
  } finally {
    await listing.close()
  }
  const failing = codex({ FAKE_DAEMON_FAILS: 'there is no room on the disk' })
  await assert.rejects(failing.start({ folder: os.tmpdir(), prompt: 'say ok' }), /Codex.s shared server did not start: there is no room on the disk/)
  await failing.close()
  const starting = codex()
  try {
    const task = await starting.start({ folder: os.tmpdir(), prompt: 'say ok', title: 'Start it' })
    assert.equal(existsSync(starting.daemonFile), true, 'starting a task started the shared server')
    const row = (await starting.list()).find((item) => item.id === task.id)
    assert.equal(row?.job, task.id, 'a thread that runs on the shared server is a task in the background')
    assert.equal(row?.title, 'Start it')
  } finally {
    await starting.close()
  }
})

test('a task opens as Codex’s own screen, which can be closed and opened again without ending the task', { timeout: 30_000 }, async () => {
  const dir = scratch()
  const backend = codex()
  try {
    const task = await backend.start({ folder: dir, prompt: 'say ok' })
    const screen = task.screen
    assert.ok(screen, 'a task on the shared server has a screen')
    assert.equal(screen.job, task.id)
    assert.equal(screen.line, `codex resume ${task.id}`, 'the line that opens it in the person’s own terminal')
    assert.equal(screen.open, true, 'starting a task opens its screen')
    await until(() => screenText(backend, task).includes(`FAKE CODEX SCREEN ${task.id}`), 'the screen to print')
    task.terminal.write('hello\r')
    await until(() => screenText(backend, task).includes('typed: hello'), 'what is typed to reach the program')
    const first = screen.screenId
    await screen.hide()
    assert.equal(screen.open, false)
    assert.equal(task.terminal, undefined)
    await until(() => task.state === 'idle', 'the task to be idle')
    assert.ok((await backend.list()).some((row) => row.id === task.id), 'the thread goes on after its screen is closed')
    await screen.show()
    assert.equal(screen.open, true)
    assert.notEqual(screen.screenId, first, 'each screen is a new one')
    task.terminal.write('/exit\r')
    await until(() => screen.open === false, 'the screen to end when its program does')
    assert.equal(screen.closed, undefined, 'one the person left says nothing')
  } finally {
    await backend.close()
  }
})

test('a Codex phone client has its own grid and draft on the same thread, and closes with the task', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    const desktop = task.terminal
    const id = task.screen.screenId
    desktop.resize(141, 37)
    const room = { cols: 52, rows: 28 }
    await assert.rejects(task.screen.phoneScreen(() => { throw new Error('revoked') }, room), /revoked/)
    const phone = await task.screen.phoneScreen(() => {}, room)
    await until(() => phone.read().text.includes('FAKE CODEX SCREEN ' + task.id), 'the same thread on the phone')
    assert.deepEqual(phone.size(), room)
    assert.deepEqual(desktop.size(), { cols: 141, rows: 37 })
    assert.equal(task.screen.screenId, id)
    assert.equal(task.terminal, desktop)
    desktop.resize(72, 36)
    assert.deepEqual(phone.size(), room)
    phone.write('from phone\r')
    await until(() => phone.read().text.includes('typed: from phone'), 'the phone input')
    assert.ok(!desktop.read().text.includes('from phone'))
    await phone.close()
    assert.equal(task.terminal, desktop)
    assert.ok(desktop.program)
    const second = await task.screen.phoneScreen(() => {}, room)
    await task.screen.hide()
    await until(() => !second.program && !desktop.program, 'both clients to close')
    assert.equal(task.terminal, undefined)
  } finally { await backend.close() }
})

test('a draining Codex server explains the temporary block and the same conversation can reconnect', { timeout: 30_000 }, async () => {
  const backend = codex({ FAKE_DRAINING: '1' })
  try {
    await assert.rejects(backend.resume('old1'), /Codex is finishing running work.*conversation is saved/)
    const task = await backend.resume('old1')
    assert.equal(task.id, 'old1')
  } finally { await backend.close() }
})

test('a screen that could not open says why, and the task goes on', { timeout: 30_000 }, async () => {
  const backend = codex({ FAKE_SCREEN_FAILS: 'failed to connect to the shared server' })
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok' })
    await until(() => task.screen.closed, 'the reason the screen closed')
    assert.match(task.screen.closed, /failed to connect to the shared server/)
    assert.equal(task.screen.open, false)
    assert.ok(task.id, 'the task itself goes on')
  } finally {
    await backend.close()
  }
})

test('a command that waits is answered here or by another client, whichever comes first, and Togle sends nothing for the one that lost', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = codex({ FAKE_CALLS: calls })
  const other = []
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run elsewhere' })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    // Another window on the same thread: it is asked what is still open, and answers it.
    const client = await otherClient(backend.daemonFile)
    other.push(client)
    await client.call('thread/resume', { threadId: task.id })
    const asked = await until(() => client.got.requests[0], 'the other client to be asked')
    assert.equal(asked.method, 'item/commandExecution/requestApproval')
    client.answer(asked, { decision: 'accept' })
    await until(() => task.pending.length === 0, 'the card to go')
    assert.deepEqual(events.find((e) => e.type === 'request-ended'), { type: 'request-ended', id: request.id, outcome: 'cancelled' })
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => e.status), ['started', 'finished'], 'the other client’s Allow ran it')
    assert.equal(answersIn(calls).length, 1, 'only the other client answered: nothing was sent for the card that was dropped')
    // And the other way: Togle answers first, and the other client is told it was answered.
    await task.send('run second')
    const second = await until(() => task.pending[0], 'the second command to wait')
    const heard = await until(() => client.got.requests[1], 'the other client to be asked too')
    task.answer(second.id, 'refuse')
    await until(() => client.got.notes.some((note) => note.method === 'serverRequest/resolved' && note.params.requestId === heard.id), 'the other client to be told')
    assert.equal(answersIn(calls).length, 2)
  } finally {
    for (const client of other) client.close()
    await backend.close()
  }
})

test('closing a task leaves what it waited for open on the server, and the next client to join the thread is asked again', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = codex({ FAKE_CALLS: calls })
  let client
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'run keep' })
    await until(() => task.pending[0], 'the command to wait')
    await task.close()
    assert.deepEqual(answersIn(calls), [], 'a task let go of answers nothing: "cancel" would end work that goes on without Togle')
    client = await otherClient(backend.daemonFile)
    await client.call('thread/resume', { threadId: task.id })
    const asked = await until(() => client.got.requests[0], 'the question to be asked again')
    assert.equal(asked.method, 'item/commandExecution/requestApproval')
    client.answer(asked, { decision: 'accept' })
    await until(() => answersIn(calls).length === 1, 'the answer to arrive')
  } finally {
    client?.close()
    await backend.close()
  }
})

test('a task that works while Togle is closed is taken up by the next Togle, which can stop it', { timeout: 60_000 }, async () => {
  const dir = scratch()
  const pidFile = path.join(dir, 'pid')
  const keep = path.join(scratch(), 'codex')
  const first = codex({ FAKE_PID_FILE: pidFile }, { backend: { keep } })
  const second = codex({ FAKE_PID_FILE: pidFile }, { daemonFile: first.daemonFile, backend: { keep } })
  try {
    const task = await first.start({ folder: dir, prompt: 'sleep', title: 'Long one' })
    const childPid = Number(await until(() => existsSync(pidFile) && readFileSync(pidFile, 'utf8'), 'the long command to start'))
    await until(() => task.state === 'working', 'the task to work')
    await first.close()
    assert.ok(alive(childPid), 'the command goes on when Togle is closed')
    const adopted = []
    await second.restore((found) => adopted.push(found))
    assert.equal(adopted.length, 1, 'the thread that works is Togle’s again')
    assert.equal(adopted[0].id, task.id)
    assert.equal(adopted[0].title, 'Long one')
    assert.equal(adopted[0].state, 'working')
    const events = watch(adopted[0])
    await adopted[0].stop()
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.equal(await adopted[0].endCommands(), 1, 'the command is found below the shared server')
    await until(() => !alive(childPid), 'the command to end')
  } finally {
    await second.close()
    await first.close()
  }
})

test('a thread the server calls not loaded in the middle of a turn is not read as stopped', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'unload' })
    const events = watch(task)
    await new Promise((resolve) => setTimeout(resolve, 300))
    assert.equal(task.state, 'working', 'the turn is still running')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['still here'])
    assert.equal(task.state, 'idle')
  } finally {
    await backend.close()
  }
})

// ---- ACP agents ----
// Togle ran Hermes through ACP before it opened Hermes's own screen; any agent a person adds that speaks ACP still runs this way
// (a conversation Togle shows). The stand-in below speaks as Hermes does, and these tests keep what the ACP code does checked.

const fakeHermes = path.join(import.meta.dirname, 'fake-hermes.mjs')
const hermes = (env = {}, options = {}) =>
  new T.AcpBackend({
    runner: 'hermes',
    name: 'Hermes',
    command: async () => [process.execPath, fakeHermes, 'acp'],
    versionOf: async () => 'Hermes Agent v0.0.0-fake',
    env: { ...process.env, ...env },
    ...options
  })
const callsOf = (file) => (existsSync(file) ? readFileSync(file, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : [])

test('an ACP agent that can list its sessions has them listed: those it kept before the task here, read page by page, and not one a task of Togle’s runs', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const kept = [
    { sessionId: 'old-1', cwd: path.join(os.tmpdir(), 'site'), title: 'Fix the login redirect', updatedAt: '2026-11-18T10:00:00Z' },
    { sessionId: 'old-2', cwd: path.join(os.tmpdir(), 'api'), title: null, updatedAt: '2026-11-17T09:00:00Z' },
    { sessionId: 'old-3', cwd: '', title: '  Three\nlines  ', updatedAt: 'not a date' }
  ]
  const backend = hermes({ FAKE_CALLS: calls, FAKE_ACP_SESSIONS: JSON.stringify(kept), FAKE_ACP_PAGE: '2' })
  try {
    const rows = await backend.list()
    assert.deepEqual(rows.map((row) => [row.id, row.title, row.folder ? path.basename(row.folder) : '', row.state, row.runner]), [
      ['old-1', 'Fix the login redirect', 'site', 'idle', 'hermes'],
      ['old-2', 'api', 'api', 'idle', 'hermes'],
      ['old-3', 'Three lines', '', 'idle', 'hermes']
    ], 'a session with no title is named by its folder')
    assert.equal(rows[0].updatedAt, Date.parse('2026-11-18T10:00:00Z'))
    assert.equal(rows[2].updatedAt, 0, 'a time that is not one is none')
    assert.deepEqual(callsOf(calls).filter((call) => call.method === 'session/list').map((call) => call.cursor ?? null), [null, '2'], 'both pages were read')
    // A session a task of Togle’s runs is that task, and not a second row.
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok' })
    const again = await backend.list()
    assert.equal(again.some((row) => row.id === task.id), false)
    assert.deepEqual(again.map((row) => row.id), ['old-1', 'old-2', 'old-3'])
    // Opened from the list, a session goes through the agent’s own way of picking one up, in the folder it was in.
    const opened = await backend.resume('old-1', { asks: true, folder: rows[0].folder })
    assert.equal(opened.id, 'old-1')
    assert.deepEqual(callsOf(calls).filter((call) => call.method === 'session/resume').map((call) => [call.sessionId, call.cwd]), [['old-1', rows[0].folder]])
  } finally {
    await backend.close()
  }
})

test('an ACP agent that wants the person signed in first says so, offers the ways it signs them in, and starts the task once they are', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = hermes({ FAKE_AUTH: '1', FAKE_CALLS: calls })
  const authenticated = () => callsOf(calls).filter((call) => call.method === 'authenticate').map((call) => call.methodId)
  try {
    assert.deepEqual(backend.signInChoices(), [], 'nothing is offered until the agent refuses a task')
    await assert.rejects(backend.start({ folder: os.tmpdir(), prompt: 'say ok' }), /^Error: Hermes needs you to sign in first\.$/, 'a plain sentence, not the agent’s RpcError')
    assert.deepEqual(backend.signInChoices(), [{ id: 'browser', name: 'Sign in with the browser' }, { id: 'plan', name: 'Sign in with a plan' }], 'the two it signs in itself; the one that has the client run a terminal is left out')
    // Picking up a session of its own says the same.
    await assert.rejects(backend.resume('old-1', { folder: os.tmpdir() }), /Hermes needs you to sign in first/)
    // A way it did not offer, and the one left to a terminal, are refused before the agent is asked anything.
    await assert.rejects(backend.signIn('nope'), /no such way to sign in/)
    await assert.rejects(backend.signIn('terminal'), /no such way to sign in/)
    assert.deepEqual(authenticated(), [])
    await backend.signIn('plan')
    assert.deepEqual(authenticated(), ['plan'], 'the agent was asked to sign in the way that was picked')
    assert.deepEqual(backend.signInChoices(), [], 'signed in: nothing more to offer')
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok' })
    assert.ok(task.id, 'and the task starts')
  } finally {
    await backend.close()
  }
})

test('a sign-in the person does not finish is an error and the ways stay; an agent that asks for none offers none', { timeout: 30_000 }, async () => {
  const cancelled = hermes({ FAKE_AUTH: '1', FAKE_AUTH_FAILS: '1' })
  try {
    await assert.rejects(cancelled.start({ folder: os.tmpdir(), prompt: 'say ok' }), /needs you to sign in first/)
    await assert.rejects(cancelled.signIn('browser'), /Sign-in was cancelled/)
    assert.equal(cancelled.signInChoices().length, 2, 'they can try again')
    await assert.rejects(cancelled.start({ folder: os.tmpdir(), prompt: 'say ok' }), /needs you to sign in first/, 'and the task still waits for it')
  } finally {
    await cancelled.close()
  }
  const plain = hermes()
  try {
    const task = await plain.start({ folder: os.tmpdir(), prompt: 'say ok' })
    assert.ok(task.id)
    assert.deepEqual(plain.signInChoices(), [])
    await assert.rejects(plain.signIn('browser'), /no such way to sign in/)
  } finally {
    await plain.close()
  }
})

test('an ACP agent that offers no list, or cannot give it, lists none, and is not asked again at once', { timeout: 30_000 }, async () => {
  const dir = scratch()
  const kept = JSON.stringify([{ sessionId: 'old-1', cwd: dir, title: 'Kept', updatedAt: '2026-11-18T10:00:00Z' }])
  const quiet = path.join(dir, 'quiet.jsonl')
  const none = hermes({ FAKE_NO_LIST: '1', FAKE_ACP_SESSIONS: kept, FAKE_CALLS: quiet })
  try {
    assert.deepEqual(await none.list(), [], 'it does not say it can list: the hub’s record of the tasks Togle started stands for its list')
    assert.equal(callsOf(quiet).filter((call) => call.method === 'session/list').length, 0, 'and it was not asked')
  } finally {
    await none.close()
  }
  const failed = path.join(dir, 'failed.jsonl')
  const failing = hermes({ FAKE_LIST_FAILS: '1', FAKE_ACP_SESSIONS: kept, FAKE_CALLS: failed })
  try {
    assert.deepEqual(await failing.list(), [])
    assert.deepEqual(await failing.list(), [])
    assert.equal(callsOf(failed).filter((call) => call.method === 'session/list').length, 1, 'asked once: the next look leaves it alone for a while')
  } finally {
    await failing.close()
  }
})

test('Hermes starts a task, keeps the name given, asks in its asking mode, and ends the turn by what it said', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = hermes({ FAKE_CALLS: calls }, { model: 'openai-codex:gpt-6.1-sol' })
  try {
    assert.deepEqual(await backend.detect(), { installed: true, command: process.execPath, version: 'Hermes Agent v0.0.0-fake' })
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok', title: 'Port the settings screen', asks: true })
    const events = watch(task)
    assert.equal(task.runner, 'hermes')
    assert.equal(task.id, 's1')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ok'], 'the pieces of what it said are one message')
    assert.equal(task.title, 'Port the settings screen', 'the name Hermes gives a session does not replace the one chosen')
    assert.equal(task.state, 'idle')
    const made = callsOf(calls)
    assert.deepEqual(made.map((c) => c.method), ['session/new', 'session/set_model', 'session/set_mode'])
    assert.deepEqual([made[1].modelId, made[2].modeId], ['openai-codex:gpt-6.1-sol', 'default'])
    await task.send('say ok')
    await until(() => events.filter((e) => e.type === 'turn-ended').length === 2, 'the next turn to end')
    // What it offers for the reply box: the commands it told as news of the session, and the models that came with it.
    await until(() => task.offers().commands.length, 'the commands it told')
    assert.deepEqual(task.offers(), {
      commands: [
        { name: 'model', description: 'Show current model and provider, or switch models', hint: 'model name to switch to' },
        { name: 'version', description: 'Show Hermes version' }
      ],
      models: [
        { id: 'openai-codex:gpt-6.1-sol', name: 'gpt-6.1-sol', description: '' },
        { id: 'openrouter:kimi-k3', name: 'kimi-k3', description: 'A second one' }
      ]
    })
  } finally {
    await backend.close()
  }
})

test('a model picked from the list Hermes gave is switched to as ACP has it, and Hermes then says which model it is on', { timeout: 30_000 }, async () => {
  const calls = path.join(scratch(), 'calls.jsonl')
  const backend = hermes({ FAKE_CALLS: calls })
  try {
    const task = await backend.start({ folder: os.tmpdir(), prompt: 'say ok', asks: true })
    const events = watch(task)
    const ended = () => events.filter((e) => e.type === 'turn-ended')
    const said = () => events.filter((e) => e.type === 'message').map((e) => e.text)
    const switched = () => callsOf(calls).filter((c) => c.method === 'session/set_model').map((c) => c.modelId)
    await until(() => ended().length === 1, 'the first turn to end')
    await until(() => task.offers().commands.length, 'the commands it told')
    // An id from its list: sent as words, Hermes would take all of it for a model's name and keep its provider.
    await task.send('/model openai-codex:gpt-6.1-sol')
    await until(() => ended().length === 2, 'the switch to end')
    assert.deepEqual(switched(), ['openai-codex:gpt-6.1-sol'], 'the protocol’s own switch')
    assert.equal(said().at(-1), 'Current model: gpt-6.1-sol\nProvider: openai-codex', 'and its own words for where it is now')
    assert.equal(task.state, 'idle')
    // A model the agent refuses: the turn ends with its reason, and the task goes on.
    await task.send('/model openrouter:kimi-k3')
    await until(() => ended().length === 3, 'the refusal')
    assert.deepEqual([ended().at(-1).outcome, ended().at(-1).error], ['failed', 'Hermes did not switch to openrouter:kimi-k3: model resolution failed.'], 'which model, and the reason Hermes gave beside its bare error')
    assert.equal(task.state, 'idle')
    assert.equal(said().length, 2, 'nothing is said of a model it did not switch to')
    // Other words after "/model" are the agent's own to read, as they are.
    await task.send('/model some-other-name')
    await until(() => ended().length === 4, 'its own command to end')
    assert.equal(said().at(-1), 'Model switched to: some-other-name\nProvider: openai-codex')
    assert.equal(switched().length, 2, 'no switch of the protocol for words that are not a listed id')
    await task.send('say ok')
    await until(() => ended().length === 5, 'a reply after them')
    assert.equal(said().at(-1), 'ok')
  } finally {
    await backend.close()
  }
  // An agent that told no "/model" of its own is switched the same way, and asked nothing after: that would be a turn.
  const quiet = hermes({ FAKE_CALLS: calls, FAKE_NO_COMMANDS: '1' })
  try {
    const task = await quiet.start({ folder: os.tmpdir(), prompt: 'say ok', asks: true })
    const events = watch(task)
    const ended = () => events.filter((e) => e.type === 'turn-ended')
    await until(() => ended().length === 1, 'the first turn to end')
    assert.deepEqual(task.offers().commands, [])
    await task.send('/model openai-codex:gpt-6.1-sol')
    await until(() => ended().length === 2, 'the switch to end')
    assert.deepEqual([ended().at(-1).outcome, task.state], ['completed', 'idle'])
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ok'], 'no words were asked of it')
    assert.equal(callsOf(calls).filter((c) => c.method === 'session/set_model').length, 3)
  } finally {
    await quiet.close()
  }
})

test('a Hermes command waits as a request, and only allow once lets it run', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'run note', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    assert.equal(request.kind, 'command')
    assert.equal(request.command, 'echo x > note.txt')
    assert.equal(request.offersAlways, true)
    assert.equal(task.state, 'waiting')
    task.answer(request.id, 'allow-once')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => e.status), ['started', 'finished'])
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ran it'])

    await task.send('run other')
    const second = await until(() => task.pending[0], 'the second command to wait')
    task.answer(second.id, 'refuse')
    await until(() => events.filter((e) => e.type === 'turn-ended').length === 2, 'the second turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => e.status), ['started', 'finished', 'started', 'declined'])
    assert.equal(events.filter((e) => e.type === 'message').at(-1).text, 'it was refused')
  } finally {
    await backend.close()
  }
})

test('an added ACP agent updates status across tools and permissions and sends only its last answer', { timeout: 30_000 }, async () => {
  const backend = T.addedBackend({ id: 'acp-example', name: 'Example', command: `"${process.execPath}" "${fakeHermes}" acp` }, '9.9.9')
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok', asks: true })
    const events = watch(task)
    await until(() => events.some(e => e.type === 'turn-ended'), 'the initial turn')
    events.length = 0
    await task.send('check progress')
    const request = await until(() => task.pending[0], 'the approval request')
    const messages = type => events.filter(e => e.type === type).map(e => e.text)
    assert.deepEqual(messages('progress'), ['Reviewing files', 'Running the checks'])
    assert.deepEqual(messages('message'), [])
    assert.doesNotMatch(JSON.stringify(events), /private thinking/)
    task.answer(request.id, 'allow-once')
    await until(() => events.some(e => e.type === 'turn-ended'), 'the end of the turn')
    assert.deepEqual(messages('message'), ['Everything passed.'])
    assert.equal(task.state, 'idle')
  } finally { await backend.close() }
})

test('an added agent speaks ACP as Hermes does, started by the command given, under its own name', { timeout: 30_000 }, async () => {
  const backend = T.addedBackend({ id: 'acp-fake', name: 'Fake Agent', command: `"${process.execPath}" "${fakeHermes}" acp` }, '9.9.9')
  try {
    assert.equal(backend.runner, 'acp-fake')
    assert.equal((await backend.detect()).installed, true)
    const task = await backend.start({ folder: scratch(), prompt: 'run note', asks: true })
    assert.equal(task.runner, 'acp-fake')
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    assert.equal(request.command, 'echo x > note.txt')
    assert.equal(request.always, 'Always allow (Fake Agent keeps it)', 'its own words, and its own name')
    task.answer(request.id, 'allow-once')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ran it'])
  } finally {
    await backend.close()
  }
  // A program that is not on this computer: not installed, and starting says so by name.
  const missing = T.addedBackend({ id: 'acp-gone', name: 'Gone', command: 'togle-no-such-agent-here --acp' }, '9.9.9')
  assert.equal((await missing.detect()).installed, false)
  await assert.rejects(missing.start({ folder: os.tmpdir(), prompt: 'x' }), /Gone is not installed on this computer/)
})

test('always, for Hermes, picks its own always option, in its own words', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'run note', asks: true })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    assert.equal(request.always, 'Always allow (Hermes keeps it)')
    task.answer(request.id, 'allow-always')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ran it, and will not ask again'])
  } finally {
    await backend.close()
  }
})

test('a Hermes edit shows its file, and an ask with no way to allow once is refused, not widened', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'edit page' })
    const events = watch(task)
    const edit = await until(() => task.pending[0], 'the edit to wait')
    assert.equal(edit.kind, 'edit')
    assert.deepEqual(edit.files, ['C:\\work\\page.txt'])
    task.answer(edit.id, 'allow-once')
    await until(() => events.some((e) => e.type === 'files'), 'the edit to be reported')
    assert.deepEqual(events.find((e) => e.type === 'files'), { type: 'files', paths: ['C:\\work\\page.txt'] })
    await until(() => task.state === 'idle', 'the turn to end')

    await task.send('noonce')
    const ask = await until(() => task.pending[0], 'the ask to wait')
    task.answer(ask.id, 'allow-once')
    await until(() => task.state === 'idle', 'the turn to end')
    assert.ok(events.some((e) => e.type === 'error' && /no way to allow this once/.test(e.message)))
    assert.deepEqual(events.filter((e) => e.type === 'command' && e.status !== 'started').at(-1), { type: 'command', command: 'echo y', status: 'failed', exitCode: null }, 'it did not run')
  } finally {
    await backend.close()
  }
})

test('Hermes that never asks just runs, and the person sees what it did', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'free' })
    const events = watch(task)
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.equal(events.some((e) => e.type === 'request'), false)
    assert.deepEqual(events.filter((e) => e.type === 'command').map((e) => [e.command, e.status]), [['dir', 'started'], ['dir', 'finished']])
  } finally {
    await backend.close()
  }
})

test('Stop cancels Hermes, which ends the running command itself, and a reply goes on in the same task', { timeout: 60_000 }, async () => {
  const dir = scratch()
  const pidFile = path.join(dir, 'pid')
  const backend = hermes({ FAKE_PID_FILE: pidFile })
  try {
    const task = await backend.start({ folder: dir, prompt: 'sleep' })
    const events = watch(task)
    const childPid = Number(await until(() => existsSync(pidFile) && readFileSync(pidFile, 'utf8'), 'the command to start'))
    assert.ok(alive(childPid))
    await task.stop()
    assert.equal(task.state, 'stopped')
    await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
    assert.deepEqual(events.find((e) => e.type === 'turn-ended'), { type: 'turn-ended', outcome: 'interrupted', error: null })
    await until(() => !alive(childPid), 'the command to end')
    assert.equal(task.state, 'stopped')
    assert.equal(await task.endCommands(), 0)
    await task.send('say ok')
    await until(() => task.state === 'idle', 'the reply to be answered')
  } finally {
    await backend.close()
  }
})

test('Stop with a Hermes request open refuses it', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'run late' })
    const events = watch(task)
    const request = await until(() => task.pending[0], 'the command to wait')
    await task.stop()
    assert.equal(task.pending.length, 0)
    assert.deepEqual(events.find((e) => e.type === 'request-ended'), { type: 'request-ended', id: request.id, outcome: 'cancelled' })
  } finally {
    await backend.close()
  }
})

test('a turn Hermes cannot finish says why in its own words', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'fail' })
    const events = watch(task)
    await until(() => task.state === 'idle', 'the turn to end')
    assert.deepEqual(events.find((e) => e.type === 'error'), { type: 'error', message: 'The provider rejected the request.' })
    assert.deepEqual(events.find((e) => e.type === 'turn-ended'), { type: 'turn-ended', outcome: 'failed', error: 'The provider rejected the request.', fault: 'Internal error' }, 'its words are shown; what its program answered is what tells signed out')
    await task.send('say ok')
    await until(() => events.some((e) => e.type === 'message' && e.text === 'ok'), 'the next turn to be answered')
  } finally {
    await backend.close()
  }
})

test('a Hermes session is picked up again, by resuming when Hermes can and by loading when it cannot, without replaying its past', { timeout: 30_000 }, async () => {
  for (const env of [{}, { FAKE_NO_RESUME: '1' }]) {
    const dir = scratch()
    const calls = path.join(dir, 'calls.jsonl')
    const backend = hermes({ FAKE_CALLS: calls, ...env })
    try {
      const task = await backend.resume('old-session', { folder: dir, asks: true })
      const events = watch(task)
      assert.equal(task.id, 'old-session')
      await task.send('say ok')
      await until(() => events.some((e) => e.type === 'turn-ended'), 'the turn to end')
      assert.deepEqual(events.filter((e) => e.type === 'message').map((e) => e.text), ['ok'], 'what Hermes replays of the past is not news')
      assert.equal(events.some((e) => e.type === 'command'), false, 'neither are the commands it ran then')
      assert.equal(callsOf(calls)[0].method, env.FAKE_NO_RESUME ? 'session/load' : 'session/resume')
      assert.equal(callsOf(calls)[0].cwd, dir)
      assert.equal((await backend.resume('old-session', { folder: dir })).id, 'old-session', 'a task already picked up is the same one')
    } finally {
      await backend.close()
    }
  }
})

test('when Hermes ends under a task, the task fails; and one that cannot start fails the start', { timeout: 30_000 }, async () => {
  const backend = hermes()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'run gone' })
    const events = watch(task)
    await until(() => task.pending[0], 'the command to wait')
    process.kill(Number(await until(async () => (await T.listProcesses()).find((p) => p.command.includes('fake-hermes.mjs') && p.ppid === process.pid)?.pid, 'the program to be found')))
    await until(() => task.state === 'failed', 'the task to fail', 10_000)
    assert.equal(task.pending.length, 0)
    assert.ok(events.some((e) => e.type === 'ended' && e.reason === 'crashed'))
  } finally {
    await backend.close()
  }
  const missing = new T.AcpBackend({ runner: 'hermes', name: 'Hermes', command: async () => [path.join(os.tmpdir(), 'no-such-hermes-program'), 'acp'] })
  await assert.rejects(missing.start({ folder: os.tmpdir(), prompt: 'say ok' }), /Hermes did not start/)
  assert.deepEqual(await missing.list(), [], 'what Hermes would not list is left to the hub\'s record')
})

test('someone who starts listening late hears what already happened, in order', { timeout: 30_000 }, async () => {
  const backend = codex()
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'say ok' })
    const early = watch(task)
    await until(() => task.state === 'idle', 'the turn to end')
    // The state says idle a moment before the last of what was said and the end of the turn have been heard (a slow runner showed it).
    await until(() => early.some((e) => e.type === 'message') && early.some((e) => e.type === 'turn-ended'), 'what was said and the end of the turn to be heard')
    const late = watch(task)
    assert.deepEqual(late.map((e) => e.type), early.map((e) => e.type), 'what is heard late is what was heard as it happened, in the same order')
    assert.ok(late.some((e) => e.type === 'message') && late.some((e) => e.type === 'turn-ended'), 'what was said, and the end of the turn')
    assert.deepEqual(late.filter((e) => e.type === 'state').map((e) => e.state), early.filter((e) => e.type === 'state').map((e) => e.state))
    await task.send('say ok')
    await until(() => late.filter((e) => e.type === 'turn-ended').length === 2, 'the next turn to end')
  } finally {
    await backend.close()
  }
})

test('a Codex program that will not start fails the start with a plain message, and a later start tries again', async () => {
  const backend = new T.CodexBackend({ command: [path.join(os.tmpdir(), 'no-such-codex-program')], told: () => undefined })
  await assert.rejects(backend.start({ folder: os.tmpdir(), prompt: 'say ok' }), /Codex did not start/)
  await assert.rejects(backend.start({ folder: os.tmpdir(), prompt: 'say ok' }), /Codex did not start/, 'the failure is not remembered')
})
