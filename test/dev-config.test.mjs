import assert from 'node:assert/strict'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { accountConfig, devConfig } from '../scripts/dev-config.mjs'
import { syncEmulatorClock } from '../scripts/dev-android.mjs'
import { syncQueue } from '../scripts/dev-watch.mjs'

test('Dev uses only its own settings, even with release variables in the shell', async t => {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'togle-dev-config-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const beta = { TOGLE_ACCOUNT_SUPABASE_URL: 'https://ipqnsfzjepjhdbbpwjfu.supabase.co',
    TOGLE_ACCOUNT_SUPABASE_KEY: 'sb_publishable_beta', TOGLE_COURIER: 'wss://togle-courier.togle.app/v1' }
  const empty = { accountUrl: '', key: '', relay: '', local: false }
  assert.deepEqual(devConfig(dir, beta), empty)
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
  const hosted = 'wss://dev-relay.togle.app/v1'
  assert.equal(devConfig(dir, { ...team, TOGLE_DEV_RELAY: hosted }).relay, hosted)
  for (const relay of [beta.TOGLE_COURIER, 'wss://prod-relay.togle.app/v1', 'wss://dev-relay.example.com/v1',
    'wss://dev-relay.togle.app:8443/v1', 'wss://dev-relay.togle.app', 'ws://dev-relay.togle.app/v1']) {
    assert.throws(() => devConfig(dir, { ...team, TOGLE_DEV_RELAY: relay }), /dedicated Dev relay/, relay)
  }
  assert.throws(() => devConfig(dir, { ...team, TOGLE_DEV_ACCOUNT_URL: beta.TOGLE_ACCOUNT_SUPABASE_URL }))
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

test('Dev corrects a stale Quick Boot clock once and verifies the result', async () => {
  let clock = Date.now() - 1_900_000
  let writes = 0, reads = 0
  const adb = async (...args) => {
    if (args[0] === 'get-serialno') return 'emulator-5588'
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
  await syncEmulatorClock(adb, 'Togle_Dev')
  await syncEmulatorClock(adb, 'Togle_Dev')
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
