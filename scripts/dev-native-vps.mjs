import { spawn, execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstat, readFile, realpath } from 'node:fs/promises'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { gzip } from 'node:zlib'
import { accountConfig, devConfig } from './dev-config.mjs'
import { digestNativeFiles } from './dev-native-sources.mjs'

const checkout = path.resolve(import.meta.dirname, '..')
const inputs = [
  'native/.cargo', 'native/Cargo.toml', 'native/Cargo.lock', 'native/deploy-linux.sh',
  'native/tests/build-linux-ghostty.sh',
  ...['session', 'ghostty', 'host', 'reach']
    .flatMap(crate => [`native/${crate}/Cargo.toml`, `native/${crate}/src`]),
  // Cargo parses every workspace manifest and its entry points. Keep UI edits
  // from uploading or redeploying the Linux host while working on a view.
  'native/terminal/Cargo.toml', 'native/terminal/src/lib.rs', 'native/terminal/src/main.rs',
  'native/terminal/src/bin', 'native/terminal/examples/gallery.rs',
  'native/android-replay/Cargo.toml', 'native/android-replay/src/lib.rs',
  'native/android-replay/src/ios.rs', 'native/android-replay/src/fixtures',
  'native/android-replay/vendor', 'native/host/agent-packages.json', 'native/release-key.pub'
]
const exec = promisify(execFile)
const compress = promisify(gzip)
const systemSsh = ['-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=30', '-o', 'ServerAliveInterval=15', '-o', 'ServerAliveCountMax=3']
const quoted = value => "'" + value.replaceAll("'", "'\\''") + "'"

export function destination(target) {
  if (!/^(?:[a-zA-Z0-9_][\w.-]*@)?[a-zA-Z0-9_][\w.-]*$/.test(target ?? ''))
    throw Error('Specify the SSH alias of your Dev host, e.g. npm run dev:vps -- my-dev-box')
  return target
}

function childResult(child) {
  return new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('close', (code, signal) => {
      if (code === null) reject(Error(`Dev command stopped by ${signal}.`))
      else resolve(code)
    })
  })
}

export async function snapshotNativeHost(root, signal, env, previous) {
  const directory = await realpath(root)
  const { stdout } = await exec('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', ...inputs],
    { cwd: root, signal, env, windowsHide: true })
  const candidates = [...new Set(stdout.split('\0').filter(Boolean))].sort()
  const files = (await Promise.all(candidates.map(async file => {
    const stat = await lstat(path.join(root, file)).catch(error => {
      if (error.code !== 'ENOENT') throw error
    })
    if (!stat?.isFile()) return null
    const actual = await realpath(path.join(directory, file))
    return path.relative(directory, actual).split(path.sep).join('/') === file ? file : null
  }))).filter(Boolean)
  // Cargo needs the entry points to parse the workspace, but the host never
  // compiles their UI code. Tar embeds timestamps, so key the build by contents
  // of the actual inputs and the list of workspace paths before archiving.
  const compiled = files.filter(file =>
    !file.startsWith('native/terminal/src/') && !file.startsWith('native/terminal/examples/') &&
    !file.startsWith('native/android-replay/src/'))
  const contents = await digestNativeFiles(directory, compiled, signal)
  const revision = createHash('sha256').update(JSON.stringify(files)).update(contents).digest('hex')
  if (previous?.revision === revision) return previous
  const tar = spawn('tar', ['-cf', '-', '--null', '-T', '-'],
    { cwd: root, signal, env, stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true })
  const result = childResult(tar)
  const parts = []
  tar.stdout.on('data', data => parts.push(data))
  tar.stdin.on('error', () => {}) // The tar exit code reports an interrupted archive.
  tar.stdin.end(files.join('\0') + '\0')
  if (await result) throw Error('Could not archive the Rust Dev host source.')
  if (contents !== await digestNativeFiles(directory, compiled, signal)) {
    throw Error('Host sources changed while archiving. Retry with the latest save.')
  }
  return { archive: await compress(Buffer.concat(parts)), revision }
}

function serviceSettings(config) {
  const account = accountConfig(config.accountUrl, config.key, true)
  if (!account || !config.relay) throw Error('Start the local Dev services or set the Dev account and relay in .env.dev.')
  return [account.url, account.publicKey, config.relay]
}

function reversePorts(config) {
  if (!config.local) return []
  return [...new Set([config.accountUrl, config.relay].map(url => {
    const { port } = new URL(url)
    if (!port) throw Error('Use explicit local Dev service ports.')
    return port
  }))]
}

function forward(target, ports, signal, env, report, start) {
  return start('ssh', [...systemSsh, '-N', '-o', 'ExitOnForwardFailure=yes',
    ...ports.flatMap(port => ['-R', `127.0.0.1:${port}:127.0.0.1:${port}`]), target],
  { signal, env, stdio: ['ignore', 'ignore', report ? 'pipe' : 'inherit'], windowsHide: true })
}

async function reconnect(target, signal, wait) {
  if (signal?.aborted) return
  console.error(`Reconnecting to ${target} in 10 seconds.`)
  try {
    await wait(10_000, undefined, { signal })
  } catch (error) {
    if (!signal?.aborted) throw error
  }
}

// A one-off sync still needs both forwarded ports after a network interruption.
// Reopen just the transport, without syncing or restarting the running host.
export async function watchNativeTunnel(target, {
  signal, root = checkout, env = process.env, config = devConfig(root, env), start = spawn, wait = delay
} = {}) {
  destination(target)
  const ports = reversePorts(config)
  if (!ports.length) throw Error('Hosted Dev services need no tunnel.')
  while (!signal?.aborted) {
    console.log('Connecting Dev services to ' + target + ' for this session.')
    try {
      const code = await childResult(forward(target, ports, signal, env, false, start))
      if (code && code !== 255) throw Error(`Dev SSH tunnel exited with code ${code}.`)
    } catch (error) {
      if (signal?.aborted) return
      throw error
    }
    await reconnect(target, signal, wait)
  }
}

// The desktop shows a reason in its own words. What SSH or the server said never reaches it.
const reasons = [
  [/Could not resolve hostname/i, 'unknown_name'],
  [/Host key verification failed|REMOTE HOST IDENTIFICATION HAS CHANGED/i, 'host_key'],
  [/Permission denied|Too many authentication failures|No supported authentication/i, 'sign_in'],
  [/remote port forwarding failed/i, 'forwarding'],
  [/must run Linux/, 'not_linux'],
  [/systemd user manager/, 'user_session'],
  [/Install Rust/, 'no_rust'],
  [/Ghostty Linux library/, 'no_ghostty'],
  [/Dev services|\.env\.dev/, 'dev_services'],
  [/Connection (?:refused|timed out|closed|reset)|No route to host|Network is unreachable|Operation timed out/i, 'unreachable']
]
export function connectionProblem(code, output) {
  return reasons.find(([words]) => words.test(output))?.[1] ?? (code === 255 ? 'unreachable' : 'install')
}

// Keeps the end of what a program wrote and still shows all of it in the terminal.
function errorsOf(child) {
  let text = ''
  child.stderr?.on('data', data => {
    process.stderr.write(data)
    text = (text + data).slice(-8192)
  })
  return () => text
}

async function send(target, bundle, options, retry = false) {
  const { config, root, signal, env, tools, report, start = spawn } = options
  const ghostty = env.TOGLE_NATIVE_VPS_GHOSTTY_VT ?? tools.TOGLE_NATIVE_VPS_GHOSTTY_VT ?? ''
  if (ghostty && !ghostty.startsWith('/')) throw Error('Set TOGLE_NATIVE_VPS_GHOSTTY_VT to an absolute path on the Linux VPS.')
  const script = (await readFile(path.join(root, 'scripts/dev-native-host.sh'), 'utf8')).replaceAll('\r\n', '\n')
  const args = [bundle.revision, ghostty, ...serviceSettings(config), retry ? 'retry' : 'upload']
  const command = `sh -c ${quoted(script)} rust-dev ${args.map(quoted).join(' ')}`
  // Standard output carries only progress lines while the desktop reads them.
  const ssh = start('ssh', [...systemSsh, target, command],
    { signal, env, stdio: ['pipe', report ? 2 : 'inherit', report ? 'pipe' : 'inherit'], windowsHide: true })
  const errors = errorsOf(ssh)
  const result = childResult(ssh)
  ssh.stdin.on('error', () => {}) // The SSH exit code reports an interrupted upload.
  ssh.stdin.end(retry ? undefined : bundle.archive)
  const code = await result
  if (code === 76 && retry) return send(target, bundle, options)
  if (code) {
    const message = code === 75 ? 'Native Dev kept the busy host running.'
      : code === 255 ? `SSH connection to ${target} was interrupted.`
        : `Native Dev host sync failed (exit ${code}).`
    throw Object.assign(Error(message), { code, output: errors() })
  }
}

export async function syncNativeHost(target, {
  signal, root = checkout, env = process.env, tools = {}, config = devConfig(root, env)
} = {}) {
  destination(target)
  serviceSettings(config)
  const bundle = await snapshotNativeHost(root, signal, env)
  await send(target, bundle, { signal, config, root, env, tools })
  return bundle.revision
}

export async function watchNativeHost(target, {
  signal, root = checkout, env = process.env, tools = {}, config = devConfig(root, env), report,
  start = spawn, wait = delay
} = {}) {
  destination(target)
  serviceSettings(config)
  const ports = reversePorts(config)
  const failed = (code, output) => report?.({ state: 'failed', reason: connectionProblem(code, output) })
  while (!signal?.aborted) {
    const attempt = new AbortController()
    const current = signal ? AbortSignal.any([signal, attempt.signal]) : attempt.signal
    let tunnel
    report?.({ state: 'connecting' })
    if (ports.length) {
      tunnel = forward(target, ports, current, env, report, start)
      const errors = errorsOf(tunnel)
      childResult(tunnel).then(code => { if (!current.aborted) failed(code || 255, errors()) },
        error => { if (!current.aborted) failed(255, errors() || error.message) })
        .finally(() => attempt.abort())
    }
    let synced, staged, bundle
    try {
      while (!current.aborted) {
        try {
          bundle = await snapshotNativeHost(root, current, env, bundle)
          if (bundle.revision !== synced) {
            if (staged !== bundle.revision) report?.({ state: 'installing' })
            try {
              await send(target, bundle, { signal: current, config, root, env, tools, report, start }, staged === bundle.revision)
            } catch (error) {
              if (error.code === 75) staged = bundle.revision
              throw error
            }
            synced = bundle.revision
            staged = undefined
            report?.({ state: 'ready' })
          }
        } catch (error) {
          if (current.aborted) break
          console.error(error.message)
          if (error.code === 75) report?.({ state: 'busy' })
          else failed(error.code, error.output ?? error.message)
          if (error.code === 255 && tunnel) break
        }
        await delay(10_000, undefined, { signal: current })
      }
    } catch (error) {
      if (!current.aborted) throw error
    } finally {
      attempt.abort()
    }
    await reconnect(target, signal, wait)
  }
}

export async function nativeHostCli(target, args = [], { signal, env = process.env } = {}) {
  destination(target)
  const remote = [
    'set -eu',
    'name=togle-native-dev-workflow',
    'base="${XDG_DATA_HOME:-$HOME/.local/share}/$name"',
    'runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}',
    'if ! IFS= read -r revision < "$base/current"; then',
    "  printf '%s\\n' 'Install this Native Dev host with npm run dev:vps first.' >&2",
    '  exit 1',
    'fi',
    'case "$revision" in ""|*[!0-9a-f]*) exit 1 ;; esac',
    '[ "${#revision}" -eq 64 ] || exit 1',
    `exec "$base/versions/$revision/togle-native-host" "$runtime/$name/host.sock" ${(args.length ? args : ['status']).map(quoted).join(' ')}`
  ].join('\n')
  const access = args[0] === 'dev-vps-setup'
    ? ['-o', 'StrictHostKeyChecking=yes', '-o', 'ForwardAgent=no', '-o', 'ClearAllForwardings=yes']
    : []
  const child = spawn('ssh', [...systemSsh, ...access, target, remote], { signal, env, stdio: 'inherit', windowsHide: true })
  const code = await childResult(child)
  if (code) throw Object.assign(Error(`Native Dev host command exited with code ${code}.`), { code })
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const cancel = new AbortController()
  for (const event of ['SIGINT', 'SIGTERM']) process.once(event, () => cancel.abort())
  const options = { signal: cancel.signal }
  try {
    const [mode, target, ...args] = process.argv.slice(2)
    if (mode === '--pair') {
      if (args.length || !target || target !== process.env.TOGLE_NATIVE_PAIR_ALIAS)
        throw Error('Use the selected Native Dev VPS for enrollment.')
      await nativeHostCli(target, ['dev-vps-setup'], { ...options, signal: AbortSignal.timeout(60_000) })
    } else if (mode === '--watch') {
      if (args[0] === '--progress') {
        // The desktop reads one line for each state and holds the other end of the input. When its window
        // closes, the input ends and every SSH connection closes with it.
        options.report = state => process.stdout.write(JSON.stringify(state) + '\n')
        process.stdin.once('end', () => cancel.abort()).once('error', () => cancel.abort()).resume()
      }
      await watchNativeHost(target, options)
    }
    else if (mode === '--cli') await nativeHostCli(target, args, options)
    else if (target) throw Error('Use dev:vps with a single SSH alias.')
    else await syncNativeHost(mode, options)
  } catch (error) {
    if (!cancel.signal.aborted) {
      options.report?.({ state: 'failed', reason: connectionProblem(error.code, error.message) })
      console.error(error.message)
      process.exitCode = error.code === 75 ? 75 : 1
    }
  } finally {
    // The desktop still holds the other end. Without this the program would wait for it.
    if (options.report) process.stdin.destroy()
  }
}
