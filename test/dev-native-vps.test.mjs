import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { cp, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { nativeHostCli, snapshotNativeHost, syncNativeHost } from '../scripts/dev-native-vps.mjs'

test('VPS setup rejects an unknown alias and accepts no additional commands', () => {
  for (const args of [['different'], ['approved', 'device-grant'], ['-oBadOption'], []]) {
    assert.throws(() => execFileSync(process.execPath, [path.resolve(import.meta.dirname, '../scripts/dev-native-vps.mjs'),
      '--pair', ...args], { env: { ...process.env, TOGLE_NATIVE_PAIR_ALIAS: 'approved' }, stdio: 'pipe', windowsHide: true }),
      /Use the selected Native Dev VPS/)
  }
})

test('host source revisions skip timestamp-only saves and UI changes', async t => {
  const root = await mkdtemp(path.join(tmpdir(), 'togle-host-archive-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  execFileSync('git', ['init', '-q'], { cwd: root, windowsHide: true })
  const host = path.join(root, 'native/host/src')
  const desktop = path.join(root, 'native/terminal/src/bin')
  await Promise.all([host, desktop].map(folder => mkdir(folder, { recursive: true })))
  const program = path.join(host, 'main.rs')
  const preview = path.join(desktop, 'preview.rs')
  await writeFile(program, 'host')
  await writeFile(preview, 'unrelated')
  const take = previous => snapshotNativeHost(root, undefined, process.env, previous)
  const original = await take()
  await writeFile(program, 'host')
  await writeFile(preview, 'new UI code')
  assert.equal(await take(original), original)
  await writeFile(program, 'edit')
  const edited = await take(original)
  assert.notEqual(edited.revision, original.revision)
  await writeFile(program, 'host')
  assert.equal((await take(edited)).revision, original.revision)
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
  for (const blocker of ['Host has active sessions', 'An Inbox agent is still answering']) {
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
