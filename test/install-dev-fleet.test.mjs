// The install script for other computers runs here with made-up programs and a made-up network.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { after, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const root = mkdtempSync(path.join(os.tmpdir(), 'togle-fleet-'))
after(() => rmSync(root, { recursive: true, force: true }))
mkdirSync(path.join(root, 'scripts'))
for (const name of ['dev-config.mjs', 'install-dev-fleet.mjs']) {
  copyFileSync(fileURLToPath(new URL('../scripts/' + name, import.meta.url)), path.join(root, 'scripts', name))
}
const services = `TOGLE_DEV_ACCOUNT_URL=https://dev-account.togle.app
TOGLE_DEV_ACCOUNT_KEY=sb_publishable_dummy
TOGLE_DEV_RELAY=wss://dev-relay.togle.app/v1
`
writeFileSync(path.join(root, 'made-up.mjs'), String.raw`
import child from 'node:child_process'
import { syncBuiltinESMExports } from 'node:module'
import path from 'node:path'
const now = JSON.parse(process.env.MADE_UP)
Object.defineProperty(process, 'platform', { value: now.platform ?? 'win32', configurable: true })
Object.defineProperty(process, 'arch', { value: now.arch ?? 'x64', configurable: true })
const commit = '1'.repeat(40)
const git = {
  branch: now.branch ?? 'build', status: now.edits ? ' M file' : '', 'rev-parse': commit,
  remote: now.remote ?? 'https://github.com/togle-app/togle.git',
  'ls-remote': (now.newer ? '2'.repeat(40) : commit) + '\trefs/heads/build'
}
child.execFileSync = (cmd, args, options) => {
  const name = path.win32.basename(cmd)
  if (name === 'git') return git[args[0]]
  if (name === 'cargo' || name === 'xcrun') return ''
  if (name === 'powershell.exe' && args.at(-1) === 'Get-ExecutionPolicy') return now.policy ?? 'RemoteSigned'
  if (name === 'rustc') return 'host: x86_64-pc-windows-' + (now.rust ?? 'msvc')
  if (name === 'vswhere.exe') return now.compiler === false ? '' : 'C:\\VS'
  if (name === 'where.exe') {
    if (now.compiler === false) throw Error('not found')
    return 'C:\\mingw\\' + args[0]
  }
  if (now.installs && cmd === process.execPath && args[1] === 'pack') {
    if (options.env.TOGLE_DEV_RELAY !== 'wss://dev-relay.togle.app/v1') throw Error('another relay')
    return 'built\n' + path.join(import.meta.dirname, 'dist-native-dev/Togle-Native-Dev-abc/Togle Native Dev.cmd')
  }
  if (now.installs && name === 'powershell.exe' && args.at(-1) === 'Togle-Native-Dev-abc') return ''
  throw Error('unexpected program ' + name)
}
syncBuiltinESMExports()
globalThis.fetch = async (url, options) => {
  const relay = url === 'https://dev-relay.togle.app/v1'
  if (!relay && url !== 'https://dev-account.togle.app/auth/v1/health') throw Error('another service')
  if (relay && options.headers.apikey || options.redirect !== 'error') throw Error('the key went to the wrong place')
  return { status: now.down ? 503 : relay ? 426 : 200 }
}
`)

function install(now, settings = services, more = []) {
  const file = path.join(root, 'settings.env')
  writeFileSync(file, settings)
  const env = { ...process.env, MADE_UP: JSON.stringify(now), TOGLE_GHOSTTY_VT: file }
  for (const name of Object.keys(env)) if (/^TOGLE_(DEV|NATIVE)_/.test(name)) delete env[name]
  const args = ['--import', './made-up.mjs', 'scripts/install-dev-fleet.mjs', '--settings', file, ...more]
  const done = spawnSync(process.execPath, args, { cwd: root, env, windowsHide: true, encoding: 'utf8' })
  const said = done.stdout + done.stderr
  assert.doesNotMatch(said, /sb_publishable_dummy|secret_fixture|not_for_a_build/)
  return { ok: done.status === 0, said }
}
const check = (now, settings, more = []) => install(now, settings, ['--check', ...more])

test('a computer that can build passes the check', () => {
  for (const [now, more] of [[{}], [{ rust: 'gnu' }], [{ platform: 'linux' }], [{ platform: 'darwin', arch: 'arm64' }, ['--iphone']]]) {
    const { ok, said } = check(now, services, more)
    assert.ok(ok, JSON.stringify(now) + said)
  }
})

test('the check says what stops the build before anything takes long', () => {
  for (const [now, words] of [
    [{ policy: 'Restricted' }, /Set-ExecutionPolicy -Scope CurrentUser RemoteSigned/],
    [{ policy: 'AllSigned' }, /blocks local scripts/],
    [{ compiler: false }, /Desktop development with C\+\+/],
    [{ compiler: false, rust: 'gnu' }, /gcc and dlltool/],
    [{ branch: 'main' }, /build branch/],
    [{ edits: true }, /has edits/],
    [{ newer: true }, /not the latest/],
    [{ remote: 'https://github.com/other/different.git' }, /togle-app\/togle/],
    [{ down: true }, /HTTP 503/],
    [{ arch: 'arm64' }, /supports x86-64/]
  ]) {
    const { ok, said } = check(now)
    assert.ok(!ok, JSON.stringify(now))
    assert.match(said, words)
  }
  assert.ok(!check({ platform: 'linux' }, services, ['--iphone']).ok)
})

test('only the public settings of the shared Dev service are taken', () => {
  for (const settings of [
    services.replace('https://dev-account.togle.app', 'http://127.0.0.1:55431').replace('wss://dev-relay.togle.app', 'ws://127.0.0.1:18787'),
    services.replace('sb_publishable_dummy', 'secret_fixture'),
    services.replace('dev-relay', 'togle-courier'),
    services.replace('dev-relay', 'prod-relay'),
    services + 'PRIVATE_VALUE=not_for_a_build\n',
    ''
  ]) assert.ok(!check({}, settings).ok, settings)
})

test('the package of this build is the one that gets installed', () => {
  const { ok, said } = install({ installs: true })
  assert.ok(ok, said)
  assert.match(said, /Installed build 1{40}/)
})
