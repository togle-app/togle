const fs = require('node:fs'),
  cp = require('node:child_process'),
  os = require('node:os'),
  path = require('node:path'),
  net = require('node:net'),
  http = require('node:http'),
  assert = require('node:assert/strict')
const { setTimeout: delay } = require('node:timers/promises')
const { createInterface } = require('node:readline')
const win = process.platform === 'win32'
const base = fs.realpathSync(process.env.LOCALAPPDATA || os.tmpdir())
const root = fs.mkdtempSync(path.join(base, win ? 'tg-native-disposable-profile-' : 'tg-'))
const project = path.join(root, 'project')
const imagePath = path.join(root, 'sample.png')
const label = 'togle-native-codex-check-' + process.pid
const endpoint = win ? label : path.join(root, 'ipc', 'host.sock')
const socketPath = win ? '\\\\.\\pipe\\' + label : endpoint
const hostExe = process.env.TOGLE_NATIVE_TEST_HOST ??
  path.resolve('native/target/debug/togle-native-host' + (win ? '.exe' : ''))
const codex = process.env.TOGLE_NATIVE_CODEX
const calls = []
const toolsSeen = []
const testQuestion = {
  id: 'choice',
  header: 'Project',
  question: 'Which project should I use in the test?',
  options: [
    { label: 'Personal', description: 'Use the personal test project' },
    { label: 'Company', description: 'Use the company test project' },
  ],
}
const call = {
  id: 'fc_fixture',
  type: 'function_call',
  name: 'request_user_input',
  call_id: 'call_fixture',
  arguments: JSON.stringify({ questions: [testQuestion] }),
}
const answer = {
  id: 'msg_fixture',
  type: 'message',
  role: 'assistant',
  status: 'completed',
  content: [{ type: 'output_text', text: 'I received your test answer.', annotations: [] }],
}
const httpServer = http.createServer(async (request, response) => {
  try {
    if (!request.url.startsWith('/v1/responses')) {
      response.writeHead(404).end()
      return
    }
    let raw = ''
    for await (const chunk of request) raw += chunk
    const data = JSON.parse(raw)
    calls.push(data.input)
    toolsSeen.push(data.tools?.map((tool) => tool.name).filter(Boolean))
    let item = calls.length === 1 ? call : answer
    const lastInput = data.input
      .filter((entry) => entry.role === 'user')
      .flatMap((entry) => entry.content)
      .at(-1)?.text
    const lastLine = lastInput?.split('\n').at(-1)
    if (lastLine?.startsWith('{"id":') || lastLine?.startsWith('{"jsonrpc":')) {
      const check = JSON.parse(lastLine)
      if (check.method === 'inbox.list') {
        item = {
          ...answer,
          content: [{
            ...answer.content[0],
            text: JSON.stringify({
              jsonrpc: '2.0',
              id: check.id,
              result: { items: [{
                threadId: 'synthetic-thread',
                tenantId: 'synthetic-tenant',
                title: 'Review the test report',
                next: 'Choose a reviewer',
              }] },
            }),
          }],
        }
      }
    }
    if (calls.length > 5) {
      response.writeHead(422).end()
      return
    }
    const id = 'resp_' + calls.length
    const events = [
      {
        type: 'response.created',
        response: { id, object: 'response', status: 'in_progress', output: [] },
      },
      {
        type: 'response.output_item.added',
        output_index: 0,
        item:
          item.type === 'function_call'
            ? { ...item, arguments: '' }
            : { ...item, content: [], status: 'in_progress' },
      },
      ...(item.type === 'message'
        ? [
            {
              type: 'response.output_text.delta',
              item_id: answer.id,
              output_index: 0,
              content_index: 0,
              delta: item.content[0].text,
            },
          ]
        : []),
      { type: 'response.output_item.done', output_index: 0, item },
      {
        type: 'response.completed',
        response: {
          id,
          object: 'response',
          status: 'completed',
          output: [item],
          usage: {
            input_tokens: 16,
            output_tokens: 12,
            total_tokens: 28,
            input_tokens_details: { cached_tokens: 0 },
            output_tokens_details: { reasoning_tokens: 0 },
          },
        },
      },
    ]
    response.writeHead(200, { 'Content-Type': 'text/event-stream' })
    response.end(
      events
        .map((event, i) => 'data: ' + JSON.stringify({ ...event, sequence_number: i }) + '\n\n')
        .join(''),
    )
  } catch (error) {
    response.writeHead(500).end()
    console.error(error.message)
  }
})
async function until(label, fn, ms = 12000) {
  const stop = Date.now() + ms
  let last
  while (Date.now() < stop) {
    try {
      last = await fn()
      if (last) return last
    } catch {}
    await delay(80)
  }
  throw new Error('Timed out waiting for ' + label)
}
async function connect() {
  const socket = net.createConnection(socketPath)
  await new Promise((resolve, reject) => {
    socket.once('connect', resolve)
    socket.once('error', reject)
  })
  let buffer = Buffer.alloc(0),
    pending
  socket.on('data', (part) => {
    buffer = Buffer.concat([buffer, part])
    if (buffer.length < 4 || buffer.length < 4 + buffer.readUInt32LE()) return
    const n = buffer.readUInt32LE()
    const value = JSON.parse(buffer.subarray(4, 4 + n))
    buffer = buffer.subarray(4 + n)
    const cb = pending
    pending = undefined
    cb?.(value)
  })
  socket.on('error', () => {})
  return {
    close: () => socket.destroy(),
    request: (action, extra = {}) =>
      new Promise((resolve, reject) => {
        const deadline = setTimeout(() => reject(new Error('No reply to ' + action)), 3500)
        pending = (value) => {
          clearTimeout(deadline)
          resolve(value)
        }
        const body = Buffer.from(JSON.stringify({ version: 1, action: { action, ...extra } }))
        const header = Buffer.alloc(4)
        header.writeUInt32LE(body.length)
        socket.write(Buffer.concat([header, body]))
      }),
  }
}

async function verifyCopiedRollout(id, profile, config) {
  const checkpoint = JSON.parse(fs.readFileSync(path.join(root, 'codex-sessions', `${id}.json`), 'utf8'))
  const originalHome = path.join(root, 'codex', profile)
  const original = fs.readdirSync(path.join(originalHome, 'sessions'), {recursive: true, withFileTypes: true})
    .find(entry => entry.isFile() && entry.name.endsWith(`-${checkpoint.thread}.jsonl`))
  assert(original, 'the installed Codex saved a rollout for the exercised conversation')
  const home = path.join(root, 'copied-codex-fixture')
  const folder = path.join(home, 'togle-imports', String(id))
  fs.mkdirSync(folder, {recursive: true})
  fs.writeFileSync(path.join(home, 'config.toml'), config)
  const copied = path.join(folder, original.name)
  const date = /^rollout-(\d{4})-(\d{2})-(\d{2})T/.exec(original.name)
  assert(date, 'the original Codex rollout filename contains its session date')
  const installed = path.join(home, 'sessions', ...date.slice(1), original.name)
  fs.copyFileSync(path.join(original.parentPath, original.name), copied)
  const env = {...process.env, CODEX_HOME: home}
  for (const name of Object.keys(env)) {
    if (/^(OPENAI_|CODEX_|CHATGPT_)/i.test(name) && name !== 'CODEX_HOME') delete env[name]
  }
  const peer = cp.spawn(codex, ['app-server', '--listen', 'stdio://'], {
    env, cwd: project, windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'],
  })
  const exit = new Promise(resolve => {
    peer.once('exit', resolve)
    peer.once('error', resolve)
  })
  peer.stdin.on('error', () => {})
  const replies = new Map()
  const lines = createInterface({input: peer.stdout})
  lines.on('line', line => {
    const packet = JSON.parse(line)
    if (packet.id !== undefined && !packet.method) replies.set(packet.id, packet)
  })
  const send = packet => peer.stdin.write(JSON.stringify(packet) + '\n')
  try {
    send({id: 1, method: 'initialize', params: {
      clientInfo: {name: 'togle_native_replay', version: '0.1.0'}, capabilities: {experimentalApi: true},
    }})
    const ready = await until('the real Codex copy reader starts', () => replies.get(1))
    assert(ready.result, JSON.stringify(ready.error))
    send({method: 'initialized'})
    fs.mkdirSync(path.dirname(installed), {recursive: true})
    fs.copyFileSync(copied, installed, fs.constants.COPYFILE_EXCL)
    send({id: 2, method: 'thread/resume', params: {
      threadId: checkpoint.thread, cwd: project, approvalPolicy: 'on-request', sandbox: 'read-only',
    }})
    const result = await until('real Codex loads the copied rollout', () => replies.get(2))
    assert.equal(result.result?.thread?.id, checkpoint.thread, JSON.stringify(result.error))
    assert.equal(fs.realpathSync.native(result.result.thread.path), fs.realpathSync.native(installed))
    assert(JSON.stringify(result.result.thread.turns).includes('I received your test answer.'))
    assert.equal(calls.length, 5, 'resuming a copied rollout did not send another prompt')
  } finally {
    lines.close()
    peer.kill()
    await exit
  }
}

async function checkServiceProfiles(client, profileId) {
  const findJob = async id => (await client.request('scheduled_jobs')).data.jobs.find(job => job.id === id)
  const connect = (profile, recurring) => client.request('connect_service', {service: 'calendar', profile, folder: project, recurring})
  const jobs = {}
  for (const provider of ['hermes', 'claude']) {
    const key = `${provider}:${profileId}`
    const recurring = provider === 'hermes'
    const started = await connect(key, recurring)
    assert.equal(started.result, 'service_connected', JSON.stringify(started))
    const job = await until(`${provider} checks the calendar`, async () => {
      const row = await findJob(started.data.job)
      return row?.latest && !['starting', 'working'].includes(row.latest.state) && row
    })
    assert.equal(job.latest.state, 'finished', JSON.stringify(job.latest))
    assert.equal(job.enabled, recurring)
    assert.equal(job.schedule.profile, key)
    const report = (await client.request('service_reports', {job: job.id})).data[0]
    assert.equal(report.rows.events.length, 24)
    assert.equal(report.rows.events[0].title.split(' ')[0], provider)
    assert.equal((await client.request('list')).data.find(row => row.id === job.latest.session).background_job, job.id)
    assert.equal((await connect(key, recurring)).result, 'error')
    jobs[provider] = job
  }
  assert.notEqual(jobs.hermes.id, jobs.claude.id)
  assert.equal(calls.length, 5, 'checking ACP profiles must not dispatch the similarly named Codex profile')
  return jobs
}

async function verifyGeniIsolation(config) {
  const home = path.join(root, 'geni-fixture')
  fs.mkdirSync(home)
  fs.writeFileSync(path.join(home, 'config.toml'), config)
  const env = {...process.env, CODEX_HOME: home}
  for (const variable of ['OPENAI_API_KEY', 'CODEX_API_KEY', 'OPENAI_BASE_URL']) delete env[variable]
  const child = cp.spawn(codex, ['app-server', '--listen', 'stdio://'], {
    cwd: home, env, windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'],
  })
  const exited = new Promise(resolve => child.once('close', resolve))
  try {
    await new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error('No isolated Codex thread response')), 10_000)
      const finish = (error) => {
        clearTimeout(timeout)
        if (error) reject(error)
        else resolve()
      }
      const send = (body) => child.stdin.write(JSON.stringify(body) + '\n')
      child.once('error', finish)
      createInterface({input: child.stdout}).on('line', line => {
        try {
          const reply = JSON.parse(line)
          if (reply.id === 1) {
            assert(reply.result, 'Codex did not initialize')
            send({method: 'initialized'})
            send({id: 3, method: 'thread/start', params: {
              cwd: home, ephemeral: true, isolatedDynamicTools: true, approvalPolicy: 'never',
              sandbox: 'read-only', environments: [], dynamicTools: [],
              baseInstructions: 'This is a disposable Togle Geni fixture.',
              developerInstructions: 'The fixture checks thread creation only.',
            }})
          }
          if (reply.id === 3) {
            assert.equal(reply.result?.isolatedDynamicTools, true, reply.error?.message)
            assert.equal(reply.result?.approvalPolicy, 'never')
            finish()
          }
        } catch (error) { finish(error) }
      })
      send({id: 1, method: 'initialize', params: {
        clientInfo: {name: 'togle_native_test', title: 'Togle Native Test', version: '0.1.0'},
        capabilities: {experimentalApi: true},
      }})
    })
    console.log('The installed Codex accepted an isolated Geni thread with no inherited tools.')
  } finally {
    child.kill()
    await exited
  }
}

async function run() {
  assert(codex, 'Codex fixture executable required')
  fs.mkdirSync(project, { recursive: true })
  fs.writeFileSync(imagePath, Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  ))
  await new Promise((resolve) => httpServer.listen(0, '127.0.0.1', resolve))
  const config = [
      'model = "gpt-5.1-codex"',
      'model_provider = "native_fixture"',
      'approval_policy = "on-request"',
      'sandbox_mode = "read-only"',
      '[features]',
      'default_mode_request_user_input = true',
      '[model_providers.native_fixture]',
      'name = "Native fixture"',
      'base_url = "http://127.0.0.1:' + httpServer.address().port + '/v1"',
      'wire_api = "responses"',
      'supports_websockets = false',
      'request_max_retries = 0',
      'stream_max_retries = 0',
      '',
    ].join('\n')
  await verifyGeniIsolation(config)
  const claudeFixture = path.join(project, 'claude-acp.cjs')
  const claudeCommand = path.join(project, win ? 'claude-acp.cmd' : 'claude-acp')
  fs.writeFileSync(claudeFixture, `
    const assert = require('node:assert/strict')
    const path = require('node:path')
    assert.equal(process.cwd(), ${JSON.stringify(project)})
    assert.equal(process.env.CLAUDE_CONFIG_DIR, path.join(${JSON.stringify(root)}, 'claude', 'profile-1'))
    assert.equal(process.env.ANTHROPIC_API_KEY, undefined)
    process.env.TOGLE_ACP_FIXTURE_PROFILE = 'claude'
    require(${JSON.stringify(path.resolve('native/tests/acp-fixture.cjs'))})
  `)
  const shQuote = value => "'" + value.replaceAll("'", "'\\''") + "'"
  fs.writeFileSync(claudeCommand, win
    ? `@echo off\r\n"${process.execPath}" "${claudeFixture}"\r\n`
    : `#!/bin/sh\nexec ${shQuote(process.execPath)} ${shQuote(claudeFixture)}\n`, {mode: 0o700})
  const startHost = () => cp.spawn(hostExe, [endpoint, 'serve'], {
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'inherit'],
    env: { ...process.env, TOGLE_NATIVE_DEV_DATA: root, CODEX_HOME: path.join(root, 'ambient-home'),
      TOGLE_NATIVE_HERMES: process.execPath, TOGLE_NATIVE_CLAUDE_ACP: claudeCommand,
      OPENROUTER_API_KEY: 'ambient-fixture-key', ANTHROPIC_API_KEY: 'ambient-fixture-key' },
  })
  let host = startHost()
  let exited = new Promise((resolve) => host.once('exit', resolve))
  let first, second, id, pid, realTerminalPid, splitId
  try {
    first = await until('Native Dev IPC', connect)
    const listProfiles = async () => {
      const setup = await first.request('local_setup')
      assert.equal(setup.result, 'local_setup', JSON.stringify(setup))
      return setup.data.profiles
    }
    assert.equal((await listProfiles()).length, 0)
    const save = async (name, id) => {
      const reply = await first.request('save_profile', { provider: 'codex', name, id })
      assert.equal(reply.result, 'profile', JSON.stringify(reply))
      return reply.data
    }
    const personal = await save('Personal')
    assert.equal((await listProfiles()).length, 1)
    const company = await save('Work')
    const renamed = await save('Company', company.id)
    assert.equal(renamed.id, company.id)
    assert.deepEqual((await listProfiles()).map(({ name }) => name), ['Company', 'Personal'])
    for (const profile of [personal, company]) {
      fs.writeFileSync(path.join(root, 'codex', profile.id, 'config.toml'), config)
    }
    const geniConnection = await first.request('geni_connection')
    if (geniConnection.data?.available) {
      const selected = await first.request('use_geni_profile', {profile: company.id})
      assert.equal(selected.result, 'geni_connection', JSON.stringify(selected))
      assert.equal(selected.data.profile, company.id)
      const messages = [{user: true, text: 'Only a signed-in subscription should receive this fixture.'}]
      assert.equal((await first.request('ask_geni', {messages, context: 'replaced-connection'})).result, 'error')
      const submitted = await first.request('ask_geni', {messages, context: selected.data.context})
      assert.equal(submitted.result, 'geni_ticket', JSON.stringify(submitted))
      const rejected = await until('Geni to verify the Codex account', async () => {
        const reply = await first.request('geni_answer', {ticket: submitted.data})
        return reply.result !== 'geni_pending' && reply
      })
      assert.equal(rejected.result, 'error', JSON.stringify(rejected))
      assert.match(rejected.data, /selected Codex subscription/)
      assert.equal(calls.length, 0)
    }
    const started = await first.request('launch_profile', {
      provider: 'codex',
      id: personal.id,
      folder: project,
    })
    assert.equal(started.result, 'started', JSON.stringify(started))
    assert.equal(started.data.label, 'Codex · Personal')
    const other = await first.request('launch_profile', {
      provider: 'codex',
      id: company.id,
      folder: project,
    })
    assert.equal(other.result, 'started', JSON.stringify(other))
    assert.equal(other.data.label, 'Codex · Company')
    assert.notEqual(other.data.pid, started.data.pid, 'profiles share an app-server process')
    assert.equal(other.data.folder, started.data.folder)
    id = started.data.id
    pid = started.data.pid
    const fetchChat = (client) =>
      client.request('codex_chat', { session: id }).then((reply) => reply.data)
    await until('Codex Chat ready', async () => {
      const value = await fetchChat(first)
      return value?.ready
    })
    const attachment = await first.request('add_codex_image', {
      session: id,
      source: imagePath,
      version: 0,
    })
    assert.equal(attachment.result, 'draft', JSON.stringify(attachment))
    assert.equal(attachment.data.images[0].name, 'sample.png')
    const send = await first.request('codex_send', {
      session: id,
      text: 'Use the test project. Ask which project first.',
      draft_version: attachment.data.version,
    })
    assert.equal(send.result, 'queued', JSON.stringify(send))
    let snapshot
    await until('structured question', async () => {
      snapshot = await fetchChat(first)
      return snapshot?.pending?.length === 1
    })
    assert.equal(snapshot.working, true)
    assert.equal((await first.request('list')).data.find((session) => session.id === id).waiting, 1)
    assert.equal(snapshot.pending[0].prompt.questions[0].text, testQuestion.question)
    const request = snapshot.pending[0].id
    const unread = await first.request('attention')
    assert.equal(unread.result, 'attention')
    assert.equal(unread.data.length, 1)
    assert.equal(unread.data[0].label, 'Codex · Personal')
    assert.equal(unread.data[0].unread, true)
    assert.equal((await first.request('read_attention', { ids: [{ session: id, request }] })).result, 'ok')
    const draft = await first.request('codex_draft', {
      session: id,
      text: 'Leave this unsent',
      version: snapshot.draft.version,
    })
    assert.equal(draft.result, 'draft')
    const task = await first.request('save_task', {title: 'Fixture follow-up', notes: '', done: false})
    assert.equal(task.result, 'task')
    const linked = await first.request('link_task_session', {
      task: task.data.id, version: task.data.version, session: id, linked: true
    })
    assert.equal(linked.result, 'task', JSON.stringify(linked))
    assert.deepEqual(linked.data.sessions, [id])
    const firstTerminal = await first.request('open_codex_terminal', { session: id })
    assert.equal(firstTerminal.result, 'started')
    realTerminalPid = firstTerminal.data.pid
    const opened = await first.request('open_shell', { parent: id })
    assert.equal(opened.result, 'started')
    assert.equal(opened.data.folder, project)
    splitId = opened.data.id
    first.close()
    second = await connect()
    const reopened = await fetchChat(second)
    assert.equal(reopened.draft.text, 'Leave this unsent')
    assert.equal(reopened.pending[0].id, request)
    const reviewed = await second.request('attention')
    assert.equal(reviewed.data.length, 1)
    assert.deepEqual(reviewed.data[0].id, { session: id, request })
    assert.equal(reviewed.data[0].unread, false)
    const terminal = await second.request('open_codex_terminal', { session: id })
    assert.equal(terminal.result, 'started', JSON.stringify(terminal))
    assert.equal(terminal.data.pid, realTerminalPid)
    const existing = await second.request('list')
    assert(
      existing.data.some((session) => session.id === splitId && session.parent === id && !session.ended),
    )
    assert.equal((await second.request('acquire', { session: splitId })).result, 'acquired')
    assert.equal(
      (await second.request('input', { session: splitId, sequence: 0, bytes: [101, 120, 105, 116, 13] }))
        .result,
      'queued',
    )
    await until('project shell exit', async () => {
      const reply = await second.request('list')
      return reply.data.some((session) => session.id === splitId && session.ended)
    })
    const screen = await until(
      'Codex terminal showing question',
      async () => {
        const reply = await second.request('read', { session: id, after: 0 })
        if (reply.result !== 'output') return
        const display = Buffer.from(reply.data.bytes).toString()
        return display.includes('state=blocked:app=codex:kind=question') ? display : null
      },
      10500,
    )
    assert(screen)
    const reply = await second.request('codex_answer', {
      session: id,
      request,
      answers: [['choice', 'Company']],
    })
    assert.equal(reply.result, 'queued', JSON.stringify(reply))
    const repeat = await second.request('codex_answer', {
      session: id,
      request,
      answers: [['choice', 'Personal']],
    })
    assert.equal(repeat.result, 'error')
    const done = await until('the answer and delivery receipt were recorded', async () => {
      const state = await fetchChat(second)
      return state?.queued?.length === 0 &&
        state.messages.some((message) => message.text === 'I received your test answer.')
        ? state
        : false
    })
    assert.equal(done.pending.length, 0)
    assert.deepEqual((await second.request('attention')).data, [])
    assert.equal((await second.request('list')).data.find((session) => session.id === id).waiting, 0)
    assert.equal(calls.length, 2)
    assert(JSON.stringify(calls[0]).includes('data:image/png;base64,'), 'image did not reach the model')
    assert(done.messages.some((message) => message.images?.[0]?.name === 'sample.png'))
    assert(
      JSON.stringify(calls[1]).includes('Company'),
      'selected answer was absent from the second model request',
    )
    const day = new Date(Date.now() + 86_400_000).toISOString().slice(0, 10)
    const scheduled = await second.request('save_scheduled_job', {
      schedule: {
        title: 'Read the fixture report',
        instructions: 'Read the fixture report without modifying it.',
        profile: company.id,
        folder: project,
        first_day: day,
        time: '09:00',
        timezone: 'UTC',
        repeat: 'once',
      },
    })
    assert.equal(scheduled.result, 'scheduled_job', JSON.stringify(scheduled))
    const command = { id: scheduled.data.id, version: scheduled.data.version }
    const run = await second.request('run_scheduled_job', command)
    assert.equal(run.result, 'job_run', JSON.stringify(run))
    assert.equal((await second.request('run_scheduled_job', command)).result, 'error')
    const finished = await until('the scheduled job ran once in its own session', async () => {
      const report = await second.request('scheduled_jobs')
      const job = report.data?.jobs?.find((job) => job.id === command.id)
      return job?.latest?.state === 'finished' && job
    })
    assert.notEqual(finished.latest.session, id)
    assert.notEqual(finished.latest.session, other.data.id)
    assert.equal(calls.length, 3)
    assert(JSON.stringify(calls[2]).includes('Read the fixture report without modifying it.'))
    const setup = { service: 'email', profile: company.id, folder: project, recurring: true }
    const inbox = await second.request('connect_service', setup)
    assert.equal(inbox.result, 'service_connected', JSON.stringify(inbox))
    assert.equal((await second.request('connect_service', setup)).result, 'error')
    const report = await until('validated inbox report', async () => {
      const reply = await second.request('service_reports', { job: inbox.data.job })
      return reply.data?.[0]
    })
    const checkJobs = (await second.request('scheduled_jobs')).data.jobs
    const checkedInbox = checkJobs.find(job => job.id === inbox.data.job)
    assert.equal(checkedInbox.schedule.profile, company.id)
    assert.equal(checkedInbox.enabled, true)
    assert(!checkedInbox.enable_on_success)
    assert.equal(calls.length, 4)
    assert.equal(report.rows.items[0].title, 'Review the test report')
    assert.equal(report.rows.items[0].next, 'Choose a reviewer')
    const meeting = await second.request('save_meeting', { title: 'Fixture planning' })
    assert.equal(meeting.result, 'meeting', JSON.stringify(meeting))
    const sources = await second.request('meeting_sources')
    assert.equal(sources.result, 'meeting_sources', JSON.stringify(sources))
    const sourceIds = [
      { kind: 'agent', id },
      { kind: 'inbox', id: inbox.data.job },
    ]
    assert(sourceIds.every((source) => sources.data.some(({ id }) => (
      id.kind === source.kind && id.id === source.id
    ))))
    const selected = await second.request('set_meeting_sources', {
      id: meeting.data.id, version: meeting.data.version, sources: sourceIds,
    })
    assert.equal(selected.result, 'meeting', JSON.stringify(selected))
    const prep = await second.request('prepare_meeting', {
      id: meeting.data.id, version: selected.data.version,
      profile: scheduled.data.schedule.profile, folder: scheduled.data.schedule.folder,
    })
    assert.equal(prep.result, 'job_run', JSON.stringify(prep))
    const prepared = await until('meeting preparation', async () => {
      const detail = await second.request('meeting', { id: meeting.data.id })
      return detail.data?.preparation && detail.data
    })
    assert.equal(prepared.sources.length, 2)
    assert.equal(calls.length, 5)
    assert(JSON.stringify(calls[4]).includes('Review the test report'))
    const audio = await second.request('meeting_audio', { id: meeting.data.id })
    assert.equal(audio.result, 'meeting_audio')
    assert.equal(audio.data.capturing, false)
    assert.equal((await second.request('pause_meeting_capture', {
      id: meeting.data.id, paused: false,
    })).result, 'error')
    assert.equal((await second.request('acquire', { session: id })).result, 'acquired')
    assert.equal((await second.request('stop', { session: id })).result, 'ok')
    realTerminalPid = undefined
    await until('idle host shutdown', async () => (await second.request('shutdown')).result === 'ok')
    second.close()
    assert.equal(await exited, 0)
    await verifyCopiedRollout(id, personal.id, config)
    host = startHost()
    exited = new Promise((resolve) => host.once('exit', resolve))
    second = await until('restarted Native Dev IPC', connect)
    const recovered = await fetchChat(second)
    assert.equal(recovered.draft.text, 'Leave this unsent')
    assert.deepEqual((await second.request('tasks')).data.find((item) => item.id === task.data.id).sessions, [id])
    assert.equal(recovered.disconnected, true)
    assert.equal((await second.request('resume_codex', { session: id })).result, 'error')
    assert.equal(calls.length, 5, 'a saved session replayed model input')
    const restoredMeeting = await second.request('meeting', { id: meeting.data.id })
    assert.equal(restoredMeeting.data.preparation, prepared.preparation)
    const external = await second.request('start_acp', {
      program: process.execPath, args: [path.resolve('native/tests/acp-fixture.cjs')], folder: project,
    })
    assert.equal(external.result, 'started', JSON.stringify(external))
    const externalId = external.data.id
    const acpChat = () => second.request('codex_chat', {session: externalId}).then(reply => reply.data)
    await until('ACP initialization', async () => (await acpChat())?.ready)
    assert.equal((await second.request('codex_send', {session: externalId, text: 'Check the ACP fixture'})).result, 'queued')
    const acp = await until('ACP permission request', async () => {
      const chat = await acpChat()
      return chat?.pending.length > 0 && chat
    })
    assert.equal(acp.working, true)
    assert.equal(acp.pending[0].prompt.command, 'echo ACP fixture')
    const permit = {session: externalId, request: acp.pending[0].id, allow: true}
    assert.equal((await second.request('codex_decide', permit)).result, 'queued')
    assert.equal((await second.request('codex_decide', permit)).result, 'error')
    await until('ACP turn completes', async () => {
      const chat = await acpChat()
      return !chat?.working && chat?.messages.some(message => message.text.includes('Approved once.'))
    })
    const currentSources = await second.request('meeting_sources')
    assert.equal(currentSources.result, 'meeting_sources')
    assert(currentSources.data.some(source => source.id.kind === 'agent' && source.id.id === externalId))
    assert.equal((await second.request('stop_acp', {session: externalId})).result, 'ok')
    await until('the unnamed ACP session stops', async () => (await acpChat()).disconnected)
    assert.equal((await second.request('resume_acp', {session: externalId})).result, 'error')
    const hermes = await second.request('save_profile', {provider: 'hermes', name: 'Hermes fixture'})
    assert.equal(hermes.result, 'profile', JSON.stringify(hermes))
    const expectedHome = path.join(root, 'hermes', hermes.data.id)
    fs.writeFileSync(path.join(project, 'acp'), `
      const assert = require('node:assert/strict')
      const fs = require('node:fs')
      assert.equal(fs.realpathSync(process.cwd()), fs.realpathSync(${JSON.stringify(project)}))
      assert.equal(fs.realpathSync(process.env.HERMES_HOME), fs.realpathSync(${JSON.stringify(expectedHome)}))
      assert.equal(process.env.OPENROUTER_API_KEY, undefined)
      process.env.TOGLE_ACP_FIXTURE_PROFILE = 'hermes'
      require(${JSON.stringify(path.resolve('native/tests/acp-fixture.cjs'))})
    `)
    const named = await second.request('launch_profile_chat', {provider: 'hermes', id: hermes.data.id, folder: project})
    assert.equal(named.result, 'started', JSON.stringify(named))
    assert.equal(named.data.label, 'Hermes · Hermes fixture')
    await until('named ACP profile initializes inside its project', async () => {
      return (await second.request('codex_chat', {session: named.data.id})).data?.ready
    })
    assert.equal((await second.request('sign_in_profile', {provider: 'hermes', id: hermes.data.id})).result, 'error')
    const claude = await second.request('save_profile', {provider: 'claude', name: 'Claude fixture'})
    assert.equal(claude.result, 'profile', JSON.stringify(claude))
    assert.equal(hermes.data.id, personal.id)
    assert.equal(claude.data.id, personal.id)
    const namedClaude = await second.request('launch_profile_chat', {provider: 'claude', id: claude.data.id, folder: project})
    assert.equal(namedClaude.result, 'started', JSON.stringify(namedClaude))
    const restoreCases = []
    const readAcp = async session => (await second.request('codex_chat', {session})).data
    for (const [profile, session] of [['hermes', named.data.id], ['claude', namedClaude.data.id]]) {
      await until(`${profile} is ready for Chat`, async () => (await readAcp(session)).ready)
      assert.equal((await second.request('codex_send', {session, text: `Follow up with ${profile}`})).result, 'queued')
      const prompt = await until(`${profile} asks for a decision`, async () => (await readAcp(session)).pending[0])
      assert.equal((await second.request('codex_decide', {session, request: prompt.id, allow: false})).result, 'queued')
      await until(`${profile} records the answer`, async () => {
        const chat = await readAcp(session)
        return !chat.working && chat.messages.some(message => message.text.includes('Denied.'))
      })
      const draft = await second.request('codex_draft', {
        session, text: `Draft for ${profile}`, version: (await readAcp(session)).draft.version,
      })
      assert.equal(draft.result, 'draft', JSON.stringify(draft))
      assert.equal((await second.request('stop_acp', {session})).result, 'ok')
      const saved = await until(`${profile} stops and remains resumable`, async () => {
        const chat = await readAcp(session)
        return chat.disconnected && chat.can_resume && chat
      })
      const archive = JSON.parse(fs.readFileSync(path.join(root, 'acp-conversations', `${session}.json`), 'utf8'))
      restoreCases.push({profile, session, prompt, saved, thread: archive.resume.thread})
    }
    const connected = await checkServiceProfiles(second, personal.id)

    const scheduleReport = (await second.request('scheduled_jobs')).data
    const tomorrow = new Date(Date.parse(`${scheduleReport.today}T12:00:00Z`) + 86400_000).toISOString().slice(0, 10)
    const queuedJob = await second.request('save_scheduled_job', {schedule: {
      title: 'Review a scheduled command', instructions: 'Check the ACP background fixture',
      profile: `hermes:${hermes.data.id}`, folder: project, first_day: tomorrow, time: '09:00',
      timezone: scheduleReport.timezone, repeat: 'once',
    }})
    assert.equal(queuedJob.result, 'scheduled_job', JSON.stringify(queuedJob))
    const taskRun = await second.request('run_scheduled_job', {id: queuedJob.data.id, version: queuedJob.data.version})
    assert.equal(taskRun.result, 'job_run', JSON.stringify(taskRun))
    const humanReview = await until('the background task is waiting for a human decision', async () => {
      return (await second.request('codex_chat', {session: taskRun.data.session})).data.pending[0]
    })
    await delay(350)
    assert.equal((await second.request('codex_chat', {session: taskRun.data.session})).data.pending[0].id, humanReview.id)
    const reject = {session: taskRun.data.session, request: humanReview.id, allow: false}
    assert.equal((await second.request('codex_decide', reject)).result, 'queued')
    assert.equal((await second.request('codex_decide', reject)).result, 'error')
    await until('the scheduled task recorded the human denial', async () => {
      const chat = (await second.request('codex_chat', {session: taskRun.data.session})).data
      return !chat.working && chat.messages.some(message => message.text.includes('Denied.'))
    })

    fs.writeFileSync(path.join(project, 'claude-partial-report'), '')
    const retry = await second.request('run_scheduled_job', {id: connected.claude.id, version: connected.claude.version})
    assert.equal(retry.result, 'job_run', JSON.stringify(retry))
    await until('an incomplete Claude response is marked failed', async () => {
      const jobs = (await second.request('scheduled_jobs')).data.jobs
      const job = jobs.find(row => row.id === connected.claude.id)
      return job?.latest?.id === retry.data.id && job.latest.state === 'failed'
    })
    const priorReport = (await second.request('service_reports', {job: connected.claude.id})).data[0]
    assert.equal(priorReport.rows.events.length, 24)
    fs.unlinkSync(path.join(project, 'claude-partial-report'))
    const meetingDetail = await second.request('meeting', {id: meeting.data.id})
    const prepareWithHermes = await second.request('prepare_meeting', {
      id: meeting.data.id, version: meetingDetail.data.version, profile: `hermes:${hermes.data.id}`, folder: project,
    })
    assert.equal(prepareWithHermes.result, 'job_run', JSON.stringify(prepareWithHermes))
    await until('Hermes prepares the meeting with the selected sources', async () => {
      const result = await second.request('meeting', {id: meeting.data.id})
      return result.data?.preparation === 'Fixture agenda prepared by hermes.' && result.data.sources.length === 2
    })

    const ledger = path.join(project, 'acp-service-runs.jsonl')
    const runs = () => fs.readFileSync(ledger, 'utf8').trim().split('\n').map(line => JSON.parse(line))
    assert.deepEqual(runs().map(run => run.provider), ['hermes', 'claude', 'claude'])
    await until('idle host stops before advancing the isolated fixture schedule', async () => (await second.request('shutdown')).result === 'ok')
    second.close()
    assert.equal(await exited, 0)
    const copyPath = path.join(root, 'workspace.json')
    const workspace = JSON.parse(fs.readFileSync(copyPath, 'utf8'))
    const recurring = workspace.jobs.find(job => job.id === connected.hermes.id)
    assert.equal(recurring.enabled, true)
    recurring.next_at = Math.floor(Date.now() / 1000) - 1
    fs.writeFileSync(copyPath, JSON.stringify(workspace))
    host = startHost()
    exited = new Promise(resolve => host.once('exit', resolve))
    second = await until('the isolated recurring host starts', connect)
    const occurrence = await until('Hermes checks its own recurring calendar', async () => {
      const jobs = (await second.request('scheduled_jobs')).data.jobs
      const job = jobs.find(row => row.id === recurring.id)
      return job?.latest?.id !== connected.hermes.latest.id && job?.latest?.state === 'finished' && job
    })
    assert(occurrence.next_at > Math.floor(Date.now() / 1000))
    assert.deepEqual(runs().map(run => run.provider), ['hermes', 'claude', 'claude', 'hermes'])
    assert.equal(new Set(runs().map(run => run.id)).size, 4)
    await until('idle host stops after the occurrence is recorded', async () => (await second.request('shutdown')).result === 'ok')
    second.close()
    assert.equal(await exited, 0)
    host = startHost()
    exited = new Promise(resolve => host.once('exit', resolve))
    second = await until('the completed occurrence is recovered', connect)
    await delay(550)
    const recoveredOccurrence = (await second.request('scheduled_jobs')).data.jobs.find(job => job.id === recurring.id)
    assert.equal(recoveredOccurrence.latest.id, occurrence.latest.id)
    assert.equal(recoveredOccurrence.latest.state, 'finished')
    assert.equal(runs().length, 4)
    assert.equal(calls.length, 5)
    const restores = path.join(project, 'acp-restores.jsonl')
    assert.equal(fs.existsSync(restores), false)
    for (const {profile, session, prompt, saved} of restoreCases) {
      assert.equal((await second.request('list')).data.find(row => row.id === session).can_resume, true)
      assert.equal((await readAcp(session)).can_resume, true)
      const restored = await second.request('resume_acp', {session})
      assert.equal(restored.result, 'started', JSON.stringify(restored))
      assert.equal(restored.data.id, session)
      assert.equal((await second.request('resume_acp', {session})).data.id, session)
      const chat = await until(`${profile} reopens its saved Chat`, async () => {
        const view = await readAcp(session)
        assert.equal(view.disconnected, false, view.notice)
        return view.ready && view
      })
      assert.equal(chat.can_resume, false)
      assert.deepEqual(chat.messages, saved.messages)
      assert.deepEqual(chat.draft, saved.draft)
      assert.equal((await second.request('codex_send', {session, text: `Resume ${profile}`})).result, 'queued')
      const newPrompt = await until(`${profile} requests a new decision`, async () => (await readAcp(session)).pending[0])
      assert.notEqual(newPrompt.id, prompt.id)
      assert.equal((await second.request('codex_decide', {session, request: prompt.id, allow: true})).result, 'error')
      assert.equal((await second.request('codex_decide', {session, request: newPrompt.id, allow: false})).result, 'queued')
      await until(`${profile} finishes the resumed turn`, async () => !(await readAcp(session)).working)
      assert.equal((await second.request('stop_acp', {session})).result, 'ok')
      const archived = await until(`${profile} stops again`, async () => {
        const view = await readAcp(session)
        return view.disconnected && view
      })
      assert(archived.can_resume)
      if (profile === 'hermes') {
        const missing = path.join(project, 'hermes-original-missing')
        fs.writeFileSync(missing, '')
        assert.equal((await second.request('resume_acp', {session})).result, 'started')
        const unavailable = await until('Hermes keeps saved Chat when the original thread is missing', async () => {
          const view = await readAcp(session)
          assert.equal(view.ready, false)
          return view.disconnected && view
        })
        assert.match(unavailable.notice, /could not reopen the original conversation/i)
        assert.deepEqual(unavailable.messages, archived.messages)
        assert.deepEqual(unavailable.draft, archived.draft)
        fs.unlinkSync(missing)
      }
      const settings = profile === 'claude' ? 'settings.json' : 'config.yaml'
      fs.writeFileSync(path.join(root, profile, personal.id, settings), 'fixture changed settings')
      const refused = await second.request('resume_acp', {session})
      assert.equal(refused.result, 'error', JSON.stringify(refused))
      assert.match(refused.data, /original profile setup changed/i)
      const retained = await readAcp(session)
      assert.equal(retained.can_resume, false)
      assert.deepEqual(retained.messages, archived.messages)
    }
    assert.deepEqual(fs.readFileSync(restores, 'utf8').trim().split('\n').map(line => JSON.parse(line)),
      restoreCases.flatMap(({profile, thread}) => {
        const load = {profile, method: 'session/load', sessionId: thread}
        return profile === 'hermes' ? [load, load] : [load]
      }))
    console.log(
      'Two named profiles started independently in the same project. Codex received the attached image, restored the waiting question, draft and terminal after reconnect, and accepted one answer.',
    )
    console.log('Run now used the Company profile in a separate background session and rejected the duplicate request.')
    console.log('The background inbox check published only the report with its matching request ID.')
    console.log('Meeting preparation used both selected sources and survived host restart. The microphone remained off.')
    console.log('The restarted host recovered the draft and refused to resume an unverified account.')
    console.log('The installed Codex discovered the copied rollout in the isolated profile and kept its original thread ID without sending a prompt.')
    console.log('The ACP fixture opened in the requested folder and delivered one structured approval.')
    console.log('The named Hermes ACP fixture kept its project, profile directory and isolated provider environment.')
    console.log('Named Claude and Hermes conversations reopened by their original thread ID after restart, retained Chat and draft, and rejected stale approvals and changed settings.')
    console.log('Claude and Hermes checked separate calendars with the same profile ID. An incomplete turn kept the previously verified report.')
    console.log('Hermes prepared the meeting and ran its recurring calendar check once across two host restarts.')
    console.log('A scheduled task used its Hermes profile and waited for one human command decision.')
  } catch (error) {
    console.error(
      'Scripted model calls',
      calls.length,
      'request_user_input tool present',
      toolsSeen[0]?.includes('request_user_input'),
    )
    throw error
  } finally {
    first?.close()
    second?.close()
    const cleanup = await connect().catch(() => null)
    if (cleanup) {
      if (splitId) {
        const acquired = await cleanup.request('acquire', { session: splitId }).catch(() => null)
        if (acquired?.result === 'acquired')
          await cleanup.request('stop', { session: splitId }).catch(() => null)
      }
      if (realTerminalPid) {
        const acquired = await cleanup.request('acquire', { session: id }).catch(() => null)
        if (acquired?.result === 'acquired')
          await cleanup.request('stop', { session: id }).catch(() => null)
      }
      let done = false
      for (let i = 0; i < 8 && !done; i++) {
        const reply = await cleanup.request('shutdown').catch(() => null)
        done = reply?.result === 'ok'
        if (!done && i === 3 && pid) {
          try {
            process.kill(pid)
          } catch {}
        }
        if (!done) await delay(100)
      }
      cleanup.close()
    }
    const stopped = await Promise.race([exited, delay(1200).then(() => false)])
    if (stopped === false) {
      try {
        host.kill()
      } catch {}
    }
    httpServer.closeAllConnections()
    await new Promise((resolve) => httpServer.close(resolve))
  }
}
run()
  .catch((error) => {
    console.error(error.stack)
    process.exitCode = 1
  })
  .finally(async () => {
    const resolved = fs.realpathSync(root)
    assert.equal(path.dirname(resolved), base)
    assert(path.basename(resolved).startsWith('tg-'))
    await fs.promises.rm(resolved, { recursive: true, force: true, maxRetries: 8, retryDelay: 400 })
  })
