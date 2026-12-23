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
const builtHost = process.env.TOGLE_NATIVE_TEST_HOST ??
  path.resolve('native/target/debug/togle-native-host' + (win ? '.exe' : ''))
const codex = process.env.TOGLE_NATIVE_CODEX
const calls = []
const siblingInput = 'Only the other terminal sees this'
const siblingAnswer = 'Reply for the other terminal'
let siblingCalls = 0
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
    // A direct Codex TUI may request a conversation title with no tools.
    const titleRequest = data.tools?.length === 0
    const sibling = !titleRequest && data.input.some(entry => entry.role === 'user' &&
      entry.content?.some(part => part.text === siblingInput))
    if (sibling) siblingCalls++
    if (!titleRequest && !sibling) {
      calls.push(data.input)
      toolsSeen.push(data.tools?.map((tool) => tool.name).filter(Boolean))
    }
    let item = titleRequest ? { ...answer, content: [{ ...answer.content[0], text: 'Fixture project' }] }
      : sibling ? { ...answer, content: [{ ...answer.content[0], text: siblingAnswer }] }
      : calls.length === 1 ? call : answer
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

async function checkServiceProfiles(client, profileId) {
  const findJob = async id => (await client.request('scheduled_jobs')).data.jobs.find(job => job.id === id)
  const connect = (profile, recurring) => client.request('connect_service', {service: 'calendar', profile, folder: project, recurring})
  const jobs = {}
  for (const provider of ['hermes', 'claude']) {
    const key = `${provider}:${profileId}`
    const initial = (await client.request('list')).data.map(row => row.id)
    const recurring = await connect(key, true)
    assert.equal(recurring.result, 'error')
    assert.match(recurring.data, /verified allowance/)
    const started = await connect(key, false)
    assert.equal(started.result, 'service_connected', JSON.stringify(started))
    const job = await until(`${provider} checks the calendar`, async () => {
      const row = await findJob(started.data.job)
      return row?.latest && !['starting', 'working'].includes(row.latest.state) && row
    })
    assert.equal(job.latest.state, 'finished', JSON.stringify(job.latest))
    assert.equal(job.enabled, false)
    const enabled = await client.request('set_schedule_enabled', {id: job.id, version: job.version, enabled: true})
    assert.equal(enabled.result, 'error')
    assert.match(enabled.data, /verified allowance/)
    assert.equal(job.schedule.profile, key)
    const report = (await client.request('service_reports', {job: job.id})).data[0]
    assert.equal(report.rows.events.length, 24)
    assert.equal(report.rows.events[0].title.split(' ')[0], provider)
    assert(!job.latest.session)
    assert.deepEqual((await client.request('list')).data.map(row => row.id), initial)
    assert.equal((await connect(key, false)).result, 'error')
    jobs[provider] = job
  }
  assert.notEqual(jobs.hermes.id, jobs.claude.id)
  assert.equal(calls.length, 5, 'checking CLI profiles must not dispatch the similarly named Codex profile')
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

// Build an earlier-format checkpoint from the installed CLI's isolated
// rollout. Only the legacy account check uses the local identity double.
// The second host starts the installed CLI and the same loopback model.
async function verifyEarlierDesktop({startHost, personal, terminalId, stopTerminal}) {
  const owner = process.env.TOGLE_NATIVE_TEST_CODEX_OWNER
  if (!owner) return
  assert(fs.statSync(owner).isFile())
  const before = calls.length
  const prior = path.join(root, 'r')
  const home = path.join(prior, 'codex', personal.id)
  const source = path.join(root, 'codex', personal.id)
  const checkpoint = JSON.parse(fs.readFileSync(path.join(root, 'terminal-sessions', terminalId + '.json'), 'utf8'))
  const {thread, rollout} = checkpoint.resume
  const session = 23
  fs.mkdirSync(home, {recursive:true,mode:0o700})
  fs.mkdirSync(path.dirname(path.join(home,rollout)), {recursive:true})
  for (const file of ['togle-profile.json','config.toml']) fs.copyFileSync(path.join(source,file),path.join(home,file))
  const [first, ...rows] = fs.readFileSync(path.join(source,rollout),'utf8').split('\n')
  const metadata = JSON.parse(first)
  assert.equal(metadata.payload.id,thread)
  metadata.payload.source = 'vscode'
  const file = path.join(home,rollout)
  fs.writeFileSync(file,[JSON.stringify(metadata), ...rows].join('\n'))
  fs.writeFileSync(path.join(home,'local-owner-test'),JSON.stringify({
    fixture:'disposable-profile',folder:project,thread,user:'fixture-user',workspace:'fixture-workspace',
  }))
  fs.mkdirSync(path.join(prior,'codex-sessions'))
  const recovery = path.join(prior,'codex-sessions',session + '.json')
  const saved = JSON.stringify({
    format:1, session:{id:session,pid:0,folder:project,ended:true,codex_profile:personal.id},
    program:codex,thread,account:{kind:'chatgpt',user:'fixture-user',workspace:'fixture-workspace'},
    draft:checkpoint.draft,unsent:[],assets:{},next_message:12,next_image:0,
  })
  fs.writeFileSync(recovery,saved)
  const open = async (binary, action) => {
    const host = startHost({TOGLE_NATIVE_DEV_DATA: prior, TOGLE_NATIVE_CODEX: binary})
    const exited = new Promise(resolve => host.once('exit',resolve))
    let client
    try {
      client = await until('earlier desktop host',connect)
      const start = await client.request(action,{session})
      assert.equal(start.result,'started',JSON.stringify(start))
      assert.equal(start.data.cli.id,personal.id)
      assert.equal(start.data.id,session)
      const chat = async () => (await client.request('codex_chat',{session})).data
      const restored = await until('the earlier desktop conversation in its master',async()=>{
        const current = await chat()
        if (!current.ready) return
        if (binary === codex) {
          const picture = await client.request('screen',{session,history_rows:0})
          if (!picture.data.frame.rows.map(row=>row.map(cell=>cell.text || ' ').join('').trimEnd()).join('\n')
            .includes('I received your test answer.')) return
        }
        return current
      },20000)
      assert.equal(restored.draft.text,'Leave this unsent')
      assert.equal(restored.messages.filter(row => row.text.includes('I received your test answer.')).length,1)
      assert(!restored.messages.some(row => row.text.includes(siblingInput) || row.text.includes(siblingAnswer)))
      assert.equal((await client.request('open_codex_terminal',{session})).data.pid,start.data.pid)
      assert.equal((await client.request('list')).data.filter(row=>row.id===session).length,1)
      assert.equal(calls.length,before)
      await stopTerminal(client,session)
      assert.equal((await client.request('shutdown')).result,'ok')
      assert.equal(await exited,0)
    } finally {
      client?.close()
      if (host.exitCode === null && host.signalCode === null) host.kill()
      await exited
    }
  }
  await open(owner,'resume_codex')
  assert.equal(fs.readFileSync(path.join(home,'checks'),'utf8'),'1')
  await open(codex,'resume_cli')
  assert.equal(fs.readFileSync(recovery,'utf8'),saved)
  assert.equal(fs.readFileSync(path.join(home,'checks'),'utf8'),'1')
  console.log('The installed Codex reopened an earlier desktop thread in its original master with one reply, its draft and no model request.')
}

async function run() {
  assert(codex, 'Codex fixture executable required')
  fs.mkdirSync(project, { recursive: true })
  // A real codex exec checks the project for Git. Keep the production
  // trust checks enabled and give this disposable project a repository.
  const gitEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')))
  cp.execFileSync('git', ['init', '--quiet', '--template=', project], { env: gitEnv, windowsHide: true })
  fs.writeFileSync(imagePath, Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  ))
  await new Promise((resolve) => httpServer.listen(0, '127.0.0.1', resolve))
  const config = [
      'model = "gpt-5.1-codex"',
      'model_provider = "native_fixture"',
      'check_for_update_on_startup = false',
      'analytics.enabled = false',
      'feedback.enabled = false',
      'projects.' + JSON.stringify(project) + '.trust_level = "trusted"',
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
  const fixture = path.join(root, win ? 'terminal-fixture.exe' : 'terminal-fixture')
  cp.execFileSync(process.env.RUSTC || 'rustc', ['--edition=2024', path.join(__dirname, 'terminal-agent.rs'), '-o', fixture], {windowsHide: true})
  const user = path.join(root, 'user')
  for (const dir of ['AppData/Local/Temp', 'AppData/Roaming', '.cache', '.config', 'Temp']) {
    fs.mkdirSync(path.join(user, dir), { recursive: true })
  }
  // Keep the test on the original build even if live mode relinks the host.
  const hostExe = win ? path.join(root, 'fixture-host.exe') : builtHost
  if (win) fs.copyFileSync(builtHost, hostExe, fs.constants.COPYFILE_EXCL)
  const startHost = (overrides = {}) => cp.spawn(hostExe, [endpoint, 'serve'], {
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'inherit'],
    env: { ...process.env, TOGLE_NATIVE_DEV_DATA: root, CODEX_HOME: path.join(root, 'ambient-home'),
      TOGLE_NATIVE_FIND_AGENTS: '0', TOGLE_NATIVE_SHARE_ALL: '0',
      TEMP: path.join(user, 'Temp'), TMP: path.join(user, 'Temp'),
      HOME: user, USERPROFILE: user, APPDATA: path.join(user, 'AppData/Roaming'), LOCALAPPDATA: path.join(user, 'AppData/Local'),
      TOGLE_NATIVE_HERMES: fixture, TOGLE_NATIVE_CLAUDE: fixture,
      TOGLE_TEST_NODE: process.execPath, TOGLE_TEST_BATCH_RESPONSE: path.join(__dirname, 'cli-batch-response.cjs'),
      OPENROUTER_API_KEY: 'ambient-fixture-key', ANTHROPIC_API_KEY: 'ambient-fixture-key', ...overrides },
  })
  let host = startHost()
  let exited = new Promise((resolve) => host.once('exit', resolve))
  let first, second, id, splitId, siblingId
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
    assert.equal(started.data.label, 'Personal · Codex')
    const other = await first.request('launch_profile', {
      provider: 'codex',
      id: company.id,
      folder: project,
    })
    assert.equal(other.result, 'started', JSON.stringify(other))
    assert.equal(other.data.label, 'Company · Codex')
    assert.equal(started.data.cli.provider, 'codex')
    assert.equal(other.data.cli.provider, 'codex')
    assert.notEqual(other.data.pid, started.data.pid)
    assert.equal(other.data.folder, started.data.folder)
    id = started.data.id
    const fetchChat = async client => (await client.request('codex_chat', {session: id})).data
    const screen = async client => {
      const reply = await client.request('screen', {session: id, history_rows: 0})
      assert.equal(reply.result, 'screen', JSON.stringify(reply))
      return reply.data.frame.rows.map(row => row.map(cell => cell.text || ' ').join('').trimEnd()).join('\n')
    }
    const key = async (client, bytes, session = id) => {
      const acquired = await client.request('acquire', {session})
      assert.equal(acquired.result, 'acquired', JSON.stringify(acquired))
      const sent = await client.request('input', {session, sequence: acquired.data.next_input, bytes: [...Buffer.from(bytes)]})
      assert.equal(sent.result, 'queued', JSON.stringify(sent))
    }
    const stopTerminal = async (client, session) => {
      assert.equal((await client.request('acquire', {session})).result, 'acquired')
      assert.equal((await client.request('stop', {session})).result, 'ok')
      await until('the selected terminal ends', async () => (await client.request('list')).data.find(row => row.id === session)?.ended)
    }
    await until('both Codex editors ready', async () => (await fetchChat(first)).ready &&
      (await first.request('codex_chat', {session: other.data.id})).data.ready, 25000)
    await stopTerminal(first, other.data.id)
    const sibling = await first.request('launch_profile', {provider: 'codex', id: personal.id, folder: project})
    assert.equal(sibling.result, 'started', JSON.stringify(sibling))
    assert.notEqual(sibling.data.pid, started.data.pid)
    siblingId = sibling.data.id
    const siblingChat = async client => (await client.request('codex_chat', {session: siblingId})).data
    await until('a separate TUI using the same account and directory', async () => (await siblingChat(first)).ready, 25000)
    const attachment = await first.request('add_codex_image', {session: id, source: imagePath, version: 0})
    assert.equal(attachment.result, 'draft', JSON.stringify(attachment))
    assert.equal(attachment.data.images[0].name, 'sample.png')
    const secondImage = await first.request('add_codex_image', {session: id, source: imagePath, version: attachment.data.version})
    assert.equal(secondImage.result, 'draft', JSON.stringify(secondImage))
    const prompt = 'Nora · on your behalf\nUse the test project. Ask which project first.'
    const typed = await first.request('codex_draft', {session: id, version: secondImage.data.version, text: prompt})
    assert.equal(typed.result, 'draft')
    const send = await first.request('codex_send', {session: id, text: prompt, draft_version: typed.data.version})
    assert.equal(send.result, 'queued', JSON.stringify(send))
    const pendingQuestion = async client => (await screen(client)).includes(testQuestion.question)
    await until('a question in the CLI', () => pendingQuestion(first), 18000)
    const snapshot = await fetchChat(first)
    assert.equal(snapshot.ready, false)
    assert.deepEqual(snapshot.pending, [], 'terminal questions stay in the CLI')
    assert.equal((await first.request('list')).data.find(session => session.id === id).waiting, 1)
    const unread = await first.request('attention')
    assert.equal(unread.result, 'attention')
    assert.equal(unread.data.length, 1)
    assert.equal(unread.data[0].label, 'Personal · Codex')
    assert.equal(unread.data[0].unread, true)
    const {request} = unread.data[0].id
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
    assert.equal(firstTerminal.data.pid, started.data.pid)
    const opened = await first.request('open_shell', { parent: id })
    assert.equal(opened.result, 'started')
    assert.equal(opened.data.folder, project)
    splitId = opened.data.id
    first.close()
    second = await connect()
    const reopened = await fetchChat(second)
    assert.equal(reopened.draft.text, 'Leave this unsent')
    assert.deepEqual(reopened.pending, [])
    const reviewed = await second.request('attention')
    assert.equal(reviewed.data.length, 1)
    assert.deepEqual(reviewed.data[0].id, { session: id, request })
    assert.equal(reviewed.data[0].unread, false)
    const terminal = await second.request('open_codex_terminal', { session: id })
    assert.equal(terminal.result, 'started', JSON.stringify(terminal))
    assert.equal(terminal.data.pid, started.data.pid)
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
    assert(await pendingQuestion(second))
    const reply = await second.request('codex_answer', {session: id, request, answers: [['choice', 'Personal']]})
    assert.equal(reply.result, 'error', 'the choice is made by terminal input only')
    await key(second, '\x1b[B')
    await until('the second option is selected', async () => /›\s+2\.\s+Company/.test(await screen(second)))
    await key(second, '\r')
    await until('the CLI received the answer', async () => (await screen(second)).includes('I received your test answer.')
      && (await fetchChat(second)).ready)
    assert.deepEqual((await second.request('attention')).data, [])
    assert.equal((await second.request('list')).data.find((session) => session.id === id).waiting, 0)
    assert.equal(calls.length, 2)
    const received = calls[0].flatMap(row => row.content ?? []).filter(part => part.type === 'input_image')
    assert.equal(received.length, 2, 'both pictures must reach the scripted model as images')
    for (const picture of received) {
      assert.match(picture.image_url?.split(',')[0] ?? '', /^data:image\/(?:png|jpeg|webp);base64$/)
      assert(Buffer.from(picture.image_url.split(',')[1], 'base64').length > 0)
    }
    assert(calls[0].some(row => row.role === 'user' && row.content.some(item => item.text?.endsWith(prompt))))
    await key(second, siblingInput, siblingId)
    await until('the second TUI displays the typed words', async () => {
      const info = await second.request('screen', {session: siblingId, history_rows: 0})
      return info.data.frame.rows.some(row => row.map(cell => cell.text || ' ').join('').includes(siblingInput))
    })
    await key(second, '\r', siblingId)
    const firstCards = await until('the saved CLI answer in Chat', async () => {
      const {messages} = await fetchChat(second)
      return messages.some(row => !row.user && row.text === answer.content[0].text) && messages
    })
    assert.deepEqual(firstCards.map(row => row.text), [prompt, answer.content[0].text])
    assert.equal(firstCards[0].images.length, 2)
    assert.equal(firstCards[0].images[0].name, 'sample.png')
    const siblingCards = await until('only the other CLI’s keyboard input and reply', async () => {
      const {messages} = await siblingChat(second)
      return messages.some(row => !row.user && row.text === siblingAnswer) && messages
    })
    assert.deepEqual(siblingCards.map(row => row.text), [siblingInput, siblingAnswer])
    assert.equal(siblingCalls, 1)
    const sessionRecord = session => JSON.parse(fs.readFileSync(path.join(root, 'terminal-sessions', session + '.json'), 'utf8'))
    assert.notEqual(sessionRecord(siblingId).resume.thread, sessionRecord(id).resume.thread)
    await stopTerminal(second, siblingId)
    siblingId = undefined
    assert.deepEqual((await fetchChat(second)).messages, firstCards)
    assert(JSON.stringify(calls[1]).includes('Company'), 'the selected answer was absent from the second model request')
    const acquired = await second.request('acquire', {session:id})
    let sequence = acquired.data.next_input
    const originalThread = sessionRecord(id).resume.thread
    for (const data of [
      '/resume\r', '/new\r', '\x04', '\x03',
      'resume\x01/\r', 'x/exit\x01\x04\r',
      '/fork\x1b[13;1:2u', '\x1b[120;5:1u', '\x1b[27;5;99~',
    ]) {
      const held = await second.request('input', {session:id, sequence: sequence++, bytes:[...Buffer.from(data)]})
      assert.equal(held.result, 'input_notice', JSON.stringify(held))
    }
    assert.equal((await second.request('open_codex_terminal', {session:id})).data.pid, started.data.pid)
    assert.equal(sessionRecord(id).resume.thread, originalThread)
    assert.deepEqual((await fetchChat(second)).messages, firstCards)
    const finish = await second.request('finish_agent', {session:id, pid:started.data.pid, sequence})
    assert.equal(finish.result, 'queued', JSON.stringify(finish))
    await until('Codex closes its own TUI and identifies its thread', async () => {
      const item = (await second.request('list')).data.find(session => session.id === id)
      return item?.ended && item.can_resume
    })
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
    const scheduledSession = finished.latest.session
    const scheduledAnswer = (await second.request('codex_chat', {session: scheduledSession})).data
    assert.equal(scheduledAnswer.disconnected, true)
    assert.deepEqual(scheduledAnswer.messages.map(row => row.text.trim()),
      [scheduled.data.schedule.instructions, 'I received your test answer.'])
    assert.equal((await second.request('resume_cli', {session: scheduledSession})).result, 'error')
    assert.equal((await second.request('open_codex_terminal', {session: scheduledSession})).result, 'error')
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
    const originalAgents = (await second.request('list')).data.map(row => row.id)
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
    const privateJob = (await second.request('scheduled_jobs')).data.jobs.find(job => job.id === prepared.preparation_job)
    assert.equal(privateJob.latest.state, 'finished')
    assert(!privateJob.latest.session)
    assert.deepEqual((await second.request('list')).data.map(row => row.id), originalAgents)
    assert.equal(calls.length, 5)
    assert(JSON.stringify(calls[4]).includes('Review the test report'))
    const audio = await second.request('meeting_audio', { id: meeting.data.id })
    assert.equal(audio.result, 'meeting_audio')
    assert.equal(audio.data.capturing, false)
    assert.equal((await second.request('pause_meeting_capture', {
      id: meeting.data.id, paused: false,
    })).result, 'error')
    await until('idle host shutdown', async () => (await second.request('shutdown')).result === 'ok')
    second.close()
    assert.equal(await exited, 0)
    await verifyEarlierDesktop({startHost,personal,terminalId:id,stopTerminal})
    host = startHost()
    exited = new Promise((resolve) => host.once('exit', resolve))
    second = await until('restarted Native Dev IPC', connect)
    const recovered = await fetchChat(second)
    assert.equal(recovered.draft.text, 'Leave this unsent')
    assert.deepEqual((await second.request('tasks')).data.find((item) => item.id === task.data.id).sessions, [id])
    assert.equal(recovered.disconnected, true)
    assert.deepEqual(recovered.messages, firstCards)
    assert.equal((await second.request('resume_codex', { session: id })).result, 'error')
    assert.equal(calls.length, 5, 'a saved session replayed model input')
    const checkpoint = JSON.parse(fs.readFileSync(path.join(root, 'terminal-sessions', id + '.json'), 'utf8'))
    const profileHome = path.join(root, 'codex', personal.id)
    const rollout = path.join(profileHome, checkpoint.resume.rollout)
    assert.match(checkpoint.resume.thread, /^[0-9a-f-]{36}$/)
    const original = fs.readFileSync(rollout)
    const wrong = Buffer.from(original.toString('utf8').replace(checkpoint.resume.thread, '00000000-0000-0000-0000-000000000001'))
    fs.writeFileSync(rollout, wrong)
    assert.equal((await second.request('resume_cli', {session: id})).result, 'error')
    fs.writeFileSync(rollout, original)
    const settings = path.join(profileHome, 'config.toml')
    // A profile edit must prevent adoption even with the right saved rollout.
    const resumed = await second.request('resume_cli', {session: id})
    assert.equal(resumed.result, 'started', JSON.stringify(resumed))
    assert.equal(resumed.data.id, id)
    assert.equal((await second.request('resume_cli', {session: id})).data.pid, resumed.data.pid)
    await until('the installed Codex TUI reopens its actual saved conversation', async () =>
      (await screen(second)).includes('I received your test answer.') && (await fetchChat(second)).ready, 20000)
    assert.equal((await fetchChat(second)).draft.text, 'Leave this unsent')
    assert.equal(calls.length, 5, 'reading a saved conversation did not replay a prompt')
    assert.deepEqual((await fetchChat(second)).messages, firstCards)
    await stopTerminal(second, id)
    fs.appendFileSync(settings, '\n# different setup\n')
    assert.equal((await second.request('resume_cli', {session: id})).result, 'error')
    assert.equal((await fetchChat(second)).draft.text, 'Leave this unsent')
    const restoredMeeting = await second.request('meeting', {id: meeting.data.id})
    assert.equal(restoredMeeting.data.preparation, prepared.preparation)

    const hermes = await second.request('save_profile', {provider: 'hermes', name: 'Hermes fixture'})
    const claude = await second.request('save_profile', {provider: 'claude', name: 'Claude fixture'})
    assert.equal(hermes.data.id, personal.id)
    assert.equal(claude.data.id, personal.id)
    const terminals = []
    for (const {data: profile} of [hermes, claude]) {
      const {provider} = profile
      const named = await second.request('launch_profile', {provider, id: profile.id, folder: project})
      assert.equal(named.result, 'started', JSON.stringify(named))
      assert.equal(named.data.cli.provider, provider)
      const session = named.data.id
      const log = path.join(root, provider, profile.id, 'fixture-' + named.data.pid + '.txt')
      const view = async () => (await second.request('codex_chat', {session})).data
      await until('the ' + provider + ' terminal opens', async () => (await view()).ready)
      assert.equal((await second.request('sign_in_profile', {provider, id: profile.id})).result, 'error')
      const text = 'Follow up with ' + provider
      assert.equal((await second.request('codex_send', {session, text})).result, 'queued')
      await until('the prompt reaches only the requested terminal', async () => fs.readFileSync(log, 'utf8').includes(text) && (await view()).ready)
      const lines = fs.readFileSync(log, 'utf8').trimEnd().split(/\r?\n/)
      assert.equal(fs.realpathSync(lines[0]), fs.realpathSync(project))
      assert.equal(lines[1], provider === 'claude' ? 'CLAUDE_CONFIG_DIR' : 'HERMES_HOME')
      assert.deepEqual(lines.slice(3), [text])
      assert.equal((await second.request('codex_draft', {session, text: 'Draft for ' + provider, version: (await view()).draft.version})).result, 'draft')
      assert((await second.request('meeting_sources')).data.some(source => source.id.kind === 'agent' && source.id.id === session))
      await stopTerminal(second, session)
      terminals.push({session, saved: await view()})
    }
    const connected = await checkServiceProfiles(second, personal.id)

    const scheduleReport = (await second.request('scheduled_jobs')).data
    const tomorrow = new Date(Date.parse(`${scheduleReport.today}T12:00:00Z`) + 86400_000).toISOString().slice(0, 10)
    const queuedJob = await second.request('save_scheduled_job', {schedule: {
      title: 'Read a scheduled report', instructions: 'Check the scheduled terminal fixture',
      profile: `hermes:${hermes.data.id}`, folder: project, first_day: tomorrow, time: '09:00',
      timezone: scheduleReport.timezone, repeat: 'once',
    }})
    assert.equal(queuedJob.result, 'scheduled_job', JSON.stringify(queuedJob))
    const taskRun = await second.request('run_scheduled_job', {id: queuedJob.data.id, version: queuedJob.data.version})
    assert.equal(taskRun.result, 'job_run', JSON.stringify(taskRun))
    const completed = await until('the scheduled terminal command completes', async () => {
      const chat = (await second.request('codex_chat', {session: taskRun.data.session})).data
      return chat?.disconnected && chat
    })
    assert.deepEqual(completed.messages.map(row => row.text),
      ['Check the scheduled terminal fixture', 'Finished the scheduled task with hermes.'])
    assert.equal(completed.working, false)
    assert.deepEqual(completed.pending, [])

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
    const beforeHermes = (await second.request('list')).data.map(row => row.id)
    const prepareWithHermes = await second.request('prepare_meeting', {
      id: meeting.data.id, version: meetingDetail.data.version, profile: `hermes:${hermes.data.id}`, folder: project,
    })
    assert.equal(prepareWithHermes.result, 'job_run', JSON.stringify(prepareWithHermes))
    await until('Hermes prepares the meeting with the selected sources', async () => {
      const result = await second.request('meeting', {id: meeting.data.id})
      return result.data?.preparation === 'Fixture agenda prepared by hermes.' && result.data.sources.length === 2
    })

    assert.deepEqual((await second.request('list')).data.map(row => row.id), beforeHermes)
    const ledger = path.join(project, 'cli-service-runs.jsonl')
    const runs = () => fs.readFileSync(ledger, 'utf8').trim().split('\n').map(line => JSON.parse(line))
    assert.deepEqual(runs().map(run => run.provider), ['hermes', 'claude', 'claude'])
    await until('idle host stops before advancing the isolated fixture schedule', async () => (await second.request('shutdown')).result === 'ok')
    second.close()
    assert.equal(await exited, 0)
    const copyPath = path.join(root, 'workspace.json')
    const workspace = JSON.parse(fs.readFileSync(copyPath, 'utf8'))
    const recurring = workspace.jobs.find(job => job.id === connected.hermes.id)
    // Exercise recovery of a pre-upgrade schedule on a profile without
    // verifiable allowance. Only a separate manual check may run.
    assert.equal(recurring.enabled, false)
    recurring.enabled = true
    recurring.next_at = Math.floor(Date.now() / 1000) - 1
    fs.writeFileSync(copyPath, JSON.stringify(workspace))
    host = startHost()
    exited = new Promise(resolve => host.once('exit', resolve))
    second = await until('the isolated recurring host starts', connect)
    const skipped = await until('the old recurring job is accounted for without sending', async () => {
      const jobs = (await second.request('scheduled_jobs')).data.jobs
      const job = jobs.find(row => row.id === recurring.id)
      return job?.latest?.id !== connected.hermes.latest.id && job
    })
    assert.equal(skipped.latest.state, 'skipped', JSON.stringify(skipped.latest))
    assert.match(skipped.latest.notice, /verified allowance|cannot verify service allowance/i)
    assert(skipped.next_at > Math.floor(Date.now() / 1000))
    assert.equal(runs().length, 3)
    const manual = await second.request('run_scheduled_job', {id: skipped.id, version: skipped.version})
    assert.equal(manual.result, 'job_run', JSON.stringify(manual))
    const occurrence = await until('the explicit manual check completes', async () => {
      const jobs = (await second.request('scheduled_jobs')).data.jobs
      const job = jobs.find(row => row.id === recurring.id)
      return job?.latest?.id === manual.data.id && job?.latest?.state === 'finished' && job
    })
    assert(!occurrence.latest.session)
    assert.equal(occurrence.next_at, skipped.next_at)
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
    const recoveredAnswer = (await second.request('codex_chat', {session: scheduledSession})).data
    assert.deepEqual(recoveredAnswer.messages, scheduledAnswer.messages)
    console.log('The installed Codex CLI returned one read-only schedule result, separate from interactive sessions, and the report survived restart.')
    assert.equal(runs().length, 4)
    assert.equal(calls.length, 5)
    for (const {session, saved} of terminals) {
      const archived = (await second.request('codex_chat', {session})).data
      assert(archived.disconnected)
      assert.deepEqual(archived.messages, saved.messages)
      assert.deepEqual(archived.draft, saved.draft)
      assert.equal((await second.request('open_codex_terminal', {session})).result, 'error')
      assert.equal((await second.request('resume_cli', {session})).result, 'error')
    }
    console.log('Two Codex profiles opened independently. The terminal accepted both images, retained a question and split shell across reconnect, and received one answer.')
    console.log('Two simultaneous CLIs in the same profile and folder kept their own keyboard input, replies, images, thread IDs and history.')
    console.log('Continuing the original thread preserved the unsent draft, rejected mismatched rollout and profile settings, and sent no extra prompt.')
    console.log('Run now used the Company profile. The inbox accepted only the matching report and meeting preparation retained both sources across restart.')
    console.log('The named Claude and Hermes CLIs isolated profile directories and drafts without reopening a shell for saved history.')
    console.log('Claude and Hermes checked separate calendars with the same profile ID. An incomplete turn kept the previously verified report.')
    console.log('Hermes prepared the meeting without a transcript. Its legacy schedule skipped an unverified check and the manual check ran once across two restarts.')
    console.log('Hermes received its scheduled instructions via stdin and saved a response before restart.')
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
      if (siblingId) {
        const acquired = await cleanup.request('acquire', {session: siblingId}).catch(() => null)
        if (acquired?.result === 'acquired') await cleanup.request('stop', {session: siblingId}).catch(() => null)
      }
      if (splitId) {
        const acquired = await cleanup.request('acquire', { session: splitId }).catch(() => null)
        if (acquired?.result === 'acquired')
          await cleanup.request('stop', { session: splitId }).catch(() => null)
      }
      if (id) {
        const acquired = await cleanup.request('acquire', { session: id }).catch(() => null)
        if (acquired?.result === 'acquired')
          await cleanup.request('stop', { session: id }).catch(() => null)
      }
      let done = false
      for (let i = 0; i < 8 && !done; i++) {
        const reply = await cleanup.request('shutdown').catch(() => null)
        done = reply?.result === 'ok'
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
