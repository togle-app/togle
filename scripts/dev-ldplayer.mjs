// Start only the named Dev instance. Never give another emulator Dev tunnel ports by accident.
import { execFile } from 'node:child_process'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { parseEnv, promisify } from 'node:util'
import { adbCommand } from './dev-android.mjs'
import { devInstance } from './dev-native-device.mjs'

const root = path.resolve(import.meta.dirname, '..')
const tools = parseEnv(readFileSync(path.join(root, 'dist-dev/tools.env'), 'utf8'))
const serial = tools.ANDROID_SERIAL
if (!tools.TOGLE_LDPLAYER_HOME || !/^emulator-\d+$/.test(serial))
  throw Error('Set TOGLE_LDPLAYER_HOME and ANDROID_SERIAL in dist-dev/tools.env.')
const cli = path.join(tools.TOGLE_LDPLAYER_HOME, 'ldconsole.exe')
const execute = promisify(execFile)
const command = async (...args) => (await execute(cli, args, { windowsHide: true, timeout: 15000 })).stdout
const adb = adbCommand(root, { ...process.env, ...tools, ANDROID_SERIAL: serial })

async function instance() {
  return devInstance(await command('list2'), serial)
}

async function start() {
  const [id, , , , state] = await instance()
  if (state === '0') await command('launch', '--index', id)
  const deadline = Date.now() + 180_000
  while (Date.now() < deadline) {
    const row = await instance()
    if (row[4] === '1') {
      const [width, height] = row.slice(7, 9).map(Number)
      if (width >= height) throw Error('Choose portrait mode for the Togle Dev instance.')
      if (await adb('shell', 'getprop', 'sys.boot_completed').catch(() => '') === '1' &&
          await adb('shell', 'pm', 'path', 'android').catch(() => '')) {
        console.log('Togle Dev in LDPlayer is ready (' + width + ' x ' + height + ').')
        return
      }
    }
    await delay(1500)
  }
  throw Error('LDPlayer did not finish starting. Check local ADB in this instance and try again.')
}

start().catch(error => { console.error(error.message); process.exitCode = 1 })
