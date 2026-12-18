// Codex's shared server, controlled from here: is it running, and start it. Codex keeps one server per computer (its
// "daemon") that every Codex screen joins, and that goes on with the work when a screen closes. A plain `codex` starts it when it
// is not running, so starting it here is nothing Codex does not do on its own; the server also keeps itself up to date: it may
// fetch a new release (hundreds of megabytes) and restart.
//
// What Codex 0.169 on Windows does, which this follows:
// - `codex app-server daemon version` prints one line of JSON (`status: "running"`, versions, the socket's path) when the server
//   answers, and fails with "failed to connect to … refused it" when nothing runs.
// - `codex app-server daemon start` starts it detached and prints one line of JSON with its process id; its progress goes to
//   the error output as JSON lines, and a failure is an `Error:` line.
// - The server is a `codex app-server --listen unix:// … --managed-daemon` process.
import { cliVersion, newerVersion } from '@shared/agent-upgrade'
import { execFile } from 'node:child_process'
import { readFile } from 'node:fs/promises'
import path from 'node:path'
import { listProcesses } from './process-tree'

export interface DaemonState {
  running: boolean
  /** The version of the server that runs, as Codex says it. */
  version?: string
  managed?: string
}

interface Out {
  ok: boolean
  out: string
  err: string
  /** Why the program could not be run at all (it is not there), when that is why. */
  launch?: string
}

const exec = (file: string, args: string[], env: NodeJS.ProcessEnv | undefined, timeout: number): Promise<Out> =>
  new Promise((resolve) => {
    execFile(file, args, { windowsHide: true, timeout, maxBuffer: 4 * 1024 * 1024, ...(env ? { env } : {}) }, (error, stdout, stderr) => {
      const code = (error as NodeJS.ErrnoException | null)?.code
      resolve({ ok: !error, out: String(stdout), err: String(stderr), ...(typeof code === 'string' && /^(ENOENT|EACCES|EPERM)$/.test(code) ? { launch: error?.message ?? code } : {}) })
    })
  })

/** The first line of JSON a program printed, or an empty object. */
function jsonLine(out: string): Record<string, unknown> {
  for (const line of out.split(/\r?\n/)) {
    if (!line.trim().startsWith('{')) continue
    try {
      const value = JSON.parse(line) as unknown
      if (typeof value === 'object' && value !== null && !Array.isArray(value)) return value as Record<string, unknown>
    } catch {
      // not JSON: the next line
    }
  }
  return {}
}

/** Why a command failed, in words: its own `Error:` line, else the first line it printed that is not progress. */
function whyNot(out: Out): string {
  const lines = `${out.err}\n${out.out}`.split(/\r?\n/).map((line) => line.trim()).filter((line) => line && !line.startsWith('{'))
  const error = lines.find((line) => /^Error:/i.test(line))
  return (error ?? lines[0] ?? 'it gave no reason').replace(/^Error:\s*/i, '').slice(0, 240)
}

/** Whether the shared server answers now. Starts nothing. */
export async function daemonState(command: string[], env?: NodeJS.ProcessEnv): Promise<DaemonState> {
  const out = await exec(command[0], [...command.slice(1), 'app-server', 'daemon', 'version'], env, 20_000)
  if (!out.ok) return { running: false }
  const told = jsonLine(out.out)
  const version = typeof told.appServerVersion === 'string' ? told.appServerVersion : undefined
  const managed = typeof told.managedCodexVersion === 'string' ? told.managedCodexVersion : undefined
  return { running: told.status === 'running', ...(version ? { version } : {}), ...(managed ? { managed } : {}) }
}

/** Starts the shared server when it is not running, and waits until it answers. Says in words why it could not. */
export async function startDaemon(command: string[], env?: NodeJS.ProcessEnv): Promise<DaemonState> {
  const now = await daemonState(command, env)
  if (now.running) return now
  const out = await exec(command[0], [...command.slice(1), 'app-server', 'daemon', 'start'], env, 120_000)
  if (out.launch) throw new Error(`Codex did not start: ${out.launch.split(/\r?\n/)[0]}`)
  if (!out.ok) throw new Error(`Codex's shared server did not start: ${whyNot(out)}`)
  for (let waited = 0; waited < 20_000; waited += 500) {
    const state = await daemonState(command, env)
    if (state.running) return state
    await new Promise((resolve) => setTimeout(resolve, 500))
  }
  throw new Error('Codex started its shared server, but it did not answer.')
}

/** The CLI can be newer than the process answering a turn. Verify the
 * actual runtime after a provider-managed restart, never kill a PID. */
export async function restartDaemon(command: string[], env: NodeJS.ProcessEnv | undefined, expected: string, pin = false): Promise<void> {
  const operation = pin ? ['update', '--from-cli', '--yes'] : ['restart']
  const result = await exec(command[0], [...command.slice(1), 'app-server', 'daemon', ...operation], env, 120_000)
  if (!result.ok) throw new Error('Codex could not be restarted.')
  const state = await daemonState(command,env)
  const running = state.running ? state : await startDaemon(command,env)
  if (pin && running.managed !== expected) throw new Error('Codex did not select the requested CLI.')
  const version = cliVersion(running.version)
  if (version !== expected && !newerVersion(version,expected)) throw new Error('The Codex server still uses an older version.')
}

/** The Linux daemon uses the default Unix socket. Older Codex releases omit the managed-daemon flag. */
export function isCodexUnixDaemon(args: readonly string[]): boolean {
  const [program, subcommand, ...options] = args
  if (!program || subcommand !== 'app-server' || !/^codex(?:-[\w-]+-linux-[\w-]+)?$/.test(path.basename(program))) return false
  const listen = options.indexOf('--listen')
  return (listen !== -1 && options[listen + 1] === 'unix://') || options.includes('--listen=unix://')
}

/** The process that is Codex's shared server, when one runs here: what the commands of a thread are started below. */
export async function daemonPid(ownsProcess?: (pid: number) => Promise<boolean>): Promise<number | null> {
  const isolatedLinux = process.platform === 'linux' && ownsProcess
  const found = (await listProcesses()).filter(proc => /\bapp-server\b/.test(proc.command) && /--listen\b/.test(proc.command))
  if (isolatedLinux) {
    // Read argv directly so a wrapper or an argument containing these words cannot stand in for Codex.
    // The default socket is mounted per host. Its listener must still belong to this host's sandbox.
    for (const { pid } of found) {
      const args = await readFile('/proc/' + pid + '/cmdline', 'utf8').catch(() => '')
      if (isCodexUnixDaemon(args.split('\0').slice(0, -1)) && await isolatedLinux(pid)) return pid
    }
    return null
  }
  const managed = found.filter(proc => /--managed-daemon\b/.test(proc.command))
  // The one the others are not below: a server does not start another.
  const candidates = managed.filter(proc => !managed.some(other => other.pid === proc.ppid))
  for (const { pid } of candidates) {
    if (!ownsProcess || await ownsProcess(pid)) return pid
  }
  return null
}
