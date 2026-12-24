import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { EventEmitter } from 'node:events'
import { cp, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { PassThrough } from 'node:stream'
import { test } from 'node:test'
import { connectionProblem, nativeHostCli, snapshotNativeHost, syncNativeHost, watchNativeHost, watchNativeTunnel } from '../scripts/dev-native-vps.mjs'

test('VPS setup rejects an unknown alias and accepts no additional commands', () => {
  for (const args of [['different'], ['approved', 'device-grant'], ['-oBadOption'], []]) {
    assert.throws(() => execFileSync(process.execPath, [path.resolve(import.meta.dirname, '../scripts/dev-native-vps.mjs'),
      '--pair', ...args], { env: { ...process.env, TOGLE_NATIVE_PAIR_ALIAS: 'approved' }, stdio: 'pipe', windowsHide: true }),
      /Use the selected Native Dev VPS/)
  }
})

test('the desktop gets a reason for a failed connection and never the words of the server', () => {
  for (const [code, output, reason] of [
    [255, 'ssh: Could not resolve hostname my-vps: No such host is known.', 'unknown_name'],
    [255, 'Host key verification failed.', 'host_key'],
    [255, 'me@my-vps: Permission denied (publickey,password).', 'sign_in'],
    [255, 'ssh: connect to host 192.0.2.4 port 22: Connection timed out', 'unreachable'],
    [255, '', 'unreachable'],
    [255, 'Error: remote port forwarding failed for listen port 18787', 'forwarding'],
    [1, 'The Native Dev VPS must run Linux.', 'not_linux'],
    [1, 'Start the Linux systemd user manager for this SSH user.', 'user_session'],
    [1, 'Install Rust 1.92 or later on the VPS.', 'no_rust'],
    [1, 'The Ghostty Linux library is missing on the VPS.', 'no_ghostty'],
    [undefined, 'Start the local Dev services or set the Dev account and relay in .env.dev.', 'dev_services'],
    [1, 'error[E0308]: mismatched types', 'install']
  ]) assert.equal(connectionProblem(code, output), reason, output)
})

test('a watcher without Dev services says so in one line and ends', async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'togle-vps-progress-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const states = []
  await assert.rejects(watchNativeHost('my-vps', { root, env: {}, report: state => states.push(state),
    config: { accountUrl: '', key: '', relay: '', local: false } }), /Dev services/)
  assert.deepEqual(states, [])
  const child = spawn(process.execPath, [path.resolve(import.meta.dirname, '../scripts/dev-native-vps.mjs'),
    '--watch', '-oBad', '--progress'], { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true })
  const lines = (await child.stdout.toArray()).join('').trim().split('\n')
  assert.deepEqual(lines.map(line => JSON.parse(line)), [{ state: 'failed', reason: 'install' }])
})

const local = { local: true, accountUrl: 'http://127.0.0.1:55431', key: 'sb_publishable_fixture',
  relay: 'ws://127.0.0.1:18787/v1' }

test('the one-off tunnel reconnects both ports after a drop without sending a host command', async () => {
  const stop = new AbortController()
  const waits = []
  let count = 0
  await watchNativeTunnel('my-vps', {
    config: local, signal: stop.signal,
    start(command, args, { signal }) {
      const child = new EventEmitter()
      assert.equal(command, 'ssh')
      assert.equal(args.at(-1), 'my-vps')
      assert.ok(args.includes('-N') && args.includes('ExitOnForwardFailure=yes'))
      assert.deepEqual(args.slice(-5, -1), ['-R', '127.0.0.1:55431:127.0.0.1:55431', '-R', '127.0.0.1:18787:127.0.0.1:18787'])
      const attempt = ++count
      queueMicrotask(() => {
        if (attempt === 3) stop.abort()
        child.emit('close', signal.aborted ? null : attempt === 1 ? 255 : 0, 'SIGTERM')
      })
      return child
    },
    async wait(ms) { waits.push(ms) }
  })
  assert.equal(count, 3)
  assert.deepEqual(waits, [10_000, 10_000])
  await assert.rejects(watchNativeTunnel('my-vps', { config: { local: false } }), /need no tunnel/)
})

test('losing a ready desktop tunnel reconnects it and closing the window stops the retry', { timeout: 15_000 }, async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'togle-vps-drop-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  await mkdir(path.join(root, 'native'))
  await mkdir(path.join(root, 'scripts'))
  await writeFile(path.join(root, 'native/Cargo.toml'), 'baseline\n')
  await writeFile(path.join(root, 'scripts/dev-native-host.sh'), 'exit 0\n')
  execFileSync('git', ['init', '-q'], { cwd: root, windowsHide: true })
  const stop = new AbortController()
  t.after(() => stop.abort())
  const events = []
  const tunnels = []
  await watchNativeHost('my-vps', {
    config: local, root, signal: stop.signal,
    start(command, args, { signal }) {
      assert.equal(command, 'ssh')
      const child = new EventEmitter()
      if (args.includes('-N')) {
        tunnels.push({ child, signal })
        signal.addEventListener('abort', () => child.emit('close', null, 'SIGTERM'), { once: true })
      } else {
        child.stdin = new PassThrough()
        child.stdin.resume()
        child.stdin.once('finish', () => child.emit('close', 0))
      }
      return child
    },
    async wait(ms) { assert.equal(ms, 10_000) },
    report(event) {
      events.push(event)
      if (event.state !== 'ready') return
      if (tunnels.length === 1) tunnels[0].child.emit('close', 255)
      else stop.abort()
    }
  })
  assert.equal(tunnels.length, 2)
  assert.ok(tunnels.every(tunnel => tunnel.signal.aborted))
  assert.deepEqual(events.map(event => event.reason ?? event.state),
    ['connecting', 'installing', 'ready', 'unreachable', 'connecting', 'installing', 'ready'])
})

test('the desktop follows a server from the first connection to a busy host, and closing it ends SSH', {
  skip: process.platform === 'win32', timeout: 60_000
}, async t => {
  const home = await mkdtemp(path.join(tmpdir(), 'togle-vps-watch-'))
  t.after(() => rm(home, { recursive: true, force: true }))
  const root = path.join(home, 'checkout')
  await mkdir(path.join(root, 'native'), { recursive: true })
  await mkdir(path.join(root, 'scripts'))
  await writeFile(path.join(root, 'native/Cargo.toml'), 'baseline\n')
  await writeFile(path.join(root, 'scripts/dev-native-host.sh'), 'exit 0\n')
  execFileSync('git', ['init', '-q'], { cwd: root })
  const bin = path.join(home, 'bin')
  await mkdir(bin)
  // The first upload meets a key that SSH refuses. The next one finds a host that works for someone.
  await writeFile(path.join(bin, 'ssh'), `#!/bin/sh
    cat >/dev/null
    echo run >>"$HOME/runs"
    if [ "$(wc -l <"$HOME/runs")" -eq 1 ]; then
      echo 'me@my-vps: Permission denied (publickey).' >&2
      exit 255
    fi
    echo 'Welcome to the server'
    exit 75
  `, { mode: 0o700 })
  const stop = new AbortController()
  const states = []
  const env = { ...process.env, HOME: home, PATH: bin + ':' + process.env.PATH }
  await watchNativeHost('my-vps', { root, env, signal: stop.signal, report: state => {
    states.push(state)
    if (state.state === 'busy') stop.abort()
  }, config: { accountUrl: 'https://account.example.test', key: 'sb_publishable_fixture',
    relay: 'wss://relay.togle.app/v1', local: false } })
  assert.deepEqual(states, [{ state: 'connecting' }, { state: 'installing' }, { state: 'failed', reason: 'sign_in' },
    { state: 'installing' }, { state: 'busy' }])
})

test('host source revisions skip timestamp-only saves and UI changes', async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'togle-host-archive-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  execFileSync('git', ['init', '-q'], { cwd: root, windowsHide: true })
  const host = path.join(root, 'native/host/src')
  const desktop = path.join(root, 'native/terminal/src/bin')
  const examples = path.join(root, 'native/terminal/examples')
  await Promise.all([host, desktop, examples].map(folder => mkdir(folder, { recursive: true })))
  const program = path.join(host, 'main.rs')
  const preview = path.join(desktop, 'preview.rs')
  await writeFile(program, 'host')
  await writeFile(preview, 'unrelated')
  await writeFile(path.join(examples, 'gallery.rs'), 'gallery')
  const take = previous => snapshotNativeHost(root, undefined, process.env, previous)
  const original = await take()
  await writeFile(program, 'host')
  await writeFile(preview, 'new UI code')
  await writeFile(path.join(examples, 'gallery.rs'), 'new gallery')
  assert.equal(await take(original), original)
  await writeFile(program, 'edit')
  const edited = await take(original)
  assert.notEqual(edited.revision, original.revision)
  await writeFile(program, 'host')
  assert.equal((await take(edited)).revision, original.revision)
})

const meetingBlockers = ['A call is being written down', 'Meeting notes are being written', 'A calendar is being changed']

test('native updaters defer all host shutdown blockers', async () => {
  const read = file => readFile(path.resolve(import.meta.dirname, '../native', file), 'utf8')
  const host = await read('host/src/server.rs')
  const checks = host.match(/fn update_blockers\b[\s\S]*?\(reason, blockers\)/)[0]
  const reasons = new Set(Array.from(checks.matchAll(/(?:let (?:message|active_sessions) = |add\(\s*)"([^"]+)"/g), match => match[1]))
  for (const blocker of meetingBlockers) assert.ok(reasons.has(blocker), blocker)
  // The running host can predate the candidate's shutdown messages.
  reasons.add('Paired meeting audio is still in progress')
  for (const [file, pattern] of [
    ['deploy-linux.sh', /case "\$reason" in([\s\S]*?)\) ;;/],
    ['update-windows.ps1', /\$waiting = \$reason -in @\(([\s\S]*?)\)/],
    ['host/src/bundle_update.rs', /fn busy_reason\b[^{]*\{([^}]+)\}/]
  ]) {
    const list = (await read(file)).match(pattern)[1]
    assert.deepEqual(new Set(Array.from(list.matchAll(/['"]([^'"]+)['"]/g), match => match[1])), reasons, file)
  }
})

test('Rust Dev VPS sync uses an isolated service and defers replacement for live work', {
  skip: process.platform !== 'linux', timeout: 30_000
}, async t => {
  const home = await mkdtemp(path.join(tmpdir(), 'togle-native-vps-'))
  t.after(() => rm(home, { recursive: true, force: true }))
  const root = path.join(home, 'checkout')
  const native = path.join(root, 'native')
  const bin = path.join(home, 'bin')
  const runtime = path.join(home, 'runtime')
  const configHome = path.join(home, 'config')
  const active = path.join(home, 'active')
  const unit = path.join(configHome, 'systemd/user/togle-native-dev-workflow-host.service')
  await Promise.all([native, path.join(root, 'scripts'), bin, runtime].map(folder => mkdir(folder, { recursive: true })))
  await cp(path.resolve(import.meta.dirname, '../native/deploy-linux.sh'), path.join(native, 'deploy-linux.sh'))
  await cp(path.resolve(import.meta.dirname, '../scripts/dev-native-host.sh'), path.join(root, 'scripts/dev-native-host.sh'))
  await writeFile(path.join(native, 'Cargo.toml'), 'baseline\n')
  execFileSync('git', ['init', '-q'], { cwd: root })
  const program = (name, source) => writeFile(path.join(bin, name), '#!/bin/sh\nset -eu\n' + source + '\n', { mode: 0o700 })
  await program('ssh', `
    for argument do command=$argument; done
    exec sh -c "$command"
  `)
  await program('cargo', `
    while [ "$1" != --target-dir ]; do shift; done
    directory=$2
    mkdir -p "$directory/debug"
    cp "$HOME/host-fixture" "$directory/debug/togle-native-host"
    cat Cargo.toml >>"$directory/debug/togle-native-host"
    chmod 700 "$directory/debug/togle-native-host"
    printf 'compiled\\n' >>"$HOME/builds"
  `)
  await program('systemctl', `
    [ "$1" = --user ]
    case "$2" in
      list-units|daemon-reload|reset-failed) exit 0 ;;
      is-active) [ -f "$HOME/active" ] ;;
      is-failed) exit 1 ;;
      start)
        [ "$3" = togle-native-dev-workflow-host.service ]
        sed -n 's/^Environment="TOGLE_NATIVE_HOST_REVISION=\\(.*\\)"$/\\1/p' \
          "$XDG_CONFIG_HOME/systemd/user/$3" >"$HOME/active" ;;
      stop)
        [ "$3" = togle-native-dev-workflow-host.service ]
        rm -f "$HOME/active" ;;
      *) exit 2 ;;
    esac
  `)
  await writeFile(path.join(home, 'host-fixture'), `#!/bin/sh
    case "$2" in
      store-format) echo 1 ;;
      status)
        [ -f "$HOME/active" ] || exit 1
        staged=false
        if [ -f "$XDG_DATA_HOME/togle-native-dev-workflow/validating" ]; then staged=true; fi
        printf '{"revision":"%s","staged":%s}\\n' "$(cat "$HOME/active")" "$staged" ;;
      shutdown)
        if [ -f "$HOME/busy" ]; then
          printf 'Error: %s\\n' "$(cat "$HOME/busy")" >&2
          exit 1
        fi
        rm -f "$HOME/active" ;;
      echo-args) printf '%s\\n' "$3" >"$HOME/cli-argument" ;;
      *) exit 2 ;;
    esac
    exit 0
  `)
  const ghostty = path.join(home, 'fixture-ghostty.so')
  await writeFile(ghostty, 'test library')
  const unchanged = path.join(home, 'legacy-marker')
  await writeFile(unchanged, 'Legacy Dev workspace')
  const config = { accountUrl: 'http://127.0.0.1:55431', key: 'sb_publishable_fixture', relay: 'ws://127.0.0.1:18787/v1' }
  const env = { ...process.env, HOME: home, PATH: bin + ':' + process.env.PATH, XDG_CONFIG_HOME: configHome,
    XDG_RUNTIME_DIR: runtime, XDG_CACHE_HOME: path.join(home, 'cache'), XDG_DATA_HOME: path.join(home, 'data'),
    XDG_STATE_HOME: path.join(home, 'state') }
  const tools = { TOGLE_NATIVE_VPS_GHOSTTY_VT: ghostty }
  const sync = (overrides = {}) => syncNativeHost('fixture-dev', { root, env, config, tools, ...overrides })
  await sync()
  const before = await readFile(active, 'utf8')
  const originalUnit = await readFile(unit, 'utf8')
  assert.match(originalUnit, /^Environment="TOGLE_NATIVE_FIND_AGENTS=1"\nEnvironment="TOGLE_NATIVE_SHARE_ALL=1"$/m)
  await sync()
  assert.equal(await readFile(path.join(home, 'builds'), 'utf8'), 'compiled\n')
  await writeFile(path.join(native, 'Cargo.toml'), 'updated source\n')
  const busy = path.join(home, 'busy')
  for (const blocker of ['Host has active sessions', 'An Inbox agent is still answering', ...meetingBlockers]) {
    await writeFile(busy, blocker)
    await assert.rejects(sync(), { code: 75 })
    assert.equal(await readFile(active, 'utf8'), before)
    assert.equal(await readFile(unit, 'utf8'), originalUnit)
  }
  await rm(busy)
  await sync()
  const updated = await readFile(active, 'utf8')
  assert.notEqual(updated, before)
  await sync({ config: { ...config, key: 'sb_publishable_updated_fixture' } })
  assert.equal(await readFile(active, 'utf8'), updated)
  const configuredUnit = await readFile(unit, 'utf8')
  const configFile = /^EnvironmentFile=-(.*)$/m.exec(configuredUnit)[1]
  assert.match(await readFile(configFile, 'utf8'), /TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY=sb_publishable_updated_fixture/)
  // The same program starts again when only the choice of sessions differs, and
  // a rollback by hand keeps that choice.
  await sync({ config: { ...config, key: 'sb_publishable_updated_fixture' }, env: { ...env, TOGLE_NATIVE_FIND_AGENTS: '0' } })
  assert.equal(await readFile(active, 'utf8'), updated)
  assert.match(await readFile(unit, 'utf8'), /^Environment="TOGLE_NATIVE_FIND_AGENTS=0"\nEnvironment="TOGLE_NATIVE_SHARE_ALL=1"$/m)
  execFileSync('sh', [path.join(native, 'deploy-linux.sh'), '--rollback'], { env: { ...env, TOGLE_NATIVE_DEPLOY_INSTANCE: 'workflow' }, stdio: 'ignore' })
  assert.equal(await readFile(active, 'utf8'), before)
  assert.match(await readFile(unit, 'utf8'), /^Environment="TOGLE_NATIVE_FIND_AGENTS=0"\nEnvironment="TOGLE_NATIVE_SHARE_ALL=1"$/m)
  assert.equal(await readFile(path.join(home, 'builds'), 'utf8'), 'compiled\ncompiled\n')
  const argument = "a 'quoted' \$(literal)"
  await nativeHostCli('fixture-dev', ['echo-args', argument], { env })
  assert.equal(await readFile(path.join(home, 'cli-argument'), 'utf8'), argument + '\n')
  assert.equal(await readFile(unchanged, 'utf8'), 'Legacy Dev workspace')
})
