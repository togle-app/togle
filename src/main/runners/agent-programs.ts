import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createWriteStream, promises as fs } from 'node:fs'
import path from 'node:path'
import { pipeline } from 'node:stream/promises'
import { promisify } from 'node:util'
import type { ProfileAgent } from '@shared/agent-account'
import { setupAgent, setupProviders, setupTimeout } from '@shared/agent-setup'
import releases from './agent-packages.json'

const execute = promisify(execFile)
const platform = process.platform + '-' + process.arch
const arch = process.arch === 'arm64' ? 'aarch64' : 'x86_64'
const os = process.platform === 'win32' ? 'pc-windows-msvc' : process.platform === 'darwin' ? 'apple-darwin' : 'unknown-linux-musl'
const extension = process.platform === 'win32' ? '.exe' : ''
const tar = process.platform === 'win32' ? path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe') : '/usr/bin/tar'

/** Native npm distributions. No package names, commands or paths come from a peer. */
function distribution(agent: ProfileAgent) {
  if (!setupAgent(agent)) return
  const version = releases[agent].version
  const sha512 = (releases[agent].sha512 as Record<string, string>)[platform]
  if (!sha512) return
  const name = 'claude-code-' + platform
  const packagePath = agent === 'codex' ? '@openai/codex/-/codex-' + version + '-' + platform :
    '@anthropic-ai/' + name + '/-/' + name + '-' + version
  const executable = agent === 'codex' ? path.join('vendor', arch + '-' + os, 'bin', 'codex' + extension) : 'claude' + extension
  return { url: 'https://registry.npmjs.org/' + packagePath + '.tgz', executable, sha512, version }
}

export class AgentPrograms {
  private readonly pending = new Set<ProfileAgent>()
  readonly available = setupProviders.filter(agent => !!distribution(agent))
  constructor(private readonly root: string, private readonly download: typeof fetch = fetch) {}

  async find(agent: ProfileAgent) {
    const pkg = distribution(agent)
    if (!pkg) return null
    const directory = path.join(this.root, agent)
    const file = path.join(directory, pkg.executable)
    try {
      if (!(await fs.lstat(directory)).isDirectory() || !(await fs.lstat(file)).isFile()) return null
      const location = await fs.realpath(file)
      if (!location.startsWith(await fs.realpath(directory) + path.sep)) return null
      return file
    } catch { return null }
  }

  /** A private install never changes PATH, uses a system package manager,
   * or executes a package lifecycle script. Publish only a complete package. */
  async install(agent: ProfileAgent, cancelled?: AbortSignal): Promise<void> {
    const pkg = distribution(agent)
    if (!pkg) throw new Error('This agent is unavailable on this platform.')
    if (this.pending.has(agent)) throw new Error('This agent is already being installed.')
    this.pending.add(agent)
    let staging: string | undefined
    const timeout = AbortSignal.timeout(setupTimeout - 15_000)
    const signal = cancelled ? AbortSignal.any([cancelled, timeout]) : timeout
    try {
      signal.throwIfAborted()
      if (await this.find(agent)) return
      await fs.mkdir(this.root, { recursive: true, mode: 0o700 })
      if (!(await fs.lstat(this.root)).isDirectory()) throw new Error()
      staging = await fs.mkdtemp(path.join(this.root, '.download-'))
      const archive = path.join(staging, 'package.tgz')
      const response = await this.download(pkg.url, { redirect: 'error', signal })
      if (!response.ok || !response.body) throw new Error()
      const digest = createHash('sha512')
      let total = 0
      await pipeline(response.body, async function * (source) {
        for await (const chunk of source) {
          total += chunk.byteLength
          if (total > 320 * 1024 * 1024) throw new Error()
          digest.update(chunk)
          yield chunk
        }
      }, createWriteStream(archive, { flags: 'wx', mode: 0o600 }), { signal })
      if (digest.digest('base64') !== pkg.sha512) throw new Error('The downloaded file did not pass verification.')
      // Only extract a pinned package with the system utility. In particular,
      // never inherit TAR_OPTIONS or a project-local command search path.
      const env = process.platform === 'win32' ? { SystemRoot: process.env.SystemRoot, PATH: path.dirname(tar) } : { PATH: '/usr/bin:/bin' }
      await execute(tar, ['-xzf', archive, '-C', staging], { windowsHide: true, env, signal, timeout: 120_000 })
      const unpacked = path.join(staging, 'package')
      const binary = path.join(unpacked, pkg.executable)
      if (!(await fs.lstat(binary)).isFile()) throw new Error()
      if (process.platform !== 'win32') await fs.chmod(binary, 0o700)
      const destination = path.join(this.root, agent)
      signal.throwIfAborted()
      if (await fs.lstat(destination).then(() => true, error => {
        if (error.code !== 'ENOENT') throw error
        return false
      })) throw new Error()
      await fs.rename(unpacked, destination)
    } catch {
      throw new Error('Installation didn’t finish. Check network access and disk space, then try again.')
    } finally {
      this.pending.delete(agent)
      if (staging && path.dirname(staging) === this.root && path.basename(staging).startsWith('.download-')) {
        await fs.rm(staging, { recursive: true, force: true, maxRetries: 2 }).catch(() => undefined)
      }
    }
  }
}

let managed: AgentPrograms | undefined

export function useAgentPrograms(root: string): AgentPrograms {
  return managed = new AgentPrograms(path.resolve(root, 'agent-programs'))
}

/** An existing native installation takes priority over a Togle install. */
export async function managedProgram(agent: ProfileAgent) {
  return await managed?.find(agent) ?? null
}
