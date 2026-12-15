import path from 'node:path'
import { homedir } from 'node:os'
import { randomBytes, createHash } from 'node:crypto'
import { promises as fs } from 'node:fs'
import { isProfile, profileAgent, type AgentProfile, type ProfileAgent } from '@shared/agent-account'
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
  private changed?: (profile: AgentProfile, add: boolean) => Promise<void>
  constructor(private readonly root: string, saved: ProfileData | null,
    private readonly write: (data: ProfileData) => void, private readonly failed?: () => void) {
    if (saved !== null && !validProfiles(saved)) throw new Error('Could not open saved agent profiles.')
    this.data = saved ?? { profiles: [], origins: {}, projects: {} }
  }
  get list(): readonly AgentProfile[] { return this.data.profiles }
  register(changed: (profile: AgentProfile, add: boolean) => Promise<void>, removable?: (id: string) => boolean): void {
    this.changed = changed
    this.removable = removable
  }

  // These updates happen after a task has already started. Keep its
  // binding in memory and suspend Geni if its durable copy fails.
  private persistTask(): void {
    try { this.write(this.data) }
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

  async add(agent: ProfileAgent, name: string, directory?: string): Promise<AgentProfile> {
    if (!this.changed || this.pending) throw new Error('Wait for the profile list to be ready.')
    if (agent !== 'codex' && agent !== 'claude' || typeof name !== 'string' || !name.trim() ||
        name.length > 50 || /[\x00-\x1f\x7f]/.test(name)) throw new Error('Choose an agent and a short profile name.')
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
      const profiles = [...this.list, profile]
      this.write({ ...this.data, profiles })
      this.data.profiles = profiles
      await this.changed(profile, true)
      return profile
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
      this.write({ ...this.data, profiles, projects })
      this.data.profiles = profiles
      this.data.projects = projects
      await this.changed(profile, false)
    } finally { this.pending = false }
  }
}
