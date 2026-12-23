import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { promisify } from 'node:util'
import { commandName } from '../release-channel'
import type { AgentProfile } from '@shared/agent-account'
import type { WrapRunnerCommand } from '../runners/types'

const bubblewrap = '/usr/bin/bwrap'
const execute = promisify(execFile)
// Provider registries contain host PIDs. A separate user namespace prevents access to the host's process roots and file descriptors.
const namespace = ['--unshare-user', '--unshare-ipc', '--cap-drop', 'ALL']
const hostProcesses = ['--ro-bind', '/proc', '/proc']

export interface AgentIsolation {
  wrapCommand: WrapRunnerCommand
  ownsProcess(pid: number): Promise<boolean>
  claudeJobs: string
}

function systemBubblewrap(): Promise<void> {
  return fs.lstat(bubblewrap).then(info => {
    if (!info.isFile() || info.uid !== 0 || (info.mode & 0o022)) throw new Error('Togle needs the system Bubblewrap executable at /usr/bin/bwrap.')
  }, () => { throw new Error('Install your Linux distribution’s bubblewrap package to run Togle agents.') })
}

export async function checkHostIsolation(wrap?: WrapRunnerCommand): Promise<void> {
  if (process.platform !== 'linux' || !process.getuid?.()) throw new Error('Run the Togle host as a regular Linux user to isolate its agents.')
  await systemBubblewrap()
  try {
    const [program, ...args] = wrap?.(['/bin/true']) ?? [bubblewrap, ...namespace, '--ro-bind', '/', '/', ...hostProcesses, '--dev', '/dev', '--', '/bin/true']
    await execute(program, args, { cwd: '/', timeout: 5_000 })
  } catch {
    throw new Error('Togle could not open a Linux sandbox. Enable user namespaces for your system Bubblewrap package.')
  }
}

function within(parent: string, child: string): boolean {
  return parent === child || child.startsWith(parent + path.sep)
}

async function privateDirectory(directory: string): Promise<string> {
  await fs.mkdir(directory, { recursive: true, mode: 0o700 })
  const info = await fs.lstat(directory)
  if (!info.isDirectory() || info.uid !== process.getuid?.() || (info.mode & 0o077)) {
    throw new Error('Togle needs a private agent folder owned by the host user.')
  }
  return directory
}

function exists(file: string): Promise<boolean> {
  return fs.lstat(file).then(() => true, error => {
    if (error.code === 'ENOENT') return false
    throw error
  })
}

/** Reveal agent state and received attachments inside the sandbox while masking the host profile. */
export async function isolatedAgents(profile: string, bundle: string, account?: AgentProfile, terminalAgents = false): Promise<AgentIsolation> {
  await systemBubblewrap()
  const [data, runtime, home] = await Promise.all([fs.realpath(profile), fs.realpath(bundle), fs.realpath(os.homedir())])
  if (within(data, home) || within(data, runtime)) throw new Error('Togle needs a dedicated private folder for its host profile.')
  const agents = await privateDirectory(path.join(data, 'agents'))
  // Additional accounts get only their own provider directory under the
  // masked host profile. Never bind a caller-selected directory or symlink.
  if (account) {
    const expected = path.join(data, 'profiles', account.id, 'config')
    if (!/^(?:codex|claude)-p-[a-f0-9]{20}$/.test(account.id) || !account.id.startsWith(account.agent + '-p-') ||
        account.directory !== expected || await fs.realpath(expected) !== expected) throw new Error('Invalid server agent profile.')
    await privateDirectory(expected)
  }
  // Existing agent state includes the default daemon's sockets. Only the
  // read-only installation directory needs to be shared with other profiles.
  const sharedRoot = account ? await privateDirectory(path.join(agents, 'agent-programs')) : agents
  // A daemon can outlive a Dev restart. Its sockets must always belong to the chosen homes.
  const state = await privateDirectory(path.join(account ? path.dirname(account.directory) : agents, terminalAgents ? 'linux-terminal' : 'linux'))
  const temporary = await privateDirectory(path.join(state, 'tmp'))
  const agentRuntime = await privateDirectory(path.join(state, 'runtime'))
  const attachments = await privateDirectory(path.join(data, 'received-attachments'))
  const providerHome = async (folder: string): Promise<string> => {
    const resolved = await fs.realpath(folder).catch(error => {
      if (error.code !== 'ENOENT') throw error
      return path.resolve(folder)
    })
    if (within(data, resolved) || within(resolved, data)) throw new Error('Togle needs a host folder separate from the agent settings.')
    return resolved
  }
  const claudeDirectory = process.env.CLAUDE_CONFIG_DIR
  const [defaultCodex, defaultClaude] = await Promise.all([
    providerHome(process.env.CODEX_HOME || path.join(home, '.codex')),
    providerHome(claudeDirectory || path.join(home, '.claude'))
  ])
  const codexHome = account?.agent === 'codex' ? account.directory : defaultCodex
  const claudeHome = account?.agent === 'claude' ? account.directory : defaultClaude
  // Setting an override changes where Claude saves account settings and folder approvals.
  // Keep an existing override-only profile from older Togle hosts usable.
  const useClaudeDirectory = account?.agent === 'claude' || !!claudeDirectory || (!await exists(path.join(home, '.claude.json')) &&
    await exists(path.join(claudeHome, '.claude.json')))
  // Keep the user's provider credentials and saved sessions. Give managed Codex a different daemon socket and runtime files.
  const control = await privateDirectory(path.join(state, 'codex-control'))
  const daemon = await privateDirectory(path.join(state, 'codex-daemon'))
  const sockets = await privateDirectory(path.join(state, 'codex-sockets'))
  const claudeJobs = await privateDirectory(path.join(state, 'claude-jobs'))
  const claudeDaemon = await privateDirectory(path.join(state, 'claude-daemon'))
  const claudeSockets = await privateDirectory(path.join(state, 'claude-sockets'))
  const configuredDataHome = process.env.XDG_DATA_HOME
  const dataHome = configuredDataHome && path.isAbsolute(configuredDataHome) ? configuredDataHome : path.join(home, '.local/share')
  const installRoot = await fs.realpath(path.join(dataHome, commandName)).catch(() => null)
  const managed = installRoot && within(installRoot, runtime)
  const protectedBundle = managed ? installRoot : runtime
  const launcherFolder = path.join(home, '.local/bin')
  const launcher = managed ? ['--ro-bind-try', launcherFolder, launcherFolder] : []
  const [profileInfo, agentsInfo, hostNamespace] = await Promise.all([fs.stat(data), fs.stat(sharedRoot), fs.stat('/proc/self/ns/user')])
  const uid = process.getuid?.()
  const sandboxTemp = `/tmp/togle-agent-${createHash('sha256').update(data).digest('hex').slice(0, 16)}`
  const sandboxRuntime = `/run/user/${uid}`
  const runtimeInfo = await fs.stat(agentRuntime)
  const extra: string[] = []
  if (account) {
    extra.push('--bind', account.directory, account.directory)
    // A provider must not find its default login if it ignores its override.
    const homes = new Set([defaultCodex, defaultClaude, path.join(home, '.codex'), path.join(home, '.claude')])
    for (const base of homes) {
      if (!within(base, home) && !within(base, data) && !within(base, runtime) && await exists(base)) extra.push('--tmpfs', base)
    }
    const oldClaude = path.join(home, '.claude.json')
    if (await exists(oldClaude)) extra.push('--ro-bind', '/dev/null', oldClaude)
  }
  const resolver = await fs.realpath('/etc/resolv.conf').catch(() => null)
  const dns = resolver?.startsWith('/run/') ? ['--ro-bind', resolver, resolver] : []

  const args = [...namespace, '--bind', '/', '/', ...hostProcesses, '--dev', '/dev', '--tmpfs', '/run',
    '--bind', agentRuntime, sandboxRuntime, ...dns,
    '--ro-bind', protectedBundle, protectedBundle, ...launcher, '--tmpfs', data, '--ro-bind', sharedRoot, sharedRoot, '--ro-bind', attachments, attachments, ...extra,
    '--bind', temporary, sandboxTemp, '--bind', sockets, `/tmp/codex-daemon-${uid}`,
    '--bind', control, path.join(codexHome, 'app-server-control'), '--bind', daemon, path.join(codexHome, 'app-server-daemon'),
    // Claude's Linux supervisor uses a socket under /tmp even when TMPDIR is set.
    '--bind', claudeJobs, path.join(claudeHome, 'jobs'), '--bind', claudeDaemon, path.join(claudeHome, 'daemon'),
    '--bind', claudeSockets, `/tmp/cc-daemon-${uid}`,
    '--setenv', 'XDG_RUNTIME_DIR', sandboxRuntime, '--setenv', 'TMPDIR', sandboxTemp, '--setenv', 'CODEX_HOME', codexHome]
  if (useClaudeDirectory) args.push('--setenv', 'CLAUDE_CONFIG_DIR', claudeHome)
  for (const name of ['TOGLE_DATA', 'TOGLE_HEADLESS_RELAY', 'TOGLE_HOST_UPDATE_TICKET', 'TOGLE_HOST_UPDATE_MODE',
    'DBUS_SESSION_BUS_ADDRESS', 'SSH_AUTH_SOCK']) args.push('--unsetenv', name)
  return {
    wrapCommand: command => [bubblewrap, ...args, '--', ...command],
    claudeJobs,
    async ownsProcess(pid): Promise<boolean> {
      if (!Number.isSafeInteger(pid) || pid < 2) return false
      try {
        const proc = `/proc/${pid}`
        const [view, shared, user, ownRuntime] = await Promise.all([
          fs.stat(proc + '/root' + data), fs.stat(proc + '/root' + sharedRoot),
          fs.stat(proc + '/ns/user'), fs.stat(proc + '/root' + sandboxRuntime)
        ])
        return user.ino !== hostNamespace.ino && (view.dev !== profileInfo.dev || view.ino !== profileInfo.ino) &&
          shared.dev === agentsInfo.dev && shared.ino === agentsInfo.ino &&
          ownRuntime.dev === runtimeInfo.dev && ownRuntime.ino === runtimeInfo.ino
      } catch { return false }
    }
  }
}
