import assert from 'node:assert/strict'
import path from 'node:path'
import test from 'node:test'
import { openPairedLDPlayer } from '../scripts/dev-native-android.mjs'

const activity = 'app.togle.native.dev/app.togle.devhost.TogleActivity'
const root = path.resolve(import.meta.dirname, '..')

function ldPlayer({ current = '10', packageChanged = false, secure = false, busyPort = false } = {}) {
  const calls = []
  let opened = current === '10'
  const serial = 'emulator-5564'
  const input = {
    root,
    env: { TOGLE_LDPLAYER_HOME: 'D:/LDPlayer', ANDROID_SERIAL: serial },
    listInstances: () => '5,Togle Dev,1,2,1,456,789,720,1560,280',
    config: { local: true, accountUrl: 'http://127.0.0.1:55431', relay: 'ws://127.0.0.1:18787/v1' },
    async adb(...args) {
      assert.deepEqual(args.slice(0, 2), ['-s', serial])
      const action = args.slice(2).join(' ')
      calls.push(action)
      switch (action) {
        case 'get-state': return 'device'
        case 'shell getprop sys.boot_completed': return '1'
        case 'shell am get-current-user': return current
        case 'shell cat /proc/sys/kernel/random/boot_id': return '12345678-1111-2222-3333-123456789abc'
        case 'shell pm list users': return 'UserInfo{0:Owner:13}\nUserInfo{10:Togle Dev:10}'
        case 'shell pm path --user 10 app.togle.native.dev':
          return 'package:/data/app/app.togle.native.dev-' + (current === '10' && packageChanged ? 'other' : 'saved') + '/base.apk'
        case 'shell am switch-user 10': current = '10'; return ''
        case 'reverse --list': return 'host-9 tcp:55431 tcp:' + (busyPort ? '8080' : '55431')
        case 'reverse --no-rebind tcp:18787 tcp:18787': return ''
        case 'shell dumpsys window windows': return 'mCurrentFocus=Window{a13 u10 ' + (opened ? activity : 'StatusBar') + '}'
        case 'shell dumpsys window policy': return 'showing=true\nsecure=' + secure
        case 'shell input keyevent KEYCODE_WAKEUP': return ''
        case 'shell wm dismiss-keyguard': assert.equal(secure, false); return ''
        case 'shell am start --user 10 --activity-single-top -n ' + activity: opened = true; return 'Starting'
        default: assert.fail('Unexpected action ' + action)
      }
    }
  }
  return { input, calls }
}

test('reopening a paired app preserves the current activity and restores only missing ports', async () => {
  const { input, calls } = ldPlayer()
  await openPairedLDPlayer(input, '10')
  assert.deepEqual(calls.filter(c => c.startsWith('reverse --no-rebind')), ['reverse --no-rebind tcp:18787 tcp:18787'])
  assert(!calls.some(c => /switch-user|am start|keyevent/.test(c)))
})

test('after a cold boot use the paired profile and leave a secure lock alone', async () => {
  const { input, calls } = ldPlayer({ current: '0', secure: true })
  await openPairedLDPlayer(input, '10')
  assert(calls.indexOf('shell am switch-user 10') < calls.indexOf('reverse --list'))
  assert.equal(calls.filter(c => c.includes('am start --user 10')).length, 1)
  assert(!calls.some(c => c.includes('dismiss-keyguard')))
})

test('a missing profile, changed APK installation or conflicting port leaves the app closed', async () => {
  for (const [settings, name, failure] of [
    [{}, '11', /profile is missing/],
    [{ packageChanged: true }, '10', /installation changed/],
    [{ busyPort: true }, '10', /another service/]
  ]) {
    const { input, calls } = ldPlayer({ current: '0', ...settings })
    await assert.rejects(openPairedLDPlayer(input, name), failure)
    assert(!calls.some(c => /am start|reverse --no-rebind/.test(c)))
  }
})
