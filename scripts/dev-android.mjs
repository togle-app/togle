import { execFile } from 'node:child_process'
import { existsSync } from 'node:fs'
import path from 'node:path'
import { promisify } from 'node:util'

const execute = promisify(execFile)

export function adbCommand(root, env, { signal } = {}) {
  const sdk = env.ANDROID_HOME || env.ANDROID_SDK_ROOT
  const binary = path.join('platform-tools', process.platform === 'win32' ? 'adb.exe' : 'adb')
  const adb = [sdk, path.join(root, 'dist-dev/tools')].filter(Boolean).map(base => path.join(base, binary)).find(existsSync) ?? 'adb'
  return async (...args) => {
    const timeout = args[args[0] === '-s' ? 2 : 0] === 'install' ? 120_000 : args.includes('-W') ? 20_000 : 8000
    return (await execute(adb, args, { env, signal, windowsHide: true, timeout })).stdout.trim()
  }
}

// A Quick Boot snapshot can restore yesterday's clock. Pairing proofs are time limited.
// Only an explicitly named local AVD may be adjusted. Pin every check and write to its serial.
export async function syncEmulatorClock(adb, name) {
  if (!name) return
  const serial = await adb('get-serialno')
  if (!/^emulator-\d+$/.test(serial)) return
  const device = (...args) => adb('-s', serial, ...args)
  if (await device('shell', 'getprop', 'ro.kernel.qemu') !== '1') return
  const avd = await device('emu', 'avd', 'name')
  if (avd.split('\n')[0].trim() !== name) return
  const inSync = async () => {
    const seconds = await device('shell', 'date', '+%s')
    if (!/^\d+$/.test(seconds)) throw Error('Could not read the emulator clock.')
    return Math.abs(Date.now() - Number(seconds) * 1000) < 15_000
  }
  if (await inSync()) return
  await device('shell', 'cmd', 'alarm', 'set-time', String(Date.now()))
  if (!(await inSync())) throw Error('The emulator clock is still out of sync.')
  console.log('Synchronized the Togle Dev emulator clock.')
}
