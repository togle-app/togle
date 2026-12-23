import { execFile, spawn } from 'node:child_process'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, rename, rm } from 'node:fs/promises'
import path from 'node:path'
import { promisify } from 'node:util'
import { accountConfig } from '../src/main/account-config.ts'
import { devConfig } from '../src/main/dev-config.ts'
import { watchNativePhone } from './dev-native-mobile-watch.mjs'

const execute = promisify(execFile)

function run(program, args, options) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { ...options, stdio: 'inherit' })
    child.once('error', reject)
    child.once('close', (code, signal) => {
      if (code === 0) resolve()
      else reject(Error(`${program} exited with ${signal || code}.`))
    })
  })
}

export function selectIosSimulator(devices, selector, onlyRunning = false) {
  const phones = Object.entries(devices)
    .filter(([runtime]) => runtime.startsWith('com.apple.CoreSimulator.SimRuntime.iOS-'))
    .sort(([first], [second]) => second.localeCompare(first, 'en', { numeric: true }))
    .flatMap(([, list]) => list)
    .filter(device => device.isAvailable && (device.deviceTypeIdentifier?.includes('.iPhone-') || device.name.startsWith('iPhone')))
  if (selector) {
    const byId = phones.find(device => device.udid.toLowerCase() === selector.toLowerCase())
    if (byId) return byId
    const named = phones.filter(device => device.name === selector)
    const booted = named.filter(device => device.state === 'Booted')
    if (booted.length === 1) return booted[0]
    if (named.length === 1) return named[0]
    if (named.length > 1) throw Error(`More than one iPhone simulator is named "${selector}". Use its simulator UDID.`)
    throw Error(`No available iPhone simulator matches "${selector}".`)
  }
  return phones.find(device => device.state === 'Booted') || (onlyRunning ? undefined : phones[0])
}

async function simulatorLibrary(root, target, options, runCommand) {
  const engine = path.join(root, 'mobile/modules/terminal')
  const cache = path.join(target, 'ghostty-ios-simulator-1.1.0')
  const library = path.join(cache, 'libghostty-vt.dylib')
  if (existsSync(library)) return library

  await runCommand('ruby', [path.join(engine, 'ios/fetch.rb')], options)
  const archive = path.join(engine, 'engine/1.1.0/ghostty-vt.xcframework/ios-arm64-simulator/libghostty-vt-fat.a')
  await mkdir(cache, { recursive: true })
  const temporary = await mkdtemp(path.join(cache, '.link-'))
  try {
    const output = path.join(temporary, path.basename(library))
    await runCommand('xcrun', ['--sdk', 'iphonesimulator', 'clang++', '-target', 'arm64-apple-ios15.0-simulator',
      '-dynamiclib', `-Wl,-force_load,${archive}`, '-install_name', '@rpath/GhosttyVT.framework/GhosttyVT', '-o', output], options)
    await rename(output, library)
  } finally {
    await rm(temporary, { recursive: true, force: true })
  }
  return library
}

function simulatorOptions(args) {
  let selector, watching = false
  for (let index = 0; index < args.length; index++) {
    if (args[index] === '--watch' && !watching) watching = true
    else if (args[index] === '--simulator' && !selector && args[index + 1]?.trim() && !args[index + 1].startsWith('--')) {
      selector = args[++index].trim()
    } else throw Error('Use npm run dev:ios -- --simulator <name-or-UDID> [--watch].')
  }
  if (watching && !selector) throw Error('Use --watch --simulator <name-or-UDID> to select a disposable iPhone simulator.')
  return { selector, watching }
}

export async function launchNativeIos({
  root, args = [], env = process.env, tools = {}, config, signal, onlyRunning = false, openSimulator = true,
  commands = { supported: process.platform === 'darwin' && process.arch === 'arm64', execute, run }
}) {
  const command = simulatorOptions(args)
  if (!commands.supported) {
    if (onlyRunning) return
    throw Error('Run the Native iPhone simulator on an Apple Silicon Mac with Xcode.')
  }
  const selector = command.selector ?? (env.TOGLE_DEV_IOS_SIMULATOR ?? tools.TOGLE_DEV_IOS_SIMULATOR)?.trim()
  const options = { cwd: root, env, signal }
  const { stdout } = await commands.execute('xcrun', ['simctl', 'list', 'devices', 'available', '--json'], options)
  const device = selectIosSimulator(JSON.parse(stdout).devices, selector, onlyRunning)
  if (!device && onlyRunning) return
  if (!device) throw Error('Install an iOS simulator runtime and create an iPhone simulator in Xcode.')

  const settings = config ?? devConfig(root, env)
  const account = accountConfig(settings.accountUrl, settings.key, true)
  if (!account || !settings.relay) throw Error('Start npm run dev:services or configure the Dev account and relay in .env.dev.')
  const target = path.resolve(root, env.CARGO_TARGET_DIR || tools.CARGO_TARGET_DIR || 'native/target', command.watching ? 'ios-watch' : '')
  const buildEnv = {
    ...env, CARGO_TARGET_DIR: target,
    TOGLE_NATIVE_ACCOUNT_URL: account.url, TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY: account.publicKey,
    TOGLE_NATIVE_RELAY_URL: settings.relay
  }
  let showSimulator = openSimulator
  async function rebuild(current, superseded) {
    const deviceOptions = { ...options, signal: current }
    const buildOptions = { ...deviceOptions, env: buildEnv }
    const library = await simulatorLibrary(root, target, buildOptions, commands.run)
    await commands.run('xcrun', ['simctl', 'bootstatus', device.udid, '-b'], deviceOptions)
    await commands.run('sh', [path.join(root, 'native/android-replay/build-ios.sh'), library,
      command.watching ? '' : device.udid, 'workspace', 'simulator'], buildOptions)
    if (command.watching) {
      current.throwIfAborted()
      if (superseded()) return
      const app = path.join(target, 'ios-workspace-simulator', 'Togle Native Dev.app')
      await commands.run('xcrun', ['simctl', 'install', device.udid, app], deviceOptions)
      await commands.run('xcrun', ['simctl', 'launch', '--terminate-running-process', device.udid, 'app.togle.native.dev.ios'],
        deviceOptions)
    }
    if (showSimulator) {
      await commands.run('open', ['-a', 'Simulator', '--args', '-CurrentDeviceUDID', device.udid], deviceOptions)
      showSimulator = false
    }
    console.log(`Opened Togle Native Dev on ${device.name}.`)
  }
  if (!command.watching) return rebuild(signal)
  console.log(`Watching Rust source for iOS on ${device.name}.`)
  return watchNativePhone(root, signal, rebuild)
}
