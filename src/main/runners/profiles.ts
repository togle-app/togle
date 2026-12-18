import path from 'node:path'
import { homedir } from 'node:os'
import { randomBytes, createHash } from 'node:crypto'
import { promises as fs } from 'node:fs'
import { isProfile, profileAgent, validProfileName, type AgentProfile, type ProfileAgent } from '@shared/agent-account'
import { claudeHome } from './session-formats/claude'
import type { SessionAccounts } from './signins'

export interface ProfileData {
  profiles: AgentProfile[]
  origins: Record<string, string>
  projects: Record<string, string>
}

const keyOf = (value: string) => createHash('sha256').update(value).digest('hex')
const canonical = (directory: string) => process.platform === 'win32' ? path.resolve(directory).toLowerCase() : path.resolve(directory)
const normalize = async (directory: string) => canonical(await fs.realpath(directory).catch(() => directory))

function validProfiles(saved: ProfileData): boolean {
  const map = (data: Record<string, string>, valid: (value: string) => boolean) => data &&
    typeof data === 'object' && !Array.isArray(data) && Object.entries(data).every(([id, value]) =>
      /^[a-f0-9]{64}$/.test(id) && typeof value === 'string' && valid(value))
  const agents = saved.profiles
  return Array.isArray(agents) && agents.length <= 20 && agents.every(profile =>
    profile && typeof profile.id === 'string' && isProfile(profile.id) && profileAgent(profile.id) === profile.agent &&
    typeof profile.name === 'string' && !!profile.name.trim() && profile.name.length <= 50 &&
    !/[\x00-\x1f\x7f]/.test(profile.name) && typeof profile.directory === 'string' && path.isAbsolute(profile.directory) &&
    !profile.directory.includes('\0') && profile.directory !== path.parse(profile.directory).root) &&
    new Set(agents.map(p => p.id)).size === agents.length &&
    new Set(agents.map(p => canonical(p.directory))).size === agents.length &&
    map(saved.origins, tag => /^[a-f0-9]{32}$/.test(tag)) &&
    map(saved.projects, id => id === 'claude' || id === 'codex' || agents.some(p => p.id === id))
}

/** Owned by one installation. Configuration directories are only ever read
 * on this computer. Forgetting a profile leaves the original agent intact. */
export class RunnerProfiles implements SessionAccounts {
  private readonly data: ProfileData
  private pending = false
  private removable?: (id: string) => boolean
  private changed?: (profile: AgentProfile, add: boolean, allowed: () => boolean) => Promise<void>
  constructor(private readonly root: string, saved: ProfileData | null,
    private readonly write: (data: ProfileData) => void | Promise<void>, private readonly failed?: () => void) {
    if (saved !== null && !validProfiles(saved)) throw new Error('Could not open saved agent profiles.')
    this.data = saved ?? { profiles: [], origins: {}, projects: {} }
  }
  get list(): readonly AgentProfile[] { return this.data.profiles }
  register(changed: (profile: AgentProfile, add: boolean, allowed: () => boolean) => Promise<void>, removable?: (id: string) => boolean): void {
    this.changed = changed
    this.removable = removable
  }

  // These updates happen after a task has already started. Keep its
  // binding in memory and suspend Geni if its durable copy fails.
  private persistTask(): void {
    try { this.write(this.data)?.catch(() => this.failed?.()) }
    catch { this.failed?.() }
  }
  get(key: string): string | undefined { return this.data.origins[keyOf(key)] }
  remember(key: string, tag: string): void {
    const id = keyOf(key)
    if (this.data.origins[id]) return
    this.data.origins[id] = tag
    this.persistTask()
  }

  preferred(folder: string, agent: string): string | undefined {
    return this.data.projects[keyOf(JSON.stringify([canonical(folder), agent]))]
  }
  setDefault(folder: string, agent: string, runner: string): void {
    if (!folder || !path.isAbsolute(folder)) return
    this.data.projects[keyOf(JSON.stringify([canonical(folder), agent]))] = runner
    this.persistTask()
  }

  async add(agent: ProfileAgent, name: string, directory?: string, allowed = () => true): Promise<AgentProfile> {
    if (!this.changed || this.pending) throw new Error('Wait for the profile list to be ready.')
    if (agent !== 'codex' && agent !== 'claude' || !validProfileName(name)) throw new Error('Choose an agent and a short profile name.')
    if (this.list.length >= 20) throw new Error('Remove a profile before adding another.')
    if (this.list.some(p => p.agent === agent && p.name.toLowerCase() === name.trim().toLowerCase()))
      throw new Error('This profile name is taken. Choose another.')
    this.pending = true
    try {
      const id = agent + '-p-' + randomBytes(10).toString('hex')
      if (directory !== undefined && (typeof directory !== 'string' || !path.isAbsolute(directory)))
        throw new Error('Choose the configuration folder for this account.')
      const dir = directory ?? path.join(this.root, 'profiles', id, 'config')
      if (!directory) await fs.mkdir(dir, { recursive: true, mode: 0o700 })
      const resolved = await fs.realpath(dir).catch(() => undefined)
      if (!resolved || !(await fs.stat(resolved)).isDirectory() || resolved === path.parse(resolved).root)
        throw new Error('Choose an accessible configuration folder.')
      const defaults = agent === 'claude' ? claudeHome() : process.env.CODEX_HOME || path.join(homedir(), '.codex')
      const existing = await Promise.all([defaults, ...this.list.map(p => p.directory)].map(normalize))
      if (existing.includes(canonical(resolved))) throw new Error('This folder is already used by a profile.')
      const profile: AgentProfile = { id, agent, name: name.trim(), directory: resolved }
      const previous = this.data.profiles
      const profiles = [...previous, profile]
      if (!allowed()) throw new Error('Access changed.')
      await this.write({ ...this.data, profiles })
      this.data.profiles = profiles
      try {
        if (!allowed()) throw new Error('Access changed.')
        await this.changed(profile, true, allowed)
        return profile
      } catch (error) {
        // A failed sandbox or revoked grant must not leave a broken account
        // in the list that is loaded on every restart.
        this.data.profiles = previous
        await this.write(this.data)
        throw error
      }
    } finally { this.pending = false }
  }

  async rename(id: string, name: string, allowed = () => true): Promise<void> {
    const profile = this.list.find(p => p.id === id)
    if (!profile || this.pending || !allowed()) throw new Error('Select the profile again.')
    if (!validProfileName(name)) throw new Error('Enter a short account name.')
    const label = name.trim()
    if (this.list.some(p => p !== profile && p.agent === profile.agent && p.name.toLowerCase() === label.toLowerCase()))
      throw new Error('This profile name is taken. Choose another.')
    this.pending = true
    try {
      const profiles = this.list.map(p => p === profile ? { ...profile, name: label } : p)
      await this.write({ ...this.data, profiles })
      if (!allowed()) {
        await this.write(this.data)
        throw new Error('Access changed.')
      }
      // Keep the live backend, session bindings and directory untouched.
      profile.name = label
    } finally { this.pending = false }
  }

  async remove(id: string): Promise<void> {
    const profile = this.list.find(p => p.id === id)
    if (!profile || this.pending || !this.changed) throw new Error('Select the profile again.')
    if (this.removable && !this.removable(id)) throw new Error('Finish the active sessions before removing this profile.')
    this.pending = true
    try {
      const profiles = this.list.filter(p => p.id !== id)
      const projects = Object.fromEntries(Object.entries(this.data.projects).filter(([, runner]) => runner !== id))
      await this.write({ ...this.data, profiles, projects })
      this.data.profiles = profiles
      this.data.projects = projects
      await this.changed(profile, false, () => true)
    } finally { this.pending = false }
  }
}
