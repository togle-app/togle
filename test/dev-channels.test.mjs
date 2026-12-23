import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import timers, { setTimeout as delay } from 'node:timers/promises'
import { rolldown } from 'rolldown'
import { accountConfig, configureDevAgents, devConfig, productionConfig, selectTerminalAgents, terminalAgentsSelected } from './.build/togle.mjs'
import channels from '../scripts/channels.cjs'
import { connectAndroid, readyDevice, syncEmulatorClock } from '../scripts/dev-android.mjs'
import { syncQueue } from '../scripts/dev-watch.mjs'

const { channelOn, releaseChannel } = channels
const temp = async t => {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'togle-dev-test-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  return dir
}

test('Dev terminal profiles are a per-machine opt-in and keep the same CLI homes and sign-ins across restarts', async t => {
  const data = await temp(t)
  const defaults = path.join(data, 'defaults')
  const shell = { CODEX_HOME: path.join(data, 'custom-codex'), HERMES_HOME: path.join(data, 'normal-hermes'),
    OPENAI_API_KEY: 'stand-in', CLAUDE_CODE_OAUTH_TOKEN: 'stand-in' }
  const isolated = { ...shell }
  assert.equal(configureDevAgents(data, defaults, isolated), false)
  assert.deepEqual(isolated, { CODEX_HOME: path.join(defaults, 'codex'), HERMES_HOME: path.join(defaults, 'hermes'),
    CLAUDE_CONFIG_DIR: path.join(defaults, 'claude') })
  selectTerminalAgents(data, true)
  selectTerminalAgents(data, true)
  assert.equal(terminalAgentsSelected(await temp(t)), false)
  const terminal = { ...shell }
  assert.equal(configureDevAgents(data, defaults, terminal), true)
  assert.deepEqual(terminal, shell)
  const standard = {}
  assert.equal(configureDevAgents(data, defaults, standard), true)
  assert.deepEqual(standard, {}, 'unset means the CLI’s normal home, including Claude’s settings')
  selectTerminalAgents(data, false)
  assert.equal(terminalAgentsSelected(data), false)
  assert.deepEqual(terminal, shell, 'a pending change cannot switch a running agent')
  await writeFile(path.join(data, 'agent-homes'), 'unknown')
  assert.equal(terminalAgentsSelected(data), false)
})

test('work on build, publish prereleases from beta and stable versions from main', () => {
  assert.equal(channelOn('build'), 'dev')
  assert.equal(channels.displayVersion('dev', '1.0.0-beta.62'), '1.0.0-dev')
  assert.equal(channels.displayVersion('beta', '1.0.0-beta.62'), '1.0.0-beta.62')
  assert.equal(channels.displayVersion('stable', '1.0.0'), '1.0.0')
  assert.equal(channelOn('beta'), 'beta')
  assert.equal(channelOn('main'), 'stable')
  assert.equal(releaseChannel('beta', '1.0.0-beta.62'), 'beta')
  assert.equal(releaseChannel('main', '1.0.0', 'stable'), 'stable')
  for (const [branch, version, override] of [
    ['build', '1.0.0-beta.62'], ['build', '1.0.0', 'stable'], ['', '1.0.0'], ['beta', '1.0.0'],
    ['main', '1.0.0-beta.62'], ['main', '1.0.0', 'beta'], ['beta', '1.0.0-beta.1', 'dev']
  ]) assert.throws(() => releaseChannel(branch, version, override))
})

test('Dev uses only its own settings, even with release variables in the shell', async t => {
  const dir = await temp(t)
  const beta = { TOGLE_ACCOUNT_SUPABASE_URL: 'https://ipqnsfzjepjhdbbpwjfu.supabase.co',
    TOGLE_ACCOUNT_SUPABASE_KEY: 'sb_publishable_beta', TOGLE_COURIER: 'wss://togle-courier.togle.app/v1' }
  const empty = { accountUrl: '', key: '', relay: '', local: false }
  assert.deepEqual(devConfig(dir, beta), empty)
  assert.deepEqual(productionConfig(beta), empty)
  await mkdir(path.join(dir, 'dist-dev'))
  await writeFile(path.join(dir, 'dist-dev', 'services.env'),
    'TOGLE_DEV_ACCOUNT_URL=http://127.0.0.1:55431\nTOGLE_DEV_ACCOUNT_KEY=sb_publishable_local\nTOGLE_DEV_RELAY=ws://127.0.0.1:18787/v1\n')
  const local = devConfig(dir, beta)
  assert.deepEqual(local, { accountUrl: 'http://127.0.0.1:55431', key: 'sb_publishable_local', relay: 'ws://127.0.0.1:18787/v1', local: true })
  assert.equal(accountConfig(local.accountUrl, local.key, true).publicKey, local.key)
  assert.throws(() => accountConfig(local.accountUrl, 'sb_secret_example', true))
  assert.throws(() => devConfig(dir, { TOGLE_DEV_RELAY: beta.TOGLE_COURIER }))
  await writeFile(path.join(dir, '.env.dev'), 'TOGLE_DEV_ACCOUNT_KEY=sb_publishable_team')
  assert.throws(() => devConfig(dir, beta), /together/)
  const team = { TOGLE_DEV_ACCOUNT_URL: 'https://team.example', TOGLE_DEV_RELAY: 'wss://team.togle.app/v1' }
  assert.deepEqual(devConfig(dir, team), { accountUrl: 'https://team.example', key: 'sb_publishable_team',
    relay: team.TOGLE_DEV_RELAY, local: false })
  assert.throws(() => devConfig(dir, { ...team, TOGLE_DEV_RELAY: beta.TOGLE_COURIER }))
  assert.throws(() => devConfig(dir, { ...team, TOGLE_DEV_ACCOUNT_URL: beta.TOGLE_ACCOUNT_SUPABASE_URL }))
  const prod = { TOGLE_PRODUCTION_ACCOUNT_URL: 'https://prod.example', TOGLE_PRODUCTION_ACCOUNT_KEY: 'sb_publishable_prod',
    TOGLE_PRODUCTION_RELAY: 'wss://prod.togle.app/v1' }
  assert.equal(productionConfig({ ...prod, ...beta, ...team }).key, prod.TOGLE_PRODUCTION_ACCOUNT_KEY)
  assert.throws(() => productionConfig({ ...prod, TOGLE_PRODUCTION_ACCOUNT_URL: beta.TOGLE_ACCOUNT_SUPABASE_URL }))
  assert.throws(() => productionConfig({ ...prod, TOGLE_PRODUCTION_RELAY: beta.TOGLE_COURIER }))
  assert.throws(() => productionConfig({ ...prod, TOGLE_PRODUCTION_RELAY: '' }))
  assert.throws(() => productionConfig({ ...prod, TOGLE_PRODUCTION_RELAY: local.relay, TOGLE_PRODUCTION_ACCOUNT_URL: local.accountUrl }))
})

test('desktop and CLI agree on the profile, with an independent Dev session and CLI sign-ins', async t => {
  const dir = await temp(t)
  const main = path.resolve(import.meta.dirname, '../src/main')
  const ids = new Set()
  const profiles = new Set()
  const activators = new Set()
  for (const [channel, { name, id, cli }] of Object.entries(channels.channels)) {
    const appData = path.join(dir, channel)
    const entry = path.join(main, 'identity-test.ts')
    const bundle = await rolldown({
      input: entry, platform: 'node',
      transform: { define: { __TOGLE_RELEASE_CHANNEL__: JSON.stringify(channel) } },
      plugins: [{
        name: 'isolated-electron',
        resolveId(source) {
          if (source === entry || source === 'electron') return source
        },
        load(source) {
          if (source === 'electron') return `
            export const app = {
              isPackaged: true, paths: { userData: process.env.APPDATA + '/Togle', appData: process.env.APPDATA },
              setName(name) { this.name = name }, getPath(key) { return this.paths[key] }, setPath(key, value) { this.paths[key] = value }
            }`
          if (source === entry) return `
            import { app } from 'electron'
            import { APP_ID, TOAST_ACTIVATOR } from './app-id'
            import { defaultDataFolder } from './channel/paths'
            import { productName, commandName } from './release-channel'
            import { desktopProduct } from '../shared/product'
            console.log(JSON.stringify({ ...app.paths, desktopProduct, id: APP_ID, productName, commandName, activator: TOAST_ACTIVATOR,
              folder: defaultDataFolder(process.env, process.env.APPDATA, 'win32'),
              homes: [process.env.CODEX_HOME, process.env.CLAUDE_CONFIG_DIR, process.env.HERMES_HOME],
              token: process.env.OPENAI_API_KEY }))`
        }
      }]
    })
    let code
    try { code = (await bundle.generate({ format: 'esm' })).output[0].code } finally { await bundle.close() }
    const env = { ...process.env, APPDATA: appData, TOGLE_RELEASE_CHANNEL: 'beta', OPENAI_API_KEY: 'dummy', TOGLE_DATA: channel === 'dev' ? 'daily' : '' }
    const info = JSON.parse(execFileSync(process.execPath, ['--input-type=module'], { env, input: code, encoding: 'utf8' }))
    assert.equal(info.id, id)
    assert.equal(info.productName, name)
    assert.equal(info.commandName, cli)
    assert.match(info.desktopProduct.deviceUpdate, new RegExp(name))
    assert.match(info.desktopProduct.serverUpdate, new RegExp(name))
    assert.equal(info.desktopProduct.serverLink, {
      dev: 'https://github.com/togle-app/togle/blob/build/docs/development.md#daily-controls',
      beta: 'https://github.com/togle-app/togle/releases',
      stable: 'https://github.com/togle-app/togle/releases/latest'
    }[channel])
    if (channel !== 'beta') assert.doesNotMatch(JSON.stringify(info.desktopProduct), /beta/i)
    assert.equal(path.normalize(info.userData), info.folder)
    ids.add(info.id)
    profiles.add(path.basename(info.folder).toLowerCase())
    activators.add(info.activator)
    if (channel === 'dev') {
      assert.equal(info.sessionData, info.folder)
      assert.equal(info.token, undefined)
      assert.deepEqual(info.homes, ['codex', 'claude', 'hermes'].map(provider => path.join(info.folder, 'defaults', provider)))
    }
  }
  for (const values of [ids, profiles, activators]) assert.equal(values.size, 3)
})

test('Android and iOS keep the existing Beta ID and independent Dev and production installs', () => {
  for (const [channel, { name, mobile }] of Object.entries(channels.channels)) {
    const env = { ...process.env, TOGLE_RELEASE_CHANNEL: channel, TOGLE_MOBILE_UPDATE_CHANNEL: mobile === 'dev' ? 'production' : mobile }
    const config = JSON.parse(execFileSync(process.execPath, ['-e',
      "console.log(JSON.stringify(require('./mobile/app.config.js')({config:{updates:{enabled:true}}})))"],
    { env, cwd: path.resolve(import.meta.dirname, '..'), encoding: 'utf8' }))
    assert.equal(config.name, name)
    assert.equal(config.android.package, 'app.togle.mobile' + (mobile === 'beta' ? '' : '.' + mobile))
    assert.equal(config.ios.bundleIdentifier, config.android.package)
    assert.equal(config.updates.enabled, channel !== 'dev')
  }
})

test('Android reconnect waits for a newly attached emulator to finish booting', async () => {
  let booted = false
  const adb = async (...args) => {
    if (args[0] === 'get-serialno') return 'emulator-5554'
    assert.deepEqual(args, ['shell', 'getprop', 'sys.boot_completed'])
    return booted ? '1' : ''
  }
  assert.equal(await readyDevice(adb), undefined)
  booted = true
  assert.equal(await readyDevice(adb), 'emulator-5554')
  assert.equal(await readyDevice(async () => 'unknown'), undefined)
})

test('Android daily startup launches only installed Dev and tunnels only Metro, auth and relay', async () => {
  const calls = []
  const adb = async (...args) => {
    calls.push(args.join(' '))
    if (args[0] === 'get-state') return 'device'
    if (args[1] === 'pm') return 'package:/installed/base.apk'
    return ''
  }
  await connectAndroid(adb, ['55431', '18787'])
  assert.deepEqual(calls, [
    'get-state', 'shell pm path app.togle.mobile.dev', 'reverse tcp:8081 tcp:8081', 'reverse tcp:55431 tcp:55431',
    'reverse tcp:18787 tcp:18787', 'shell am start -n app.togle.mobile.dev/app.togle.mobile.MainActivity'
  ])
  const noApp = []
  await assert.rejects(connectAndroid(async (...args) => {
    noApp.push(args[0])
    return args[0] === 'get-state' ? 'device' : ''
  }, ['55431']), /dev:legacy:android/)
  assert.deepEqual(noApp, ['get-state', 'shell'])
})

test('Android installs wait for launch and retry only a missing Dev process, without installing twice', async t => {
  t.mock.method(timers, 'setTimeout', async ms => assert.ok(ms > 0))
  const activity = 'shell am start -W -n app.togle.mobile.dev/app.togle.mobile.MainActivity'
  const probe = 'shell pidof app.togle.mobile.dev'
  const run = async (replies, expectedError) => {
    const calls = []
    const adb = async (...args) => {
      const call = args.join(' ')
      calls.push(call)
      if (call === 'get-state') return 'device'
      if (call === 'install -r local.apk') return 'Success'
      if (call === 'shell pm path app.togle.mobile.dev') return 'package:/installed/base.apk'
      if (call === 'reverse tcp:8081 tcp:8081') return ''
      const next = replies.shift()
      assert.ok(next, 'Unexpected Android command: ' + call)
      assert.equal(call, next[0])
      if (next[1] instanceof Error) throw next[1]
      return next[1]
    }
    const opened = connectAndroid(adb, [], { apk: 'local.apk' })
    if (expectedError) await assert.rejects(opened, expectedError)
    else await opened
    assert.equal(replies.length, 0)
    assert.equal(calls.filter(call => call.startsWith('install ')).length, 1)
  }
  const ok = [activity, 'Status: ok\r\nActivity: app.togle.mobile.dev/app.togle.mobile.MainActivity']
  const gone = [probe, Object.assign(Error('pidof'), { code: 1, stderr: '' })]
  await run([ok, [probe, '1234']])
  await run([ok, gone, [probe, '2345']])
  await run([ok, gone, gone, gone, ok, [probe, '3456']])
  await run([[activity, Object.assign(Error('timeout'), { killed: true })], gone, gone, gone, ok, [probe, '4567']])
  await run([ok, gone, gone, gone, ok, gone, gone, gone], /did not stay open/)
  await run([[activity, 'Status: timeout'], [probe, '1234']], /did not confirm/)
  await run([ok, [probe, 'not a process ID']], /did not confirm/)
  await run([[activity, 'Error: activity missing']], /activity missing/)
  await run([ok, [probe, Object.assign(Error('device offline'), { code: 1, stderr: 'device offline' })]], /device offline/)
})

test('Android clock sync requires an opt-in and the exact local virtual device', async () => {
  for (const [name, serial, qemu, actual, last] of [
    [undefined, 'emulator-5588', '1', 'Togle_Dev', undefined],
    ['Togle_Dev', 'usb-phone', '0', 'Togle_Dev', 'get-serialno'],
    ['Togle_Dev', 'emulator-5588', '0', 'Togle_Dev', 'shell getprop ro.kernel.qemu'],
    ['Togle_Dev', 'emulator-5588', '1', 'Togle_Dev_other', 'emu avd name']
  ]) {
    const calls = []
    const adb = async (...args) => {
      const key = args[0] === 'get-serialno' ? args.join(' ') : args.slice(2).join(' ')
      calls.push(key)
      return { 'get-serialno': serial, 'shell getprop ro.kernel.qemu': qemu, 'emu avd name': actual }[key]
    }
    await syncEmulatorClock(adb, name)
    assert.equal(calls.at(-1), last)
    assert(!calls.some(call => call.includes('set-time')))
  }
})

test('Dev corrects a stale Quick Boot clock once, before the app opens, and verifies the result', async () => {
  let clock = Date.now() - 1_900_000
  let writes = 0, opens = 0, reads = 0
  const adb = async (...args) => {
    if (args[0] === 'get-state') return 'device'
    if (args[1] === 'pm') return 'package:/installed/base.apk'
    if (args[0] === 'get-serialno') return 'emulator-5588'
    if (args[0] === 'reverse') return ''
    if (args[1] === 'am') {
      assert.equal(writes, 1)
      assert.equal(reads, opens + 2)
      opens++
      return ''
    }
    assert.deepEqual(args.slice(0, 2), ['-s', 'emulator-5588'])
    switch (args.slice(2).join(' ')) {
      case 'shell getprop ro.kernel.qemu': return '1'
      case 'emu avd name': return 'Togle_Dev\r\nOK'
      case 'shell date +%s': reads++; return String(Math.floor(clock / 1000))
    }
    assert.deepEqual(args.slice(2, -1), ['shell', 'cmd', 'alarm', 'set-time'])
    clock = Number(args.at(-1))
    writes++
    return ''
  }
  await connectAndroid(adb, [], { syncClockFor: 'Togle_Dev' })
  await connectAndroid(adb, [], { syncClockFor: 'Togle_Dev' })
  assert.equal(opens, 2)
  assert.equal(writes, 1)
  assert.equal(reads, 3)
  assert.ok(Math.abs(Date.now() - clock) < 15_000)
})

test('VPS updates serialize edits, retry busy handoffs with the latest saved code, and stop on abort', async () => {
  const controller = new AbortController()
  const invocations = []
  let current = 1
  const entered = Promise.withResolvers()
  const resume = Promise.withResolvers()
  const finished = Promise.withResolvers()
  const queue = syncQueue(async () => {
    invocations.push(current)
    if (current === 1) {
      entered.resolve()
      await resume.promise
      throw Object.assign(Error('busy'), { code: 75 })
    }
    finished.resolve()
  }, controller.signal, { debounce: 2, retry: 4, onError: () => {} })
  queue(true)
  await entered.promise
  current = 2
  queue()
  current = 3
  queue()
  resume.resolve()
  await finished.promise
  current = 4
  queue(true)
  controller.abort()
  await delay(10)
  assert.deepEqual(invocations, [1, 3])
})
