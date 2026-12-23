import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import timers from 'node:timers/promises'
import test from 'node:test'
import { androidInstalledRevision, repairAndroidConnection, androidReloadReady, launchNativeAndroid, watchNativeAndroid } from '../scripts/dev-native-android.mjs'
import { devInstance, pinEmulator, stackOptions } from '../scripts/dev-native-device.mjs'

const root = path.resolve(import.meta.dirname, '..')
const application = 'app.togle.native.dev'
const local = {
  local: true, accountUrl: 'http://127.0.0.1:55431', relay: 'ws://127.0.0.1:18787/v1'
}
const hosted = {
  local: false, accountUrl: 'https://dev-account.togle.app', relay: 'wss://dev-relay.togle.app/v1'
}

function fakeDevice(serial, api = '28') {
  const calls = []
  const replies = {
    'get-state': 'device',
    'shell getprop sys.boot_completed': '1',
    [`shell dumpsys activity ${application}/app.togle.devhost.TogleActivity togle-reload`]: 'TogleDevReload=ready\nTogleDevForeground=1',
    'shell getprop ro.build.version.sdk': api,
    [`shell pm path ${application}`]: 'package:/data/app/native/base.apk',
    'reverse tcp:55431 tcp:55431': '',
    'reverse tcp:18787 tcp:18787': '',
    [`shell am start -W -n ${application}/app.togle.devhost.TogleActivity`]: 'Status: ok',
    [`shell pidof ${application}`]: '12345'
  }
  return {
    calls,
    adb: async (...args) => {
      assert.deepEqual(args.slice(0, 2), ['-s', serial])
      const command = args.slice(2).join(' ')
      calls.push(command)
      assert.ok(Object.hasOwn(replies, command), 'Unexpected adb command: ' + command)
      return replies[command]
    }
  }
}

test('Android live reload waits for an explicit acknowledgement from a running Dev app', async () => {
  const status = (s, prepare, pid = '5678') => async (...args) => {
    if (args[1] === 'pidof') return pid
    assert.equal(args[1], 'dumpsys')
    return args.at(-1) === 'togle-prepare-reload' ? prepare : s
  }
  const ready = '    TogleDevReload=ready\r\n    TogleDevPrepare=1\r\n'
  assert.equal(await androidReloadReady(status(ready, ready)), true)
  assert.equal(await androidReloadReady(status(ready, 'TogleDevReload=busy')), false)
  assert.equal(await androidReloadReady(status('TogleDevReload=busy')), false)
  assert.equal(await androidReloadReady(status('ACTIVITY com.other ...')), false)
  assert.equal(await androidReloadReady(status('TogleDevReload=rea')), false)
  assert.equal(await androidReloadReady(status('No activities match', undefined, '')), true)
})

test('Android reload explains both probes using only known safe labels', async () => {
  const ready = 'TogleDevReload=ready\nTogleDevPrepare=1\nTogleDevForeground=1'
  const issues = []
  const blocked = reason => issues.push(reason)
  const check = async (first, next) => androidReloadReady(
    async (...args) => args.at(-1) === 'togle-reload' ? first : next, true, blocked)
  assert.equal(await check(ready, 'TogleDevReload=busy\nTogleDevIssue=goal\nTogleDevForeground=1'), false)
  assert.match(issues.pop(), /goal edit/)
  assert.equal(await check(ready + '\nTogleDevIssue=keyboard'), false)
  assert.match(issues.pop(), /keyboard/)
  assert.equal(await check('TogleDevReload=busy\nTogleDevIssue=private_text\nMy private text'), false)
  assert.doesNotMatch(issues.pop(), /private/)
  assert.equal(await check(ready, 'TogleDevReload=busy\nTogleDevForeground=0'), false)
  assert.match(issues.pop(), /front/)
  assert.equal(await check(ready, ready), true)
  assert.deepEqual(issues, [])
})

test('automatic Android updates wait for Dev focus during both readiness checks', async () => {
  let prepared = 0
  const probe = (before, during) => async (...args) => {
    assert.equal(args[1], 'dumpsys')
    const prepare = args.at(-1) === 'togle-prepare-reload'
    if (prepare) prepared++
    return 'TogleDevReload=ready\nTogleDevPrepare=1\n' + (prepare ? during : before)
  }
  const front = '    TogleDevForeground=1\r\n'
  const back = '    TogleDevForeground=0\r\n'
  for (const state of ['', back, 'TogleDevForeground=', front + back]) {
    assert.equal(await androidReloadReady(probe(state, front), true), false)
  }
  assert.equal(prepared, 0, 'do not checkpoint a background activity')
  assert.equal(await androidReloadReady(probe(front, back), true), false)
  assert.equal(await androidReloadReady(probe(front, front), true), true)
  assert.equal(await androidReloadReady(probe(back, back)), true, 'explicit launch still opens Dev')
  assert.equal(await androidReloadReady(async () => 'No activities match', true), false)
})

test('watch startup compares the pinned user’s installed Dev APK without inspecting app data', async () => {
  const calls = []
  const hash = 'd'.repeat(64)
  const file = '/data/app/app.togle.native.dev-hTyTFw==/base.apk'
  const device = async (...args) => {
    calls.push(args)
    return args[1] === 'pm' ? 'package:' + file : hash + '  ' + file
  }
  assert.equal(await androidInstalledRevision(device, ['--user', '10']), hash)
  assert.deepEqual(calls, [
    ['shell', 'pm', 'path', '--user', '10', application],
    ['shell', 'sha256sum', file]
  ])
  for (const value of ['package:/data/app/../private/base.apk', 'package:/data/app/a/base.apk\npackage:/data/app/a/split.apk', '']) {
    const unsafe = async (...args) => { assert.equal(args[1], 'pm'); return value }
    assert.equal(await androidInstalledRevision(unsafe, []), undefined)
  }
})

test('Native Dev reconnect pins the selected device and forwards only local account and relay ports', async t => {
  t.mock.method(timers, 'setTimeout', async () => {})
  const { adb, calls } = fakeDevice('emulator-5564')
  await launchNativeAndroid({
    root, adb, config: local, env: { ANDROID_SERIAL: 'emulator-5554' },
    args: ['--connect', '--serial', 'emulator-5564']
  })
  assert.deepEqual(calls, [
    'get-state', 'shell getprop sys.boot_completed', 'shell getprop ro.build.version.sdk',
    `shell pm path ${application}`, 'reverse tcp:55431 tcp:55431', 'reverse tcp:18787 tcp:18787',
    `shell am start -W -n ${application}/app.togle.devhost.TogleActivity`, `shell pidof ${application}`
  ])
})

test('Native Dev reconnect leaves ADB port mappings alone for hosted services', async t => {
  t.mock.method(timers, 'setTimeout', async () => {})
  const { adb, calls } = fakeDevice('emulator-5564')
  await launchNativeAndroid({ root, adb, config: hosted, env: {}, args: ['--serial', 'emulator-5564', '--connect'] })
  assert.ok(calls.some(call => call.startsWith('shell am start')))
  assert.ok(calls.every(call => !call.startsWith('reverse ')))
})

test('Native Dev refuses a device below API 28 before installation or launch', async () => {
  const { adb, calls } = fakeDevice('emulator-5564', '24')
  await assert.rejects(launchNativeAndroid({
    root, adb, config: local, env: {}, args: ['--serial', 'emulator-5564', '--prebuilt']
  }), /API 28/)
  assert.deepEqual(calls, ['get-state', 'shell getprop sys.boot_completed', 'shell getprop ro.build.version.sdk'])
})

test('the Android watcher is optional when ADB is unavailable', async () => {
  const signal = new AbortController().signal
  let attempts = 0
  const adb = async () => {
    attempts++
    throw Object.assign(Error('adb missing'), { code: 'ENOENT' })
  }
  await watchNativeAndroid({ root, adb, config: local, signal, env: {} })
  assert.equal(attempts, 1)
})

test('the Android watcher reconnects to an existing Native workspace without reinstalling', async t => {
  const controller = new AbortController()
  t.mock.method(timers, 'setTimeout', async ms => {
    if (ms === 4000) controller.abort()
  })
  const { adb, calls } = fakeDevice('emulator-5564')
  await watchNativeAndroid({ root, adb, config: local, signal: controller.signal, env: { ANDROID_SERIAL: 'emulator-5564' } })
  assert.equal(calls.filter(call => call.startsWith('shell am start')).length, 1)
  assert.ok(calls.every(call => !call.startsWith('install ')))
})

test('Android source watching requires an explicit emulator serial', async () => {
  const adb = () => assert.fail('The device selector should be checked before querying ADB.')
  for (const args of [['--watch'], ['--serial', 'usb-phone', '--watch']]) {
    await assert.rejects(launchNativeAndroid({ root, adb, config: local, env: { ANDROID_SERIAL: 'emulator-5554' }, args }),
      /disposable Android emulator/)
  }
})

test('Android source saves coalesce and apply only to the pinned emulator', { timeout: 6000 }, async t => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'togle-native-watch-'))
  const controller = new AbortController()
  t.after(() => {
    controller.abort()
    rmSync(fixture, { recursive: true, force: true })
  })
  for (const folder of ['.cargo', 'android-replay', 'ghostty', 'reach', 'session', 'terminal']) {
    mkdirSync(path.join(fixture, 'native', folder), { recursive: true })
  }
  const fonts = path.join(fixture, 'mobile/android/app/src/main/assets/fonts')
  mkdirSync(fonts, { recursive: true })
  mkdirSync(path.join(fixture, 'mobile/assets/icons'), { recursive: true })
  const icon = path.join(fixture, 'mobile/assets/icons/usage.png')
  const source = path.join(fixture, 'native/android-replay/ui.rs')
  const keyboard = path.join(fixture, 'native/terminal/src/keyboard.rs')
  mkdirSync(path.dirname(keyboard), { recursive: true })
  writeFileSync(keyboard, '// initial keyboard')
  const font = path.join(fonts, 'Togle-Text-Regular.ttf')
  const signingTarget = path.join(fixture, 'configured-native-target')
  writeFileSync(source, '// initial')
  writeFileSync(font, 'fixture font')
  t.mock.method(timers, 'setTimeout', async () => {})
  const errors = t.mock.method(console, 'error', () => controller.abort())
  const serial = 'emulator-5574'
  const { adb: original } = fakeDevice(serial)
  const installs = []
  let avd = 'Togle_Watch_Fixture'
  let builds = 0, waiting = 0
  const adb = async (...args) => {
    assert.deepEqual(args.slice(0, 2), ['-s', serial])
    const command = args.slice(2).join(' ')
    if (command === 'emu avd name') return avd + '\nOK'
    if (command === 'shell getprop ro.product.cpu.abilist') return 'x86_64'
    if (builds === 3 && command.endsWith(' togle-reload') && ++waiting === 1) {
      writeFileSync(font, 'updated fixture font') // Unchanged while the app is in the background.
      return 'TogleDevReload=ready\nTogleDevForeground=0'
    }
    if (command.startsWith('install ')) {
      if (builds === 3) assert.equal(waiting, 2, 'never switch away from another app')
      installs.push(args.slice(2))
      return 'Success'
    }
    const result = await original(...args)
    if (command.startsWith('shell pidof') && builds === 2) writeFileSync(font, 'updated fixture font')
    if (command.startsWith('shell pidof') && builds === 3) writeFileSync(icon, 'updated shared icon')
    if (command.startsWith('shell pidof') && builds === 4) writeFileSync(keyboard, '// shared keyboard change')
    return result
  }
  const buildApk = async (context, abi, mode) => {
    assert.equal(context.target, path.join(signingTarget, 'android-watch'))
    assert.equal(context.signingTarget, signingTarget)
    assert.equal(abi, 'x86_64')
    assert.equal(mode, 'build')
    builds++
    if (builds === 1) {
      writeFileSync(source, '// first save')
      writeFileSync(source, '// second save')
      // Hold the fake build open until Windows delivers the file events.
      await new Promise(resolve => setTimeout(resolve, 80))
    }
    if (builds === 5) avd = 'Different_Emulator'
    return 'fixture-' + builds + '.apk'
  }
  await launchNativeAndroid({
    root: fixture, adb, buildApk, fingerprint: async path => path, config: hosted, env: { CARGO_TARGET_DIR: signingTarget },
    signal: controller.signal, args: ['--watch', '--serial', serial]
  })
  assert.equal(builds, 5, 'a keyboard-only save reaches the phone watcher')
  assert.deepEqual(installs, [['install', '-r', 'fixture-2.apk'], ['install', '-r', 'fixture-3.apk'], ['install', '-r', 'fixture-4.apk']], 'never install a build superseded by a save')
  assert.match(errors.mock.calls[0].arguments[0], /different emulator/)
})

test('LDPlayer watch recovers after ADB timeouts without another save or duplicate install', { timeout: 6000 }, async t => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'togle-native-ld-'))
  const controller = new AbortController()
  t.after(() => {
    controller.abort()
    rmSync(fixture, { recursive: true, force: true })
  })
  for (const folder of ['.cargo', 'android-replay', 'ghostty', 'reach', 'session', 'terminal']) {
    mkdirSync(path.join(fixture, 'native', folder), { recursive: true })
  }
  mkdirSync(path.join(fixture, 'mobile/android/app/src/main/assets/fonts'), { recursive: true })
  mkdirSync(path.join(fixture, 'mobile/assets/icons'), { recursive: true })
  writeFileSync(path.join(fixture, 'native/android-replay/ui.rs'), '// only save')
  const timer = globalThis.setTimeout
  t.mock.method(globalThis, 'setTimeout', (fn, ms, ...args) => timer(fn, ms === 15_000 ? 10 : ms, ...args))
  t.mock.method(timers, 'setTimeout', async () => {})
  const errors = t.mock.method(console, 'error', () => {})
  const serial = 'emulator-5564'
  const env = { ANDROID_SERIAL: serial, TOGLE_LDPLAYER_HOME: 'test' }
  const digest = 'a'.repeat(64)
  let bootChecks = 0, installs = 0, opened = 0, verified = 0
  const { adb: original } = fakeDevice(serial)
  const timeout = () => { throw Object.assign(Error('ADB timeout'), { killed: true }) }
  const adb = async (...args) => {
    assert.deepEqual(args.slice(0, 2), ['-s', serial])
    const command = args.slice(2).join(' ')
    if (command === 'shell am get-current-user') return '10'
    if (command === 'shell cat /proc/sys/kernel/random/boot_id') {
      bootChecks++
      if ([1, 3].includes(bootChecks)) timeout()
      return '12345678-abcd-abcd-abcd-123456789abc'
    }
    if (command === 'shell getprop ro.product.cpu.abilist') return 'x86_64'
    if (command === 'shell pm path --user 10 ' + application) return 'package:/data/app/dev/base.apk'
    if (command === 'shell sha256sum /data/app/dev/base.apk') {
      verified++
      return (installs ? digest : 'b'.repeat(64)) + '  /data/app/dev/base.apk'
    }
    if (command === 'install -r --user 10 dev.apk') {
      installs++
      timeout()
    }
    if (command === 'shell am start -W --user 10 -n ' + application + '/app.togle.devhost.TogleActivity') {
      opened++
      return 'Status: ok'
    }
    if (command === 'shell pidof ' + application) {
      timer(() => controller.abort(), 20)
      return '12345'
    }
    return original(...args)
  }
  await launchNativeAndroid({
    root: fixture, adb, env, config: hosted, signal: controller.signal,
    args: ['--watch', '--serial', serial], buildApk: async () => 'dev.apk',
    fingerprint: async () => digest,
    listInstances: async () => '5,Togle Dev,10,20,1,1234,5678,720,1560,280'
  })
  assert.equal(errors.mock.calls.length, 2)
  assert.equal(installs, 1)
  assert.equal(verified, 2)
  assert.equal(opened, 1)
})

test('dev:live selects only a configured emulator and accepts an explicit override', () => {
  assert.deepEqual(stackOptions(['--watch', 'demo'], {}, { ANDROID_SERIAL: 'emulator-5564' }),
    { watch: true, lan: false, serial: 'emulator-5564', target: 'demo' })
  assert.equal(stackOptions(['--watch'], { ANDROID_SERIAL: 'physical-device' }, {}).serial, undefined)
  assert.equal(stackOptions(['--serial', 'emulator-5564', '--watch'], { ANDROID_SERIAL: 'emulator-5554' }, {}).serial, 'emulator-5564')
  assert.throws(() => stackOptions(['--watch', '--serial', 'other'], {}, {}))
  assert.throws(() => stackOptions(['--watch', 'one', 'two'], {}, {}))
})

test('LDPlayer pin verifies the configured Dev instance, process, boot and Android user without an AVD console', async () => {
  const serial = 'emulator-5564'
  const settings = { ANDROID_SERIAL: serial, TOGLE_LDPLAYER_HOME: 'test' }
  const row = '5,Togle Dev,10,20,1,1234,5678,720,1560,280'
  let user = '10', listing = row, boot = '12345678-abcd-abcd-abcd-123456789abc'
  const device = async (...args) => {
    if (args.join(' ') === 'shell am get-current-user') return user
    assert.equal(args.join(' '), 'shell cat /proc/sys/kernel/random/boot_id')
    return boot
  }
  const pin = await pinEmulator({ serial, device, get: key => settings[key], listInstances: async () => listing })
  assert.equal(pin.user, '10')
  await pin.confirm()
  user = '0'
  await assert.rejects(pin.confirm(), /user changed/)
  user = '10'
  listing = row.replace('1234', '9876')
  await assert.rejects(pin.confirm(), /instance/)
  listing = row
  boot = boot.replace('ab', 'ee')
  await assert.rejects(pin.confirm(), /instance/)
  assert.throws(() => devInstance(row, 'emulator-5554'))
  assert.throws(() => devInstance(row + '\n' + row, serial))
  assert.throws(() => devInstance(row.replace('Togle Dev', 'Other user'), serial))
})

test('the Native Android packager reuses the configured Dev key without replacing it', { skip: process.platform !== 'win32' }, t => {
  const fixture = mkdtempSync(path.join(tmpdir(), 'togle-native-signing-'))
  t.after(() => rmSync(fixture, { recursive: true, force: true }))
  const normal = path.join(fixture, 'configured')
  const watched = path.join(normal, 'android-watch')
  const legacy = path.join(fixture, 'legacy')
  for (const folder of [normal, watched, legacy]) mkdirSync(path.join(folder, 'android-replay'), { recursive: true })
  const key = target => path.join(target, 'android-replay/debug.keystore')
  for (const [target, bytes] of [[normal, 'normal signer'], [watched, 'old watch signer'], [legacy, 'legacy signer']]) {
    writeFileSync(key(target), bytes)
  }
  const script = `
    $ErrorActionPreference = 'Stop'
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($env:TOGLE_TEST_BUILD_SCRIPT, [ref]$null, [ref]$null)
    $function = $ast.Find({ param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Get-TogleAndroidDevKey' }, $true)
    . ([scriptblock]::Create($function.Extent.Text))
    $normal = $env:TOGLE_TEST_SIGNING_NORMAL
    $legacy = $env:TOGLE_TEST_SIGNING_LEGACY
    Get-TogleAndroidDevKey $normal $legacy
    $fresh = Join-Path (Split-Path -Parent $normal) 'new-signing-target'
    Get-TogleAndroidDevKey $fresh $legacy
    $racing = Join-Path (Split-Path -Parent $normal) 'concurrent-signing-target'
    $winner = Join-Path $racing 'android-replay/debug.keystore'
    $env:JAVA_HOME = Split-Path -Parent $normal
    function Invoke-TogleBuildTool {
      param([string] $Program, [string[]] $Arguments)
      $pending = $Arguments[[array]::IndexOf($Arguments, '-keystore') + 1]
      [IO.File]::WriteAllText($pending, 'generated candidate')
      [IO.File]::WriteAllText($winner, 'concurrent signer')
    }
    Get-TogleAndroidDevKey $racing (Join-Path $racing 'absent-legacy')
  `
  const result = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
    encoding: 'utf8', windowsHide: true, env: {
      ...process.env, TOGLE_TEST_BUILD_SCRIPT: path.join(root, 'native/android-replay/build.ps1'),
      TOGLE_TEST_SIGNING_NORMAL: normal, TOGLE_TEST_SIGNING_LEGACY: legacy
    }
  })
  assert.equal(result.status, 0, result.stderr)
  const fresh = path.join(fixture, 'new-signing-target')
  const racing = path.join(fixture, 'concurrent-signing-target')
  assert.deepEqual(result.stdout.trim().split(/\r?\n/).map(value => path.normalize(value)), [key(normal), key(fresh), key(racing)])
  assert.equal(readFileSync(key(normal), 'utf8'), 'normal signer')
  assert.equal(readFileSync(key(watched), 'utf8'), 'old watch signer')
  assert.equal(readFileSync(key(legacy), 'utf8'), 'legacy signer')
  assert.equal(readFileSync(key(fresh), 'utf8'), 'legacy signer')
  assert.equal(readFileSync(key(racing), 'utf8'), 'concurrent signer')
})

test('a restarted LDPlayer needs the same user, randomized install, package contents and foreground Dev', async () => {
  const serial = 'emulator-5564'
  const base = '/data/app/app.togle.native.dev-d0Pqr5j0xxxx0012==/base.apk'
  let installed = base, hash = 'a'.repeat(64), user = '10', boot = '1'.repeat(36), pid = '1234'
  let foreground = 1, routes = 'host-1 tcp:55431 tcp:55431'
  const restored = []
  const device = async (...args) => {
    const command = args.join(' ')
    if (command === 'shell am get-current-user') return user
    if (command === 'shell cat /proc/sys/kernel/random/boot_id') return boot
    if (command === 'shell pm path --user 10 ' + application) return 'package:' + installed
    if (command === 'shell sha256sum ' + base) return hash + '  ' + base
    if (command === 'shell dumpsys activity ' + application + '/app.togle.devhost.TogleActivity togle-reload') {
      return 'TogleDevForeground=' + foreground
    }
    if (command === 'reverse --list') return routes
    if (command.startsWith('reverse --no-rebind ')) {
      restored.push(command)
      return ''
    }
    assert.fail('Unexpected ADB request during recovery: ' + command)
  }
  const identify = device => pinEmulator({ device, serial, get: key => key === 'ANDROID_SERIAL' ? serial : 'test',
    listInstances: async () => '5,Togle Dev,10,20,1,' + pid + ',5678,720,1560,280' })
  const old = await identify(device)
  const watch = { base, lastOpened: hash, installed: hash, pin: old, identify }
  const repair = () => repairAndroidConnection(watch, device, local)
  boot = '2'.repeat(36)
  pid = '9999'
  user = '0'
  await assert.rejects(repair(), /user changed/)
  user = '10'
  installed = base.replace('0012', '3456')
  await assert.rejects(repair(), /instance changed/)
  installed = base
  hash = 'b'.repeat(64)
  await assert.rejects(repair(), { code: 'LD_INSTALL_CHANGED' })
  hash = watch.lastOpened
  foreground = 0
  await assert.rejects(repair(), /front/)
  foreground = 1
  await repairAndroidConnection(watch, device, local, () => true)
  assert.equal(watch.pin, old)
  assert.deepEqual(restored, [])
  await repair()
  assert.notEqual(watch.pin, old)
  await watch.pin.confirm()
  await assert.rejects(old.confirm(), /instance changed/)
  assert.deepEqual(restored, ['reverse --no-rebind tcp:18787 tcp:18787'])
  routes += '\nhost-1 tcp:18787 tcp:18787'
  await repair()
  routes = routes.replace('tcp:18787 tcp:18787', 'tcp:18787 tcp:12345')
  await assert.rejects(repair(), /another service/)
  routes = routes.split('\n').at(-1)
  await assert.rejects(repair(), { code: 'LD_PORT_BUSY' })
  assert.equal(restored.length, 1)
})

test('watch mode cannot adopt an unverifiable Android installation', async () => {
  const pin = { user: '10', confirm: async () => { throw Object.assign(Error('instance changed'), { code: 'LD_RESTART' }) } }
  for (const base of [undefined, '/data/app/dev/base.apk', '/data/app/other.application-a5b456789012/base.apk']) {
    await assert.rejects(repairAndroidConnection({ pin, base, lastOpened: 'a'.repeat(64) },
      async () => assert.fail('Should not contact an unverified device'), local), /instance changed/)
  }
})
