import { spawn, execFileSync } from 'node:child_process'
import { createInterface } from 'node:readline'
import { createHash } from 'node:crypto'
import { promises as fs } from 'node:fs'
import path from 'node:path'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { devConfig } from '../src/main/dev-config.ts'
import { accountConfig } from '../src/main/account-config.ts'

const root = path.resolve(import.meta.dirname, '..')
export function destination(target) {
  if (!/^(?:[a-zA-Z0-9_][\w.-]*@)?[a-zA-Z0-9_][\w.-]*$/.test(target ?? ''))
    throw Error('Specify the SSH alias of your Dev host, e.g. npm run dev:vps -- my-dev-box')
  return target
}

export async function devBundle(config = devConfig(root)) {
  const account = accountConfig(config.accountUrl, config.key, true)
  if (!account || !config.relay) throw Error('Start npm run dev:services first, or configure your team’s Dev service in .env.dev.')
  const { bundleHost } = await import('./bundle-headless.mjs')
  const staged = await fs.mkdtemp(path.join(tmpdir(), 'togle-dev-'))
  try {
    await bundleHost(staged, { channel: 'dev', account, relay: config.relay })
    await fs.copyFile(path.join(root, 'scripts/togle-dev.sh'), path.join(staged, 'togle-dev'))
    // The JS is bundled locally, only the terminal's native dependencies are needed on the host.
    const lock = JSON.parse(await fs.readFile(path.join(root, 'package-lock.json'), 'utf8'))
    const pkg = { name: 'togle-dev-host', private: true, version: '0.0.0', dependencies: { 'node-pty': lock.packages[''].dependencies['node-pty'] } }
    const packages = { '': pkg }
    function include(name) {
      const key = 'node_modules/' + name
      if (packages[key]) return
      const entry = packages[key] = lock.packages[key]
      if (!entry?.integrity) throw Error('Missing native dependency lock for ' + name)
      for (const child of Object.keys(entry.dependencies ?? {})) include(child)
    }
    include('node-pty')
    await fs.writeFile(path.join(staged, 'package.json'), JSON.stringify(pkg))
    await fs.writeFile(path.join(staged, 'package-lock.json'), JSON.stringify({ lockfileVersion: lock.lockfileVersion, packages }))
    const hash = createHash('sha256')
    const names = (await fs.readdir(staged, { recursive: true, withFileTypes: true })).filter(entry => entry.isFile())
      .map(entry => path.relative(staged, path.join(entry.parentPath, entry.name)).split(path.sep).join('/')).sort()
    for (const name of names) hash.update(name + '\0').update(await fs.readFile(path.join(staged, name)))
    const revision = hash.digest('hex').slice(0, 16)
    await fs.writeFile(path.join(staged, 'revision'), revision + '\n')
    const archive = execFileSync('tar', ['-czf', '-', '-C', staged, '.'], { maxBuffer: 32 * 1024 * 1024, windowsHide: true })
    return { revision, archive }
  } finally { await fs.rm(staged, { recursive: true, force: true }) }
}

// Keep one SSH connection. Check the running revision once on connection, then send only changes.
// Read a whole frame before install. A busy host can retry the same file without another transfer.
export async function hostSession(target, ports = []) {
  destination(target)
  const script = (await fs.readFile(path.join(root, 'scripts/sync-dev-host.sh'), 'utf8')).replaceAll('\r\n', '\n')
  const receiver = `umask 077
incoming=$(mktemp) || exit 1
trap 'rm -f -- "$incoming"' EXIT
while IFS= read -r size; do
  probe=
  case "$size" in
    check:*) probe=\${size#check:}; [ -n "$probe" ] || exit 1 ;;
    retry) [ -s "$incoming" ] || exit 1 ;;
    ''|*[!0-9]*) exit 1 ;;
    *)
      [ "$size" -le 33554432 ] || exit 1
      head -c "$size" > "$incoming" || exit 1
      [ "$(wc -c < "$incoming")" -eq "$size" ] || exit 1
      ;;
  esac
  (
${script}
  ) < "$incoming"
  printf 'TOGLE_DEV_RESULT=%s\\n' "$?"
done`
  const args = ['-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=30', '-o', 'ServerAliveInterval=15',
    '-o', 'ExitOnForwardFailure=yes', ...ports.flatMap(port => ['-R', '127.0.0.1:' + port + ':127.0.0.1:' + port])]
  const child = spawn('ssh', [...args, target, receiver], { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true })
  let pending, lastUpload
  let first = true
  let error
  const closed = new Promise(resolve => {
    child.once('error', failure => { error = failure })
    child.once('close', code => {
      error ??= Error('SSH connection to ' + target + ' closed (exit ' + code + ').')
      pending?.reject(error)
      pending = undefined
      resolve(error)
    })
  })
  child.stdin.on('error', () => {}) // A transport failure is reported by the close event.
  forEachResult(child.stdout, code => {
    if (!pending) return
    if (code === 0 || code === 76) pending.resolve(code)
    else pending.reject(Object.assign(Error(code === 75 ? 'Dev kept the busy host running.' : 'Togle Dev sync failed.'), { code }))
    pending = undefined
  })
  function request(line, archive) {
    return new Promise((resolve, reject) => {
      if (error) return reject(error)
      if (pending) return reject(Error('A Dev sync is in progress.'))
      pending = { resolve, reject }
      child.stdin.write(line + '\n')
      if (archive) child.stdin.write(archive)
    })
  }
  return {
    closed,
    close: () => child.stdin.end(),
    async send({ revision, archive }) {
      if (!/^[0-9a-f]{16}$/.test(revision)) throw Error('Invalid Dev revision.')
      if (first) {
        console.log('Checking Togle Dev on ' + target + '…')
        const status = await request('check:' + revision)
        first = false
        if (status === 0) return revision
      }
      const since = performance.now()
      if (lastUpload === revision) {
        console.log('Retrying the Dev restart on ' + target + '…')
        await request('retry')
      } else {
        console.log(`Sending Togle Dev ${revision} to ${target} (${Math.ceil(archive.length / 1024)} KB).`)
        lastUpload = revision
        await request(archive.length, archive)
      }
      console.log('Dev host ready in ' + ((performance.now() - since) / 1000).toFixed(1) + 's.')
      return revision
    }
  }
}

function forEachResult(output, finish) {
  const lines = createInterface({ input: output })
  lines.on('line', line => {
    const result = /^TOGLE_DEV_RESULT=(\d+)$/.exec(line)
    if (result) finish(Number(result[1]))
    else console.log(line)
  })
}

export async function syncHost(target) {
  const session = await hostSession(target)
  try { return await session.send(await devBundle()) }
  finally { session.close() }
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
  syncHost(process.argv[2]).catch(error => { console.error(error.message); process.exitCode = error.code === 75 ? 75 : 1 })
}
