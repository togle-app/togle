// How long the host lets everyone wait. Made-up people, journals, programs and
// words: a home with hundreds of conversations, terminals that never rest, 12
// clients that ask what a window asks, and a busy disk.
//
//   node host-load.mjs <host> [--seconds 40] [--journals 400] [--disk 2] [--keep]
//
// A host that was built with the feature `table-trace` also tells who held its
// session table. It gets a data folder, a home and a pipe of its own.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { appendFileSync, closeSync, fsyncSync, mkdirSync, openSync, readFileSync, rmSync, utimesSync, writeFileSync, writeSync } from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads'

const windows = process.platform === 'win32'

export function connect(address) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection(address)
    let waits, chunks = [], had = 0, need = 0
    const fail = error => { socket.destroy(); reject(error); waits?.fail(error); waits = undefined }
    socket.once('error', fail)
    socket.once('close', () => fail(new Error('The host closed the connection')))
    socket.on('data', part => {
      chunks.push(part); had += part.length
      if (!need && had >= 4) { chunks = [Buffer.concat(chunks)]; need = 4 + chunks[0].readUInt32LE() }
      if (!need || had < need) return
      const body = JSON.parse(Buffer.concat(chunks).subarray(4))
      const { done } = waits
      waits = undefined; chunks = []; had = need = 0
      done(body)
    })
    socket.once('connect', () => resolve({
      close: () => socket.destroy(),
      call: (action, args = {}) => new Promise((done, fail) => {
        assert(!waits, 'one request at a time')
        const text = Buffer.from(JSON.stringify({ version: 1, action: { action, ...args } }))
        const size = Buffer.alloc(4)
        size.writeUInt32LE(text.length)
        waits = { done, fail }
        socket.write(Buffer.concat([size, text]))
      }),
    }))
  })
}

// One client of the host, on a thread of its own so that a long answer of
// another one cannot look like a silence of the host.
async function client({ address, name, ids, agents, saved, until }) {
  const link = await connect(address)
  const times = {}
  const problems = {}
  const ask = async (action, args) => {
    const at = performance.now()
    const reply = await link.call(action, args)
    ;(times[action] ??= []).push(performance.now() - at)
    if (reply.result === 'error') problems[action + ': ' + reply.data] = (problems[action + ': ' + reply.data] ?? 0) + 1
    return reply
  }
  const going = () => Date.now() < until
  const every = async (ms, work) => {
    while (going()) {
      const at = performance.now()
      await work()
      await pause(Math.max(1, ms - (performance.now() - at)))
    }
  }
  const sidebar = async () => {
    for (const [action, args] of [['list'], ['agent_groups', { known: null }], ['device_setup'], ['attention'], ['tasks'],
      ['scheduled_jobs'], ['plans', { command: { op: 'list' } }], ['geni_sessions', { request: { op: 'list' } }]]) await ask(action, args)
  }
  const viewer = id => {
    let revision
    return async () => { revision = (await ask('screen', { session: id, packed: true, history_rows: 0, revision })).data?.revision ?? revision }
  }
  const kinds = {
    'terminal 1': () => every(12, viewer(ids[1])),
    'terminal 2': () => every(12, viewer(ids[2])),
    'agent screen': () => every(16, viewer(agents[0] ?? ids[1])),
    typing: async () => {
      const claim = await ask('acquire', { session: ids[0] })
      let sequence = claim.data.next_input, letter = 0
      const look = viewer(ids[0])
      await every(45, async () => {
        const reply = await ask('input', { session: ids[0], sequence, bytes: [97 + letter++ % 26] })
        if (reply.result !== 'error') sequence += 1
        await look(); await look()
      })
    },
    // Moves from one terminal to the other and back.
    switching: async () => {
      let turn = 0
      await every(300, async () => {
        const session = ids[1 + turn++ % 2]
        if ((await ask('acquire', { session })).result === 'error') return
        await ask('resize', { session, cols: 120 + turn % 2, rows: 40 })
        await ask('screen', { session, packed: true, history_rows: 0 })
        await ask('release', { session })
      })
    },
    'sidebar 1': () => every(1000, sidebar),
    'sidebar 2': () => every(1000, sidebar),
    'chat of an agent': () => every(250, () => ask('codex_chat', { session: agents[0] ?? saved[0] })),
    'saved chat': async () => {
      let next = 0
      await every(700, async () => {
        const session = saved[next++ % saved.length]
        const chat = await ask('codex_chat', { session })
        const before = chat.data?.earlier && chat.data.messages[0]?.id
        if (typeof before === 'string') await ask('earlier_chat', { session, before })
      })
    },
    services: () => every(1000, async () => {
      for (const action of ['meetings', 'meeting_sources', 'inbox_unread', 'task_suggestions', 'letter_suggestions', 'agent_usage', 'geni_connection']) await ask(action)
    }),
    settings: () => every(1500, async () => {
      for (const action of ['local_setup', 'agent_directory', 'host_info']) await ask(action)
      await ask('geni_connections', { command: { op: 'list' } })
    }),
    writing: async () => {
      let version = 0
      await every(400, async () => {
        const saved = await ask('save_task', { id: null, version: null, title: 'Water the beds ' + randomUUID(), notes: 'x'.repeat(400), done: false })
        if (saved.result === 'task') await ask('save_task', { id: saved.data.id, version: saved.data.version, title: saved.data.title, notes: '', done: true })
        if (agents[0]) {
          const draft = await ask('codex_draft', { session: agents[0], text: 'Draft ' + version, version })
          version = draft.data?.version ?? (await ask('codex_chat', { session: agents[0] })).data?.draft?.version ?? version
        }
      })
    },
  }
  await kinds[name]()
  link.close()
  return { name, times, problems }
}

if (!isMainThread) {
  if (workerData.disk) {
    // A build on the same disk: files that are written and flushed.
    const block = Buffer.alloc(4 * 1024 * 1024, 7)
    const file = path.join(workerData.disk, 'build-' + workerData.name + '.tmp')
    while (Date.now() < workerData.until) {
      const out = openSync(file, 'w')
      for (let part = 0; part < 24; part++) writeSync(out, block)
      fsyncSync(out); closeSync(out)
    }
    parentPort.postMessage({})
  } else parentPort.postMessage(await client(workerData))
}

const slug = folder => folder.replace(/[^A-Za-z0-9]/g, '-')

function journals(person, folder, count) {
  const now = Date.now()
  const made = []
  const words = 'The beds by the gate get tulips, and the path stays free. '
  for (let number = 0; number < count; number++) {
    const thread = randomUUID(), at = now - number * 47 * 60_000 - 60_000
    const big = number % 12 === 0
    const time = new Date(at).toISOString()
    let file, rows
    if (number % 4 === 3) {
      const head = { timestamp: time, type: 'session_meta', payload: { id: thread, timestamp: time, cwd: folder, source: 'cli', thread_source: 'user' } }
      rows = [head]
      for (let turn = 0; turn < (big ? 900 : 40); turn++) {
        const event = payload => rows.push({ timestamp: time, type: 'event_msg', payload })
        event({ type: 'task_started' }); event({ type: 'user_message', message: `Bed ${turn}? ` + words })
        rows.push({ timestamp: time, type: 'response_item', payload: { type: 'function_call_output', output: 'x'.repeat(4000) } })
        event({ type: 'agent_message', message: words.repeat(6) }); event({ type: 'task_complete' })
      }
      const day = new Date(at)
      const pad = value => String(value).padStart(2, '0')
      const dir = path.join(person, '.codex/sessions', String(day.getUTCFullYear()), pad(day.getUTCMonth() + 1), pad(day.getUTCDate()))
      mkdirSync(dir, { recursive: true })
      file = path.join(dir, `rollout-${time.slice(0, 19).replaceAll(':', '-')}-${thread}.jsonl`)
    } else {
      rows = []
      for (let turn = 0; turn < (big ? 900 : 30); turn++) {
        const row = (type, message) => rows.push({ type, uuid: randomUUID(), sessionId: thread, cwd: folder, entrypoint: 'cli', timestamp: time, message })
        row('user', { role: 'user', content: `Bed ${turn}? ` + words })
        row('assistant', { role: 'assistant', stop_reason: 'tool_use', content: [{ type: 'tool_use', id: 't' + turn, name: 'Bash', input: { command: 'ls' } }] })
        row('user', { role: 'user', content: [{ type: 'tool_result', tool_use_id: 't' + turn, content: 'x'.repeat(4000) }] })
        row('assistant', { role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: words.repeat(6) }] })
      }
      rows.push({ type: 'custom-title', customTitle: 'Garden ' + number, sessionId: thread })
      const dir = path.join(person, '.claude/projects', slug(folder))
      mkdirSync(dir, { recursive: true })
      file = path.join(dir, thread + '.jsonl')
    }
    writeFileSync(file, rows.map(row => JSON.stringify(row) + '\n').join(''))
    utimesSync(file, new Date(at), new Date(at))
    made.push({ thread, file, big, codex: number % 4 === 3, title: 'Garden ' + number })
  }
  return made
}

const terminal = [
  "process.stdin.setRawMode(true);process.stdin.setEncoding('utf8');let keys='',i=0;",
  "const screen=()=>Array.from({length:36},(_,n)=>'\\x1b['+(n+2)+';1H'+('  output '+n+' '+i+' | ').padEnd(110,'x')).join('');",
  "const draw=()=>process.stdout.write('\\x1b[?25l'+screen()+'\\x1b[39;1HProgress '+(i++)+'\\x1b[K\\x1b[H> '+keys.slice(-60)+'\\x1b[K\\x1b[?25h');",
  "draw();setInterval(draw,+process.argv[2]);process.stdin.on('data',t=>{keys+=t;draw()});",
].join('\n')

export async function measure(host, { seconds = 40, count = 400, disk = 2, keep = false, base = os.tmpdir() } = {}) {
  const root = path.join(base, 'host-load-' + process.pid)
  const folder = path.join(root, 'Projects', 'Garden'), person = path.join(root, 'person'), bin = path.join(person, '.local', 'bin')
  for (const dir of [folder, bin, path.join(root, 'local'), path.join(root, 'roaming'), path.join(root, 'notes')]) mkdirSync(dir, { recursive: true })
  writeFileSync(path.join(root, 'notes', 'made-up-home'), root)
  const made = journals(person, folder, count)
  const script = path.join(root, 'terminal.cjs')
  writeFileSync(script, terminal)
  const agent = path.join(bin, 'claude' + (windows ? '.exe' : ''))
  const source = path.join(path.dirname(fileURLToPath(import.meta.url)), 'terminal-agent.rs')
  execFileSync(process.env.RUSTC ?? 'rustc', ['--edition=2024', source, '-o', agent], { windowsHide: true, stdio: 'ignore' })
  const system = process.env.SystemRoot ?? 'C:\\Windows'
  const env = {
    ...process.env, HOME: person, USERPROFILE: person, LOCALAPPDATA: path.join(root, 'local'), APPDATA: path.join(root, 'roaming'),
    XDG_CONFIG_HOME: path.join(root, 'roaming'), TOGLE_NATIVE_FIND_AGENTS: '1', TOGLE_NATIVE_SHARE_ALL: '1',
    TOGLE_NATIVE_DEV_DATA: path.join(root, 'private'), TOGLE_TEST_AGENT_NOTES: path.join(root, 'notes'),
    TOGLE_TABLE_TRACE: path.join(root, 'trace.json'),
    ...(windows ? { PATH: [path.join(system, 'System32'), system].join(';') } : {}),
  }
  for (const name of Object.keys(env)) if (/^(CLAUDE|CODEX_|HERMES_|ANTHROPIC_|OPENAI_|TOGLE_NATIVE_(CLAUDE|CODEX|HERMES)$)/i.test(name)) delete env[name]
  const label = 'togle-load-' + process.pid
  const address = windows ? '\\\\.\\pipe\\' + label : path.join(root, 'host.sock')
  const child = spawn(host, [windows ? label : address, 'serve'], { cwd: root, env, windowsHide: true, stdio: ['ignore', 'ignore', 'inherit'] })
  let main
  try {
    for (let turn = 0; !main; turn++) {
      main = await connect(address).catch(() => undefined)
      if (!main) { assert(child.exitCode === null && turn < 400, 'The host did not start'); await pause(50) }
    }
    const ok = async (action, args) => { const reply = await main.call(action, args); assert.notEqual(reply.result, 'error', action + ' ' + reply.data); return reply.data }
    const ids = []
    for (const speed of ['40', '12', '12']) {
      const { id } = await ok('start', { program: process.execPath, args: [script, speed], folder })
      ids.push(id)
      await ok('acquire', { session: id }); await ok('resize', { session: id, cols: 120, rows: 40 }); await ok('release', { session: id })
    }
    for (let task = 0; task < 60; task++) await ok('save_task', { id: null, version: null, title: 'Task ' + task, notes: 'words '.repeat(60), done: task % 3 === 0 })
    let rows = []
    for (let turn = 0; rows.filter(row => row.outside).length < count * 0.9 && turn < 200; turn++) { rows = await ok('list'); await pause(100) }
    const big = made.filter(row => row.big)
    const ofTitle = title => rows.find(row => row.label === title)?.id
    const agents = []
    for (const talk of big.filter(row => !row.codex).slice(0, 3)) {
      const reply = await main.call('resume_cli', { session: ofTitle(talk.title) })
      if (reply.result === 'started') agents.push(reply.data.id)
      else console.error('An agent did not start: ' + JSON.stringify(reply))
    }
    const saved = rows.filter(row => row.outside && !agents.includes(row.id)).slice(0, 24).map(row => row.id)
    await pause(2500)
    const cpu = () => windows ? Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', `(Get-Process -Id ${child.pid}).TotalProcessorTime.TotalMilliseconds`], { encoding: 'utf8', windowsHide: true })) : 0
    const before = cpu(), at = Date.now(), until = at + seconds * 1000
    const names = ['terminal 1', 'terminal 2', 'agent screen', 'typing', 'switching', 'sidebar 1', 'sidebar 2', 'chat of an agent', 'saved chat', 'services', 'settings', 'writing']
    const start = data => new Promise((done, fail) => {
      const worker = new Worker(fileURLToPath(import.meta.url), { workerData: data })
      worker.once('message', done); worker.once('error', fail)
    })
    const work = names.map(name => start({ address, name, ids, agents, saved, until }))
    const load = Array.from({ length: disk }, (_, name) => start({ disk: root, name, until }))
    // Agents outside Togle that go on writing to their long journals.
    const writers = big.filter(row => !row.codex).slice(3, 8)
    const more = JSON.stringify({ type: 'progress', data: 'x'.repeat(3000) }) + '\n'
    // The open agents answer all the time, so their saved conversations change too.
    const talks = big.filter(row => !row.codex).slice(0, 3)
    for (let turn = 0; Date.now() < until; turn++) {
      for (const { file } of writers) appendFileSync(file, more)
      const row = (type, message, thread) => JSON.stringify({ type, uuid: randomUUID(), sessionId: thread, cwd: folder, entrypoint: 'cli', timestamp: new Date().toISOString(), message }) + '\n'
      if (turn % 3 === 0) for (const { file, thread } of talks) {
        appendFileSync(file, row('user', { role: 'user', content: 'More on bed ' + turn }, thread)
          + row('assistant', { role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: 'It gets water. '.repeat(20) }] }, thread))
      }
      await pause(250)
    }
    const results = await Promise.all(work)
    await Promise.all(load)
    const used = (cpu() - before) / (Date.now() - at)
    await pause(700)
    let trace
    try { trace = JSON.parse(readFileSync(env.TOGLE_TABLE_TRACE, 'utf8')) } catch {}
    return { results, trace, cpu: used }
  } finally {
    // Stop only what belongs to this run.
    main?.close()
    if (windows) try { execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }) } catch {}
    else child.kill('SIGKILL')
    await pause(500)
    if (!keep) try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }) } catch (error) { console.error(String(error)) }
  }
}

const at = (list, part) => list[Math.min(list.length - 1, Math.floor(list.length * part))]

export function show({ results, trace, cpu }) {
  const all = {}
  const problems = {}
  for (const row of results) {
    for (const [action, times] of Object.entries(row.times)) (all[action] ??= []).push(...times)
    for (const [text, count] of Object.entries(row.problems)) problems[text] = (problems[text] ?? 0) + count
  }
  const lines = [`Processor time of the host: ${(cpu * 100).toFixed(0)} % of one core`, '', 'From the request to the answer, in ms, as the clients see it',
    'action'.padEnd(22) + ['count', 'median', '95 %', 'longest'].map(text => text.padStart(10)).join('')]
  for (const [action, times] of Object.entries(all).sort((a, b) => Math.max(...b[1]) - Math.max(...a[1]))) {
    times.sort((a, b) => a - b)
    lines.push(action.padEnd(22) + String(times.length).padStart(10) + [at(times, 0.5), at(times, 0.95), times.at(-1)].map(time => time.toFixed(1).padStart(10)).join(''))
  }
  if (trace) {
    const ms = value => ((value ?? 0) / 1000).toFixed(1).padStart(10)
    lines.push('', 'Who held the session table, in ms', 'work'.padEnd(22) + ['count', 'median', '95 %', 'longest', 'in all', 'waited max'].map(text => text.padStart(10)).join('') + '  waited longest behind')
    const rows = Object.entries(trace.seen).map(([name, row]) => [name, row, row.held.count ? row.held : row.whole])
    for (const [name, row, held] of rows.sort((a, b) => (b[2].max ?? 0) - (a[2].max ?? 0))) {
      const behind = Object.entries(row.behind).sort((a, b) => b[1] - a[1]).slice(0, 2).map(([name, time]) => `${name} ${(time / 1000).toFixed(0)}`).join(', ')
      lines.push(name.padEnd(22) + String(held.count).padStart(10) + ms(held.median) + ms(held.p95) + ms(held.max) + ms(held.sum) + ms(row.waited.max) + '  ' + behind)
    }
  }
  if (Object.keys(problems).length) lines.push('', 'Refused', ...Object.entries(problems).map(([text, count]) => `${count} × ${text}`))
  return lines.join('\n')
}

if (isMainThread && process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2)
  const option = (name, value) => { const at = args.indexOf('--' + name); return at < 0 ? value : Number(args[at + 1]) }
  const run = await measure(path.resolve(args[0]), {
    seconds: option('seconds', 40), count: option('journals', 400), disk: option('disk', 2), keep: args.includes('--keep'),
    base: process.env.TOGLE_LOAD_FOLDER ?? os.tmpdir(),
  })
  console.log(show(run))
}
