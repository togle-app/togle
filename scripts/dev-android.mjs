import { execFile } from 'node:child_process'
import { existsSync } from 'node:fs'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { promisify } from 'node:util'

const execute = promisify(execFile)
const application = 'app.togle.mobile.dev'

export function adbCommand(root, env) {
  const sdk = env.ANDROID_HOME || env.ANDROID_SDK_ROOT
  const binary = path.join('platform-tools', process.platform === 'win32' ? 'adb.exe' : 'adb')
  const adb = [sdk, path.join(root, 'dist-dev/tools')].filter(Boolean).map(base => path.join(base, binary)).find(existsSync) ?? 'adb'
  return async (...args) => (await execute(adb, args, { env, windowsHide: true, timeout: args[0] === 'install' ? 120_000 : 8000 })).stdout.trim()
}

export async function connectAndroid(adb, ports, apk) {
  if (await adb('get-state') !== 'device') throw Error('Connect an Android phone and allow USB debugging.')
  if (apk) console.log(await adb('install', '-r', apk))
  const installed = await adb('shell', 'pm', 'path', application).catch(error => {
    if (error.code === 1) return ''
    throw error
  })
  if (!installed.includes('package:')) {
    throw Error('Install Togle Dev once with npm run dev:android.')
  }
  for (const port of ['8081', ...ports]) await adb('reverse', 'tcp:' + port, 'tcp:' + port)
  const result = await adb('shell', 'am', 'start', '-n', application + '/app.togle.mobile.MainActivity')
  if (/Error:|Exception/.test(result)) throw Error(result)
  console.log('Opened Togle Dev on Android.')
}

// ADB can see a booting emulator before Package Manager is able to launch the app.
export async function readyDevice(adb, last) {
  const serial = await adb('get-serialno')
  if (!serial || serial === 'unknown') return
  if (serial === last || await adb('shell', 'getprop', 'sys.boot_completed') === '1') return serial
}

// Wait for Metro before starting the app. Detect a newly attached phone, including after a USB reconnect.
export async function watchAndroid(adb, ports, signal) {
  while (!signal.aborted) {
    try {
      const status = await fetch('http://127.0.0.1:8081/status', { signal: AbortSignal.timeout(1000) })
      if (status.ok && (await status.text()).includes('packager-status:running')) break
    } catch { /* Metro is starting */ }
    await delay(500, undefined, { signal })
  }
  let last
  while (!signal.aborted) {
    let device
    try { device = await readyDevice(adb, last) }
    catch (error) {
      if (error.code === 'ENOENT') {
        console.log('Android optional. Install Android SDK platform-tools to use USB.')
        return
      }
    }
    if (device && last !== device && !signal.aborted) {
      try { await connectAndroid(adb, ports) }
      catch (error) { console.log('Android optional. ' + error.message) }
    } else if (last === undefined && !device) console.log('Android optional. Connect over USB or run npm run dev:android for a first install.')
    last = device ?? null
    await delay(4000, undefined, { signal })
  }
}
