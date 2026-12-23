import { execFile, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { homedir } from 'node:os'
import path from 'node:path'
import timers from 'node:timers/promises'
import { promisify } from 'node:util'
import { adbCommand, syncEmulatorClock } from './dev-android.mjs'
import { watchNativePhone } from './dev-native-mobile-watch.mjs'
import { pinEmulator } from './dev-native-device.mjs'

const execute = promisify(execFile)
const application = 'app.togle.native.dev'
const activity = application + '/app.togle.devhost.TogleActivity'
const ghosttyKeys = { x86_64: 'TOGLE_NATIVE_ANDROID_GHOSTTY_X86_64', 'arm64-v8a': 'TOGLE_NATIVE_ANDROID_GHOSTTY_ARM64' }
const windows = process.platform === 'win32'

function options(args) {
  let serial, mode = 'build'
  for (let index = 0; index < args.length; index++) {
    const argument = args[index]
    if (argument === '--serial' && !serial && /^[A-Za-z0-9][A-Za-z0-9_.:\[\]-]*$/.test(args[index + 1] ?? '')) {
      serial = args[++index]
    } else if (['--prebuilt', '--connect', '--watch'].includes(argument) && mode === 'build') {
      mode = argument.slice(2)
    } else {
      throw Error('Use --serial <serial>, with one of --prebuilt, --connect or --watch if needed.')
    }
  }
  if (mode === 'watch' && !/^emulator-\d+$/.test(serial ?? '')) {
    throw Error('Use --watch --serial emulator-<port> to select a disposable Android emulator.')
  }
  return { serial, mode }
}

function settings({ root, env = process.env, tools = {}, config, signal, adb, buildApk = apkFor }, watching = false) {
  const get = name => env[name]?.trim() || tools[name]?.trim()
  const home = homedir()
  const defaultSdk = windows ? path.join(env.LOCALAPPDATA ?? home, 'Android', 'Sdk')
    : path.join(home, ...(process.platform === 'darwin' ? ['Library', 'Android', 'sdk'] : ['Android', 'Sdk']))
  const sdk = path.resolve(root, get('ANDROID_HOME') || get('ANDROID_SDK_ROOT') || defaultSdk)
  const ndk = path.resolve(root, get('ANDROID_NDK_HOME') || get('ANDROID_NDK_ROOT') || path.join(sdk, 'ndk', '27.1.12297006'))
  const signingTarget = path.resolve(root, get('CARGO_TARGET_DIR') || 'native/target')
  const target = watching ? path.join(signingTarget, 'android-watch') : signingTarget
  const childEnv = { ...env, ANDROID_HOME: sdk, CARGO_TARGET_DIR: target }
  if (get('ANDROID_SERIAL')) childEnv.ANDROID_SERIAL = get('ANDROID_SERIAL')
  return {
    root, config, signal, sdk, ndk, target, signingTarget, env: childEnv, get, buildApk,
    adb: adb ?? adbCommand(root, childEnv, { signal })
  }
}

async function selectDevice(adb, selected) {
  const serial = selected || await adb('get-serialno')
  if (!serial || serial === 'unknown') throw Error('Connect an Android device or start a Dev emulator.')
  const device = async (...args) => {
    try {
      return await adb('-s', serial, ...args)
    } catch (error) {
      // A busy emulator can exceed the ADB timeout without disconnecting.
      // Only device commands get this classification, never failed builds.
      if (error.killed && error.name !== 'AbortError') error.adbTimeout = true
      throw error
    }
  }
  if (await device('get-state') !== 'device' || await device('shell', 'getprop', 'sys.boot_completed') !== '1') {
    throw Error('Wait for the selected Android device to finish booting.')
  }
  return { serial, device }
}

async function installedNativeDev(device, user = []) {
  return (await packageFiles(device, user)).startsWith('package:')
}

async function apkFor({ root, get, sdk, ndk, target, signingTarget, config, signal, env }, abi, mode) {
  const fixture = mode === 'fixture'
  const expected = fixture ? application + '.fixture' : application
  const apk = fixture
    ? path.join(target, 'android-workspace-fixture', abi, 'Togle-Native-Dev-Fixture.apk')
    : path.join(target, 'android-workspace', abi, 'Togle-Native-Dev.apk')
  if (mode === 'build' || fixture) {
    const jdk = get('JAVA_HOME')
    const ghostty = path.resolve(root, get(ghosttyKeys[abi]) || `dist-dev/native/android/${abi}/libghostty-vt.so`)
    if (!jdk) throw Error('Set JAVA_HOME to the Android build JDK.')
    if (!existsSync(ndk)) throw Error('Install NDK 27.1.12297006 or set ANDROID_NDK_HOME.')
    if (!existsSync(ghostty)) throw Error(`Set ${ghosttyKeys[abi]} to the verified Ghostty Android library or place it at ${ghostty}.`)
    const { accountConfig } = await import('../src/main/account-config.ts')
    const account = accountConfig(config.accountUrl, config.key, true)
    const buildEnv = {
      ...env, JAVA_HOME: path.resolve(root, jdk),
      TOGLE_DEV_ACCOUNT_URL: account?.url ?? '',
      TOGLE_DEV_ACCOUNT_KEY: account?.publicKey ?? '',
      TOGLE_DEV_RELAY: config.relay,
      TOGLE_NATIVE_ACCOUNT_URL: account?.url ?? '',
      TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY: account?.publicKey ?? '',
      TOGLE_NATIVE_RELAY_URL: config.relay
    }
    for (const name of Object.keys(buildEnv)) {
      if (name.startsWith('TOGLE_NATIVE_ANDROID_RELEASE_')) delete buildEnv[name]
    }
    if (signingTarget !== target) {
      buildEnv.CARGO_PROFILE_RELEASE_INCREMENTAL = 'true'
      buildEnv.CARGO_PROFILE_RELEASE_OPT_LEVEL ??= '1'
    }
    const powershell = windows
      ? path.join(env.SystemRoot ?? 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe')
      : 'pwsh'
    const args = ['-NoProfile', '-File', path.join(root, 'native/android-replay/build.ps1'), '-Sdk', sdk,
      '-Ndk', ndk, '-Jdk', buildEnv.JAVA_HOME, '-Ghostty', ghostty, '-Abi', abi, fixture ? '-Fixture' : '-Workspace']
    if (signingTarget !== target) args.push('-DevSigningTarget', signingTarget)
    const gradle = get('TOGLE_NATIVE_ANDROID_GRADLE')
    if (gradle) args.push('-Gradle', path.resolve(root, gradle))
    await new Promise((resolve, reject) => {
      const child = spawn(powershell, args, { cwd: root, env: buildEnv, signal, stdio: 'inherit', windowsHide: true })
      child.once('error', error => reject(error.code === 'ENOENT' && !windows
        ? Error('Install PowerShell Core (pwsh) to build Native Android on this host.') : error))
      child.once('close', code => code === 0 ? resolve() : reject(Error(`Native Android build exited with code ${code}.`)))
    })
  }
  if (!existsSync(apk)) throw Error(`No cached Native Dev APK for ${abi}. Run npm run dev:android to build it.`)
  const aapt = path.join(sdk, 'build-tools', '36.0.0', windows ? 'aapt.exe' : 'aapt')
  if (!existsSync(aapt)) throw Error('Install Android SDK Build Tools 36.0.0 to verify the Native Dev APK.')
  const { stdout } = await execute(aapt, ['dump', 'badging', apk], { env, signal, windowsHide: true, timeout: 8000 })
  if (!stdout.startsWith(`package: name='${expected}' `) ||
      !stdout.split(/\r?\n/).some(line => line.startsWith('native-code: ') && line.includes(`'${abi}'`))) {
    throw Error('The cached APK is not the expected Native Dev app for this Android device.')
  }
  return apk
}

// Only these fixed tokens are safe to show. Never log a raw activity
// dump, which may also contain private Android or accessibility data.
const reloadReasons = new Map([
  ['starting', 'Waiting for Android Dev to start.'],
  ['account', 'Finish account setup in Android Dev.'],
  ['goal', 'Finish the goal edit or message in Ask Geni on Android.'],
  ['geni', 'Finish the request or draft in Ask Geni on Android.'],
  ['inbox', 'Finish the Inbox edit on Android.'],
  ['meetings', 'Finish the meeting edit on Android.'],
  ['tasks', 'Finish the task edit on Android.'],
  ['agents', 'Finish agent setup or the current agent operation on Android.'],
  ['attachment', 'Finish the picker, scanner or upload on Android.'],
  ['terminal', 'Waiting for the Android terminal to finish sending input.'],
  ['chat', 'Waiting for Android to save the Chat draft.'],
  ['request', 'Waiting for the current Android request to finish.'],
  ['keyboard', 'Finish editing and close the Android keyboard.'],
  ['touch', 'Waiting for the current Android gesture to finish.'],
  ['checkpoint', 'Android could not save the current view. Keeping it open.'],
])

function reloadMessage(status, requireFocus) {
  if (requireFocus && /^\s*TogleDevForeground=0\s*$/m.test(status)) return 'Bring Android Dev to the front to reload.'
  const token = /^\s*TogleDevIssue=([a-z]+)\s*$/m.exec(status)?.[1]
  return reloadReasons.get(token) ?? 'Waiting for Android Dev to be in front with no pending edits or operations.'
}

// A missing or partial dumpsys reply is not permission to close an editor.
export async function androidReloadReady(device, requireFocus = false, blocked = () => {}) {
  const result = await device('shell', 'dumpsys', 'activity', activity, 'togle-reload')
  // An explicit watch launch opens Dev. A later source save must never
  // take focus away from a different app, another user or a system dialog.
  const wait = status => {
    blocked(reloadMessage(status, requireFocus))
    return false
  }
  const ready = status => /^\s*TogleDevReload=ready\s*$/m.test(status) &&
    !status.includes('TogleDevReload=busy') && !status.includes('TogleDevIssue=') &&
    (!requireFocus || (/^\s*TogleDevForeground=1\s*$/m.test(status) && !status.includes('TogleDevForeground=0')))
  if (ready(result)) {
    if (!result.includes('TogleDevPrepare=1')) return true
    const prepared = await device('shell', 'dumpsys', 'activity', activity, 'togle-prepare-reload')
    return ready(prepared) || wait(prepared)
  }
  if (requireFocus || result.includes('TogleDevReload=busy') || result.includes('TogleDevIssue=')) return wait(result)
  const running = await device('shell', 'pidof', application).catch(error => {
    if (error.code === 1 && !error.stderr?.trim()) return ''
    throw error
  })
  return !running.trim() || wait(result)
}

// ADB drops all reverse bindings on disconnect, even if no source changed.
// Keep the selected user and install pinned. Never start an app or reinstall
// anything from this idle check.
function connectionPorts(config) {
  return new Set([new URL(config.accountUrl).port, new URL(config.relay).port])
}

function installedBase(files) {
  const match = /^package:(\/data\/app\/[a-zA-Z0-9._=+~/-]+\/base\.apk)$/.exec(files.trim())
  if (match && !match[1].split('/').includes('..')) return match[1]
}

async function packageFiles(device, user) {
  return device('shell', 'pm', 'path', ...user, application).catch(error => {
    if (error.code === 1 && !error.stderr?.trim()) return ''
    throw error
  })
}

async function confirmWatch(watch, device, stale) {
  try {
    await watch.pin.confirm()
    return
  } catch (error) {
    if (error.code !== 'LD_RESTART') throw error
    const mismatch = Object.assign(Error(error.message, { cause: error }), { code: 'LD_INSTALL_CHANGED' })
    if (!watch.pin.user || !watch.base || !/^[a-f0-9]{64}$/.test(watch.lastOpened) ||
        !/\/app\.togle\.native\.dev-[\w=+-]{12,}\/base\.apk$/.test(watch.base)) throw mismatch
    // A matching emulator label or reused ADB serial alone is insufficient.
    // A replacement install gets a different randomized package directory.
    const pin = await watch.identify(device)
    if (pin.user !== watch.pin.user) throw mismatch
    const user = ['--user', pin.user]
    if (installedBase(await packageFiles(device, user)) !== watch.base ||
        await androidInstalledRevision(device, user) !== watch.lastOpened) throw mismatch
    const status = await device('shell', 'dumpsys', 'activity', activity, 'togle-reload')
    if (!/^\s*TogleDevForeground=1\s*$/m.test(status) || status.includes('TogleDevForeground=0')) {
      throw Object.assign(Error('Bring the original Android Dev app to the front after restarting LDPlayer.'), { code: 75 })
    }
    await pin.confirm()
    if (stale()) return
    watch.pin = pin
    watch.installed = watch.lastOpened
    console.log('Reconnected to the same Android Dev installation after LDPlayer restarted.')
  }
}

export async function repairAndroidConnection(watch, device, config, stale = () => false) {
  await confirmWatch(watch, device, stale)
  if (!config.local || stale()) return
  const bindings = (await device('reverse', '--list')).trim().split(/\r?\n/)
    .map(line => line.trim().split(/\s+/).slice(-2))
  const missing = []
  for (const port of connectionPorts(config)) {
    const target = 'tcp:' + port
    const bound = bindings.find(([from]) => from === target)
    if (!bound) missing.push(port)
    else if (bound[1] !== target) {
      throw Object.assign(Error('Android Dev port ' + port + ' is already forwarded to another service.'), { code: 'LD_PORT_BUSY' })
    }
  }
  for (const port of missing) {
    const target = 'tcp:' + port
    if (stale()) return
    await watch.pin.confirm()
    if (stale()) return
    await device('reverse', '--no-rebind', target, target)
    console.log('Restored Android Dev forwarding on port ' + port + '.')
  }
}

export async function androidInstalledRevision(device, user) {
  // Compare with the installed base package on the first build after restarting
  // watch mode. Reading the package does not touch the app's private data.
  const base = installedBase(await packageFiles(device, user))
  if (!base) return
  const hash = await device('shell', 'sha256sum', base).catch(error => {
    if (disconnected(error)) throw error
    return ''
  })
  return /^([a-f0-9]{64})\s/.exec(hash)?.[1]
}

function disconnected(error) {
  if (error.adbTimeout) return true
  return error.code !== 'ENOENT' && /(?:device .*not found|device offline|no devices|not connected|still booting|finish booting|device unauthorized|transport (?:error|is closing)|adb.+closed)/i.test(error.message)
}

async function firstConnection({ adb, get, signal }, serial, listInstances) {
  let waiting = false
  while (true) {
    signal?.throwIfAborted()
    try {
      const { device } = await selectDevice(adb, serial)
      return await pinEmulator({ device, serial, signal, get, listInstances })
    } catch (error) {
      if (!disconnected(error) || !signal) throw error
      if (!waiting) console.log('Waiting for the selected Android Dev device (' + serial + ').')
      waiting = true
      await timers.setTimeout(2500, undefined, { signal })
    }
  }
}

async function launch(context, { serial, mode, watch, superseded, changedAfterBuild }) {
  const { signal, config, adb, get, buildApk } = context
  const { serial: chosen, device } = await selectDevice(adb, serial)
  const user = watch?.pin.user ? ['--user', watch.pin.user] : []
  if (watch) await confirmWatch(watch, device, superseded)
  if (superseded?.()) return
  const api = await device('shell', 'getprop', 'ro.build.version.sdk')
  if (!/^\d+$/.test(api) || Number(api) < 28) throw Error('Native Dev requires Android API 28 or later.')
  if (mode !== 'connect') {
    const reported = await device('shell', 'getprop', 'ro.product.cpu.abilist')
    const abi = reported.split(',').find(name => Object.hasOwn(ghosttyKeys, name))
    if (!abi) throw Error('Native Dev requires an x86-64 or ARM64 Android device.')
    const apk = await buildApk(context, abi, mode)
    if (superseded?.()) return
    const revision = watch && await watch.fingerprint(apk)
    if (watch && revision === watch.installed) {
      console.log('Android Dev is up to date.')
      return chosen
    }
    const current = watch && !watch.installed && /^[a-f0-9]{64}$/.test(revision) &&
      await androidInstalledRevision(device, user) === revision
    if (current && watch.lastOpened === revision) {
      // A transient transport failure invalidated the digest cache. The
      // current build already launched successfully before the interruption.
      watch.installed = revision
      return chosen
    }
    if (watch && !current) {
      let lastIssue
      const blocked = reason => {
        if (lastIssue !== reason) console.log(reason)
        lastIssue = reason
      }
      while (true) {
        signal.throwIfAborted()
        await watch.pin.confirm()
        if (await changedAfterBuild()) return
        if (await androidReloadReady(device, watch.lastOpened !== undefined, blocked)) break
        await timers.setTimeout(1000, undefined, { signal })
      }
    }
    signal?.throwIfAborted()
    await watch?.pin.confirm()
    if (await changedAfterBuild?.()) return
    if (current) {
      console.log('The installed Android Dev package is current. Connecting without reinstalling.')
    } else {
      const installed = await device('install', '-r', ...user, apk)
      if (!/\bSuccess\b/.test(installed)) throw Error('Android did not confirm the Native Dev install.')
      await watch?.pin.confirm()
    }
    if (watch) watch.next = revision
  }
  const files = await packageFiles(device, user)
  if (!files.startsWith('package:')) throw Error('Install Native Dev once with npm run dev:android.')
  try {
    // The clock helper rechecks the guest's serial and AVD name before changing it.
    if (!user.length) await syncEmulatorClock((...args) => args[0] === '-s' ? adb(...args) : device(...args), get('TOGLE_DEV_SYNC_AVD_CLOCK'))
  } catch {
    signal?.throwIfAborted()
    console.warn('Could not synchronize the named Dev emulator clock. Cold boot it if pairing times out.')
  }
  if (config.local && watch?.pin.user) {
    await repairAndroidConnection(watch, device, config, superseded)
    if (superseded()) return
  } else if (config.local) {
    for (const port of connectionPorts(config)) await device('reverse', 'tcp:' + port, 'tcp:' + port)
  }
  for (let attempt = 0; attempt < 2; attempt++) {
    await watch?.pin.confirm()
    const result = await device('shell', 'am', 'start', '-W', ...user, '-n', activity).catch(error => {
      if (error.killed && !signal?.aborted) return 'Status: timeout'
      throw error
    })
    if (/Error:|Exception/.test(result)) throw Error(result)
    for (const ms of [500, 1000, 2000]) {
      await timers.setTimeout(ms, undefined, { signal })
      const pid = await device('shell', 'pidof', application).catch(error => {
        if (error.code === 1 && !error.stderr?.trim()) return ''
        throw error
      })
      if (/^\d+(?:\s+\d+)*$/.test(pid) && /^Status:\s*ok\s*$/im.test(result)) {
        if (watch) {
          watch.base = installedBase(files)
          watch.installed = watch.next
          watch.lastOpened = watch.next
        }
        console.log('Opened Togle Native Dev on Android.')
        return chosen
      }
    }
  }
  throw Error('Native Dev did not stay open. Run npm run dev:connect to try it again.')
}

// Produce installable workspace APKs even when no emulator or phone is connected.
// This path never selects a device, opens a tunnel or starts an activity.
export async function buildNativeAndroid(input) {
  const args = [...(input.args ?? [])]
  const fixture = args.indexOf('--fixture')
  if (fixture !== -1) args.splice(fixture, 1)
  const supported = Object.keys(ghosttyKeys)
  if (args.length && (args.length !== 2 || args[0] !== '--abi' || !supported.includes(args[1]))) {
    throw Error('Use npm run build:android [-- --abi x86_64|arm64-v8a] [--fixture].')
  }
  const context = settings(input)
  const packages = []
  for (const abi of args.length ? [args[1]] : supported) {
    input.signal?.throwIfAborted()
    packages.push(await context.buildApk(context, abi, fixture === -1 ? 'build' : 'fixture'))
  }
  return packages
}

export async function launchNativeAndroid(input) {
  const command = options(input.args ?? [])
  const context = settings(input, command.mode === 'watch')
  if (command.mode !== 'watch') return launch(context, command)
  const { root, env, signal } = context
  const { serial } = command
  const pin = await firstConnection(context, serial, input.listInstances)
  const fingerprint = input.fingerprint ?? (async apk => createHash('sha256').update(await readFile(apk)).digest('hex'))
  const identify = device => pinEmulator({ device, serial, signal, get: context.get, listInstances: input.listInstances })
  const watch = { pin, fingerprint, identify }
  let waiting
  async function onStable(current, stale) {
    try {
      const { device } = await selectDevice(context.adb, serial)
      if (!stale()) await repairAndroidConnection(watch, device, context.config, stale)
      waiting = undefined
    } catch (error) {
      if (current.aborted || stale()) return
      const note = disconnected(error) ? 'Waiting for Android Dev to reconnect.' :
        [75, 'LD_RESTART', 'LD_INSTALL_CHANGED', 'LD_PORT_BUSY'].includes(error.code)
          ? error.message : 'Could not restore Android Dev forwarding. Check the selected device.'
      if (waiting !== note) console.warn(note)
      waiting = note
    }
  }
  console.log('Watching Rust source for Android on ' + pin.name + ' (' + serial + ').')
  return watchNativePhone(root, signal, async (current, superseded, changedAfterBuild) => {
    try {
      await launch({
        ...context, signal: current, adb: input.adb ?? adbCommand(root, env, { signal: current })
      }, { serial, mode: 'build', watch, superseded, changedAfterBuild })
    } catch (error) {
      // If the guest rebooted during the build, retry from the start and
      // verify the original installation before any further action.
      if (error.code === 'LD_RESTART' && watch.base) {
        throw Object.assign(Error(error.message, { cause: error }), { code: 75 })
      }
      if (disconnected(error)) {
        // Installation might have completed before its acknowledgement. Read
        // the actual installed digest on retry, even after a previous success.
        watch.installed = undefined
        const message = error.adbTimeout ? 'Android Dev timed out. Retrying on the same device.' : error.message
        throw Object.assign(new Error(message, { cause: error }), { code: 75 })
      }
      throw error
    }
  }, { onStable: pin.user ? onStable : undefined })
}

// Reopen the installed app on a named LDPlayer instance. ADB can report the
// same package and several PIDs for different Android users on one emulator.
export async function openPairedLDPlayer(input, user) {
  const { adb, get, config, signal } = settings(input)
  const serial = get('ANDROID_SERIAL')
  if (!get('TOGLE_LDPLAYER_HOME') || !/^emulator-\d+$/.test(serial) || !/^(0|[1-9]\d{0,5})$/.test(user)) {
    throw Error('Choose the configured Togle Dev emulator and an Android user number.')
  }
  const { device } = await selectDevice(adb, serial)
  const identify = () => pinEmulator({ device, serial, get, signal, listInstances: input.listInstances })
  let pin = await identify()
  const users = await device('shell', 'pm', 'list', 'users')
  if (!users.includes('UserInfo{' + user + ':Togle Dev:') && !(user === '0' && users.includes('UserInfo{0:'))) {
    throw Error('The selected Togle Dev profile is missing. Check LDPlayer users before reconnecting.')
  }
  const args = ['--user', user]
  const base = installedBase(await packageFiles(device, args))
  if (!base) throw Error('Install Togle Native Dev for the selected Android user first.')
  if (pin.user !== user) {
    const boot = await device('shell', 'cat', '/proc/sys/kernel/random/boot_id')
    await pin.confirm()
    await device('shell', 'am', 'switch-user', user)
    for (let i = 0; i < 30; i++) {
      if (await device('shell', 'am', 'get-current-user') === user) break
      await timers.setTimeout(500, undefined, { signal })
    }
    pin = await identify()
    if (pin.user !== user || boot !== await device('shell', 'cat', '/proc/sys/kernel/random/boot_id') ||
        base !== installedBase(await packageFiles(device, args))) {
      throw Error('The selected LDPlayer instance or Android installation changed.')
    }
  }
  await repairAndroidConnection({ pin }, device, config)
  await pin.confirm()
  const focus = 'u' + user + ' ' + activity
  const inFront = async () => (await device('shell', 'dumpsys', 'window', 'windows'))
    .split('\n').some(line => line.includes('mCurrentFocus=') && line.includes(focus))
  if (await inFront()) return
  await pin.confirm()
  await device('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP')
  const lock = await device('shell', 'dumpsys', 'window', 'policy')
  if (/^\s*showing=true\s*$/m.test(lock) && /^\s*secure=false\s*$/m.test(lock)) {
    await pin.confirm()
    await device('shell', 'wm', 'dismiss-keyguard')
  }
  await pin.confirm()
  const result = await device('shell', 'am', 'start', ...args, '--activity-single-top', '-n', activity)
  if (/Error:|Exception/.test(result)) throw Error('Android could not open Togle Dev.')
  for (let i = 0; i < 15; i++) {
    await timers.setTimeout(500, undefined, { signal })
    if (await inFront()) return
  }
  throw Error('Unlock the Togle Dev profile in LDPlayer to finish opening the app.')
}

export async function watchNativeAndroid(input) {
  const context = settings(input)
  const { adb, get, signal } = context
  const selected = get('ANDROID_SERIAL')
  let last
  while (!signal.aborted) {
    let ready
    try {
      ready = await selectDevice(adb, selected)
    } catch (error) {
      if (signal.aborted || error.code === 'ENOENT') return
    }
    if (ready && ready.serial !== last) {
      try {
        const mode = await installedNativeDev(ready.device) ? 'connect' : 'build'
        signal.throwIfAborted()
        await launch(context, { serial: ready.serial, mode })
      } catch (error) {
        if (signal.aborted) return
        console.warn('Android optional. ' + error.message)
        ready = undefined
      }
    }
    last = ready?.serial
    try { await timers.setTimeout(4000, undefined, { signal }) }
    catch (error) { if (error.name !== 'AbortError') throw error }
  }
}
