import assert from 'node:assert/strict'
import { test } from 'node:test'
import { randomUUID } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { CODEX_DEVICE_PAGE, CODEX_LOGIN_MS, CodexAccountLogin, ServerCodexLogin, codexLoginRequest, codexLoopbackLogin,
  CodexBackend, RunnerHub, profiled, profileEnv } from './.build/togle.mjs'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

const challenge = { type: 'chatgptDeviceCode', loginId: 'internal-only', verificationUrl: CODEX_DEVICE_PAGE, userCode: 'TEST-1234' }
const loggedOut = { account: null, requiresOpenaiAuth: true }
const request = (token = 't'.repeat(43)) => ({ action: 'start', id: randomUUID(), runner: 'codex', token })

function provider(result = challenge, status = loggedOut) {
  const calls = []
  const login = new CodexAccountLogin({
    async request(method, params) {
      calls.push([method, params])
      if (method === 'account/read') return status
      if (method === 'account/login/start') return result
      if (method === 'account/login/cancel') return { status: 'canceled' }
      assert.fail(method)
    }
  })
  return { login, calls }
}

test('warn only for ChatGPT authorization links that expect a Codex callback on loopback', () => {
  const auth = 'https://auth.openai.com/oauth/authorize?redirect_uri='
  for (const host of ['localhost', '127.0.0.1', '[::1]'])
    assert.equal(codexLoopbackLogin(auth + encodeURIComponent('http://' + host + ':1455/auth/callback')), true)
  for (const other of [CODEX_DEVICE_PAGE, 'https://example.org', 'http://localhost:1455/auth/callback',
    auth, auth + 'https://example.org/auth/callback', auth + 'http://localhost:1455/other',
    'https://example.org/authorize?redirect_uri=http://localhost:1455/auth/callback'])
    assert.equal(codexLoopbackLogin(other), false)
})

test('Codex only signs in an unconfigured OpenAI profile and accepts its own device challenge', async () => {
  for (const status of [{ account: { type: 'chatgpt' } }, { account: { type: 'apiKey' } },
    { account: null, requiresOpenaiAuth: false }, { account: null }, {}]) {
    const { login, calls } = provider(challenge, status)
    await assert.rejects(login.start(new AbortController().signal))
    assert.deepEqual(calls, [['account/read', { refreshToken: false }]])
  }
  for (const fields of [{ verificationUrl: 'https://auth.openai.com.example.net/codex/device' },
    { verificationUrl: CODEX_DEVICE_PAGE + '?secret=123' }, { type: 'chatgpt' },
    { userCode: 'injected\ntext' }, { userCode: '0'.repeat(100) }]) {
    const { login, calls } = provider({ ...challenge, ...fields })
    await assert.rejects(login.start(new AbortController().signal))
    assert.deepEqual(calls.at(-1), ['account/login/cancel', { loginId: challenge.loginId }])
  }
  const { login, calls } = provider()
  const controller = new AbortController()
  const first = await login.start(controller.signal)
  await assert.rejects(login.start(controller.signal))
  assert.deepEqual(calls[1], ['account/login/start', { type: 'chatgptDeviceCode' }])
  assert.deepEqual(Object.keys(first).sort(), ['completed', 'userCode'])
  login.completed({ loginId: 'another', success: true })
  controller.abort()
  login.completed({ loginId: challenge.loginId, success: true })
  assert.equal(await first.completed, false)
  assert.deepEqual(calls.at(-1), ['account/login/cancel', { loginId: challenge.loginId }])
  const second = await login.start(new AbortController().signal)
  login.closed()
  assert.equal(await second.completed, false)
})

test('a completion in the same RPC frame matches only the challenge that started it', async () => {
  const login = new CodexAccountLogin({ request: async method => {
    if (method === 'account/read') return loggedOut
    login.completed({ loginId: challenge.loginId, success: false, error: 'private' })
    return challenge
  } })
  const result = await login.start(new AbortController().signal)
  assert.equal(await result.completed, false)
})

test('a late challenge is cancelled and raw provider errors cannot reach the desktop', async () => {
  const late = Promise.withResolvers()
  const { login, calls } = provider(late.promise)
  const controller = new AbortController()
  const first = login.start(controller.signal)
  await until(() => calls.length === 2, 'login RPC')
  controller.abort()
  late.resolve(challenge)
  await assert.rejects(first)
  assert.deepEqual(calls.at(-1), ['account/login/cancel', { loginId: challenge.loginId }])
  const broken = new CodexAccountLogin({ request: async () => { throw new Error('provider-private-data') } })
  await assert.rejects(broken.start(new AbortController().signal), error => !error.message.includes('provider-private-data'))
})

test('only the initiating desktop and profile can cancel a challenge, which also expires or ends on lost access', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let changed = 0
  const host = new ServerCodexLogin(() => changed++)
  const signals = []
  const pending = Promise.withResolvers()
  const launch = async (runner, signal) => {
    signals.push(signal)
    return { userCode: challenge.userCode, completed: pending.promise }
  }
  let can = true
  const allowed = () => can
  const first = request()
  assert.ok(codexLoginRequest(first))
  for (const bad of [{ runner: 'claude' }, { token: '' }, { runner: 'codex-other' }, { id: 'invalid' }, { action: 'show' }])
    assert.equal(codexLoginRequest({ ...first, ...bad }), false)
  assert.equal(await host.request('owner', first, launch, allowed), challenge.userCode)
  await assert.rejects(host.request('owner', request(), launch, allowed))
  const cancel = { ...first, action: 'cancel' }
  await host.request('other', cancel, launch, allowed)
  await host.request('owner', { ...cancel, runner: 'codex-p-' + '1'.repeat(20) }, launch, allowed)
  assert.equal(signals[0].aborted, false)
  t.mock.timers.tick(CODEX_LOGIN_MS)
  assert.equal(signals[0].aborted, true)
  assert.deepEqual(host.result('owner', first.token), { id: first.id, runner: 'codex', state: 'expired' })
  assert.equal(host.result('other', first.token), undefined)
  assert.equal(host.result('owner', 'changed'), undefined)
  const second = request()
  await host.request('owner', second, launch, allowed)
  host.close('other')
  assert.equal(signals[1].aborted, false)
  can = false
  host.check()
  assert.equal(signals[1].aborted, true)
  pending.resolve(true)
  await Promise.resolve()
  assert.equal(host.result('owner', second.token), undefined)
  assert.equal(changed, 1)
})

test('provider approval waits for the requested account to become available and respects cancellation', async t => {
  for (const runner of ['claude', 'codex']) {
    let checks = 0
    const backend = {
      runner, name: runner, async close() {},
      account: async () => ++checks === 1 ? { state: 'signed-out' } : { state: 'observed', tag: 'a'.repeat(32) },
      [runner + 'Login']: async () => ({ completed: Promise.resolve(true) })
    }
    const hub = new RunnerHub({ backends: [backend], changed() {} })
    t.after(() => hub.dispose())
    const cancel = new AbortController()
    const begin = () => hub[runner + 'Login'](runner, cancel.signal)
    assert.equal(await (await begin()).completed, true)
    assert.equal(checks, 2)
    checks = 0
    const second = await begin()
    await new Promise(resolve => setImmediate(resolve))
    cancel.abort()
    assert.equal(await second.completed, false)
    assert.equal(checks, 1)
  }
})

test('device login in an isolated Codex profile leaves the other profile signed out', async t => {
  const folder = await mkdtemp(path.join(os.tmpdir(), 'togle-profile-login-'))
  const profiles = ['Work', 'Personal'].map((name, i) => ({
    name, directory: path.join(folder, name), agent: 'codex', id: 'codex-p-' + String(i + 1).repeat(20)
  }))
  const backends = profiles.map(profile => profiled(new CodexBackend({
    command: [process.execPath, path.join(import.meta.dirname, 'fake-codex.mjs')],
    env: { ...profileEnv(profile), FAKE_DEVICE_LOGIN: 'signed-out', FAKE_DAEMON_FAILS: 'an isolated profile cannot use the shared daemon' },
    isolated: true, told: () => assert.fail('no terminal expected')
  }), profile))
  const hub = new RunnerHub({ backends, changed() {} })
  t.after(async () => { await hub.dispose(); await rm(folder, { recursive: true, force: true }) })
  for (const profile of profiles) assert.equal((await hub.readAccount(profile.id)).state, 'signed-out')
  const login = await hub.codexLogin(profiles[1].id, new AbortController().signal)
  assert.equal(await login.completed, true)
  assert.equal((await hub.readAccount(profiles[0].id, true)).state, 'signed-out')
  assert.equal((await hub.readAccount(profiles[1].id, true)).state, 'observed')
})

for (const fromPhone of [false, true]) test(`a failed saved Codex thread with no error line can be signed in and explicitly continued from the ${fromPhone ? 'phone' : 'desktop'} after a host restart`, async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-saved-codex-')))
  const saved = { id: randomUUID(), folder, updatedAt: Math.floor(Date.now() / 1000) }
  const key = 'codex:' + saved.id
  const fake = path.join(import.meta.dirname, 'fake-codex.mjs')
  const env = { ...process.env, CODEX_HOME: folder, FAKE_DEVICE_LOGIN: 'history',
    FAKE_SAVED_CODEX: JSON.stringify({ ...saved, writerBusy: true }), FAKE_DAEMON_FILE: path.join(folder, 'daemon.json') }
  const backend = new CodexBackend({ command: [process.execPath, fake], env, told: () => assert.fail('no screen until requested') })
  let host
  const hub = new RunnerHub({ backends: [backend], changed: () => host?.tasksChanged() })
  const { device, add } = await cloudflareWorld(t)
  t.after(async () => {
    await hub.dispose()
    execFileSync(process.execPath, [fake, 'app-server', 'daemon', 'stop'], { env })
    await rm(folder, { recursive: true, force: true, maxRetries: 5 })
  })
  const tasks = Object.assign(new Tasks(), {
    status: async () => [{ runner: 'codex', installed: true, name: 'Codex', login: await hub.readAccount('codex') }],
    list: view => hub.list(view),
    start: () => assert.fail('no replacement task'),
    codexLogin: (runner, signal) => hub.codexLogin(runner, signal),
    checkSessionAccount: (key, expected) => hub.checkSessionAccount(key, expected),
    phone: { detail: key => hub.detail(key, 'report') },
    phoneMessage: () => assert.fail('no automatic retry'),
    terminal: () => assert.fail('no automatic terminal'),
    watchTerminal: () => assert.fail('no terminal output on Continue'),
    changePane: () => assert.fail('no additional shell'),
    terminalHandoff: {
      offer: (...args) => hub.handoffOffer(...args),
      takeOver: (...args) => hub.takeOverFromDevice(...args)
    }
  })
  const owner = await device('Desktop', 'computer', { account: signedIn('test-token') })
  await owner.connectAccount()
  host = await device('VPS', 'server', { tasks })
  await add(owner, host)
  const desktop = owner.state().me.device
  const id = host.state().me.device
  await host.setSharedFolder(folder, { actOnThis: true, includeTerminal: true, includeTerminalHistory: true })
  await host.setControlAccess(desktop, true)
  await host.setChatAccess(desktop, true)
  await host.setTerminalAccess(desktop, true)
  const peer = () => owner.remoteTasks().find(row => row.device === id)
  const row = () => peer()?.tasks.find(task => task.key === key)
  await until(() => row()?.canRead && peer()?.start?.codexDeviceLogin, 'failed saved session on the server')
  assert.deepEqual([row().state, row().mine, row().line, row().signedOut, row().handoff], ['failed', false, '', undefined, undefined])
  assert.equal(peer().start.agents[0].login.state, 'signed-out')
  await owner.remoteCodexLogin(id, request(peer().start.token))
  const token = await until(() => row()?.handoff?.token, 'Continue on the original session')
  assert.equal(row().handoff.needsTerminal, true)
  assert.equal(row().mine, false)
  const task = (await hub.list()).find(t => t.key === key)
  const chatOffer = hub.handoffOffer(task, true)
  assert.equal(chatOffer.kind, 'saved')
  assert.equal(chatOffer.needsTerminal, undefined)
  assert.notEqual(chatOffer.token, token)
  await assert.rejects(hub.takeOverFromDevice(task, token, () => true, true), /changed/)
  await assert.rejects(hub.takeOverFromDevice(task, chatOffer.token, () => true, false), /changed/)
  for (const patch of [{ state: 'waiting' }, { state: 'working' }, { commandsRunning: true }, { pid: 123 },
    { pending: [{}] }, { accountChanged: true }, { id: '--other' }]) {
    assert.equal(hub.handoffOffer({ ...task, ...patch }, false), undefined)
    assert.equal(hub.handoffOffer({ ...task, ...patch }, true), undefined)
  }
  const resume = { what: 'take-over', task: key, token }
  await assert.rejects(owner.act(id, { ...resume, interrupt: true }))
  await assert.rejects(owner.act(id, { ...resume, token: 'w'.repeat(43) }))
  await assert.rejects(hub.takeOverFromDevice({ ...task, updatedAt: task.updatedAt - 1000 }, token, () => true), /changed/)
  const stale = { ...task, updatedAt: task.updatedAt - 3000 }
  // The CLI's detail timestamp really is three seconds older. A fresh list
  // must reject that stale offer but allow the current list's timestamp.
  await assert.rejects(hub.takeOverFromDevice(stale, hub.handoffOffer(stale, false).token, () => true), /changed/)
  await assert.rejects(hub.takeOverFromDevice(task, token, () => false), /changed/)
  await assert.rejects(backend.takeOverSession(task, token, () => true, false, 'e'.repeat(32)), /changed/)
  await host.setTerminalAccess(desktop, false)
  await until(() => row() && !row().handoff, 'revoke before continuing')
  await assert.rejects(owner.act(id, resume))
  await host.setTerminalAccess(desktop, true)
  await until(() => row()?.handoff?.token === token, 'newly approved access')
  let controller = owner, action = resume
  if (fromPhone) {
    const phone = await device('Android', 'phone')
    await add(owner, phone)
    const deviceId = phone.state().me.device
    const summary = () => phone.remoteTasks().find(peer => peer.device === id)
    const savedRow = () => summary()?.tasks.find(item => item.key === key)
    await until(() => savedRow()?.canRead, 'saved history on the paired phone')
    assert.equal(savedRow().handoff, undefined)
    action = { ...resume, token: chatOffer.token }
    await assert.rejects(phone.act(id, action))
    await host.setControlAccess(deviceId, true)
    await host.setChatAccess(deviceId, true)
    await until(() => summary()?.canAct && owner.state().devices.find(item => item.device === id)?.phoneAccess
      ?.some(item => item.device === deviceId && item.terminal === false && item.access === 'chat'), 'phone with only Chat access')
    assert.equal(savedRow().handoff, undefined)
    await assert.rejects(phone.act(id, action))
    await owner.setPhoneTerminal(id, deviceId, true)
    await until(() => savedRow()?.handoff?.token === action.token, 'Continue on the phone')
    assert.equal(savedRow().handoff.needsTerminal, undefined)
    await assert.rejects(phone.act(id, resume))
    await assert.rejects(phone.act(id, { ...action, interrupt: true }))
    await owner.setPhoneTerminal(id, deviceId, false)
    await until(() => savedRow() && !savedRow().handoff, 'Continue withdrawn on revocation')
    await assert.rejects(phone.act(id, action))
    await owner.setPhoneTerminal(id, deviceId, true)
    await until(() => savedRow()?.handoff?.token === action.token, 'Continue restored after approval')
    controller = phone
  }
  await assert.rejects(controller.act(id, action), { message: 'Another Codex session has this conversation open. Close it there, then try again.' })
  assert.equal(row().mine, false)
  assert.equal(row().handoff.token, token)
  await controller.act(id, action)
  await until(() => row()?.mine && row()?.canSend && row()?.remoteTerminal, 'the same Chat and Terminal')
  assert.equal(row().origin, peer().start.agents[0].login.tag)
  assert.equal(row().state, 'idle')
  assert.equal((await hub.detail(key, 'report')).log.filter(entry => entry.kind === 'you').length, 0)
  if (fromPhone) await until(() => controller.remoteTasks().find(peer => peer.device === id)?.tasks.some(item =>
    item.key === key && item.mine && item.canSend && item.remoteTerminal && !item.handoff), 'phone can use the original Chat and Terminal')
  await assert.rejects(controller.act(id, action))
})

test('the desktop can retry a signed-out VPS task on the original Codex thread after login', async t => {
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-login-thread-')))
  const backend = new CodexBackend({
    command: [process.execPath, path.join(import.meta.dirname, 'fake-codex.mjs')],
    env: { ...process.env, CODEX_HOME: root, FAKE_DEVICE_LOGIN: 'signed-out', FAKE_DAEMON_FILE: path.join(root, 'daemon.json') },
    isolated: true, told: () => assert.fail('no terminal expected')
  })
  let host
  const hub = new RunnerHub({ backends: [backend], changed: () => host?.tasksChanged() })
  const { device, add } = await cloudflareWorld(t)
  t.after(async () => { await hub.dispose(); await rm(root, { recursive: true, force: true }) })
  const tasks = Object.assign(new Tasks(), {
    status: async () => [{ runner: 'codex', installed: true, name: 'Codex', login: await hub.readAccount('codex') }],
    list: view => hub.list(view),
    start: (request, check) => hub.start(request, check),
    codexLogin: (runner, signal) => hub.codexLogin(runner, signal),
    checkSessionAccount: (key, expected) => hub.checkSessionAccount(key, expected),
    phone: { detail: key => hub.detail(key, 'report') },
    phoneMessage: (key, words, quote, expected) => hub.sendFromPhone(key, words, quote, expected),
    terminal: () => assert.fail('no terminal needed')
  })
  const owner = await device('Desktop', 'computer', { account: signedIn('test-token') })
  await owner.connectAccount()
  host = await device('VPS', 'server', { tasks })
  await add(owner, host)
  const desktop = owner.state().me.device
  const id = host.state().me.device
  await host.setSharedFolder(root, { actOnThis: true })
  await host.setControlAccess(desktop, true)
  await host.setChatAccess(desktop, true)
  await host.setTerminalAccess(desktop, true)
  const report = () => owner.remoteTasks().find(peer => peer.device === id)
  const { token } = await until(() => report()?.start, 'Codex on the VPS')
  assert.equal(report().start.agents[0].login.state, 'signed-out')
  // An older desktop can still attempt a task before signing in.
  const key = await owner.startRemoteTask(id, { what: 'start-task', runner: 'codex', token,
    id: 'a'.repeat(24), text: 'First signed-out task' })
  const row = () => report().tasks.find(task => task.key === key)
  const log = async () => (await hub.detail(key, 'report')).log
  await until(() => row()?.signedOut, 'signed-out task')
  const code = await owner.remoteCodexLogin(id, request(token))
  assert.equal(code, 'DEMO-1234')
  await until(() => report()?.start?.codexLoginResult?.state === 'connected' && row()?.canSend, 'the original reply box')
  assert.equal(row().origin, report().start.agents[0].login.tag)
  assert.equal((await log()).filter(entry => entry.kind === 'you').length, 1)
  const delivery = await owner.sendReply(id, { what: 'send-message', id: 'b'.repeat(24), task: key,
    text: 'Reviewed retry', ifLogin: row().origin, createdAt: Date.now() })
  assert.equal(delivery, 'sent')
  await until(async () => (await log()).some(entry => entry.kind === 'agent'), 'Codex to answer')
  assert.deepEqual((await log()).filter(entry => entry.kind === 'you').map(entry => entry.text), ['First signed-out task', 'Reviewed retry'])
  assert.ok(!JSON.stringify(report()).includes(code))
})

test('paired VPS login is a private, online action of the managing desktop with Terminal access', async t => {
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-device-login-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const { device, add, relay } = await cloudflareWorld(t)
  const store = memoryStore()
  const tasks = new Tasks()
  tasks.tasks = [{ ...tasks.tasks[0], state: 'failed', signedOut: true, line: 'Codex is signed out.', folder: root, pending: [] }]
  let login = { state: 'signed-out' }
  tasks.status = async () => [{ installed: true, runner: 'codex', name: 'Codex', login }]
  tasks.start = () => assert.fail('a login must never start a task')
  tasks.terminal = () => assert.fail('a login must never type into a terminal')
  const attempts = []
  tasks.codexLogin = async (runner, signal) => {
    const finish = Promise.withResolvers()
    attempts.push({ signal, runner, finish })
    return { userCode: challenge.userCode, completed: finish.promise }
  }
  const owner = await device('Owner', 'computer', { account: signedIn('test-login') })
  await owner.connectAccount()
  const host = await device('VPS', 'server', { store, tasks })
  const other = await device('Second desktop')
  await add(owner, host)
  await add(owner, other)
  const id = host.state().me.device
  const report = peer => peer.remoteTasks().find(item => item.device === id)
  await host.setSharedFolder(root, { actOnThis: true })
  for (const peer of [owner, other]) {
    await host.setControlAccess(peer.state().me.device, true)
    await host.setTerminalAccess(peer.state().me.device, true)
  }
  const offer = await until(() => report(owner)?.start, 'the managing desktop to see installed Codex')
  const second = await until(() => report(other)?.start, 'another Terminal desktop')
  assert.equal(offer.codexDeviceLogin, true)
  assert.equal(report(owner).tasks[0].signedOut, true)
  assert.equal(second.codexDeviceLogin, undefined)
  await assert.rejects(other.remoteCodexLogin(id, request(second.token)))
  await assert.rejects(other.act(id, { what: 'codex-login', ...request(second.token) }))
  await assert.rejects(owner.act(id, { what: 'codex-login', ...request() }))
  await assert.rejects(owner.remoteCodexLogin(id, { ...request(offer.token), runner: 'claude' }))
  assert.equal(attempts.length, 0)
  const start = request(offer.token)
  assert.equal(await owner.remoteCodexLogin(id, start), challenge.userCode)
  assert.equal(attempts[0].runner, 'codex')
  await assert.rejects(owner.remoteCodexLogin(id, request(offer.token)))
  await owner.remoteCodexLogin(id, { ...start, action: 'cancel' })
  assert.equal(attempts[0].signal.aborted, true)
  const next = request(offer.token)
  assert.equal(await owner.remoteCodexLogin(id, next), challenge.userCode)
  attempts[0].finish.resolve(true)
  login = { state: 'observed', tag: 'd'.repeat(32) }
  attempts[1].finish.resolve(true)
  await until(() => report(owner)?.start?.codexLoginResult?.id === next.id, 'confirmed sign-in')
  assert.deepEqual(report(owner).start.codexLoginResult, { id: next.id, runner: 'codex', state: 'connected' })
  assert.deepEqual(report(owner).start.agents[0].login, login)
  assert.equal(report(other).start.codexLoginResult, undefined)
  await assert.rejects(owner.remoteCodexLogin(id, request(offer.token)))
  assert.equal(attempts.length, 2)
  for (const value of [report(owner), report(other), host.state(), [...store.files], [...owner.options.store.files]]) {
    assert.ok(!JSON.stringify(value).includes(challenge.userCode), 'no code in storage, reports or device activity')
  }
  login = { state: 'signed-out' }
  host.tasksChanged()
  await until(() => report(owner)?.start?.agents[0].login.state === 'signed-out', 'sign-out')
  await owner.remoteCodexLogin(id, request(offer.token))
  await host.setTerminalAccess(owner.state().me.device, false)
  await until(() => attempts[2].signal.aborted, 'cancellation when Terminal access is revoked')
  attempts[2].finish.resolve(true)
  await host.setTerminalAccess(owner.state().me.device, true)
  const fresh = await until(() => {
    const next = report(owner)?.start
    return next && next.token !== offer.token && next
  }, 'a new grant')
  await assert.rejects(owner.remoteCodexLogin(id, request(offer.token)))
  await owner.remoteCodexLogin(id, request(fresh.token))
  relay.dropAll()
  await until(() => attempts[3].signal.aborted, 'cancellation after the paired connection drops')
  attempts[3].finish.resolve(true)
  assert.equal(tasks.done.length, 0)
})
