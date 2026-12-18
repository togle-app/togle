import { spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { parseEnv } from 'node:util'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { devConfig } from '../src/main/dev-config.ts'
import { destination, devBundle, hostSession } from './dev-vps.mjs'
import { adbCommand, connectAndroid, watchAndroid } from './dev-android.mjs'
import { follow } from './dev-watch.mjs'
import channels from './channels.cjs'

const root = path.resolve(import.meta.dirname, '..')
const mobile = path.join(root, 'mobile')
const require = createRequire(import.meta.url)
const [action = 'desktop', ...args] = process.argv.slice(2)
const devPaths = path.join(root, 'dist-dev/tools.env')
const backend = path.resolve(root, '../togle-private/courier/cloudflare/dev-services.mjs')
const tools = existsSync(devPaths) ? parseEnv(readFileSync(devPaths, 'utf8')) : {}
const children = new Set()
const stop = new AbortController()
const node = process.execPath
const devEnvironment = { ...process.env, TOGLE_RELEASE_CHANNEL: 'dev' }
delete devEnvironment.ELECTRON_RUN_AS_NODE
delete devEnvironment.TOGLE_DATA
delete devEnvironment.TOGLE_MOBILE_UPDATE_CHANNEL
for (const key of ['JAVA_HOME', 'ANDROID_HOME']) if (tools[key]) devEnvironment[key] ??= tools[key]
devEnvironment.EXPO_OFFLINE = '1'
// Metro workers set FORCE_COLOR. Avoid repeating Node's conflicting environment warning for every file.
if (process.env.NO_COLOR !== undefined) {
  delete devEnvironment.NO_COLOR
  devEnvironment.FORCE_COLOR = '0'
}
const adb = adbCommand(root, devEnvironment)
const androidOptions = { syncClockFor: (process.env.TOGLE_DEV_SYNC_AVD_CLOCK ?? tools.TOGLE_DEV_SYNC_AVD_CLOCK)?.trim() }

function halt() {
  if (stop.signal.aborted) return
  stop.abort()
  for (const child of children) child.kill('SIGTERM')
}
process.once('SIGINT', halt)
process.once('SIGTERM', halt)
function run(cmd, argv, cwd = root) {
  const child = spawn(cmd, argv, { cwd, env: devEnvironment, stdio: 'inherit', windowsHide: true })
  children.add(child)
  return new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('close', code => {
      children.delete(child)
      if (code && !stop.signal.aborted) reject(Error(path.basename(cmd) + ' exited with code ' + code))
      else resolve()
    })
  })
}

function desktop() {
  const live = 'dist-dev/live'
  mkdirSync(live, { recursive: true })
  writeFileSync(path.join(live, 'package.json'), JSON.stringify({ name: 'togle-dev', productName: 'Togle Dev',
    version: channels.displayVersion('dev', require('../package.json').version), main: './main/index.js' }))
  return run(node, ['node_modules/electron-vite/bin/electron-vite.js', 'dev', '--watch', '--outDir', live, '--entry', live])
}

function services(command) {
  if (!existsSync(backend)) throw Error('Set your team’s Dev service in .env.dev, or check out the team relay beside this repo.')
  const mode = command === 'stop' || command === 'accounts' ? command : path.join(root, 'dist-dev/services.env')
  return run(node, [backend, mode])
}

function reversePorts(config) {
  if (!config.local) return []
  return [config.accountUrl, config.relay].map(address => {
    const port = new URL(address).port
    if (!port) throw Error('Use explicit local Dev ports.')
    return port
  })
}
function tunnel(target, config) {
  const ports = reversePorts(config)
  if (!ports.length) throw Error('Hosted Dev services need no tunnel.')
  console.log('Connecting Dev services to ' + target + ' for this session.')
  return run('ssh', ['-NT', '-o', 'BatchMode=yes', '-o', 'ExitOnForwardFailure=yes', '-o', 'ServerAliveInterval=15',
    ...ports.flatMap(port => ['-R', '127.0.0.1:' + port + ':127.0.0.1:' + port]), target])
}

function configurePhone() {
  return run(node, ['--disable-warning=MODULE_TYPELESS_PACKAGE_JSON', '--experimental-strip-types', 'scripts/configure.mjs', '--dev'], mobile)
}
async function android() {
  const apk = path.join(root, 'dist-dev/Togle-Dev.apk')
  if (args.includes('--prebuilt')) {
    if (!existsSync(apk)) throw Error('Build and install the Android app with npm run dev:android first.')
    return connectAndroid(adb, reversePorts(devConfig(root)), { ...androidOptions, apk })
  }
  await configurePhone()
  const windows = process.platform === 'win32'
  const tasks = [':app:assembleDebug', '-PreactNativeArchitectures=arm64-v8a,x86_64', '--max-workers=4']
  await run(windows ? 'cmd.exe' : './gradlew', windows ? ['/d', '/c', 'gradlew.bat', ...tasks] : tasks, path.join(mobile, 'android'))
  mkdirSync(path.dirname(apk), { recursive: true })
  copyFileSync(path.join(mobile, 'android/app/build/outputs/apk/debug/app-debug.apk'), apk)
  await connectAndroid(adb, reversePorts(devConfig(root)), { ...androidOptions, apk })
}
function metro() {
  return run(node, ['node_modules/expo/bin/cli', 'start', '--port', '8081', args.includes('--lan') ? '--lan' : '--localhost'], mobile)
}

// An SSH outage must not take the desktop or Metro down with it.
async function watchHost(target, ports) {
  while (!stop.signal.aborted) {
    const session = await hostSession(target, ports)
    const round = new AbortController()
    const signal = AbortSignal.any([stop.signal, round.signal])
    let revision
    try {
      const host = async () => {
        const bundle = await devBundle()
        if (signal.aborted || bundle.revision === revision) return
        const first = !revision
        revision = await session.send(bundle)
        if (first) console.log('Watching host changes. To pair once, run ssh -t ' + target + ' togle-dev setup')
      }
      const error = await Promise.race([follow(root, signal, { host }), session.closed])
      if (!stop.signal.aborted) console.error(error?.message, 'Reconnecting to ' + target + ' in 10 seconds.')
    } finally {
      round.abort()
      session.close()
    }
    if (!stop.signal.aborted) await delay(10_000, undefined, { signal: stop.signal })
  }
}

async function responds(path, status) {
  try {
    const res = await fetch('http://127.0.0.1:' + path, { signal: AbortSignal.timeout(1000), redirect: 'error' })
    // Read the small health response to completion so workerd can reuse the local connection.
    await res.text()
    return res.status === status
  } catch { return false }
}

async function localServices(jobs) {
  const relayReady = () => existsSync('dist-dev/services.env') && responds('18787/v1', 426)
  const accountsReady = () => responds('55431/auth/v1/health', 200)
  if (await relayReady()) {
    // A separately running Worker can outlive Docker Desktop and the local account containers.
    if (!(await accountsReady())) await services('accounts')
    return
  }
  const local = services()
  jobs.push(local)
  const wait = async () => {
    while (!stop.signal.aborted) {
      if (await relayReady() && await accountsReady()) return
      await delay(500)
    }
  }
  await Promise.race([local, wait()])
}

async function main() {
  if (action === 'desktop') return desktop()
  if (action === 'preview') return run(node, ['node_modules/electron-vite/bin/electron-vite.js', 'preview'])
  if (action === 'services') return services(args[0])
  if (action === 'pack') return run(node, ['scripts/build.cjs', 'package', '--dir', '--config.directories.output=dist-dev-app'])
  if (action === 'cli') return run(node, ['dist-dev/live/main/cli.js', ...args])
  if (action === 'android') return android()
  if (action === 'connect') return connectAndroid(adb, reversePorts(devConfig(root)), androidOptions)
  if (action === 'ios') {
    if (process.platform !== 'darwin') throw Error('Install the iPhone Dev build on a Mac with Xcode.')
    await configurePhone()
    return run(node, ['node_modules/expo/bin/cli', 'run:ios', '--configuration', 'Debug', ...args], mobile)
  }
  const host = args.find(arg => arg !== '--lan')
  const target = host ? destination(host) : undefined
  if (action === 'tunnel') return tunnel(destination(target), devConfig(root))
  if (action === 'watch') return watchHost(destination(target), reversePorts(devConfig(root)))
  if (action !== 'all' && action !== 'mobile') throw Error('Unknown Dev command.')
  const jobs = []
  if (!existsSync(path.join(mobile, 'node_modules/expo/bin/cli'))) throw Error('Install the phone dependencies once with npm --prefix mobile ci.')
  if (args.includes('--lan') && (!devConfig(root).relay || devConfig(root).local)) {
    throw Error('Use your team’s TLS Dev services in .env.dev for a physical iPhone on Wi-Fi. Android over USB and the iOS simulator can use local services.')
  }
  if (action === 'all' && (target || existsSync(backend)) && !existsSync('.env.dev') && !process.env.TOGLE_DEV_RELAY) {
    await localServices(jobs)
    if (stop.signal.aborted) return
  }
  const config = devConfig(root)
  if (target && !config.relay) throw Error('Configure Dev services before connecting a VPS.')
  await configurePhone()
  if (action === 'all') jobs.push(desktop())
  jobs.push(metro())
  jobs.push(follow(root, stop.signal, { phone: configurePhone }))
  if (target) jobs.push(watchHost(target, reversePorts(config)))
  if (action === 'all') {
    watchAndroid(adb, reversePorts(config), stop.signal, androidOptions).catch(error => {
      if (!stop.signal.aborted) console.error('Android:', error.message)
    })
  }
  await Promise.race(jobs)
}

main().catch(error => { if (!stop.signal.aborted) { console.error(error.message); process.exitCode = 1 } }).finally(halt)
