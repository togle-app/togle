// node native/tests/windows-original-console.cjs <native Dev bundle>
// Rehearse an existing CLI owned by node-pty, including two sessions under
// the same profile and project. No account, network, or interactive desktop.
const assert = require('node:assert/strict')
const { spawn, execFileSync } = require('node:child_process')
const { randomUUID } = require('node:crypto')
const fs = require('node:fs')
const net = require('node:net')
const os = require('node:os')
const path = require('node:path')
const { setTimeout: delay } = require('node:timers/promises')
const { once } = require('node:events')
const { spawn: terminal } = require('node-pty')

async function until(check, message) {
  const deadline = Date.now() + 12000
  do {
    const result = await check()
    if (result) return result
    await delay(40)
  } while (Date.now() < deadline)
  throw Error(message)
}

function exchange(endpoint, action) {
  return new Promise((resolve, reject) => {
    const socket = net.connect('\\\\.\\pipe\\' + endpoint)
    const data = Buffer.from(JSON.stringify({ version: 1, action: { action } }))
    const size = Buffer.alloc(4)
    size.writeUInt32LE(data.length)
    socket.once('connect', () => socket.write(Buffer.concat([size, data])))
    socket.once('error', reject)
    socket.setTimeout(6000, () => socket.destroy(new Error('Host not responding')))
    const receive = packet => {
      result = Buffer.concat([result, packet])
      if (result.length < 4 || result.length < 4 + result.readUInt32LE()) return
      socket.off('data', receive)
      socket.end()
      // Session IDs are u64. Preserve the digits when parsing a list.
      resolve(JSON.parse(result.subarray(4).toString().replace(/"id":(\d+)/g, '"id":"$1"')))
    }
    let result = Buffer.alloc(0)
    socket.on('data', receive)
  })
}

function viewer(binary, endpoint, id, env) {
  const child = spawn(binary, ['--follow-console', endpoint, id], { env, windowsHide: true })
  let pending = Buffer.alloc(0)
  const errors = []
  child.stdout.on('data', data => { pending = Buffer.concat([pending, data]) })
  child.stderr.on('data', data => errors.push(data.toString()))
  child.stdin.on('error', () => {})
  const poll = async (text = '') => {
    const packet = Buffer.alloc(7 + Buffer.byteLength(text))
    packet[0] = 1
    packet.writeUInt32LE(packet.length - 7, 3)
    packet.write(text, 7)
    child.stdin.write(packet)
    await until(() => {
      if (child.exitCode !== null) throw Error('Viewer stopped ' + errors.join(''))
      return pending.length >= 4 && pending.length >= pending.readUInt32LE() + 4
    }, 'Missing viewer response')
    const size = pending.readUInt32LE()
    const bytes = pending.subarray(4, size + 4)
    pending = pending.subarray(size + 4)
    if (!size) return ''
    const w = bytes.readUInt16LE()
    const h = bytes.readUInt16LE(2)
    assert.equal(bytes.length, w * h * 4 + 76)
    let screen = ''
    for (let i = 76; i < bytes.length; i += 4) screen += String.fromCharCode(bytes.readUInt16LE(i))
    return screen
  }
  return { child, poll }
}

async function run(bundle) {
  assert.equal(process.platform, 'win32')
  assert(bundle, 'Expected the folder of a Dev bundle')
  const base = fs.realpathSync(os.tmpdir())
  const root = fs.mkdtempSync(path.join(base, 'togle-console-'))
  const home = path.join(root, '.codex')
  const records = path.join(home, 'sessions', '2026', '10', '30')
  const notes = path.join(root, 'notes')
  const project = path.join(root, 'project')
  const binary = path.join(root, 'codex.exe')
  const endpoint = 'togle-test-' + randomUUID()
  const directory = fs.realpathSync(bundle)
  const desktop = path.join(directory, 'togle-native-terminal.exe')
  const env = {
    SystemRoot: process.env.SystemRoot, PATH: process.env.PATH, TEMP: root, TMP: root,
    HOME: root, USERPROFILE: root, LOCALAPPDATA: path.join(root, 'local'), APPDATA: path.join(root, 'roaming'),
    CODEX_HOME: home, TOGLE_TEST_AGENT_NOTES: notes, TOGLE_NATIVE_FIND_AGENTS: '1',
    TOGLE_NATIVE_DEV_DATA: path.join(root, 'dev'), TOGLE_NATIVE_SHARE_ALL: '0',
    TOGLE_GHOSTTY_VT: path.join(directory, 'ghostty-vt.dll')
  }
  const ptys = []
  let host
  let view
  try {
    for (const folder of [records, notes, project, env.LOCALAPPDATA, env.APPDATA, env.TOGLE_NATIVE_DEV_DATA]) {
      fs.mkdirSync(folder, { recursive: true })
    }
    execFileSync('rustc.exe', ['--edition', '2024', path.join(__dirname, 'terminal-agent.rs'), '-o', binary], { windowsHide: true })
    fs.writeFileSync(path.join(notes, 'made-up-home'), root)
    for (const label of ['First task', 'Second task']) {
      const id = randomUUID()
      const meta = { id, cwd: project, source: 'cli', timestamp: new Date().toISOString() }
      const lines = [
        { type:'session_meta', payload:meta },
        { type:'event_msg', payload:{ type:'user_message', message:label, images:[] } },
        { type:'event_msg', payload:{ type:'task_started' }, timestamp:meta.timestamp }
      ]
      const rollout = path.join(records, 'rollout-2026-10-30T13-00-00-' + id + '.jsonl')
      fs.writeFileSync(rollout, lines.map(line => JSON.stringify(line)).join('\n') + '\n')
      const pty = terminal(binary, ['--no-daemon', 'resume', id], { env, cwd:project, cols:96, rows:30 })
      const row = { pty, id, label, output:'', exited:false }
      ptys.push(row)
      pty.onData(data => { row.output += data })
      pty.onExit(({ exitCode }) => { row.exited = true; row.code = exitCode })
      await until(() => {
        if (row.exited) throw Error('Fixture exited ' + row.code + ': ' + row.output)
        return /Terminal ready CODEX_HOME PID \d+\r?\n/.test(row.output)
      }, 'Fixture did not start')
      row.pid = Number(row.output.match(/PID (\d+)/)[1])
      row.keys = () => fs.readFileSync(path.join(notes, 'fixture-' + row.pid + '.txt'), 'utf8')
    }
    host = spawn(path.join(directory, 'togle-native-host.exe'), [endpoint, 'serve'], { cwd:project, env, windowsHide:true })
    host.stdout.resume()
    host.stderr.on('data', data => process.stderr.write(data))
    const sessions = await until(async () => {
      const rows = (await exchange(endpoint, 'list').catch(() => ({}))).data
      return rows?.length === 2 && rows.every(row => row.ended && row.outside) && rows
    }, 'Both simulated conversations should appear')
    const original = sessions.find(row => row.label === ptys[1].label)
    assert(original)
    view = viewer(desktop, endpoint, original.id, env)
    const first = await view.poll()
    assert(first.includes('PID ' + ptys[1].pid), 'Expected the selected terminal')
    assert(!first.includes('PID ' + ptys[0].pid))
    assert.equal(await view.poll(), '', 'No new frame for an unchanged screen')
    const reply = 'Only the second task receives this'
    await view.poll('\x1b[200~' + reply + '\x1b[201~\r')
    await until(() => ptys[1].keys().includes(reply), 'Reply was not received')
    assert.equal(ptys[1].keys().split(reply).length, 2, 'No duplicate reply')
    assert(!ptys[0].keys().includes(reply))
    assert(!ptys[1].keys().includes('Escape at the prompt'))
    // Both programs go on while a conversation moves between them. What is
    // typed then reaches neither of them.
    const [other, watched] = ptys
    const tell = async (row, line) => {
      const before = row.keys().split(line).length
      row.pty.write(line + '\r')
      await until(() => row.keys().split(line).length > before, 'The program did not take a line')
    }
    const move = async (id, from, to) => {
      await tell(from, '__fixture_leaves__ ' + id)
      await tell(to, '__fixture_writes__ ' + id)
    }
    const refused = async words => {
      await delay(300)
      await assert.rejects(view.poll(words + '\r'), /Viewer stopped/)
      await delay(300)
      assert(ptys.every(row => !row.exited && !row.keys().includes(words)), 'A program got the words')
    }
    const attach = () => until(async () => {
      await exchange(endpoint, 'list')
      view = viewer(desktop, endpoint, original.id, env)
      return view.poll().catch(() => '')
    }, 'The viewer could not come back')
    await move(other.id, other, watched)
    await refused('for a program with two conversations')
    await move(other.id, watched, other)
    await attach()
    await tell(other, '__fixture_leaves__ ' + other.id)
    await move(watched.id, watched, other)
    await refused('for a conversation that went away')
    await move(watched.id, other, watched)
    await attach()
    await view.poll('It is back\r')
    await until(() => watched.keys().includes('It is back'), 'Reply was not received')
    const closed = once(view.child, 'exit')
    view.child.stdin.end()
    await closed
    assert(ptys.every(row => !row.exited))
    ptys[1].pty.write('original still owns the terminal\r')
    await until(() => ptys[1].keys().includes('original still owns the terminal'), 'Original terminal stopped')
    console.log('Verified exact original screen, same-folder isolation, single reply, unchanged frame suppression, refused keys after a conversation moved, and hand back.')
  } finally {
    if (view?.child.exitCode === null) view.child.stdin.end()
    if (host?.exitCode === null) {
      await exchange(endpoint, 'shutdown').catch(() => {})
      await until(() => host.exitCode !== null, 'Test host failed to exit').catch(() => host.kill())
    }
    for (const row of ptys) if (!row.exited) row.pty.write('exit\r')
    await until(() => ptys.every(row => row.exited), 'Fixture failed to exit').catch(() => {
      for (const row of ptys) if (!row.exited) row.pty.kill()
    })
    const resolved = fs.realpathSync(root)
    assert.equal(path.dirname(resolved), base)
    assert(path.basename(resolved).startsWith('togle-console-'))
    fs.rmSync(resolved, { recursive:true, force:true, maxRetries:8 })
  }
}

run(process.argv[2]).then(() => process.exit(0), error => {
  console.error(error)
  process.exit(1)
})
