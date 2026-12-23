import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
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

test('every npm command starts a script that is there', () => {
  const { scripts } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  const actions = readFileSync(path.join(root, 'scripts/dev.mjs'), 'utf8')
  for (const [name, command] of Object.entries(scripts)) {
    const [, action, file] = /^(?:npm run dev -- ([\w-]+)(?: --watch)?|node (scripts\/[\w-]+\.mjs)|node --test .+)$/.exec(command) ??
      assert.fail(name + ' runs ' + command)
    if (action) assert(actions.includes(`'${action}'`), name)
    if (file) assert(existsSync(path.join(root, file)), name)
  }
  const unknown = spawnSync(process.execPath, ['scripts/dev.mjs', 'no-such-command'], { cwd: root, windowsHide: true, encoding: 'utf8' })
  assert.equal(unknown.status, 1)
  assert.match(unknown.stderr, /Unknown Dev command/)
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
