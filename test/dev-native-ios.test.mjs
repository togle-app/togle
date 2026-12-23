import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { launchNativeIos, selectIosSimulator } from '../scripts/dev-native-ios.mjs'

const runtime = 'com.apple.CoreSimulator.SimRuntime.'
const newest = { name: 'iPhone 17', udid: 'NEWEST', state: 'Shutdown', isAvailable: true }
const older = { name: 'iPhone 17', udid: 'OLDER', state: 'Booted', isAvailable: true }
const unavailable = { ...older, udid: 'UNAVAILABLE', isAvailable: false }
const customPhone = {
  name: 'Togle test phone', udid: 'CUSTOM', state: 'Shutdown', isAvailable: true,
  deviceTypeIdentifier: 'com.apple.CoreSimulator.SimDeviceType.iPhone-17'
}

test('Rust Dev reuses a booted iPhone and chooses the newest available runtime otherwise', () => {
  assert.equal(selectIosSimulator({
    [runtime + 'iOS-18-5']: [older],
    [runtime + 'iOS-26-1']: [newest]
  }), older)
  assert.equal(selectIosSimulator({
    [runtime + 'iOS-18-5']: [{ ...older, state: 'Shutdown' }],
    [runtime + 'iOS-26-1']: [newest]
  }), newest)
})

test('dev:all needs a booted or explicitly selected iPhone simulator', () => {
  const devices = {
    [runtime + 'watchOS-26-1']: [{ ...older, name: 'Apple Watch' }],
    [runtime + 'iOS-26-1']: [unavailable, { ...older, name: 'iPad' }, customPhone]
  }
  assert.equal(selectIosSimulator(devices, undefined, true), undefined)
  assert.equal(selectIosSimulator(devices, 'Togle test phone', true), customPhone)
  assert.equal(selectIosSimulator(devices, 'custom', true), customPhone)
  assert.throws(() => selectIosSimulator(devices, 'UNAVAILABLE', true), /No available iPhone/)
})

test('an ambiguous name requires a UDID unless exactly one match is booted', () => {
  const devices = {
    [runtime + 'iOS-18-5']: [older],
    [runtime + 'iOS-26-1']: [newest]
  }
  assert.equal(selectIosSimulator(devices, 'iPhone 17'), older)
  devices[runtime + 'iOS-18-5'] = [{ ...older, state: 'Shutdown' }]
  assert.throws(() => selectIosSimulator(devices, 'iPhone 17'), /Use its simulator UDID/)
})

test('iOS source watching requires an explicit simulator', async () => {
  await assert.rejects(launchNativeIos({ args: ['--watch'], env: { TOGLE_DEV_IOS_SIMULATOR: 'CUSTOM' } }),
    /disposable iPhone simulator/)
})

test('iOS source watching updates and relaunches only the pinned simulator after a successful build', { timeout: 6000 }, async t => {
  const root = mkdtempSync(path.join(tmpdir(), 'togle-native-watch-'))
  const controller = new AbortController()
  t.after(() => {
    controller.abort()
    rmSync(root, { recursive: true, force: true })
  })
  for (const folder of ['.cargo', 'android-replay', 'ghostty', 'reach', 'session', 'terminal']) {
    mkdirSync(path.join(root, 'native', folder), { recursive: true })
  }
  mkdirSync(path.join(root, 'mobile/android/app/src/main/assets/fonts'), { recursive: true })
  mkdirSync(path.join(root, 'mobile/assets/icons'), { recursive: true })
  const logo = path.join(root, 'mobile/assets/togle.png')
  writeFileSync(logo, 'fixture logo')
  const target = path.join(root, 'native/target/ios-watch')
  const ghostty = path.join(target, 'ghostty-ios-simulator-1.1.0')
  mkdirSync(ghostty, { recursive: true })
  const library = path.join(ghostty, 'libghostty-vt.dylib')
  writeFileSync(library, 'fixture')
  const errors = t.mock.method(console, 'error', () => {})
  let lists = 0, builds = 0
  const calls = []
  const commands = {
    supported: true,
    execute: async (program, args) => {
      lists++
      assert.equal(program, 'xcrun')
      assert.deepEqual(args, ['simctl', 'list', 'devices', 'available', '--json'])
      return { stdout: JSON.stringify({ devices: { [runtime + 'iOS-26-1']: [newest, customPhone] } }) }
    },
    run: async (program, args, options) => {
      calls.push([program, ...args])
      if (program === 'sh') {
        assert.equal(options.env.CARGO_TARGET_DIR, target)
        if (++builds === 1) {
          writeFileSync(path.join(root, 'mobile/assets/icons/claude.png'), 'updated shared icon')
          throw Error('Fixture build failed.')
        }
        if (builds === 2) {
          writeFileSync(logo, 'changed during compilation')
          await new Promise(resolve => setTimeout(resolve, 120))
        }
      }
      if (program === 'open') controller.abort()
    }
  }
  await launchNativeIos({
    root, commands, env: {}, signal: controller.signal, args: ['--simulator', customPhone.name, '--watch'],
    config: { accountUrl: 'https://dev-account.togle.app', key: 'sb_publishable_fixture', relay: 'wss://dev-relay.togle.app/v1' }
  })
  const packageApp = ['sh', path.join(root, 'native/android-replay/build-ios.sh'), library, '', 'workspace', 'simulator']
  const boot = ['xcrun', 'simctl', 'bootstatus', customPhone.udid, '-b']
  assert.equal(lists, 1)
  assert.deepEqual(calls, [
    boot, packageApp, boot, packageApp, boot, packageApp,
    ['xcrun', 'simctl', 'install', customPhone.udid, path.join(target, 'ios-workspace-simulator', 'Togle Native Dev.app')],
    ['xcrun', 'simctl', 'launch', '--terminate-running-process', customPhone.udid, 'app.togle.native.dev.ios'],
    ['open', '-a', 'Simulator', '--args', '-CurrentDeviceUDID', customPhone.udid]
  ])
  assert.deepEqual(errors.mock.calls.map(call => call.arguments), [['Fixture build failed.']])
})
