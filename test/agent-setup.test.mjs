import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { mkdtemp, readdir, realpath, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { AgentPrograms, HermesBackend, RunnerHub, ServerAgentSetup, claudeAuthorization, claudeLogin, readyFirst, setupRequest, validClaudeCode, validSetupOffer } from './.build/togle.mjs'
import { Tasks, cloudflareWorld, memoryStore, signedIn, until } from './host-harness.mjs'

const link = 'https://claude.ai/oauth/authorize?a-' + 'X'.repeat(43)
const secret = 'one-time-test#' + 'A'.repeat(32)
const profile = 'claude-p-' + 'a'.repeat(20)
const request = (action, runner = 'claude', token = 't'.repeat(43)) => ({ action, runner, id: randomUUID(), token })

test('agent setup only allows known providers, one-time codes and the CLI authorization page', () => {
  const first = request('install')
  assert.ok(setupRequest(first))
  for (const changes of [{ action: 'shell' }, { action: 'submit', code: 'sk-ant-abc123456' },
    { runner: profile }, { runner: 'claude --help' }, { runner: '../codex' }, { code: secret }, { token: '' }])
    assert.equal(setupRequest({ ...first, ...changes }), false)
  assert.ok(setupRequest({ ...request('submit', profile), code: secret }))
  assert.ok(validClaudeCode(secret))
  assert.ok(setupRequest({ ...request('rename', profile), name: 'Team' }))
  for (const name of ['', ' ', 'a\nb', 'a'.repeat(51), null]) assert.equal(setupRequest({ ...request('rename', profile), name }), false)
  assert.equal(setupRequest({ ...request('rename', 'codex'), name: 'Default' }), false)
  for (const item of ['one\ntwo', 'sk-abc12345678', 'https://example.org', 'a'.repeat(800)]) assert.equal(validClaudeCode(item), false)
  assert.ok(claudeAuthorization(link))
  for (const value of [link + '#other', link + '&redirect_uri=https://example.org', link.replace('claude.ai', 'claude.ai.example.net'),
    link.replace('https:', 'http:'), link.replace('authorize', 'some-page'), 'https://claude.ai/oauth/authorize?bad=1'])
    assert.equal(claudeAuthorization(value), false)
  assert.ok(validSetupOffer({ install: ['codex'], profiles: ['claude'], claude: true }))
  for (const offer of [{ install: ['codex'], profiles: ['codex'] }, { install: ['x'], profiles: [] },
    { install: ['codex', 'codex'], profiles: [] }, { install: [], profiles: [], result: { id: 'x' } }]) assert.equal(validSetupOffer(offer), false)
  const agents = [{ runner: 'codex', login: { state: 'signed-out' } }, { runner: 'hermes' }, { runner: profile, login: { state: 'verified', tag: 'a'.repeat(32) } }]
  assert.deepEqual(readyFirst(agents).map(a => a.runner), [profile, 'codex', 'hermes'])
  assert.equal(agents[0].runner, 'codex')
})

test('setup never executes an unverified download and cancels a pending install', async t => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'togle-installer-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const requests = []
  const tools = new AgentPrograms(root, async (url, options) => {
    requests.push(url)
    assert.equal(options.redirect, 'error')
    return new Response('invalid archive')
  })
  await assert.rejects(tools.install('../codex'))
  await assert.rejects(tools.install('hermes'))
  assert.equal(requests.length, 0)
  if (!tools.available.includes('claude')) return
  await assert.rejects(tools.install('claude'))
  assert.equal(requests.length, 1)
  assert.match(requests[0], /^https:\/\/registry\.npmjs\.org\/@anthropic-ai\/claude-code-/)
  assert.deepEqual(await readdir(root), [])
  assert.equal(await tools.find('claude'), null)
  await assert.rejects(tools.install('claude', AbortSignal.abort()))
  assert.equal(requests.length, 1)
})

test('Claude signs in through its own child with split output, sanitized failures and at most one code', async () => {
  const command = [process.execPath, '-e', `
    if (process.argv.slice(1).join(' ') !== 'auth login') process.exit(8)
    process.stdout.write('If the browser did not open, visit:\\n' + '${link}'.slice(0,40))
    setTimeout(() => {
      process.stdout.write('${link}'.slice(40) + '\\nPaste code here if prompted > ')
      process.stdin.once('data', data => process.exit(data.toString().trim() === '${secret}' ? 0 : 2))
    }, 15)
  `]
  const controller = new AbortController()
  const first = await claudeLogin(command, process.env, controller.signal)
  assert.equal(first.authUrl, link)
  assert.throws(() => first.submit('not a code\n'))
  first.submit(secret)
  assert.throws(() => first.submit(secret))
  assert.equal(await first.completed, true)
  const retry = await claudeLogin(command, process.env, controller.signal)
  controller.abort()
  assert.equal(await retry.completed, false)
  assert.throws(() => retry.submit(secret))
  await assert.rejects(claudeLogin([process.execPath, '-e', "console.log('https://bad.example/secret')"], process.env, new AbortController().signal), error => !error.message.includes('secret'))
})

test('a server separates Claude attempts by owning desktop, grant, profile and request, including revocation', async () => {
  const current = request('sign-in', profile)
  const accepted = []
  const state = new ServerAgentSetup(() => {})
  const finish = Promise.withResolvers()
  let aborted
  const actions = { signIn: async (_, signal) => {
    aborted = signal
    return { authUrl: link, completed: finish.promise, submit: code => accepted.push(code) }
  } }
  let allowed = true
  assert.equal((await state.request('one', current, actions, () => allowed)).claudeAuthUrl, link)
  const reply = { ...current, action: 'submit', code: secret }
  for (const [device, changes] of [['two', {}], ['one', { token: 'f'.repeat(43) }], ['one', { runner: 'claude' }], ['one', { id: randomUUID() }]])
    await assert.rejects(state.request(device, { ...reply, ...changes }, actions, () => true))
  assert.deepEqual(accepted, [])
  await state.request('one', reply, actions, () => true)
  await assert.rejects(state.request('one', reply, actions, () => true))
  assert.deepEqual(accepted, [secret])
  allowed = false
  state.check()
  assert.equal(aborted.aborted, true)
  finish.resolve(true)
})

test('Hermes setup uses only the model picker and keeps the draft out of agent sessions', async t => {
  const folder = await mkdtemp(path.join(os.tmpdir(), 'togle-picker-'))
  t.after(() => rm(folder, { force: true, recursive: true }))
  const file = path.join(folder, 'hermes.cjs')
  await writeFile(file, `
    if (process.argv.slice(2).join(' ') !== 'model --no-browser') process.exit(1)
    console.log('Choose a provider')
    process.stdin.on('data', () => console.log('Selection made'))
  `)
  const backend = new HermesBackend({ command: [process.execPath, file], told: () => assert.fail('task stream') })
  const hub = new RunnerHub({ backends: [backend], changed() {} })
  t.after(() => hub.dispose())
  const output = []
  const key = await hub.openHermesSetup(chunk => output.push(chunk))
  assert.ok(key.startsWith('hermes:setup-'))
  assert.equal(hub.idleForRestart(), false)
  await until(() => hub.terminalRead(key).text.includes('Choose a provider'), 'provider list')
  await assert.rejects(hub.openHermesSetup(() => {}), /unavailable/)
  hub.terminalWrite(key, '1\r')
  await until(() => output.some(chunk => chunk.key === key && chunk.data.includes('Selection made')), 'selection')
  await hub.closeDraftTerminal(key)
  assert.throws(() => hub.terminalRead(key))
  assert.equal(hub.idleForRestart(), true)
  await assert.rejects(hub.remoteHermesSetup(() => { throw new Error('Grant revoked') }), /revoked/)
})

for (const kind of ['server', 'computer']) test(`an empty paired ${kind} can install and select a profile without sending the draft or replacing another login`, async t => {
  const folder = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-new-device-')))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const { device, add } = await cloudflareWorld(t)
  const store = memoryStore()
  const agents = [{ installed: false, runner: 'claude', name: 'Claude Code' }]
  const calls = []
  const approved = Promise.withResolvers()
  let picking = false
  const tasks = Object.assign(new Tasks(), {
    tasks: [], status: async () => structuredClone(agents),
    start: () => assert.fail('setup never sends the draft'), terminal: () => assert.fail('setup never sends terminal keys'),
    agentSetup: {
      available: ['claude', 'codex'],
      async rename(runner, name, allowed) {
        assert.equal(runner, profile)
        assert.ok(allowed())
        agents[1].profile = name
        agents[1].name = 'Claude Code · ' + name
      },
      async hermes(checkAccess) {
        checkAccess()
        picking = true
        return {
          read: () => ({ text: 'provider', start: 0, end: 8 }),
          write() {}, resize() {}, active: () => picking, close: () => { picking = false }
        }
      },
      async upgrade(plan, signal, allowed) {
        assert.equal(signal.aborted, false)
        assert.equal(allowed(), true)
        assert.deepEqual(plan, agents[0].upgrade)
        calls.push('upgrade ' + plan.agent)
        delete agents[0].upgrade
      },
      async install(agent) {
        calls.push('install ' + agent)
        agents[0].installed = true
        agents[0].login = { state: 'observed', tag: 'b'.repeat(32) }
      },
      async add(agent) {
        calls.push('add ' + agent)
        agents.push({ installed: true, runner: profile, name: 'Claude Code · Account 2', profile: 'Account 2', login: { state: 'signed-out' } })
        return profile
      },
      async signIn(runner) {
        calls.push('login ' + runner)
        return { authUrl: link, completed: approved.promise, submit(code) {
          assert.equal(code, secret)
          agents[1].login = { state: 'verified', tag: 'c'.repeat(32) }
          approved.resolve(true)
        } }
      }
    }
  })
  const opened = []
  const owner = await device('Owner', 'computer', { account: signedIn('test-login'), openAgentBrowser: async url => opened.push(url) })
  await owner.connectAccount()
  const host = await device('Host', kind, { store, tasks })
  const other = await device('Colleague')
  await add(owner, host)
  await add(owner, other)
  const id = host.state().me.device
  const offer = peer => peer.remoteTasks().find(item => item.device === id)?.start
  await host.setSharedFolder(folder, { actOnThis: true })
  for (const peer of [owner, other]) {
    await host.setControlAccess(peer.state().me.device, true)
    await host.setTerminalAccess(peer.state().me.device, true)
  }
  const first = await until(() => offer(owner), 'empty device setup offer')
  assert.deepEqual(first.agents, [])
  assert.deepEqual(first.setup.install, ['claude'])
  assert.equal(offer(other)?.setup, undefined)
  const make = (action, runner = 'claude') => request(action, runner, first.token)
  await assert.rejects(owner.remoteAgentSetup(id, make('install', 'codex')))
  await assert.rejects(other.act(id, { what: 'agent-setup', ...make('install') }))
  assert.deepEqual(calls, [])
  assert.equal(await owner.remoteAgentSetup(id, make('install')), 'claude')
  await until(() => offer(owner)?.setup?.profiles.includes('claude'), 'installed agent')
  await assert.rejects(owner.remoteAgentSetup(id, make('sign-in')))
  assert.equal(await owner.remoteAgentSetup(id, make('add')), profile)
  await until(() => offer(owner)?.agents.some(a => a.runner === profile), 'new profile')
  const begin = make('sign-in', profile)
  await owner.remoteAgentSetup(id, begin)
  assert.deepEqual(opened, [link])
  await owner.remoteAgentSetup(id, { ...begin, action: 'submit', code: secret })
  await until(() => offer(owner)?.setup?.result?.state === 'connected', 'confirmed sign-in')
  assert.equal(offer(owner).agents[0].login.tag, 'b'.repeat(32))
  assert.equal(offer(owner).agents[1].login.tag, 'c'.repeat(32))
  assert.deepEqual(calls, ['install claude', 'add claude', 'login ' + profile])
  assert.equal(offer(other)?.setup, undefined)
  for (const saved of [offer(owner), offer(other), owner.state(), host.state(), [...store.files]]) {
    const json = JSON.stringify(saved ?? {})
    assert.ok(!json.includes(secret) && !json.includes(link))
  }
  const rename = { ...make('rename', profile), name: 'Personal' }
  await assert.rejects(other.act(id, { what: 'agent-setup', ...rename }))
  await owner.remoteAgentSetup(id, rename)
  await until(() => offer(owner)?.agents[1].profile === 'Personal', 'saved account label')
  assert.equal(offer(owner).agents[1].login.tag, 'c'.repeat(32))
  const plan = agents[0].upgrade = { agent:'claude',kind:'install',from:'2.0.1',to:'2.0.2' }
  host.tasksChanged()
  await until(() => offer(owner)?.setup?.upgrades?.length, 'the update for the manager')
  assert.deepEqual(offer(owner).setup.upgrades, [plan])
  assert.equal(offer(other)?.setup, undefined)
  const approveUpgrade = () => ({...make('upgrade'),plan})
  await assert.rejects(other.act(id, {what:'agent-setup',...approveUpgrade()}))
  await assert.rejects(owner.remoteAgentSetup(id, {...approveUpgrade(),plan:{...plan,to:'2.0.3'}}))
  await assert.rejects(owner.act(id, {what:'agent-setup',...approveUpgrade(),plan:{...plan,to:'2.0.3'}}))
  assert.equal(calls.includes('upgrade claude'), false)
  assert.equal(await owner.remoteAgentSetup(id,approveUpgrade()), 'claude')
  await until(() => !offer(owner)?.setup?.upgrades, 'confirmed update')
  await assert.rejects(owner.remoteAgentSetup(id,approveUpgrade()))
  assert.equal(calls.filter(action => action === 'upgrade claude').length,1)
  assert.equal(offer(owner).agents[0].login.tag, 'b'.repeat(32))
  const picker = { op: 'open', setup: 'hermes', token: first.token }
  await assert.rejects(owner.remoteTerminal(id, picker))
  agents.push({ runner: 'hermes', name: 'Hermes', installed: true })
  host.tasksChanged()
  await until(() => offer(owner)?.setup?.hermes, 'model setup for the manager')
  await assert.rejects(other.remoteTerminal(id, picker))
  for (const bad of [{ token: 'x'.repeat(43) }, { setup: 'shell' }, { task: 'some task' }, { review: first.token }]) {
    await assert.rejects(owner.remoteTerminal(id, { ...picker, ...bad }))
  }
  assert.equal(picking, false)
  const view = await owner.remoteTerminal(id, picker)
  assert.equal(view.data, 'provider')
  assert.equal(picking, true)
  await host.setTerminalAccess(owner.state().me.device, false)
  await until(() => !picking, 'setup closed when the terminal grant ends')
  await until(() => !offer(owner), 'revoked setup access')
  await assert.rejects(owner.remoteAgentSetup(id, make('add')))
})
