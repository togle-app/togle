import { SPACES, type SpaceChange, type SpaceMember, type SpaceSetup } from '@shared/geni-space'
import type { GeniBadge, GeniResponse, GeniResult, GeniSnapshot, GeniWorker } from '@shared/geni'
import type { AIProfile } from '@shared/types'
import type { GeniHost, GeniProvider } from './host'
import type { GeniWorkspace } from './workspace'
import { digest, newId } from './workspace'
import { checkQuery, requireThat } from './validation'

/** Saved in the OS-encrypted desktop registry. Source is the local
 * connection selector. Binding changes on a different subscription login.
 * No actual credentials, account IDs from providers, or prompts here. */
export type Space = {
  id: string
  name: string
  source: string
  binding: string
  members: SpaceMember[]
  archived?: boolean
}
export type Directory = {
  items: Space[]
  active?: string
  revision: string
  defaults: Record<string, string>
  /** Entries still to suspend after the switch from an unpartitioned desktop. */
  returning?: string[]
  /** Only routing hints. The grant is checked independently on each query. */
  selected?: Record<string, string>
}
const empty = (): Directory => ({ items: [], revision: newId(), defaults: {} })
const offline: GeniBadge = { status: 'offline', count: 0 }
const offlineMessage = 'Open this workspace with its original AI sign-in.'
const changed = 'This workspace changed. Check the selected agents again.'
const validId = (text: unknown) => typeof text === 'string' && /^[a-f0-9]{24,32}$/.test(text)
type Link = {
  /** Empty on the first unpartitioned desktop, for backward compatibility. */
  namespace?: string
  get(): Space | undefined
  focused(phone?: string): boolean
  ai(): GeniProvider
  owns(call: string): boolean
}
export type DirectoryOptions = {
  saved: Directory | null
  write(next: Directory): void
  provider(source?: string): GeniProvider
  sources(): SpaceSetup['sources']
  defaultSource(): string
  create(link: Link): { host: GeniHost; workspace: GeniWorkspace }
  currentCall(): string | undefined
  changed(): void
  background?: boolean
}
type Runtime = { host: GeniHost; workspace: GeniWorkspace; id: string; key: string; locked(): boolean }
const identity = (p: GeniProvider) => digest(p.account ?? p.identity)
const safeProvider = (provider: GeniProvider): GeniProvider => ({
  identity: digest('closed', provider.identity),
  connection: { name: offlineMessage, available: false, windows: [], tools: false }
})

/** A change of model under the same sign-in preserves memory. Moving
 * the same set of accounts between purposes must not transfer history
 * from, for example, a personal chat to a company chat. */
export function managerAccount(source: string, profile: AIProfile | undefined, account: (id: string) => string[]): string {
  const tasks = profile?.tasks
  if (!tasks || Object.values(tasks).every(task => task.sourceId === source)) return digest(account(source))
  return digest('routes', account(source), ...Object.keys(tasks).sort().map(lane =>
    [lane, account(tasks[lane as keyof typeof tasks].sourceId)]))
}

/** Each space owns its host, job scheduler, usage cache, calendar, and
 * encrypted store. A switch changes the selected client only. No workspace
 * setup, directory data, or other workspace summaries reach a provider. */
export class GeniSpaces {
  private directory: Directory
  private readonly hosts = new Map<string, Runtime>()
  private busy = false
  private stopped = false
  private failed = false
  private opened = false
  private updating?: Promise<void>

  /** The app can still open its manual controls if a system keychain is
   * locked. Never create an empty writable directory over unreadable data. */
  static async connect(options: Omit<DirectoryOptions, 'saved'> & { read(): Promise<Directory | null> }) {
    let manager: GeniSpaces | undefined
    try {
      manager = new GeniSpaces({ ...options, saved: await options.read() })
      await manager.start()
    } catch {
      manager ??= new GeniSpaces({ ...options, saved: null })
      await manager.storageFailed()
    }
    return manager
  }

  async storageFailed() {
    this.failed = true
    await this.dispose().catch(() => {})
    this.options.changed()
  }

  constructor(private readonly options: DirectoryOptions) {
    const saved = options.saved
    if (saved !== null) {
      requireThat(Array.isArray(saved.items) && validId(saved.revision) && saved.defaults &&
        typeof saved.defaults === 'object' && !Array.isArray(saved.defaults) &&
        Object.keys(saved.defaults).every(validId) &&
        new Set(saved.items.map(item => item.id)).size === saved.items.length &&
        saved.items.every(row => validId(row.id) && validId(row.binding) && typeof row.name === 'string' &&
          typeof row.source === 'string' && Array.isArray(row.members) && row.members.every(member =>
            typeof member.id === 'string' && !!member.id && (member.login === undefined || validId(member.login)) &&
            (member.existing === undefined || typeof member.existing === 'boolean'))) &&
        Object.values(saved.defaults).every(id => !id || validId(id)) &&
        (!saved.returning || Array.isArray(saved.returning) && saved.returning.every(validId)) &&
        (!saved.selected || Object.values(saved.selected).every(validId)) &&
        (!saved.active ? saved.items.every(row => row.archived) : saved.items.some(p => p.id === saved.active && !p.archived)),
      'Geni’s saved workspaces require a compatible version of Togle.')
    }
    this.directory = saved ?? empty()
  }
  private get current(): string { return this.directory.active ?? '' }
  private get items() { return this.directory.items.filter(s => !s.archived) }
  private get active() { return this.hosts.get(this.current) }
  get source(): string | undefined { return this.stopped ? undefined : this.items.find(s => s.id === this.current)?.source }
  get isolated(): boolean { return !!this.current }
  /** Never silently delete a connection needed to return to a workspace. */
  usesConnection(source: string, includeArchived = false): boolean {
    return this.failed || this.directory.items.some(s => s.source === source && (includeArchived || !s.archived))
  }

  private save(update: Partial<Directory>): void {
    const next = { ...this.directory, ...update, revision: newId() }
    this.options.write(next)
    this.directory = next
  }

  /** The original Togle setup continues to follow AI settings. Remember a
   * different default store for a different identity, including after restart. */
  private defaultKey(): string {
    const provider = this.options.provider()
    if (!provider.connection.available) return this.active?.key ?? Object.keys(this.directory.defaults)[0] ?? ''
    return identity(provider)
  }
  private async open(id: string) {
    const find = () => this.directory.items.find(s => s.id === id)
    const key = find()?.binding ?? this.defaultKey()
    if (!id && key && !Object.hasOwn(this.directory.defaults, key)) {
      this.save({ defaults: { ...this.directory.defaults, [key]: Object.keys(this.directory.defaults).length ? newId() : '' } })
    }
    const locked = () => {
      if (this.stopped || id && (!find() || find()?.archived) || !id && this.isolated) return true
      const p = this.options.provider(find()?.source)
      return id || key ? !p.connection.available || identity(p) !== key : p.connection.available
    }
    const ai = () => {
      const p = this.options.provider(find()?.source)
      return locked() ? safeProvider(p) : p
    }
    const focused = (phone?: string) => this.selected(phone)?.id === id
    const link: Link = {
      get: find, ai, focused, namespace: id || this.directory.defaults[key] || undefined,
      owns: call => this.hosts.get(id)?.host.ownsCall(call) === true
    }
    const { host, workspace } = this.options.create(link)
    if (id) workspace.restrict(find()!.members)
    const runtime: Runtime = { id, host, workspace, key, locked }
    this.hosts.set(id, runtime)
    const returning = this.directory.returning?.includes(id || key)
    await host.start(this.options.background ?? true, returning)
    if (returning && host.available && !this.stopped) {
      this.save({ returning: this.directory.returning!.filter(k => k !== (id || key)) })
    }
  }
  private async close(id: string) {
    const runtime = this.hosts.get(id)
    this.hosts.delete(id)
    await runtime?.host.dispose()
  }
  async start() {
    if (this.current) await Promise.all(this.items.map(s => this.open(s.id)))
    else await this.open('')
    this.opened = true
  }

  private followDefault(): Promise<void> | undefined {
    if (this.updating || this.isolated || this.busy || !this.opened || this.stopped || this.active?.key === this.defaultKey()) return this.updating
    this.updating = (async () => {
      await this.close('')
      if (!this.stopped) await this.open('')
    })().catch(() => {
      this.failed = true
      this.stopped = true
      throw new Error('Couldn’t open Geni’s encrypted storage. Check the system keychain and restart Togle.')
    }).finally(() => {
      this.updating = undefined
      this.options.changed()
    })
    return this.updating
  }
  notice(): void {
    if (this.stopped) return
    void this.followDefault()?.catch(() => {})
    for (const { host } of this.hosts.values()) host.notice()
  }
  manualStart(key: string, runner: string) {
    if (this.stopped || this.busy || this.updating) return
    const space = this.items.find(s => s.members.some(m => m.id === 'local/' + runner))
    const owner = this.hosts.get(space?.id ?? '')
    if (owner && !owner.locked()) void owner.host.manualStart(key).catch(() => {})
  }

  async tick(): Promise<void> {
    if (this.stopped) return
    await this.followDefault()
    await Promise.all([...this.hosts.values()].map(runtime => runtime.host.tick()))
  }
  private eligible(runtime: Runtime, phone?: string): boolean {
    return !phone || !runtime.locked() && runtime.host.canUse(phone)
  }
  private selected(phone?: string): Runtime | undefined {
    if (this.stopped) return undefined
    if (!phone) return this.active
    const preferred = this.hosts.get(this.directory.selected?.[digest(phone)] ?? this.current)
    if (preferred && this.eligible(preferred, phone)) return preferred
    return [...this.hosts.values()].find(item => this.eligible(item, phone))
  }
  private selectPhone(phone: string, id: string) {
    if (!id || this.directory.selected?.[digest(phone)] === id) return
    const selected = { ...this.directory.selected, [digest(phone)]: id }
    // Routing a phone does not invalidate an open membership editor.
    const next = { ...this.directory, selected: Object.fromEntries(Object.entries(selected).slice(-128)) }
    this.options.write(next)
    this.directory = next
  }
  canUse(phone: string) { return !!this.selected(phone) }
  badge(phone?: string): GeniBadge {
    const current = this.selected(phone)
    const badge = current?.host.badge() ?? offline
    if (!current || badge.status !== 'online') return badge
    if (this.options.currentCall()) return { ...badge, count: 0 }
    let count = badge.count
    for (const runtime of this.hosts.values())
      if (runtime !== current && !runtime.locked() && this.eligible(runtime, phone)) count += runtime.host.badge().count
    return { ...badge, count }
  }
  private desktop(): GeniHost {
    requireThat(this.active && !this.active.locked(), offlineMessage)
    return this.active.host
  }
  requireActive(epoch: string) {
    const host = this.desktop()
    host.requireActive(epoch)
    const call = this.options.currentCall()
    requireThat(!call || host.ownsCall(call), 'Open this meeting with its original Geni account.')
  }
  get meetingContext(): string | undefined {
    const runtime = this.active
    return runtime?.host.available && !runtime.locked() ? digest('meeting', runtime.id, runtime.key) : undefined
  }
  shareImage(...args: Parameters<GeniHost['shareImage']>) {
    this.requireActive(args[0])
    return this.desktop().shareImage(...args)
  }
  meetingIdentity(event?: string) { return this.active?.host.meetingIdentity(event) }
  async meetingStarted(event: string | undefined, call: string, owner = this.meetingContext, quickStart?: number) {
    if (owner && owner === this.meetingContext && !this.active?.locked()) return this.active?.host.meetingStarted(event, call, quickStart)
  }
  async meetingEnded(call: string) { await this.active?.host.meetingEnded(call) }
  async forgetCall(call: string) {
    await Promise.all([...this.hosts.values()].map(runtime => runtime.host.forgetCall(call)))
  }
  async dispose() {
    this.stopped = true
    await this.updating?.catch(() => {})
    await Promise.all([...this.hosts.keys()].map(id => this.close(id)))
  }

  private async inventory(runtime: Runtime, fresh = false): Promise<GeniWorker[]> {
    if (fresh) await runtime.workspace.refreshLogins()
    return runtime.workspace.workers([], [], true)
  }

  private async decorate(runtime: Runtime, snapshot: GeniSnapshot, phone?: string) {
    const current = this.items.find(s => s.id === runtime.id)
    snapshot.spaces = this.items.flatMap(item => {
      const host = this.hosts.get(item.id)
      if (!host || !this.eligible(host, phone)) return []
      return [{ id: item.id, name: item.name, current: item.id === runtime.id,
        ...(host.locked() ? offline : host.host.badge()) }]
    })
    if (phone) return
    const workers = await this.inventory(runtime)
    const choices: SpaceSetup['choices'] = workers.map(w => {
      const selected = current?.members.find(m => m.id === w.id)
      const other = this.items.find(s => s.id !== runtime.id && s.members.some(m => m.id === w.id))
      return { id: w.id, name: w.name, host: w.host, login: w.login?.tag, status: w.login?.state, selected: !!selected, assigned: other?.name,
        existing: selected?.existing, mismatch: !!selected && selected.login !== w.login?.tag }
    })
    for (const m of current?.members ?? []) if (!choices.some(w => w.id === m.id)) {
      choices.push({ ...m, selected: true, host: 'Offline', name: 'Unavailable agent' })
    }
    const archived = this.directory.items.filter(s => s.archived).map(s => ({
      id: s.id, name: s.name, reason: this.restoreIssue(s)
    }))
    snapshot.setup = { choices, archived, revision: this.directory.revision, source: current?.source ?? this.options.defaultSource(),
      locked: runtime.locked(), unreadable: !runtime.host.available, sources: this.options.sources(), separated: !!current }
  }

  async query(value: unknown, phone?: string): Promise<GeniResponse> {
    requireThat(!this.failed, 'Couldn’t open Geni’s encrypted storage. Check the system keychain and restart Togle.')
    checkQuery(value, !phone)
    await this.followDefault()
    const runtime = this.selected(phone)
    requireThat(runtime && !this.stopped && !this.busy, phone ? 'Check this phone’s Geni access.' : 'Wait for workspaces to finish opening.')
    if (phone && value.op === 'snapshot') this.selectPhone(phone, runtime.id)
    const command = value.op === 'change' ? value.request.change : undefined
    if (value.op === 'change' && command && (command.op === 'space-save' || command.op === 'space-switch' || command.op === 'space-archive' || command.op === 'space-restore')) {
      runtime.host.requireClient(value.request.epoch, phone, command.op === 'space-switch')
      if (command.op === 'space-switch') {
        const next = this.hosts.get(command.id)
        requireThat(next && this.eligible(next, phone), 'Choose an available workspace.')
        if (next !== runtime) {
          if (!phone) {
            requireThat(!this.options.currentCall(), 'Finish the meeting before switching workspaces on this computer.')
            this.save({ active: next.id })
          } else this.selectPhone(phone, next.id)
          runtime.host.leave(phone)
          this.options.changed()
        }
        return { op: 'change', data: { message: 'Workspace selected.' } }
      }
      requireThat(!phone, 'Manage workspaces on this desktop.')
      this.busy = true
      try {
        const data = await this.configure(runtime, command, () => runtime.host.requireClient(value.request.epoch))
        return { op: 'change', data }
      } finally { this.busy = false; this.options.changed() }
    }
    const call = value.op === 'ask' ? value.prompt.live ?? value.prompt.after : value.op === 'history' ? value.call :
      command?.op === 'meeting-setup' ? command.call : undefined
    requireThat(!call || runtime.host.ownsCall(call), 'Open this meeting with its original Geni account.')
    const locked = runtime.locked()
    if (locked || !runtime.host.available) {
      requireThat(!phone, offlineMessage)
      if (value.op === 'history') return { op: 'history', data: [] }
      requireThat(value.op === 'snapshot', offlineMessage)
    }
    if (!phone && value.op === 'snapshot' && value.refresh && this.isolated && runtime.host.available && !locked)
      await runtime.workspace.refreshLogins(runtime.host.badge().status === 'online')
    const result = await runtime.host.query(value, phone)
    if (result.op === 'snapshot') {
      const v = result.data
      if (runtime.locked() && runtime.host.available) {
        Object.assign(v, { enabled: true, paused: false, pausedAt: undefined, catchUp: undefined, reused: 0, historyVersion: undefined, activity: [], insights: [], workers: [], sessions: [], schedules: [],
          draftScope: undefined, work: undefined, calendars: [], todos: [], events: [], skills: [], runs: [], team: undefined, goal: undefined, checks: undefined, memory: undefined, phones: [], note: offlineMessage })
      }
      await this.decorate(runtime, v, phone)
    }
    requireThat(!this.busy && this.selected(phone) === runtime && runtime.locked() === locked && !this.stopped, changed)
    return result
  }

  private restoreIssue(saved: Space): string | undefined {
    if (this.items.length >= SPACES) return 'Archive a workspace to make room.'
    if (this.items.some(s => s.name.toLowerCase() === saved.name.toLowerCase())) return 'Another workspace uses this name. Rename it first.'
    const provider = this.options.provider(saved.source)
    if (!provider.connection.available || identity(provider) !== saved.binding) return offlineMessage
    const other = this.items.find(s => s.members.some(m => saved.members.some(w => w.id === m.id)))
    if (other) return 'Remove shared agent profiles from ' + other.name + ' first.'
  }

  private async activate(runtime: Runtime, space: Space, restore = false) {
    const returning = new Set(this.directory.returning)
    if (!runtime.id) for (const key of Object.keys(this.directory.defaults)) returning.add(key)
    if (restore) returning.add(space.id)
    this.save({ items: [...this.directory.items.filter(r => r.id !== space.id), space], active: space.id, returning: [...returning] })
    if (!runtime.id) await this.close('')
    else runtime.host.leave()
    await this.open(space.id)
  }

  private async configure(runtime: Runtime, command: SpaceChange, check: () => void): Promise<GeniResult> {
    const verify = () => {
      check()
      requireThat(!this.stopped && command.revision === this.directory.revision, changed)
      requireThat(!this.options.currentCall(), 'Finish the meeting before changing workspaces.')
    }
    verify()
    if (command.op === 'space-restore') {
      const archived = this.directory.items.find(s => s.id === command.id && s.archived)
      requireThat(archived, changed)
      const issue = this.restoreIssue(archived)
      requireThat(!issue, issue || changed)
      await this.activate(runtime, { ...archived, archived: false }, true)
      return { message: 'Restored ' + archived.name + '. Review schedules and phone access.', id: archived.id }
    }
    const before = this.items.find(s => s.id === command.id)
    requireThat(!command.id || before && before.id === runtime.id, changed)
    if (command.op === 'space-archive') {
      requireThat(before, changed)
      const next = this.items.find(s => s.id !== command.id)?.id
      this.save({ items: this.directory.items.map(s => s.id === command.id ? { ...s, archived: true } : s), active: next })
      await this.close(command.id)
      if (!next) await this.open('')
      return { message: next ? 'Workspace archived.' : 'Returned to the original Geni.' }
    }

    const name = command.name.trim()
    requireThat(before || this.items.length < SPACES, 'Archive a workspace before adding another.')
    requireThat(!this.items.some(s => s.id !== before?.id && s.name.toLowerCase() === name.toLowerCase()), 'Choose a different workspace name.')
    const workers = await this.inventory(runtime, true)
    verify()
    const source = this.options.provider(command.source)
    requireThat(source.connection.available && this.options.sources().some(s => s.id === command.source && s.available), 'Choose a connected AI account.')
    const binding = identity(source)
    requireThat(!before || before.source === command.source && before.binding === binding, offlineMessage)
    const members = command.members.map(m => {
      const worker = workers.find(w => w.id === m.id)
      const old = before?.members.find(saved => saved.id === m.id)
      requireThat(!this.items.some(s => s.id !== before?.id && s.members.some(other => other.id === m.id)),
        'Remove the agent from its current workspace first.')
      if (!worker && old && old.login === m.login && old.existing === m.existing) return old
      requireThat(worker && worker.login?.tag === m.login, 'An agent’s sign-in changed. Refresh the available agents.')
      requireThat(!old || old.login === m.login, 'Remove this agent first, then review its new sign-in.')
      return { id: m.id, login: m.login, existing: m.existing === true }
    })
    const space: Space = { id: before?.id ?? newId(), name, source: command.source, binding, members }
    if (before) {
      this.save({ items: this.directory.items.map(s => s.id === space.id ? space : s) })
      runtime.workspace.restrict(members)
      runtime.host.invalidate()
    } else await this.activate(runtime, space)
    return { message: before ? 'Workspace updated.' : 'Opened ' + name + '.', id: space.id }
  }
}
