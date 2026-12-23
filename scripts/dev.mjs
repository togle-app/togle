import { execFileSync, spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { parseEnv } from 'node:util'
import { homedir } from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { accountConfig, devConfig } from './dev-config.mjs'
import { stackOptions } from './dev-native-device.mjs'
import { destination } from './dev-native-vps.mjs'

const root = path.resolve(import.meta.dirname, '..')
const [action = 'native', ...args] = process.argv.slice(2)
const devPaths = path.join(root, 'dist-dev/tools.env')
const backend = path.resolve(root, '../togle-private/courier/cloudflare/dev-services.mjs')
const tools = existsSync(devPaths) ? parseEnv(readFileSync(devPaths, 'utf8')) : {}
const children = new Set()
const stop = new AbortController()
const node = process.execPath
const devEnvironment = { ...process.env }
delete devEnvironment.TOGLE_NATIVE_DEV_RELOAD
delete devEnvironment.TOGLE_NATIVE_PAIR_ALIAS
delete devEnvironment.TOGLE_NATIVE_PAIR_NODE
delete devEnvironment.TOGLE_NATIVE_PAIR_SCRIPT
delete devEnvironment.TOGLE_NATIVE_PACKAGED_DEV_SERVICES
for (const key of ['JAVA_HOME', 'ANDROID_HOME', 'ANDROID_SERIAL']) if (tools[key]) devEnvironment[key] ??= tools[key]
const windows = process.platform === 'win32'
const windowsRoot = process.env.SystemRoot ?? 'C:\\Windows'
const powershell = windows && path.join(windowsRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe')

function halt() {
  if (stop.signal.aborted) return
  stop.abort()
  for (const child of children) child.kill('SIGTERM')
}
process.once('SIGINT', halt)
process.once('SIGTERM', halt)
function run(cmd, argv, cwd = root, env = devEnvironment, signal) {
  stop.signal.throwIfAborted()
  const child = spawn(cmd, argv, { cwd, env, signal, stdio: 'inherit', windowsHide: true })
  children.add(child)
  return new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('close', (code, signal) => {
      children.delete(child)
      if ((code || signal) && !stop.signal.aborted) reject(Error(path.basename(cmd) + ' exited with ' + (signal ?? 'code ' + code)))
      else resolve()
    })
  })
}

function nativeToolEnvironment() {
  const env = { ...devEnvironment }
  const configuredTools = env.TOGLE_NATIVE_TOOLCHAIN_BIN || tools.TOGLE_NATIVE_TOOLCHAIN_BIN
  if (configuredTools) {
    const key = Object.keys(env).find(name => name.toLowerCase() === 'path') ?? 'Path'
    env[key] = [path.resolve(root, configuredTools), env[key]].filter(Boolean).join(path.delimiter)
  }
  if (tools.TOGLE_DEV_ZIG) env.TOGLE_DEV_ZIG ??= path.resolve(root, tools.TOGLE_DEV_ZIG)
  // A portable GNU setup may use Zig instead of a system MinGW compiler.
  // cc-rs otherwise supplies a target triple that Zig cannot parse.
  if (windows && env.TOGLE_DEV_ZIG && !env.CC && !env.CC_x86_64_pc_windows_gnu &&
      existsSync(path.join(path.dirname(env.TOGLE_DEV_ZIG), 'lib', 'std', 'std.zig'))) {
    const key = Object.keys(env).find(name => name.toLowerCase() === 'path') ?? 'Path'
    env[key] = [path.dirname(env.TOGLE_DEV_ZIG), env[key]].filter(Boolean).join(path.delimiter)
    env.CC_x86_64_pc_windows_gnu = 'zig cc'
    // Rust's GNU linker has no Zig-specific UBSan runtime.
    env.CFLAGS_x86_64_pc_windows_gnu ??= '--target=x86_64-windows-gnu -fno-sanitize=undefined'
    env.AR_x86_64_pc_windows_gnu ??= 'zig ar'
  }
  return env
}

function nativeEnvironment(config = devConfig(root)) {
  const env = nativeToolEnvironment()
  // The host passes its environment to every terminal. The color settings of the terminal this command
  // runs in, and what an editor such as VS Code leaves behind, would change the agents in them.
  for (const name of Object.keys(env)) {
    if (/^(NO_COLOR|FORCE_COLOR|ELECTRON_.+)$/i.test(name)) delete env[name]
  }
  for (const name of ['TOGLE_GHOSTTY_VT', 'TOGLE_NATIVE_VPS_GHOSTTY_VT', 'CARGO_TARGET_DIR', 'TOGLE_NATIVE_SHARED_FOLDER', 'TOGLE_NATIVE_FIND_AGENTS', 'TOGLE_NATIVE_SHARE_ALL', 'TOGLE_NATIVE_VOICE']) {
    if (tools[name]) env[name] ??= tools[name]
  }
  // The desktop connects a VPS with this script. The SSH name comes from its private form or from the
  // command line below, never from chat.
  env.TOGLE_NATIVE_PAIR_NODE = node
  env.TOGLE_NATIVE_PAIR_SCRIPT = path.join(root, 'scripts', 'dev-native-vps.mjs')
  const account = accountConfig(config.accountUrl, config.key, true)
  if (account) {
    env.TOGLE_NATIVE_ACCOUNT_URL = account.url
    env.TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY = account.publicKey
    env.TOGLE_NATIVE_RELAY_URL = config.relay
  }
  return env
}

function desktopCommand(launchArgs) {
  if (windows) return [powershell, '-NoProfile', '-File', path.join(root, 'native/dev.ps1'), ...launchArgs]
  if (process.platform === 'linux' || process.platform === 'darwin') {
    return ['sh', path.join(root, 'native/dev.sh'), ...launchArgs]
  }
  throw Error('Togle Native Dev supports Windows, Linux and macOS.')
}

function nativeDesktop(launchArgs = args, env = nativeEnvironment()) {
  const [command, ...commandArgs] = desktopCommand(launchArgs)
  return run(command, commandArgs, root, env)
}

function services(command) {
  if (!existsSync(backend)) throw Error('Set your team’s Dev service in .env.dev, or check out the team relay beside this repo.')
  const mode = command === 'stop' || command === 'accounts' ? command : path.join(root, 'dist-dev/services.env')
  return run(node, [backend, mode])
}

function nativeOptions(commandArgs = args, config = devConfig(root)) {
  return { root, args: commandArgs, config, env: nativeToolEnvironment(), tools, signal: stop.signal }
}

async function nativeAndroid(commandArgs = args) {
  const { launchNativeAndroid } = await import('./dev-native-android.mjs')
  return launchNativeAndroid(nativeOptions(commandArgs))
}

async function nativeIos(onlyRunning = false) {
  const { launchNativeIos } = await import('./dev-native-ios.mjs')
  return launchNativeIos({ ...nativeOptions(onlyRunning ? [] : args), onlyRunning })
}

function desktopTarget(env) {
  return path.resolve(root, env.CARGO_TARGET_DIR || (windows
    ? path.join(env.LOCALAPPDATA || path.join(homedir(), 'AppData', 'Local'), 'togle-native-build')
    : 'native/target'))
}

function nativeBin(env) {
  return path.join(desktopTarget(env), 'debug', 'togle-native-host' + (windows ? '.exe' : ''))
}

function nativeCargo(cargoArgs, env, signal) {
  const executable = windows ? 'cargo.exe' : 'cargo'
  const rustup = path.join(homedir(), '.cargo/bin', executable)
  return run(existsSync(rustup) ? rustup : executable, cargoArgs, path.join(root, 'native'), env, signal)
}

function buildNativeDesktop(env, signal) {
  const features = env.TOGLE_NATIVE_VOICE === '1' ? 'voice' : 'window'
  return nativeCargo(
    ['build', '--locked', '-p', 'togle-native-host', '-p', 'togle-native-terminal', '--features', 'togle-native-terminal/' + features],
    env, signal)
}

async function nativeWatchedDesktop(env = nativeEnvironment()) {
  if (!env.TOGLE_GHOSTTY_VT) throw Error('Set TOGLE_GHOSTTY_VT to the verified desktop Ghostty 1.1.0 library.')
  const library = path.resolve(root, env.TOGLE_GHOSTTY_VT)
  if (!existsSync(library)) throw Error('The configured desktop Ghostty library was not found.')
  const target = desktopTarget(env)
  env.CARGO_TARGET_DIR = target
  const suffix = windows ? '.exe' : ''
  const libraryName = windows ? 'ghostty-vt.dll' : 'libghostty-vt.so'
  const files = Object.fromEntries(['togle-native-host', 'togle-native-terminal'].map(name => {
    const file = name + suffix
    return [file, path.join(target, 'debug', file)]
  }))
  files[libraryName] = library
  const { watchNativeDesktop, windowsWatchCommand } = await import('./dev-native-desktop-watch.mjs')

  async function launch(directory, request, prepare = false) {
    const [command, ...argv] = windows
      ? windowsWatchCommand(windowsRoot, path.join(root, 'native/dev.ps1'),
        directory, path.join(directory, libraryName), prepare)
      : desktopCommand(['--artifacts', directory])
    const child = spawn(command, argv, {
      cwd: root, env: { ...env, TOGLE_NATIVE_DEV_RELOAD: request },
      detached: true, stdio: 'inherit', windowsHide: true
    })
    child.unref()
    return new Promise((resolve, reject) => {
      child.once('error', reject)
      child.once('close', (code, signal) => {
        if (code || signal) reject(Error('Native Dev ' + (prepare ? 'preparation' : 'window') + ' exited with ' + (signal ?? 'code ' + code)))
        else resolve()
      })
    })
  }

  const prepare = windows ? (directory, request) => launch(directory, request, true) : undefined
  return watchNativeDesktop({ root, target, signal: stop.signal, files, build: signal => buildNativeDesktop(env, signal), prepare, launch })
}

async function nativePack() {
  if (args.length) throw Error('Run npm run pack:dev to package the currently configured Native desktop.')
  const config = devConfig(root)
  const env = nativeEnvironment(config)
  // A portable launch has no checkout, Node process or services.env.
  // Package only the same validated public Dev settings as the phone.
  if (config.accountUrl) {
    env.TOGLE_NATIVE_PACKAGED_DEV_SERVICES = JSON.stringify([
      env.TOGLE_NATIVE_ACCOUNT_URL, env.TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY, env.TOGLE_NATIVE_RELAY_URL
    ])
  }
  if (!env.TOGLE_GHOSTTY_VT) throw Error('Set TOGLE_GHOSTTY_VT to the verified desktop Ghostty 1.1.0 library.')
  const library = path.resolve(root, env.TOGLE_GHOSTTY_VT)
  if (!existsSync(library)) throw Error('The configured desktop Ghostty library was not found.')
  env.CARGO_TARGET_DIR = desktopTarget(env)
  if (process.platform === 'darwin') return run('sh', ['native/build-macos.sh', library], root, env)
  if (!windows && process.platform !== 'linux') throw Error('Native Dev packaging supports Windows, Linux and macOS.')
  // Keep the Dev identity and local service checks while optimizing the UI
  // for daily use. The watcher's fast edit/build cache stays separate.
  env.CARGO_TARGET_DIR = path.join(env.CARGO_TARGET_DIR, 'pack-dev')
  env.CARGO_PROFILE_DEV_OPT_LEVEL ??= '2'
  env.CARGO_PROFILE_DEV_DEBUG ??= '0'
  env.CARGO_INCREMENTAL ??= '0'
  await buildNativeDesktop(env)
  if (stop.signal.aborted) return
  const parent = path.join(root, 'dist-native-dev')
  mkdirSync(parent, { recursive: true })
  const bundle = mkdtempSync(path.join(parent, 'Togle-Native-Dev-'))
  const binaries = path.join(env.CARGO_TARGET_DIR, 'debug')
  const copy = (source, name) => copyFileSync(source, path.join(bundle, name))
  const suffix = windows ? '.exe' : ''
  for (const name of ['togle-native-host', 'togle-native-terminal']) copy(path.join(binaries, name + suffix), name + suffix)
  copy(library, windows ? 'ghostty-vt.dll' : 'libghostty-vt.so')
  const launcher = path.join(bundle, windows ? 'Togle Native Dev.cmd' : 'togle-native-dev')
  if (windows) {
    for (const name of ['dev.ps1', 'dev-services.ps1', 'dev-host-cache.ps1', 'update-windows.ps1']) copy(path.join(root, 'native', name), name)
    writeFileSync(launcher, '@echo off\r\n"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -NoProfile -File "%~dp0dev.ps1" -Artifacts "%~dp0." -Ghostty "%~dp0ghostty-vt.dll" %*\r\n')
  } else {
    copy(path.join(root, 'native/dev.sh'), 'dev.sh')
    writeFileSync(launcher, '#!/bin/sh\nset -eu\nbundle=$(CDPATH="" cd -- "$(dirname -- "$0")" && pwd)\nexport CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/togle-native-build}"\nexec sh "$bundle/dev.sh" --artifacts "$bundle" "$@"\n', { mode: 0o755 })
  }
  console.log(launcher)
}

function localEndpoint(env) {
  if (env.TOGLE_NATIVE_DEV_SOCKET) return env.TOGLE_NATIVE_DEV_SOCKET
  if (windows) {
    const sid = execFileSync(powershell, ['-NoProfile', '-NonInteractive', '-Command',
      '[Security.Principal.WindowsIdentity]::GetCurrent().User.Value'],
    { encoding: 'utf8', windowsHide: true }).trim()
    if (!/^S-[\d-]+$/.test(sid)) throw Error('Could not identify your Native Dev named pipe.')
    return 'togle-native-dev-' + sid
  }
  const runtime = env.XDG_RUNTIME_DIR || env.TMPDIR || '/tmp'
  const older = path.join(runtime, 'togle-native-dev/host.sock')
  if (!env.TOGLE_NATIVE_DEV_DATA && (existsSync(older) || existsSync(older + '.update.json'))) return older
  return path.join(runtime, 'togle-native-dev-' + process.getuid(), 'host.sock')
}

async function nativeCli() {
  if (args[0] === '--host') {
    const { nativeHostCli } = await import('./dev-native-vps.mjs')
    return nativeHostCli(destination(args[1]), args.slice(2), nativeOptions([], {}))
  }
  const explicit = args[0] === '--endpoint'
  if (explicit && !args[1]) throw Error('Pass the Native Dev socket or named pipe after --endpoint.')
  const env = nativeEnvironment({})
  const executable = nativeBin(env)
  if (!existsSync(executable)) throw Error('Build the Native Dev desktop with npm run dev first.')
  const command = explicit ? args.slice(2) : args
  return run(executable, [explicit ? args[1] : localEndpoint(env), ...(command.length ? command : ['status'])], root, env)
}

async function nativeCheck() {
  const env = nativeEnvironment()
  const executable = nativeBin(env)
  if (!existsSync(executable)) throw Error('Build the Native Dev desktop with npm run dev first.')
  return run(node, ['native/tests/reach-live.mjs'], root, {
    ...env,
    TOGLE_NATIVE_TEST_HOST: executable,
    TOGLE_NATIVE_TEST_OWNER: '1',
  })
}

async function allNative({ target, watch, serial, lan }) {
  if (target) target = destination(target)
  const jobs = []
  if ((target || existsSync(backend)) && !existsSync(path.join(root, '.env.dev')) && !devEnvironment.TOGLE_DEV_RELAY) {
    await localServices(jobs)
    if (stop.signal.aborted) return
  }
  const config = devConfig(root)
  if (target && !config.relay) throw Error('Configure Dev services before connecting a VPS.')
  if (lan && (!config.relay || config.local)) {
    throw Error('Use your team’s TLS Dev services in .env.dev for phones on Wi-Fi.')
  }
  const env = nativeEnvironment(config)
  const { watchNativeAndroid } = await import('./dev-native-android.mjs')
  if (target) {
    const { watchNativeHost } = await import('./dev-native-vps.mjs')
    jobs.push(watchNativeHost(target, nativeOptions([], config)))
    // The desktop doesn't start a second connection to this server.
    env.TOGLE_NATIVE_PAIR_ALIAS = target
  }
  jobs.push(watch ? nativeWatchedDesktop(env) : nativeDesktop([], env))
  const optional = (label, work) => work.catch(error => {
    if (!stop.signal.aborted) console.error(label + ':', error.message)
  })
  if (watch && serial) optional('Android', nativeAndroid(['--watch', '--serial', serial]))
  else optional('Android', watchNativeAndroid(nativeOptions([], config)))
  if (process.platform === 'darwin') optional('iOS', nativeIos(true))
  return Promise.race(jobs)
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
  if (action === 'ui-preview') {
    const env = nativeToolEnvironment()
    env.CARGO_TARGET_DIR = desktopTarget({ ...env, CARGO_TARGET_DIR: env.CARGO_TARGET_DIR || tools.CARGO_TARGET_DIR })
    return nativeCargo(['run', '--locked', '-p', 'togle-native-terminal', '--features', 'ui-preview',
      '--bin', 'togle-native-ui-preview'], env, stop.signal)
  }
  if (action === 'build') {
    if (args.length) throw Error('Run npm run build without options.')
    const env = nativeEnvironment()
    env.CARGO_TARGET_DIR = desktopTarget(env)
    await buildNativeDesktop(env, stop.signal)
    if (!stop.signal.aborted) console.log(path.join(env.CARGO_TARGET_DIR, 'debug'))
    return
  }
  if (action === 'build-android') {
    const { buildNativeAndroid } = await import('./dev-native-android.mjs')
    for (const output of await buildNativeAndroid(nativeOptions())) console.log(output)
    return
  }
  if (action === 'build-ios') {
    const { buildNativeIos } = await import('./dev-native-ios.mjs')
    console.log(await buildNativeIos(nativeOptions()))
    return
  }
  if (action === 'native' || action === 'desktop' || action === '--watch') {
    if (action === '--watch' || args.includes('--watch')) {
      if (args.length !== (action === '--watch' ? 0 : 1)) throw Error('Run npm run dev -- --watch to rebuild the Native desktop on save.')
      return nativeWatchedDesktop()
    }
    return nativeDesktop()
  }
  if (action === 'services') return services(args[0])
  if (action === 'pack') return nativePack()
  if (action === 'cli') return nativeCli()
  if (action === 'check') return nativeCheck()
  if (action === 'android') return nativeAndroid()
  if (action === 'connect') return nativeAndroid(['--connect', ...args])
  if (action === 'open-ldplayer') {
    if (args.length !== 1 || !/^(0|[1-9]\d{0,5})$/.test(args[0])) throw Error('Choose the paired LDPlayer Android user number.')
    const { openPairedLDPlayer } = await import('./dev-native-android.mjs')
    await run(node, ['scripts/dev-ldplayer.mjs'])
    const options = nativeOptions([])
    // The launcher and the subsequent connection must use the same instance.
    options.env.ANDROID_SERIAL = tools.ANDROID_SERIAL
    options.env.TOGLE_LDPLAYER_HOME = tools.TOGLE_LDPLAYER_HOME
    return openPairedLDPlayer(options, args[0])
  }
  if (action === 'ios') return nativeIos()
  if (action === 'mobile') return process.platform === 'darwin' ? nativeIos() : nativeAndroid()
  if (action === 'all') {
    return allNative(stackOptions(args, devEnvironment, tools))
  }
  if (action === 'vps' || action === 'watch') {
    if (args.length !== 1) throw Error('Use dev:' + action + ' with a single SSH alias.')
    const target = destination(args[0])
    const { syncNativeHost, watchNativeHost } = await import('./dev-native-vps.mjs')
    return (action === 'watch' ? watchNativeHost : syncNativeHost)(target, nativeOptions([]))
  }
  if (action === 'tunnel') {
    if (args.length !== 1) throw Error('Use dev:tunnel with a single SSH alias.')
    const target = destination(args[0])
    const { watchNativeTunnel } = await import('./dev-native-vps.mjs')
    return watchNativeTunnel(target, nativeOptions([]))
  }
  throw Error('Unknown Dev command.')
}

main().catch(error => { if (!stop.signal.aborted) { console.error(error.message); process.exitCode = 1 } }).finally(halt)
