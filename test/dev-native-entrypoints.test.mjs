import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { buildNativeAndroid } from '../scripts/dev-native-android.mjs'
import { buildNativeIos } from '../scripts/dev-native-ios.mjs'

const root = path.resolve(import.meta.dirname, '..')
const config = { accountUrl: 'https://dev-account.togle.app', key: 'sb_publishable_fixture', relay: 'wss://dev-relay.togle.app/v1' }
function scratch(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 'togle-native-entry-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

test('the Dev build and pack commands route to the Rust launcher without an Electron installation', t => {
  const dir = scratch(t)
  const scripts = path.join(dir, 'scripts')
  mkdirSync(scripts)
  for (const file of ['build.cjs', 'channels.cjs', 'build-tools.cjs']) {
    copyFileSync(path.join(root, 'scripts', file), path.join(scripts, file))
  }
  writeFileSync(path.join(scripts, 'dev.mjs'), 'console.log(JSON.stringify(process.argv.slice(2)))')
  const run = (...args) => spawnSync(process.execPath, ['scripts/build.cjs', ...args], {
    cwd: dir, env: { ...process.env, TOGLE_RELEASE_CHANNEL: 'dev' }, windowsHide: true, encoding: 'utf8'
  })
  for (const [input, output] of [[['build'], ['build']], [['package', '--dir'], ['pack']]]) {
    const result = run(...input)
    assert.equal(result.status, 0, result.stderr)
    assert.deepEqual(JSON.parse(result.stdout), output)
  }
  const publish = run('package', '--publish', 'always')
  assert.equal(publish.status, 1)
  assert.match(publish.stderr, /Dev is local/)
})

test('desktop and phone Dev commands keep the legacy apps explicitly selectable', () => {
  const scripts = dir => JSON.parse(readFileSync(path.join(root, dir, 'package.json'), 'utf8')).scripts
  const desktop = scripts('.')
  assert.equal(desktop['dev:desktop'], 'npm run dev -- desktop')
  assert.equal(desktop['dev:legacy'], 'npm run dev -- legacy-desktop')
  assert.match(desktop['build:legacy'], /legacy-build/)
  assert.match(desktop['pack:legacy'], /legacy-package/)
  const phone = scripts('mobile')
  for (const name of ['start', 'android', 'ios']) {
    assert.equal(phone[name], 'npm --prefix .. run dev:' + (name === 'start' ? 'mobile' : name) + ' --')
    assert.match(phone[name + ':legacy'], /^expo /)
  }
})

test('building Android without ADB produces both CPU packages, or an explicitly isolated fixture', async () => {
  const options = {
    root, env: {}, config, adb: () => assert.fail('a build must not interact with any phone'),
    buildApk: async ({ target }, abi, mode) => {
      assert.equal(target, path.join(root, 'native/target'))
      return [abi, mode]
    }
  }
  assert.deepEqual(await buildNativeAndroid(options), [['x86_64', 'build'], ['arm64-v8a', 'build']])
  const args = ['--fixture', '--abi', 'x86_64']
  assert.deepEqual(await buildNativeAndroid({ ...options, args }), [['x86_64', 'fixture']])
  assert.equal(args[0], '--fixture')
  for (const input of [['--abi', 'bad'], ['--serial', 'device'], ['--fixture', '--fixture'], ['--watch']]) {
    await assert.rejects(buildNativeAndroid({ ...options, args: input }), /build:android/)
  }
  const controller = new AbortController()
  controller.abort()
  await assert.rejects(buildNativeAndroid({ ...options, signal: controller.signal }), { name: 'AbortError' })
})

test('building iOS uses the correct terminal library and never selects or launches a phone', async t => {
  const dir = scratch(t)
  const target = path.join(dir, 'native/target')
  const calls = []
  const commands = {
    supported: true,
    run: async (program, args, { env }) => {
      assert.equal(env.TOGLE_NATIVE_ACCOUNT_URL, config.accountUrl)
      assert.equal(env.TOGLE_NATIVE_RELAY_URL, config.relay)
      calls.push([program, ...args])
      if (program === 'xcrun') writeFileSync(args.at(-1), 'fixture')
    }
  }
  const base = { root: dir, config, commands, env: {} }
  await assert.rejects(buildNativeIos({ ...base, args: ['--device'] }), /TOGLE_NATIVE_IOS_SIGN_IDENTITY/)
  await assert.rejects(buildNativeIos({ ...base, args: ['--watch'] }), /build:ios/)
  await assert.rejects(buildNativeIos({ ...base, commands: { supported: false } }), /Mac with Xcode/)
  assert.equal(calls.length, 0)
  for (const destination of ['simulator', 'device']) {
    const device = destination === 'device'
    const env = device ? { TOGLE_NATIVE_IOS_SIGN_IDENTITY: 'test', TOGLE_NATIVE_IOS_PROVISION: 'fixture' } : {}
    const app = await buildNativeIos({ ...base, env, args: device ? ['--device'] : [] })
    assert.equal(app, path.join(target, 'ios-workspace-' + destination, 'Togle Native Dev.app'))
    assert.deepEqual(calls.map(row => row[0]), ['ruby', 'xcrun', 'sh'])
    assert.equal(calls[1][2], device ? 'iphoneos' : 'iphonesimulator')
    assert(calls[1].some(value => value.includes(path.join(device ? 'ios-arm64' : 'ios-arm64-simulator', 'libghostty-vt-fat.a'))))
    assert.deepEqual(calls[2].slice(2), [
      path.join(target, 'ghostty-ios-' + destination + '-1.1.0/libghostty-vt.dylib'), '', 'workspace', destination
    ])
    calls.length = 0
  }
})
