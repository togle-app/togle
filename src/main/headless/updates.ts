import { spawn, type ChildProcess } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import type { HostUpdateMode, HostUpdateStatus } from '@shared/updates'
import { Updates } from '../updates'
import { RELEASE_KEY } from '../release-key'
import { commandName } from '../release-channel'

/** Only installations laid out by Togle's signed installer can replace their launcher. */
export async function managedHost(bundle: string): Promise<boolean> {
  const home = os.homedir()
  const data = process.env.XDG_DATA_HOME
  const root = path.join(data && path.isAbsolute(data) ? data : path.join(home, '.local/share'), commandName)
  const launcher = path.join(home, '.local/bin', commandName)
  const isBundle = (folder: string) => path.basename(folder) === 'togle' &&
    path.dirname(path.dirname(folder)) === root && path.basename(path.dirname(folder)).startsWith('host-')
  if (!isBundle(bundle)) return false
  const [link, installer] = await Promise.all([
    fs.readlink(launcher).catch(error => error.code === 'ENOENT' ? '' : undefined),
    fs.stat(path.join(bundle, 'install-host.sh')).catch(() => undefined)
  ])
  return installer?.isFile() === true && (link === '' || (!!link && path.basename(link) === commandName && isBundle(path.dirname(link))))
}

type Launch = (version: string, ticket: string, mode: HostUpdateMode) => ChildProcess

export function launchHostInstaller(bundle: string, folder: string): Launch {
  const env: NodeJS.ProcessEnv = { ...process.env, PATH: '/usr/bin:/bin' }
  for (const name of ['ENV', 'BASH_ENV', 'LD_PRELOAD', 'LD_LIBRARY_PATH', 'NODE_OPTIONS', 'NODE_PATH'] as const) delete env[name]
  return (version, ticket, mode) => spawn('/bin/sh', [path.join(bundle, 'install-host.sh'), '--managed-update'], {
    cwd: folder, detached: true, stdio: ['ignore', 'inherit', 'inherit'],
    env: { ...env, TOGLE_DATA: folder, TOGLE_INSTALL_PLATFORM: '', TOGLE_INSTALL_DRY_RUN: '0',
      TOGLE_INSTALL_RELEASES: `https://api.github.com/repos/togle-app/togle/releases/tags/v${version}`,
      TOGLE_HOST_UPDATE_TICKET: ticket, TOGLE_HOST_UPDATE_MODE: mode }
  })
}

/** The installer stages the signed archive while the host remains available. Only the running host can authorize the restart. */
export class HostUpdates {
  private readonly updates: Updates
  private job?: { process: ChildProcess; ticket: string; version: string; mode: HostUpdateMode; allowed: () => boolean; committed: boolean }
  private failed = false

  constructor(
    private readonly current: string,
    private readonly launch: Launch | undefined,
    private readonly idle: () => boolean,
    private readonly changed: () => void,
    options?: { key: string; fetch: typeof fetch }
  ) {
    const folder = '' // The host checks metadata here. The bundled installer owns the downloaded files.
    this.updates = new Updates({ current, folder, key: options?.key ?? RELEASE_KEY, fetch: options?.fetch ?? fetch, changed,
      platform: 'linux', target: 'host', channel: current.includes('-beta.') ? 'beta' : 'stable', downloadOnCheck: false })
  }

  status(): HostUpdateStatus {
    const check = this.updates.status()
    const available = this.job?.version ?? (check.phase === 'available' ? check.version : undefined)
    const phase = this.job ? this.job.mode === 'when-idle' && !this.job.committed ? 'queued' : 'installing'
      : this.failed || check.phase === 'failed' || check.phase === 'refused' ? 'failed'
      : check.phase === 'available' || check.phase === 'checking' ? check.phase : 'none'
    return { current: this.current, ...(available ? { available } : {}), phase, canUpdate: !!this.launch }
  }

  async check(): Promise<HostUpdateStatus> {
    if (!this.job && this.launch) {
      this.failed = false
      await this.updates.check()
    }
    return this.status()
  }

  request(version: string, mode: HostUpdateMode, allowed: () => boolean): void {
    if (this.job) throw new Error('An update is already scheduled on this host.')
    if (!this.launch || !allowed() || this.status().available !== version) throw new Error('That host update is unavailable. Check for updates again.')
    if (mode === 'now' && !this.idle()) throw new Error('The host is in use. Choose Update when idle to update after its sessions are finished.')
    const ticket = randomBytes(24).toString('base64url')
    const child = this.launch(version, ticket, mode)
    const job = this.job = { process: child, ticket, version, mode, allowed, committed: false }
    const ended = () => {
      if (this.job !== job) return
      this.job = undefined
      this.failed = true
      this.changed()
    }
    child.once('error', ended)
    child.once('exit', ended)
    child.unref()
    this.changed()
  }

  handoff(ticket: unknown, version: unknown): 'busy' | 'ready' {
    const job = this.job
    if (!job || job.ticket !== ticket || job.version !== version || job.committed || !job.allowed()) {
      throw new Error('The requested host update is no longer authorized.')
    }
    if (!this.idle()) return 'busy'
    job.committed = true
    this.changed()
    return 'ready'
  }

  close(): void {
    const job = this.job
    this.job = undefined
    if (job && !job.committed) job.process.kill()
  }
}
