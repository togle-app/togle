// Install a Dev desktop from an up-to-date build checkout. No checkout changes,
// sign-in codes, pairing secrets, or running session shutdowns are needed here.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { accessSync, constants, copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readlinkSync, renameSync, symlinkSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import { parseArgs, parseEnv } from 'node:util'
import { accountConfig, devConfig } from './dev-config.mjs'

const root = path.resolve(import.meta.dirname, '..')
const at = (...args) => path.join(root, ...args)
const windows = process.platform === 'win32'
const mac = process.platform === 'darwin'
const env = { ...process.env }
const tools = existsSync(at('dist-dev/tools.env')) ? parseEnv(readFileSync(at('dist-dev/tools.env'), 'utf8')) : {}
const settings = ['TOGLE_DEV_ACCOUNT_URL', 'TOGLE_DEV_ACCOUNT_KEY', 'TOGLE_DEV_RELAY']

function run(cmd, args, capture = false, cwd = root) {
  return execFileSync(cmd, args, { cwd, env, windowsHide: true, encoding: 'utf8',
    stdio: ['ignore', capture ? 'pipe' : 'inherit', 'inherit'] })?.trim()
}

function snapshot() {
  const git = (...args) => run('git', args, true)
  if (git('branch', '--show-current') !== 'build') throw Error('Switch to the build branch first.')
  if (!/^(?:https:\/\/github\.com\/|git@github\.com:|ssh:\/\/git@github\.com\/)togle-app\/togle(?:\.git)?\/?$/i.test(git('remote', 'get-url', 'origin'))) {
    throw Error('Use the togle-app/togle GitHub checkout.')
  }
  if (git('status', '--porcelain')) throw Error('The checkout has edits. Use a separate clean checkout.')
  const head = git('rev-parse', 'HEAD')
  const remote = git('ls-remote', '--exit-code', 'origin', 'refs/heads/build').split(/\s/)[0]
  if (remote !== head) throw Error('This is not the latest GitHub build. Run git pull --ff-only origin build and try again.')
  return head
}

function services(file) {
  if (file) {
    const input = parseEnv(readFileSync(path.resolve(file), 'utf8'))
    if (Object.keys(input).some(key => !settings.includes(key)) || settings.some(key => !input[key])) {
      throw Error('Select the public Dev settings file with exactly the three TOGLE_DEV values.')
    }
    Object.assign(env, input)
  }
  const config = devConfig(root, env)
  if (config.local || config.relay !== 'wss://dev-relay.togle.app/v1' ||
      !accountConfig(config.accountUrl, config.key)) {
    throw Error('Use the shared Dev settings with --settings FILE. A local server works only on its own computer.')
  }
  const { accountUrl, key, relay } = config
  Object.assign(env, { TOGLE_DEV_ACCOUNT_URL: accountUrl, TOGLE_DEV_ACCOUNT_KEY: key, TOGLE_DEV_RELAY: relay })
  return accountUrl
}

async function checkService(url, code, headers = {}) {
  const reply = await fetch(url, { redirect: 'error', headers, signal: AbortSignal.timeout(12000) })
  await reply.body?.cancel()
  if (reply.status !== code) throw Error('Check the shared Dev service at ' + url + ' (HTTP ' + reply.status + ').')
}

// Git for Windows puts another tar first in the path. That one can't unpack a zip archive.
const system = name => path.join(env.SystemRoot || 'C:\\Windows', 'System32', name)
const powershell = () => system('WindowsPowerShell/v1.0/powershell.exe')

/** What stops a Windows build or its shortcut, before anything takes long. */
function checkWindows() {
  const policy = run(powershell(), ['-NoProfile', '-NonInteractive', '-Command', 'Get-ExecutionPolicy'], true)
  if (['Restricted', 'AllSigned'].includes(policy)) {
    throw Error('Windows blocks local scripts here (' + policy + '). Run this once in PowerShell and try again: Set-ExecutionPolicy -Scope CurrentUser RemoteSigned')
  }
  if (env.TOGLE_NATIVE_TOOLCHAIN_BIN || env.TOGLE_DEV_ZIG || tools.TOGLE_NATIVE_TOOLCHAIN_BIN || tools.TOGLE_DEV_ZIG) return
  const found = (cmd, args) => { try { return run(cmd, args, true) } catch { return '' } }
  if (/^host: .*-msvc$/m.test(found('rustc', ['-vV']))) {
    const search = path.join(env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)', 'Microsoft Visual Studio/Installer/vswhere.exe')
    if (found(search, ['-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationPath'])) return
    throw Error('Install the Visual Studio Build Tools with “Desktop development with C++” and try again.')
  }
  if (!found(system('where.exe'), ['gcc.exe']) || !found(system('where.exe'), ['dlltool.exe'])) {
    throw Error('This Rust toolchain needs MinGW with gcc and dlltool. Or switch to the MSVC one: rustup default stable-x86_64-pc-windows-msvc')
  }
}

function windowsLibrary(cache) {
  const zig = 'zig-x86_64-windows-0.17.1'
  const engine = 'libghostty-vt-1.1.0'
  const base = 'https://release.files.ghostty.org/libghostty-vt/1.1.0/'
  const archives = [
    ['https://ziglang.org/download/0.17.1/' + zig + '.zip', 'b03f477a1943673e02aca0f570e8030dffd536ce1f45cbc4d3326ec31159562e'],
    [base + engine + '.tar.gz', 'e6bc7f1299b57c74c61fbf8d8a05cc102974d0a848731dae568bb7a362eee570'],
    [base + engine + '-deps.tar.gz', 'a4165a3ad16193a0740eb77d1b1379d43cfd90f42d42a89bf74ce21794eb5ac8']
  ]
  const dest = mkdtempSync(path.join(cache, 'build-'))
  for (const [url, digest] of archives) {
    const file = path.join(dest, path.basename(url))
    run(system('curl.exe'), ['--fail', '--silent', '--show-error', '--location', '--retry', '2', '--output', file, url])
    if (createHash('sha256').update(readFileSync(file)).digest('hex') !== digest) throw Error('Unexpected archive digest for ' + url)
    run(system('tar.exe'), ['-xf', file, '-C', dest])
  }
  const prefix = path.join(dest, 'install')
  run(path.join(dest, zig, 'zig.exe'), ['build', '--system', path.join(dest, engine + '-deps'), '--prefix', prefix,
    '-Doptimize=ReleaseFast', '-Dcpu=baseline', '-Dtarget=x86_64-windows-gnu'], false, path.join(dest, engine))
  for (const sub of ['bin', 'lib']) {
    const lib = path.join(prefix, sub, 'ghostty-vt.dll')
    if (existsSync(lib)) return lib
  }
  throw Error('Windows terminal library was not produced.')
}

function terminalLibrary() {
  const supplied = env.TOGLE_GHOSTTY_VT || tools.TOGLE_GHOSTTY_VT
  if (supplied) {
    const file = path.resolve(root, supplied)
    if (!existsSync(file)) throw Error('Check TOGLE_GHOSTTY_VT on this computer.')
    return file
  }
  const cache = at('dist-dev', 'ghostty-' + process.platform + '-' + process.arch + '-1.1.0')
  mkdirSync(cache, { recursive: true })
  const library = path.join(cache, windows ? 'ghostty-vt.dll' : mac ? 'libghostty-vt.dylib' : 'libghostty-vt.so')
  if (existsSync(library)) return library
  const temp = mkdtempSync(path.join(cache, 'prepare-'))
  const ready = path.join(temp, path.basename(library))
  if (windows) {
    copyFileSync(windowsLibrary(temp), ready)
  } else if (mac) {
    run('ruby', ['native/ghostty/fetch-apple.rb', temp])
    const archive = path.join(temp, 'ghostty-vt.xcframework/macos-arm64_x86_64/libghostty-vt.a')
    run('xcrun', ['--sdk', 'macosx', 'clang++', '-arch', process.arch === 'arm64' ? 'arm64' : 'x86_64',
      '-dynamiclib', '-Wl,-force_load,' + archive, '-install_name', '@rpath/libghostty-vt.dylib', '-o', ready])
  } else {
    run('bash', ['native/tests/build-linux-ghostty.sh', temp])
    copyFileSync(path.join(temp, 'install/lib/libghostty-vt.so'), ready)
  }
  renameSync(ready, library)
  return library
}

function desktop(launcher, revision) {
  if (windows) {
    const bundle = path.dirname(launcher)
    if (path.dirname(bundle) !== at('dist-native-dev') || path.basename(launcher) !== 'Togle Native Dev.cmd') throw Error('Unexpected Windows package.')
    run(powershell(), [
      '-NoProfile', '-NonInteractive', '-File', at('scripts/install-native-dev-shortcut.ps1'), '-Bundle', path.basename(bundle)])
    return
  }
  const base = mac ? path.join(homedir(), 'Applications') : path.resolve(env.XDG_DATA_HOME || path.join(homedir(), '.local/share'))
  const versions = path.join(base, 'Togle Dev Builds')
  mkdirSync(versions, { recursive: true })
  const stage = mkdtempSync(path.join(versions, revision.slice(0, 10) + '-'))
  if (mac) {
    if (path.basename(launcher) !== 'Togle Native Dev.app') throw Error('Unexpected Mac app.')
    const link = path.join(base, 'Togle Native Dev.app')
    const previous = lstatSync(link, { throwIfNoEntry: false })
    if (previous && (!previous.isSymbolicLink() || !path.resolve(base, readlinkSync(link)).startsWith(versions + path.sep))) {
      throw Error('There is already an independently installed app at ' + link + '. The new build is at ' + launcher)
    }
    const app = path.join(stage, path.basename(link))
    run('/usr/bin/ditto', [launcher, app])
    run('/usr/bin/codesign', ['--verify', '--deep', '--strict', app])
    const next = path.join(stage, 'link')
    symlinkSync(app, next)
    renameSync(next, link)
    console.log('Installed', link)
  } else {
    if (path.dirname(path.dirname(launcher)) !== at('dist-native-dev') || path.basename(launcher) !== 'togle-native-dev') throw Error('Unexpected Linux bundle.')
    cpSync(path.dirname(launcher), stage, { recursive: true })
    copyFileSync(at('build/icon.svg'), path.join(stage, 'icon.svg'))
    for (const file of ['togle-native-terminal', 'togle-native-host', 'togle-native-dev']) accessSync(path.join(stage, file), constants.X_OK)
    accessSync(path.join(stage, 'libghostty-vt.so'), constants.R_OK)
    const entry = path.join(base, 'applications/app.togle.native.dev.desktop')
    mkdirSync(path.dirname(entry), { recursive: true })
    const marker = 'X-Togle-Dev-Installer=true'
    if (existsSync(entry) && !readFileSync(entry, 'utf8').split('\n').includes(marker)) throw Error('Existing desktop entry preserved at ' + entry)
    if (/[\r\n\\]/.test(stage)) throw Error('Unsupported desktop shortcut path.')
    const executable = path.join(stage, 'togle-native-dev').replace(/[%]/g, '%%').replace(/["$\x60]/g, '\\\\$&')
    const temp = path.join(stage, 'launcher.desktop')
    writeFileSync(temp, ['[Desktop Entry]', 'Name=Togle Dev', 'Type=Application', 'Terminal=false', 'Categories=Development;',
      'Exec=/usr/bin/env TOGLE_NATIVE_SHARE_ALL=0 "' + executable + '"', 'Icon=' + path.join(stage, 'icon.svg'), marker, ''].join('\n'), { mode: 0o755 })
    renameSync(temp, entry)
    console.log('Installed', entry)
  }
}

async function main() {
  const { values } = parseArgs({ options: { check: { type: 'boolean' }, settings: { type: 'string' },
    iphone: { type: 'boolean' }, simulator: { type: 'string' }, help: { type: 'boolean' } } })
  if (values.help) return console.log('node scripts/install-dev-fleet.mjs [--settings public-dev.env] [--iphone] [--simulator name-or-UDID] [--check]')
  const ios = values.iphone || values.simulator !== undefined
  if (ios && (!mac || process.arch !== 'arm64')) throw Error('Use an Apple Silicon Mac for an iPhone simulator.')
  if (mac ? !['arm64', 'x64'].includes(process.arch) : !['win32', 'linux'].includes(process.platform) || process.arch !== 'x64') {
    throw Error('This installer supports x86-64 Windows or Linux, and Apple Silicon or Intel Macs.')
  }
  const revision = snapshot()
  const account = services(values.settings)
  console.log('GitHub build', revision, 'Dev account service', account, 'Relay', env.TOGLE_DEV_RELAY)
  run('cargo', ['--version'])
  if (windows) checkWindows()
  if (mac) run('xcrun', ['--sdk', 'macosx', '--show-sdk-version'])
  if (ios) run('xcrun', ['simctl', 'list', 'devices', 'available'])
  await Promise.all([checkService(account + '/auth/v1/health', 200, { apikey: env.TOGLE_DEV_ACCOUNT_KEY }), checkService('https://dev-relay.togle.app/v1', 426)])
  if (values.check) return
  env.TOGLE_GHOSTTY_VT = terminalLibrary()
  env.CARGO_PROFILE_DEV_OPT_LEVEL ??= '2'
  env.CARGO_PROFILE_DEV_DEBUG ??= '0'
  env.CARGO_INCREMENTAL ??= '0'
  if (windows || mac) env.TOGLE_NATIVE_VOICE ??= '1'
  const output = run(process.execPath, [at('scripts/dev.mjs'), 'pack'], true)
  if (snapshot() !== revision) throw Error('The GitHub build changed during compilation. Pull again before installing.')
  const launcher = output.split(/\r?\n/).at(-1)
  desktop(launcher, revision)
  if (ios) {
    run('rustup', ['target', 'add', 'aarch64-apple-ios-sim'])
    run(process.execPath, [at('scripts/dev.mjs'), 'ios', ...(values.simulator ? ['--simulator', values.simulator] : [])])
  }
  console.log('Installed build ' + revision + '. Open Togle Dev, sign in with the same Dev email and join with a fresh invitation for each device.')
}
main().catch(error => { console.error(error.message); process.exitCode = 1 })
