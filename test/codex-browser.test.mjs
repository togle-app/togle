import assert from 'node:assert/strict'
import { test } from 'node:test'
import { randomBytes, randomUUID } from 'node:crypto'
import { createServer, request } from 'node:http'
import { once } from 'node:events'
import { mkdtemp, realpath, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { CODEX_LOGIN_MS, CodexAccountLogin, DesktopCodexLogin, ServerCodexLogin, codexCallback } from './.build/togle.mjs'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

const port = 1457
const host = '127.0.0.1'
const state = randomBytes(32).toString('base64url')
const code = 'demo-authorization-code'
const callback = `http://${host}:${port}/auth/callback`
const challenge = (options = {}) => 'https://auth.openai.com/oauth/authorize?' + new URLSearchParams({
  response_type: 'code', client_id: 'app_EMoamEEZ73f0CkXaXp7hrann', redirect_uri: callback, state,
  code_challenge: 'k'.repeat(43), code_challenge_method: 'S256', originator: 'togle',
  scope: 'openid profile email offline_access api.connectors.read api.connectors.invoke',
  id_token_add_organizations: 'true', codex_cli_simplified_flow: 'true', ...options
})
const start = (token = 'b'.repeat(43)) => ({ action: 'browser', id: randomUUID(), runner: 'codex', token })
const visit = (query = { state, code }, options = {}) => new Promise((resolve, reject) => {
  const req = request({ host, port, path: '/auth/callback?' + new URLSearchParams(query), agent: false, ...options }, res => {
    let body = ''
    res.setEncoding('utf8')
    res.on('data', data => { body += data })
    res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body }))
  })
  req.on('error', reject)
  req.end()
})
const bind = async (t, handler) => {
  const server = createServer(handler)
  server.listen(port, host)
  await once(server, 'listening')
  t.after(() => server.close())
  return server
}

test('only the official Codex PKCE flow with a fixed loopback callback can reach the browser', async () => {
  assert.deepEqual(codexCallback(challenge()), { host, port, state })
  assert.deepEqual(codexCallback(challenge({ redirect_uri: 'http://localhost:1455/auth/callback' })),
    { host: 'localhost', port: 1455, state })
  for (const url of [
    challenge().replace('auth.openai.com', 'auth.openai.com.example.org'),
    challenge().replace('https:', 'http:'), challenge().replace('auth.openai.com', 'user@auth.openai.com'),
    challenge() + '#token', challenge() + '&state=' + state, challenge() + '&redirect_uri=' + encodeURIComponent(callback),
    challenge() + '&return_to=https%3A%2F%2Fexample.org', challenge({ state: '' }),
    challenge({ client_id: 'other' }), challenge({ scope: 'openid write:everything' }),
    challenge({ code_challenge_method: 'plain' }), challenge({ code_challenge: 'short' }),
    challenge({ redirect_uri: callback + '?nested=1' }), challenge({ redirect_uri: callback.replace('1457', '22') }),
    challenge({ redirect_uri: callback.replace(host, 'localhost.example.org') }), challenge({ redirect_uri: callback.replace(host, '0.0.0.0') })
  ]) assert.equal(codexCallback(url), undefined)

  const calls = []
  const login = new CodexAccountLogin({ request: async (method, params) => {
    calls.push([method, params])
    if (method === 'account/read') return { account: null, requiresOpenaiAuth: true }
    return { type: 'chatgpt', loginId: 'private-id', authUrl: challenge({ client_id: 'other' }) }
  } })
  await assert.rejects(login.start(new AbortController().signal, 'browser'))
  assert.deepEqual(calls.slice(1), [['account/login/start', { type: 'chatgpt' }], ['account/login/cancel', { loginId: 'private-id' }]])
})

test('the VPS completes the local Codex redirect without transmitting its query, body or headers', async t => {
  const requests = []
  let destination = `http://localhost:${port}/success?id_token=private`
  await bind(t, (req, res) => {
    requests.push([req.url, req.headers.cookie])
    if (req.url.startsWith('/auth/callback?')) res.writeHead(302, { Location: destination, 'Set-Cookie': 'secret=private' })
    res.end('private response')
  })
  const controller = new AbortController()
  const login = new CodexAccountLogin({ request: async method => method === 'account/read'
    ? { account: null, requiresOpenaiAuth: true } : { type: 'chatgpt', loginId: 'local', authUrl: challenge() } })
  const attempt = await login.start(controller.signal, 'browser')
  await attempt.submit(code + '&state=bogus')
  assert.deepEqual(requests, [['/auth/callback?code=' + code + '%26state%3Dbogus&state=' + state, undefined], ['/success', undefined]])
  destination = `http://127.0.0.1:${port}/cancel`
  await attempt.submit(code)
  assert.equal(requests.length, 3)
  controller.abort()
  assert.equal(await attempt.completed, false)
})

test('a busy callback port, an untrusted URL or a cancelled start never opens the browser', async t => {
  const desktop = new DesktopCodexLogin()
  t.after(() => desktop.close())
  let opened = false
  const run = (req, url) => desktop.start('host', req, () => true, async () => url,
    async () => { opened = true }, async () => assert.fail())
  const late = Promise.withResolvers()
  const first = start()
  const pending = run(first, late.promise)
  desktop.close('host', first)
  late.resolve(challenge())
  await assert.rejects(pending)
  await assert.rejects(run(start(), 'https://example.org/'))
  await bind(t, () => assert.fail('must not contact a busy port'))
  await assert.rejects(run(start(), challenge()))
  assert.equal(opened, false)
})

test('the callback port is released on browser failure, expiry, revoked access and disconnect', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const desktop = new DesktopCodexLogin()
  t.after(() => desktop.close())
  let allowed = true
  const run = (open = async () => {}) => desktop.start('owner', start(), () => allowed,
    async () => challenge(), open, async () => assert.fail('no reply expected'))
  await assert.rejects(run(async () => { throw new Error('secret launch URL') }), error => !error.message.includes('secret'))
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
  await run()
  t.mock.timers.tick(CODEX_LOGIN_MS)
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
  await run()
  allowed = false
  desktop.check()
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
  allowed = true
  await run()
  desktop.close('owner')
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
})

test('the VPS binds each response to its owner, grant, profile, attempt and OAuth state exactly once', async () => {
  const hostLogin = new ServerCodexLogin(() => {})
  const attempt = start()
  const finish = Promise.withResolvers()
  const received = []
  const launch = async (runner, signal, method) => {
    assert.equal(method, 'browser')
    return { authUrl: challenge(), completed: finish.promise, submit: async code => { received.push(code) } }
  }
  await hostLogin.request('owner', attempt, launch, () => true)
  const reply = { ...attempt, state, code }
  assert.equal(await hostLogin.callback('other', reply), false)
  for (const wrong of [{ token: 'a'.repeat(43) }, { runner: 'codex-p-' + '1'.repeat(20) }, { id: randomUUID() },
    { state: 'wrong' }, { code: '\n' }, { code: 'x'.repeat(4100) }])
    assert.equal(await hostLogin.callback('owner', { ...reply, ...wrong }), false)
  assert.deepEqual(received, [])
  const result = hostLogin.callback('owner', reply)
  assert.equal(await hostLogin.callback('owner', reply), false)
  assert.deepEqual(received, [code])
  finish.resolve(false)
  assert.equal(await result, false)
  assert.equal(hostLogin.result('owner', attempt.token).state, 'failed')
})

test('a dropped CLI response cannot override a later provider confirmation or resend the code', async () => {
  const host = new ServerCodexLogin(() => {})
  const attempt = start()
  const finished = Promise.withResolvers()
  const received = []
  await host.request('owner', attempt, async () => ({
    authUrl: challenge(), completed: finished.promise,
    async submit(value) { received.push(value); throw new Error('ECONNRESET') }
  }), () => true)
  const reply = { ...attempt, state, code }
  const confirmation = host.callback('owner', reply)
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(host.result('owner', attempt.token), undefined)
  assert.equal(await host.callback('owner', reply), false)
  finished.resolve(true)
  assert.equal(await confirmation, true)
  assert.deepEqual(received, [code])
  assert.equal(host.result('owner', attempt.token).state, 'connected')
})

for (const kind of ['server', 'computer']) test(`paired browser sign-in confirms with the ${kind} without leaving a challenge in reports or storage`, async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-codex-browser-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const { device, add } = await cloudflareWorld(t)
  const opened = [], received = [], attempts = []
  let login = { state: 'signed-out' }
  const tasks = Object.assign(new Tasks(), {
    status: async () => [{ installed: true, runner: 'codex', name: 'Codex', login }],
    terminal: () => assert.fail('must not type into a terminal'),
    start: () => assert.fail('must not send the draft'),
    codexBrowserLogin: true,
    codexLogin: async (runner, signal, method) => {
      assert.equal(method, 'browser')
      const finished = Promise.withResolvers()
      attempts.push({ signal, finished })
      return { authUrl: challenge(), completed: finished.promise, submit: async value => { received.push(value) } }
    }
  })
  const owner = await device('Desktop', 'computer', {
    account: signedIn('test-login'), openAgentBrowser: async url => { opened.push(url) }
  })
  await owner.connectAccount()
  const store = memoryStore()
  const server = await device('VPS', kind, { store, tasks })
  await add(owner, server)
  const desktop = owner.state().me.device
  const id = server.state().me.device
  await server.setSharedFolder(folder, { actOnThis: true })
  await server.setControlAccess(desktop, true)
  await server.setTerminalAccess(desktop, true)
  const report = () => owner.remoteTasks().find(item => item.device === id)
  const offer = await until(() => report()?.start, 'VPS sign-in')
  assert.equal(offer.codexBrowserLogin, true)
  const first = start(offer.token)
  assert.equal(await owner.remoteCodexLogin(id, first), undefined)
  assert.deepEqual(opened, [challenge()])
  await assert.rejects(owner.remoteCodexLogin(id, start(offer.token)))
  for (const args of [
    [{ state: 'other', code }], [{ state, code, error: 'denied' }], [{ state, code: '' }],
    [[['state', state], ['state', state], ['code', code]]],
    [undefined, { method: 'POST' }], [undefined, { path: '/cancel' }], [undefined, { headers: { host: 'example.org' } }],
    [undefined, { headers: { 'Sec-Fetch-Mode': 'cors' } }]
  ]) assert.equal((await visit(...args)).status, 400)
  assert.equal(received.length, 0)
  const denied = await visit({ state, error: 'access_denied', error_description: 'private-error-detail' })
  assert.match(denied.body, /didn’t finish/)
  assert.equal(denied.body.includes('private-error-detail'), false)
  assert.equal(attempts[0].signal.aborted, true)
  assert.equal(received.length, 0)
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })

  const cancel = start(offer.token)
  await owner.remoteCodexLogin(id, cancel)
  await owner.remoteCodexLogin(id, { ...cancel, action: 'cancel' })
  assert.equal(attempts[1].signal.aborted, true)
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })

  const pending = start(offer.token)
  await owner.remoteCodexLogin(id, pending)
  await server.setTerminalAccess(desktop, false)
  await until(() => attempts[2].signal.aborted && !report()?.start?.codexBrowserLogin, 'revoking browser access')
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
  await server.setTerminalAccess(desktop, true)
  const fresh = await until(() => {
    const next = report()?.start
    return next?.codexBrowserLogin && next.token !== offer.token && next
  }, 'a new grant')
  const next = start(fresh.token)
  await owner.remoteCodexLogin(id, next)
  const page = visit({ state, code, scope: 'ignored' }, { headers: { Cookie: 'private-test-cookie', 'Sec-Fetch-Mode': 'navigate' } })
  await until(() => received.length, 'the single authorization response on the server')
  await assert.rejects(visit(), { code: 'ECONNREFUSED' })
  assert.deepEqual(received, [code])
  // The account update can arrive before account/login/completed. The UI
  // unmounts here because the profile is now connected. It must not cancel
  // the already submitted callback or turn its browser response into failure.
  login = { state: 'observed', tag: 'd'.repeat(32) }
  server.tasksChanged()
  await until(() => report()?.start?.agents[0]?.login?.tag === login.tag, 'profile before acknowledgement')
  await owner.remoteCodexLogin(id, { ...next, action: 'cancel', dismiss: true })
  assert.equal(attempts[3].signal.aborted, false)
  attempts[3].finished.resolve(true)
  const { status, body, headers } = await page
  assert.equal(status, 200)
  assert.match(body, /Signed in to Codex/)
  assert.match(body, /connected on <b>VPS<\/b>/)
  assert.equal(headers['cache-control'], 'no-store')
  assert.equal(headers['referrer-policy'], 'no-referrer')
  await until(() => report().start.codexLoginResult?.id === next.id, 'confirmed account')
  assert.equal(report().start.codexLoginResult.state, 'connected')
  assert.deepEqual(report().start.agents[0].login, login)
  for (const value of [body, headers, report(), owner.state(), server.state(), [...store.files], [...owner.options.store.files]]) {
    const json = JSON.stringify(value)
    for (const secret of [code, state, 'code_challenge', 'auth.openai.com', 'private-test-cookie', 'private-error-detail'])
      assert.ok(!json.includes(secret), 'sensitive fixture data must not be retained')
  }
  assert.deepEqual(tasks.done, [])
})

test('a lost acknowledgement after an approval gives a status check, never a false refusal or success', async t => {
  const desktop = new DesktopCodexLogin()
  t.after(() => desktop.close())
  await desktop.start('owner', start(), () => true, async () => challenge(), async () => {},
    async () => { throw new Error('No confirmation from the server') }, '<unsafe host>')
  const { body } = await visit({ state, code })
  assert.match(body, /Check sign-in in Togle/)
  assert.doesNotMatch(body, /didn’t finish|Signed in to Codex|<unsafe host>|No confirmation/)
  for (const privateValue of [code, state]) assert.ok(!body.includes(privateValue))
})
