import { spawn, execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstat, readFile, realpath } from 'node:fs/promises'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { gzip } from 'node:zlib'
import { accountConfig } from '../src/main/account-config.ts'
import { devConfig } from '../src/main/dev-config.ts'
import { destination } from './dev-vps.mjs'

const checkout = path.resolve(import.meta.dirname, '..')
const inputs = [
  'native/.cargo', 'native/Cargo.toml', 'native/Cargo.lock', 'native/deploy-linux.sh',
  'native/tests/build-linux-ghostty.sh', 'build/icon.ico',
  ...['session', 'ghostty', 'host', 'reach', 'terminal', 'android-replay']
    .flatMap(crate => [`native/${crate}/Cargo.toml`, `native/${crate}/src`]),
  'native/android-replay/vendor', 'src/main/geni/skills', 'src/main/release-key.ts',
  'src/main/runners/agent-packages.json'
]
const exec = promisify(execFile)
const compress = promisify(gzip)
const systemSsh = ['-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=30', '-o', 'ServerAliveInterval=15', '-o', 'ServerAliveCountMax=3']
const quoted = value => "'" + value.replaceAll("'", "'\\''") + "'"

function childResult(child) {
  return new Promise((resolve, reject) => {
    child.once('error', reject)
    child.once('close', (code, signal) => {
      if (code === null) reject(Error(`Dev command stopped by ${signal}.`))
      else resolve(code)
    })
  })
}

async function snapshot(root, signal, env) {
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
  const tar = spawn('tar', ['-cf', '-', '--null', '-T', '-'],
    { cwd: root, signal, env, stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true })
  const result = childResult(tar)
  const parts = []
  tar.stdout.on('data', data => parts.push(data))
  tar.stdin.on('error', () => {}) // The tar exit code reports an interrupted archive.
  tar.stdin.end(files.join('\0') + '\0')
  if (await result) throw Error('Could not archive the Rust Dev host source.')
  // Windows tar zips with a wall-clock timestamp, which would rebuild on every poll.
  const plain = Buffer.concat(parts)
  const revision = createHash('sha256').update(plain).digest('hex')
  return { archive: await compress(plain), revision }
}

function serviceSettings(config) {
  const account = accountConfig(config.accountUrl, config.key, true)
  if (!account || !config.relay) throw Error('Start the local Dev services or set the Dev account and relay in .env.dev.')
  return [account.url, account.publicKey, config.relay]
}

function reversePorts(config) {
  if (!config.local) return []
  return [config.accountUrl, config.relay].map(url => {
    const { port } = new URL(url)
    if (!port) throw Error('Use explicit local Dev service ports.')
    return port
  })
}

async function send(target, bundle, options, retry = false) {
  const { config, root, signal, env, tools } = options
  const ghostty = env.TOGLE_NATIVE_VPS_GHOSTTY_VT ?? tools.TOGLE_NATIVE_VPS_GHOSTTY_VT ?? ''
  if (ghostty && !ghostty.startsWith('/')) throw Error('Set TOGLE_NATIVE_VPS_GHOSTTY_VT to an absolute path on the Linux VPS.')
  const script = (await readFile(path.join(root, 'scripts/dev-native-host.sh'), 'utf8')).replaceAll('\r\n', '\n')
  const args = [bundle.revision, ghostty, ...serviceSettings(config), retry ? 'retry' : 'upload']
  const command = `sh -c ${quoted(script)} rust-dev ${args.map(quoted).join(' ')}`
  const ssh = spawn('ssh', [...systemSsh, target, command],
    { signal, env, stdio: ['pipe', 'inherit', 'inherit'], windowsHide: true })
  const result = childResult(ssh)
  ssh.stdin.on('error', () => {}) // The SSH exit code reports an interrupted upload.
  ssh.stdin.end(retry ? undefined : bundle.archive)
  const code = await result
  if (code === 76 && retry) return send(target, bundle, options)
  if (code) {
    const message = code === 75 ? 'Native Dev kept the busy host running.'
      : code === 255 ? `SSH connection to ${target} was interrupted.`
        : `Native Dev host sync failed (exit ${code}).`
    throw Object.assign(Error(message), { code })
  }
}

export async function syncNativeHost(target, {
  signal, root = checkout, env = process.env, tools = {}, config = devConfig(root, env)
} = {}) {
  destination(target)
  serviceSettings(config)
  const bundle = await snapshot(root, signal, env)
  await send(target, bundle, { signal, config, root, env, tools })
  return bundle.revision
}

export async function watchNativeHost(target, {
  signal, root = checkout, env = process.env, tools = {}, config = devConfig(root, env)
} = {}) {
  destination(target)
  serviceSettings(config)
  const ports = reversePorts(config)
  while (!signal?.aborted) {
    const attempt = new AbortController()
    const current = signal ? AbortSignal.any([signal, attempt.signal]) : attempt.signal
    let tunnel
    if (ports.length) {
      tunnel = spawn('ssh', [...systemSsh, '-N', '-o', 'ExitOnForwardFailure=yes',
        ...ports.flatMap(port => ['-R', `127.0.0.1:${port}:127.0.0.1:${port}`]), target],
      { signal: current, env, stdio: ['ignore', 'ignore', 'inherit'], windowsHide: true })
      childResult(tunnel).catch(() => {}).finally(() => attempt.abort())
    }
    let synced, staged
    try {
      while (!current.aborted) {
        try {
          const bundle = await snapshot(root, current, env)
          if (bundle.revision !== synced) {
            try {
              await send(target, bundle, { signal: current, config, root, env, tools }, staged === bundle.revision)
            } catch (error) {
              if (error.code === 75) staged = bundle.revision
              throw error
            }
            synced = bundle.revision
            staged = undefined
          }
        } catch (error) {
          if (current.aborted) break
          console.error(error.message)
          if (error.code === 255 && tunnel) break
        }
        await delay(10_000, undefined, { signal: current })
      }
    } catch (error) {
      if (!current.aborted) throw error
    } finally {
      attempt.abort()
    }
    if (signal?.aborted) break
    console.error(`Reconnecting to ${target} in 10 seconds.`)
    await delay(10_000, undefined, { signal }).catch(error => { if (!signal?.aborted) throw error })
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
  const child = spawn('ssh', [...systemSsh, target, remote], { signal, env, stdio: 'inherit', windowsHide: true })
  const code = await childResult(child)
  if (code) throw Object.assign(Error(`Native Dev host command exited with code ${code}.`), { code })
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const cancel = new AbortController()
  for (const event of ['SIGINT', 'SIGTERM']) process.once(event, () => cancel.abort())
  const options = { signal: cancel.signal }
  try {
    const [mode, target, ...args] = process.argv.slice(2)
    if (mode === '--watch') await watchNativeHost(target, options)
    else if (mode === '--cli') await nativeHostCli(target, args, options)
    else if (target) throw Error('Use dev:vps with a single SSH alias.')
    else await syncNativeHost(mode, options)
  } catch (error) {
    if (!cancel.signal.aborted) {
      console.error(error.message)
      process.exitCode = error.code === 75 ? 75 : 1
    }
  }
}
