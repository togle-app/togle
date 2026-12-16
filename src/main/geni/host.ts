import { forgetSkillPatterns, dismissedSuggestion, hasExpiredMemory, pruneMemory, preferredReads, memoryView, changeMemory, learnRequest, learnSetup, learnFocus } from './learning'
import { phoneReview } from './tools'
import { teamCall, teamWorker } from '@shared/geni-team'
import { removeRole, saveRole, type SetupConnector } from './team'
import { TeamChat } from './team-chat'
import { nextAccountName } from '@shared/agent-account'
import { chatModels, chatSelection } from './chat-model'
import { TodoChecks } from './todo-checks'
import { nextCheck } from '@shared/geni-todos'
import type { LLMProvider, Usage } from '../providers/types'
import type { TodoFile } from '../todo'
import {
  GENI_SKILL_LIMIT, geniWorkerId, GENI_CALL_KINDS, geniError, geniShort, type GeniBadge, type GeniConnection, type GeniDesktopCommand, type GeniInsight, type GeniMessage, type GeniPrompt,
  type GeniWork, type GeniPresence, type GeniQuery, type GeniResponse, type GeniResult, type GeniSession, type GeniSnapshot, type GeniTodo, type GeniWrite
} from '@shared/geni'
import { assistantAnswer, DEFAULT_ASSISTANT, onBehalf } from '@shared/geni-presence'
import { noticeCount } from '@shared/geni-client'
import { canDraftForGoal, eligibleForGoal } from '@shared/geni-goal'
import { isProgressRequest, localFields, questionKey, recommendations, relatedWork } from '@shared/geni-logic'
import { answer, canSuggest, expandSkill, liveScope, observation, readUpdates, suggest, type LiveContext } from './brain'
import { GeniJobs, skipDue } from './jobs'
import { Planner, type CalendarService } from './planner'
import { GeniStore, initialData, recordActivity, remember, type Persistence } from './store'
import { asData, digest, newId, type Check, type GeniWorkspace } from './workspace'
import { checkQuery, requireThat } from './validation'
import type { NativeReader } from './tools'

type Phone = { id: string; name: string; eligible: boolean; pairing?: string }
const phoneGrant = (p: Phone) => p.pairing ? p.id + '/' + p.pairing : p.id
export type GeniProvider = {
  identity: string
  /** A stable connection identity independent of display labels and model choice. */
  account?: string
  connection: Omit<GeniConnection, 'tokens'>
  provider?: LLMProvider
  /** The unwrapped provider for the current chat account, even with per-task routing. */
  chat?(): LLMProvider
}
export type GeniHostOptions = {
  connectTeamService?: SetupConnector
  focused?(phone?: string): boolean
  isolated?: boolean
  profiles?: import('../runners/profiles').RunnerProfiles
  signin?(profile: import('@shared/agent-account').AgentProfile): Promise<void>
  workspace: GeniWorkspace
  todo: Pick<TodoFile, 'setDone' | 'list' | 'remove' | 'edit' | 'add' | 'link'>
  ai(): GeniProvider
  phones(): Phone[]
  changed(): void
  badgeChanged?(): void
  reset?(): void
  stream?(id: string, text: string): void
  calendar: CalendarService
  currentCall(): string | undefined
  linkedSessions?(call: string): readonly string[]
  savedMeeting?(call: string): Promise<LiveContext>
  live(prompt: GeniPrompt, passive?: boolean): LiveContext | Promise<LiveContext>
  desktop?(command: GeniDesktopCommand): Promise<string>
  readNative?: NativeReader
  storage?: Persistence
  now?(): number
}
type Turn = { controller: AbortController; thread: string; phone?: string; work?: GeniWork; private?: boolean }
type Completion = NonNullable<GeniPresence['latest']>
const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone
const emptyTokens = () => ({ input: 0, cached: 0, output: 0, requests: 0 })
const threadOf = (event?: string, mode?: string) => event || (mode === 'meeting' ? 'meeting' : 'agents')
const todoKey = (item: { line: number; text: string }) => digest(item.line, item.text)
const MAX_HISTORY = 60
const stale = 'Geni’s connection or permissions changed. Review your request again.'
const goalChanged = 'The goal changed. Open it again to review the latest sessions.'
const membership = (session: GeniSession, workers: GeniSnapshot['workers']) => {
  const worker = workers.find(w => w.device === session.device && w.runner === session.runner)
  return digest(session.device, session.runner, session.key, session.origin, worker?.login?.tag)
}
const minutes = (n: number) => n * 60_000
const withoutCall = ({ call: _call, endedAt: _ended, ...event }: GeniSnapshot['events'][number]) => event

/** One owner for the desktop and all connected phones. Only the owner stores
 * credentials, runs timers, watches sessions, and dispatches approved changes. */
export class GeniHost {
  readonly store: GeniStore
  private readonly now: () => number
  private readonly workspace: GeniWorkspace
  private readonly jobs: GeniJobs
  private readonly checks: TodoChecks
  private readonly planner: Planner
  private epoch = newId()
  private readonly teamChat = new TeamChat()
  private context = newId()
  private revision = 0
  private count = 0
  private lastCountRevision = -1
  private timer?: NodeJS.Timeout
  private notifyTimer?: NodeJS.Timeout
  private ready = false
  private stopped = false
  private note?: string
  private identity?: string
  private account = ''
  private turns = new Map<string, Turn>()
  private inFlight = new Map<string, { hash: string; promise: Promise<GeniResult> }>()
  private refresh?: Promise<void>
  private observation?: { key: string; insight?: GeniInsight; at: number }
  private briefing?: AbortController
  private checking?: GeniWork
  private latest?: Completion
  private privateLatest?: Completion
  private nextSuggestion = 0
  private nextUsage = 0
  private catalog?: { epoch: string; at: number; rows: Awaited<ReturnType<typeof chatModels>> }
  private nextPrune = 0
  private nextCalendar = 0
  private seenTurns = new Set<string>()

  constructor(private readonly options: GeniHostOptions) {
    this.now = options.now ?? Date.now
    this.workspace = options.workspace
    this.store = new GeniStore(() => this.changed(), options.storage)
    this.planner = new Planner(this.store, options.calendar, this.now)
    this.jobs = new GeniJobs({ store: this.store, workspace: options.workspace, view: () => this.snapshot(),
      now: this.now, account: () => this.account, check: phone => this.guard(this.epoch, phone, true, true), reason: () => this.reason() })
    this.checks = new TodoChecks({ store: this.store, jobs: this.jobs, link: (ref, task) => options.todo.link(ref, task, true),
      check: phone => this.guard(this.epoch, phone, true, true), meeting: () => !!options.currentCall() })
  }

  async start(background = true, returning = false): Promise<void> {
    try {
      await this.store.load()
      await this.prune()
      // An archived host has no current authorizations. Only restore the
      // content. This runs before timers, recovery or phone discovery.
      if (returning) await this.store.update(data => {
        delete data.checks
        data.phones = []
        data.proactive = false
        delete data.observation
        for (const job of data.jobs) if (!job.finished && !job.paused) { job.paused = true; ++job.version }
        recordActivity(data, this.now(), 'Workspace restored', 'Review paused schedules, AI suggestions and phone access.')
      })
      await this.options.calendar.load()
      const source = this.options.ai()
      this.identity = source.identity
      this.account = digest(source.account ?? source.identity)
      // A crash can leave a future, prepared event marked as in progress.
      // Close its call before looking for any due pre-meeting checks.
      const live = this.options.currentCall()
      if (this.store.data.events.some(e => e.call && e.call !== live && !e.endedAt)) {
        await this.store.update(data => {
          for (const event of data.events) if (event.call && event.call !== live && !event.endedAt) {
            event.endedAt = this.now()
            ++event.version
          }
        })
      }
      const last = this.store.data.observation
      if (this.store.data.proactive && last && last.at <= this.now() && last.connection === digest(this.identity)) {
        this.observation = last
        this.nextSuggestion = last.at + minutes(10)
      }
      this.ready = true
      await this.jobs.recover()
    } catch {
      this.ready = false
      this.note = 'Couldn’t open Geni’s encrypted storage. Your saved data has been left in place. Check the system keychain and restart Togle.'
    }
    if (this.stopped) return
    this.changed()
    if (background && this.ready) {
      this.timer = setInterval(() => void this.tick().catch(() => {}), 15_000)
      this.timer.unref()
      void this.tick().catch(() => {})
    }
  }

  get available(): boolean { return this.ready && !this.stopped }

  private reason(): string | undefined {
    if (!this.ready || this.stopped) return this.note || 'Geni is offline.'
    const data = this.store.data
    if (!data.enabled) return 'Geni is off.'
    if (data.pausedAt) return 'Geni is paused.'
    if (!this.options.ai().connection.available) return 'The selected AI connection is offline.'
  }

  private changed(): void {
    if (this.stopped) return
    ++this.revision
    if (this.notifyTimer) return
    this.notifyTimer = setTimeout(() => {
      this.notifyTimer = undefined
      if (!this.stopped) this.options.changed()
    }, 140)
    this.notifyTimer.unref()
  }

  /** Event-driven invalidation is token-free. The periodic tick handles
   * allowances, deadlines and completion reports independent of panel visibility. */
  notice(): void {
    if (!this.ready || this.stopped) return
    this.checkIdentity()
    this.workspace.releaseExpired()
    if (!this.reason()) this.changed()
  }

  private checkIdentity(): void {
    const source = this.options.ai()
    const account = digest(source.account ?? source.identity)
    if (source.identity === this.identity && account === this.account) return
    if (account !== this.account) {
      this.context = newId()
      this.checks.reset()
    }
    this.account = account
    this.identity = source.identity
    this.nextSuggestion = 0
    this.invalidate()
  }

  invalidate(): void {
    this.teamChat.clear()
    this.epoch = newId()
    this.nextUsage = 0
    this.observation = undefined
    this.checking = this.latest = this.privateLatest = undefined
    this.count = 0
    this.seenTurns.clear()
    for (const t of this.turns.values()) t.controller.abort()
    this.briefing?.abort()
    this.options.reset?.()
    this.workspace.reset()
    this.changed()
  }

  badge(): GeniBadge {
    const status = this.store.data.pausedAt ? 'paused' : this.reason() ? 'offline' : 'online'
    return { status, count: status === 'online' && !this.options.currentCall() ? this.count : 0 }
  }

  canUse(phone: string): boolean {
    return this.ready && !this.stopped && this.store.data.enabled &&
      this.options.phones().some(p => p.id === phone && p.eligible && this.store.data.phones.includes(phoneGrant(p)))
  }

  private chat() {
    return chatSelection(this.options.ai(), this.store.data.chatModels?.[this.account])
  }

  private async models(epoch: string, phone?: string) {
    const check = this.guard(epoch, phone)
    check()
    if (this.catalog?.epoch === epoch && this.now() - this.catalog.at < minutes(5)) return this.catalog.rows
    const rows = await chatModels(this.options.ai())
    check()
    this.catalog = { epoch, rows, at: this.now() }
    return rows
  }

  private guard(epoch: string, phone?: string, active = true, tools = false): Check {
    return () => {
      this.checkIdentity()
      requireThat(this.ready && !this.stopped && this.epoch === epoch, stale)
      if (phone) requireThat(this.canUse(phone), 'Ask Geni access to this desktop ended.')
      const reason = active && this.reason()
      requireThat(!reason, reason || undefined)
      if (tools) requireThat(this.chat().connection.tools, 'Choose an AI connection that supports actions.')
    }
  }

  private async snapshot(phone?: string, skill?: string, includeMeeting = false): Promise<GeniSnapshot> {
    this.checkIdentity()
    const epoch = this.epoch
    const revision = this.revision
    const data = this.ready ? this.store.data : initialData()
    const now = this.now()
    const source = this.ready ? this.chat() : this.options.ai()
    const enabled = data.enabled && this.ready
    const canRead = enabled && !data.pausedAt
    const shared = canRead ? await this.workspace.sessions(data.policies) : []
    // The inbox worker keeps its full chat. Geni and paired phones receive a
    // bounded summary, including when the worker ignored the requested format.
    const inboxes = new Map(data.runs.filter(r => r.kind === 'inbox' && r.session).map(r => [r.session!, r]))
    const archived = new Set(data.inboxSessions)
    const pending = new Set(data.runs.filter(r => r.kind === 'inbox' && !r.session && (r.status === 'sending' ||
      r.status === 'unknown' && !r.seen)).map(r => r.worker))
    const sessions = shared.map(s => {
      const run = inboxes.get(s.id)
      if (!run && !pending.has(geniWorkerId(s.device, s.runner)) && (!archived.size || !archived.has(digest(s.id)))) return s
      const summary = run?.status === 'done' && !run.stale && (!run.teamId || run.account === this.account) ? run.result : undefined
      return { ...s, title: run?.title ?? GENI_CALL_KINDS.inbox, inbox: true as const, line: summary || s.status,
        requests: s.requests.map(q => ({ id: q.id, kind: q.kind, text: 'Review this request in the work agent’s session.' })) }
    })
    const policies = data.policies.map(w => w.pool === 'geni' && w.manager !== this.account ?
      { ...w, pool: undefined, auto: false, mailbox: false, login: undefined } : w)
    const workers = canRead ? await this.workspace.workers(sessions, policies) : []
    const allTodos = canRead ? await this.options.todo.list().catch(() => []) : []
    const todos = this.options.isolated ? allTodos.filter(item =>
      item.task ? sessions.some(s => s.id === item.task) : data.todoKeys?.includes(todoKey(item))) : allTodos
    requireThat(this.epoch === epoch && (!phone || this.canUse(phone)), stale)
    const localZone = zone()
    const usage = data.usageByAccount?.[this.account]
    const tokens = usage?.day === localFields(now, localZone).day ? usage : emptyTokens()
    const connection = { ...source.connection, tokens }
    const events = data.events.map(e => ({ ...(phone ? withoutCall(e) : e),
      hasChat: !!data.chats[this.account + '/' + e.id]?.length,
      past: !!e.endedAt || !!e.start && e.start + e.minutes * 60_000 <= now }))
      .sort((a, b) => Number(a.past) - Number(b.past) || (a.start ?? Infinity) - (b.start ?? Infinity))
    const goal = enabled && data.goals?.[this.account]
    const sources = goal ? goal.members.filter(member => sessions.some(s => s.id === member.id && eligibleForGoal(s) &&
      membership(s, workers) === member.identity)).map(member => member.id) : []
    const view: GeniSnapshot = {
      team: canRead ? data.teams?.[this.account] ?? [] : undefined,
      goal: goal ? { id: goal.id, title: goal.title, sources, missing: goal.members.length - sources.length } : null,
      historyVersion: digest(this.account, Object.entries(data.chats).filter(([key]) => key.startsWith(this.account + '/')).map(([key, chat]) => [key, chat.at(-1)?.id])),
      context: this.context, revision: this.revision, now, zone: localZone, epoch, enabled, paused: !!data.pausedAt,
      pausedAt: data.pausedAt, catchUp: data.catchUp, host: this.workspace.host(), proactive: data.proactive && data.proactiveAccount === this.account, reserve: data.reserve,
      assistant: data.assistantNames?.[this.account] || DEFAULT_ASSISTANT,
      connection, sessions, workers, events, calendars: this.planner.info(), todos, skills: data.skills,
      checks: canRead ? this.checks.present(this.account, todos) : undefined,
      activity: data.activity, insights: [], reused: data.reused,
      schedules: data.jobs.filter(j => !j.call.team || data.teams?.[this.account]?.some(m => m.id === j.call.team?.id))
        .map(({ owner, ...job }) => phone && phone !== owner ? { ...job, editable: false } : job),
      runs: data.runs.filter(r => !r.teamId || r.account === this.account)
        .map(({ completeTitle: _completeTitle, account: _account, scope: _scope, input: _input, key: _key, owner: _owner, workerVersion: _version, hasReply: _reply, ended: _ended, ...run }) =>
        run.kind !== 'inbox' || !run.findings ? run : { ...run,
          findings: run.findings.map(item => ({ ...item, related: relatedWork(item, sessions) })) }),
      ...(!phone ? { profiles: this.options.profiles?.list, phones: this.options.phones().map(p => ({ id: p.id, name: p.name, eligible: p.eligible, allowed: data.phones.includes(phoneGrant(p)) })) } : {}),
      note: this.note
    }
    view.memory = memoryView(data, this.account, view, !!phone, skill)
    if (canRead) {
      const insights = recommendations(view, data.dismissed)
      const insight = this.observation?.insight
      if (insight && view.proactive && !data.dismissed.includes(insight.id) && observation(view).key === this.observation?.key) {
        insights.push(insight)
        insights.sort((a, b) => a.priority - b.priority)
      }
      const priorities = new Set(view.memory.priorities)
      if (priorities.size) {
        const focus = new Set(sessions.filter(s => s.projectId && priorities.has(s.projectId)).map(s => s.id))
        const rank = (i: GeniInsight) => Number(i.sources.some(id => focus.has(id)))
        insights.sort((a, b) => a.priority - b.priority || rank(b) - rank(a))
      }
      view.insights = insights
    }
    // Ordinary questions are saved into shared history. Only the desktop UI
    // and the private meeting itself can see private activity, even indirectly.
    const privateView = includeMeeting && !phone
    const active = [...this.turns.values()].flatMap(t => !t.controller.signal.aborted && t.work && (!t.private || privateView) ? [t.work] : [])
    if (this.checking && this.briefing && !this.briefing.signal.aborted) active.push(this.checking)
    const latest = privateView && this.privateLatest && (!this.latest || this.latest.ended <= this.privateLatest.ended) ? this.privateLatest : this.latest
    view.presence = {
      active: canRead ? active : [], latest: canRead ? latest : undefined,
      suggestions: !view.proactive ? 'off' : !canRead || this.options.currentCall() ? 'quiet' :
        !connection.available || connection.routes?.background?.available === false ? 'unavailable' :
          !canSuggest(view) ? 'limited' : 'ready',
      lastCheck: view.proactive && canRead ? this.observation?.at : undefined
    }
    const count = noticeCount(view)
    if (data === this.store.data && revision === this.revision) this.lastCountRevision = revision
    if (count !== this.count && data === this.store.data && revision === this.revision) {
      this.count = count
      this.options.badgeChanged?.()
    }
    return view
  }

  private async prune() {
    const now = this.now()
    if (now < this.nextPrune) return
    this.nextPrune = now + minutes(60)
    if (hasExpiredMemory(this.store.data, now)) await this.store.update(data => pruneMemory(data, now))
  }

  /** A task started manually in Togle is a signal about project focus.
   * Don't retain its title, prompt, activity or files. Discard it if the
   * window is no longer bound to the same host when the lookup finishes. */
  async manualStart(key: string): Promise<void> {
    if (this.reason() || this.store.data.learning?.[this.account]?.enabled === false) return
    const account = this.account, epoch = this.epoch, now = this.now()
    const policies = this.store.data.policies
    const sessions = await this.workspace.sessions(policies)
    const session = sessions.find(s => s.key === key && s.device === 'local' && !s.terminal && !s.accountChanged)
    const project = session?.projectId
    if (!session || !project || !session.read) return
    const id = geniWorkerId(session.device, session.runner)
    const worker = (await this.workspace.workers(sessions, policies)).find(w => w.id === id && w.projectId === project &&
      w.auto && w.confirmed && !w.mailbox && !w.accountChanged && w.login?.tag === session.origin)
    await this.store.update(data => {
      if (this.epoch === epoch && this.account === account && !this.reason())
        learnFocus(data, account, project, session.id, now, worker)
    })
  }

  async tick(): Promise<void> {
    if (this.stopped || !this.ready) return
    this.checkIdentity()
    this.workspace.releaseExpired()
    if (this.now() >= this.nextPrune) await this.prune()
    const now = this.now()
    if (this.store.data.jobs.some(j => !j.paused && !j.finished && j.due <= now)) {
      // A slow host must not delay another worker's scheduled start.
      void this.jobs.due().catch(() => {})
    }
    if (this.refresh || this.reason()) return
    const work = async () => {
      const check = this.guard(this.epoch)
      if (now >= this.nextUsage) {
        this.nextUsage = now + minutes(1)
        await this.workspace.refreshUsage()
        check()
        this.changed()
      }
      const data = this.store.data
      const inactiveChanges = this.options.focused?.() === false && this.revision !== this.lastCountRevision
      const checkTodos = !this.options.currentCall() && this.checks.due(this.account, now)
      if (checkTodos || inactiveChanges || data.runs.some(r => r.status === 'working' || r.status === 'waiting' || !r.seen && !r.stale) || data.proactive) {
        const view = await this.snapshot()
        check()
        await this.jobs.reconcile(view)
        check()
        if (checkTodos) await this.checks.run(this.account, view, check)
        check()
        if (view.proactive && !this.options.currentCall() && !this.turns.size)
          void this.background(view, check).catch(() => {})
      }
      if (now >= this.nextCalendar) {
        this.nextCalendar = now + minutes(10)
        for (const account of this.planner.info().filter(c => c.connected)) {
          check()
          await this.planner.change({ op: 'sync', calendar: account.id }, check, newId()).catch(() => undefined)
        }
      }
    }
    this.refresh = work().finally(() => { this.refresh = undefined })
    return this.refresh
  }

  private async background(view: GeniSnapshot, check: Check): Promise<void> {
    if (this.briefing || view.now < this.nextSuggestion || !canSuggest(view)) return
    if (view.memory?.quietSuggestions && this.observation && view.now - this.observation.at < minutes(60)) return
    const { key, sessions } = observation(view)
    if (!sessions.length || key === this.observation?.key) return
    this.nextSuggestion = view.now + minutes(10)
    const controller = this.briefing = new AbortController()
    const route = view.connection.routes?.background || view.connection
    this.checking = { kind: 'suggestion', at: view.now, model: route.model, connection: route.name, scope: liveScope(sessions) }
    this.changed()
    let completed = false
    const timeout = setTimeout(() => controller.abort(), minutes(1))
    try {
      const account = this.account
      const insight = await suggest(view, { check, signal: controller.signal,
        onModel: model => {
          if (this.checking && !controller.signal.aborted && model !== this.checking.model) {
            this.checking = { ...this.checking, model }
            this.changed()
          }
        },
        provider: this.options.ai().provider, usage: u => this.usage(u, account) })
      check()
      if (!controller.signal.aborted) {
        const next = { key, insight, at: view.now, connection: digest(this.identity) }
        await this.store.update(data => {
          check()
          requireThat(data.proactive && !controller.signal.aborted)
          data.observation = next
        })
        if (!controller.signal.aborted) { this.observation = next; completed = true }
      }
    } finally {
      clearTimeout(timeout)
      if (this.checking && !controller.signal.aborted)
        this.latest = { ...this.checking, ended: this.now(), outcome: completed ? 'completed' : 'failed' }
      this.checking = undefined
      this.briefing = undefined
      this.changed()
    }
  }

  private usage(usage: Usage, account: string): void {
    if (this.stopped) return
    void this.store.update(data => {
      const day = localFields(this.now(), zone()).day
      const counts = data.usageByAccount ??= {}
      for (const id of Object.keys(counts)) if (counts[id].day !== day) delete counts[id]
      const tokens = counts[account] ??= { day, ...emptyTokens() }
      tokens.requests++
      for (const name of ['input', 'cached', 'output'] as const)
        if (Number.isFinite(usage[name])) tokens[name] += Math.max(0, usage[name])
    }).catch(() => {})
  }

  meetingIdentity(id?: string) {
    if (!id || !this.ready || this.stopped) return
    const event = this.store.data.events.find(e => e.id === id)
    if (!event) return
    const start = event.start ?? this.now()
    return { id: event.id, title: event.title, start, end: start + event.minutes * 60_000 }
  }

  requireClient(epoch: string, phone?: string, switching = false): void {
    if (!phone && switching && !this.ready && !this.stopped && epoch === this.epoch) return
    this.guard(epoch, phone, false)()
  }
  leave(phone?: string): void {
    for (const turn of this.turns.values()) if (turn.phone === phone) turn.controller.abort()
    if (!phone) this.options.reset?.()
  }

  ownsCall(id: string) {
    return !!this.store.data.callAccounts?.[digest(id)] && this.store.data.callAccounts[digest(id)] === this.account
  }

  requireActive(epoch: string): void { this.guard(epoch)() }

  async shareImage(epoch: string, call: string, target: import('@shared/geni').GeniTarget, bytes: Uint8Array, words: string) {
    const active = this.guard(epoch, undefined, true, true)
    const check = () => {
      active()
      requireThat((!this.options.isolated || this.ownsCall(call)) && call === this.options.currentCall(), 'This meeting ended.')
    }
    check()
    const assistant = this.store.data.assistantNames?.[this.account]
    const delivery = await this.workspace.sendPicture(target, this.store.data.policies, bytes, words, check, assistant)
    const message = delivery === 'queued' ? 'Screenshot queued' : 'Screenshot sent'
    await this.store.update(data => recordActivity(data, this.now(), message, onBehalf(assistant), { session: target.id }))
    return message
  }

  async query(value: unknown, phone?: string): Promise<GeniResponse> {
    checkQuery(value, !phone)
    const query: GeniQuery = value
    requireThat(!phone || this.canUse(phone), 'Ask Geni access to this desktop ended.')
    this.checkIdentity()
    if (query.op === 'history' || query.op === 'updates') requireThat(!query.context || query.context === this.context, stale)
    switch (query.op) {
      case 'models': return { op: 'models', data: await this.models(query.epoch, phone) }
      case 'snapshot':
        if (query.refresh && !this.reason()) await this.workspace.refreshUsage(true)
        return { op: query.op, data: await this.snapshot(phone, undefined, !phone) }
      case 'history': {
        if (query.event) requireThat(this.store.data.events.some(e => e.id === query.event), 'Select a meeting first.')
        return { op: query.op, data: this.history(threadOf(query.event, query.mode), phone) }
      }
      case 'updates': {
        const check = this.guard(this.epoch, phone)
        check()
        const view = await this.snapshot(phone)
        const sessions = view.sessions.filter(s => !query.ids || query.ids.includes(s.id)).slice(0, 40)
        return { op: query.op, data: await readUpdates(this.workspace, sessions, check) }
      }
      case 'ask': return { op: query.op, data: await this.ask(query.prompt, query.epoch, phone) }
      case 'change': return { op: query.op, data: await this.write(query.request, phone) }
    }
  }

  private history(key: string, phone?: string): GeniMessage[] {
    // A desktop can switch sign-ins while a phone is connected. Only a
    // transcript created under this connection can go to its model.
    const messages = this.store.data.chats[this.account + '/' + key] ?? []
    return messages.slice(-MAX_HISTORY).map(message =>
      this.store.data.pausedAt || message.epoch && message.epoch !== this.epoch ||
        message.goalId && message.goalId !== this.store.data.goals?.[this.account]?.id ? { ...message, proposals: undefined } :
        phone ? { ...message, proposals: message.proposals?.filter(p =>
          p.kind !== 'native' || phoneReview(p.operation)) } : message)
  }

  /** Bind preparation to the real capture session, even when the panel is
   * closed or an unrelated renderer request is awaiting confirmation. */
  async meetingStarted(id: string | undefined, call: string): Promise<void> {
    this.briefing?.abort()
    if (!this.ready || this.stopped) return
    this.checkIdentity()
    const owner = this.account
    await this.store.update(data => {
      if (this.options.currentCall() !== call) return
      const calls = data.callAccounts ??= {}
      calls[digest(call)] ??= owner
      if (!id || calls[digest(call)] !== owner) return
      const event = data.events.find(e => e.id === id)
      if (!event || this.options.currentCall() !== call || event.call === call) return
      event.call = call
      event.endedAt = undefined
      ++event.version
    })
  }

  async meetingEnded(call: string): Promise<void> {
    for (const turn of this.turns.values()) if (turn.thread === 'live/' + call) turn.controller.abort()
    this.seenTurns.clear()
    if (!this.ready || this.stopped || !this.store.data.events.some(e => e.call === call)) return
    await this.store.update(data => {
      const event = data.events.find(e => e.call === call)
      if (event && !event.endedAt) { event.endedAt = this.now(); ++event.version }
    })
  }

  async forgetCall(id: string): Promise<void> {
    for (const turn of this.turns.values()) if (turn.thread === 'after/' + id || turn.thread === 'live/' + id) turn.controller.abort()
    if (!this.ready || !this.store.data.callAccounts?.[digest(id)] && !this.store.data.events.some(e => e.call === id)) return
    await this.store.update(data => {
      if (data.callAccounts) delete data.callAccounts[digest(id)]
      for (const event of data.events) if (event.call === id) {
        delete event.call
        ++event.version
      }
    })
  }

  private async ask(prompt: GeniPrompt, epoch: string, phone?: string): Promise<GeniMessage> {
    const access = this.guard(epoch, phone)
    const guard = () => {
      access()
      requireThat(this.options.focused?.(phone) !== false, stale)
    }
    guard()
    const account = this.account
    const thread = prompt.live ? 'live/' + prompt.live : prompt.after ? 'after/' + prompt.after : threadOf(prompt.event, prompt.mode)
    const history = prompt.live || prompt.after ? [] : this.history(thread, phone)
    const repeated = history.findIndex(m => m.id === prompt.id && m.role === 'user')
    if (repeated >= 0 && history[repeated + 1]?.role === 'assistant') {
      requireThat(history[repeated].text === prompt.text, 'That request changed.')
      return history[repeated + 1]
    }
    requireThat(this.turns.size < 5 && !this.turns.has(prompt.id), 'Geni is still answering. Try again in a moment.')
    const controller = new AbortController()
    const turn: Turn = { controller, thread, phone, private: !!(prompt.live || prompt.after) }
    let completed = false
    const call = prompt.live ?? prompt.after
    const owner = call && this.store.data.callAccounts?.[digest(call)]
    requireThat(call && this.options.isolated ? owner === account : !owner || owner === account, 'Open this meeting with its original Geni account.')
    let version: number | undefined
    let linked: string | undefined
    const checkScope = () => {
      requireThat(!controller.signal.aborted && this.turns.get(prompt.id) === turn, 'Geni stopped this request.')
      if (prompt.intent === 'goal') requireThat(this.store.data.goals?.[account]?.id === prompt.goalId, goalChanged)
      if (prompt.live) requireThat(this.options.currentCall() === prompt.live, 'That meeting is no longer live.')
      if (version !== undefined) requireThat(this.store.data.events.find(e => e.id === prompt.event)?.version === version,
        'The meeting changed. Ask again with the current sources.')
      if (linked && call) requireThat(digest(this.options.linkedSessions?.(call)) === linked,
        'Linked sessions changed. Ask again with the current sources.')
    }
    const check = () => { guard(); checkScope() }
    const timeout = setTimeout(() => controller.abort(), prompt.turn ? 30_000 : minutes(3))
    this.turns.set(prompt.id, turn)
    this.briefing?.abort()
    try {
      check()
      const view = await this.snapshot(phone, prompt.skill, turn.private)
      const event = view.events.find(e => e.id === prompt.event)
      version = event?.version
      requireThat(!prompt.event || event, 'Select the meeting again.')
      if (call && this.options.linkedSessions) linked = digest(this.options.linkedSessions(call))
      check()
      const words = expandSkill(prompt, view)
      const passive = !!prompt.live && !prompt.image && (prompt.intent === 'updates' ||
        !prompt.intent && (isProgressRequest(words) || !!assistantAnswer(view, words)))
      const live = prompt.live ? await this.options.live(prompt, passive) : prompt.after ? await this.options.savedMeeting?.(prompt.after) : undefined
      if (prompt.after) requireThat(live && live.call === prompt.after && !live.image && this.options.currentCall() !== prompt.after,
        'Open a saved meeting that has ended.')
      if (live) {
        if (prompt.additional?.length) {
          requireThat(prompt.additional.every(id => view.sessions.some(s => s.id === id)), 'Choose the sessions for this meeting again.')
          live.sources = [...new Set([...live.sources, ...prompt.additional])]
        }
        if (prompt.turn) {
          const id = digest(prompt.live, prompt.turn)
          requireThat(!this.seenTurns.has(id), 'This question was already considered.')
          if (this.seenTurns.size > 200) this.seenTurns.clear()
          this.seenTurns.add(id)
        }
        if (event) {
          requireThat(event.call === (prompt.live ?? prompt.after), 'Choose the preparation linked to this meeting.')
          live.title = event.title
          live.brief = this.history(event.id).findLast(m => m.role === 'assistant' && (!m.work || m.work.kind === 'prep'))?.text
          live.sources = [...new Set([...event.sources, ...live.sources])]
        }
      }
      check()
      const skillReads = prompt.skill ? new Set<string>() : undefined
      const skillVersion = view.skills.find(s => s.id === prompt.skill)?.version
      const local = prompt.mode === 'agents' && !prompt.intent && !prompt.skill && !prompt.session &&
        await this.teamChat.reply(prompt.text, history.at(-1)?.id, view, phone, {
          check,
          snapshot: async () => {
            check()
            await this.workspace.refreshUsage(true)
            check()
            return this.snapshot(phone)
          },
          save: (change, current) => {
            requireThat(!phone)
            return saveRole(change, current, account, this.store, this.workspace, this.options.connectTeamService, check, true)
          },
          run: id => this.change({ op: 'team-run', id }, prompt.id, phone, check),
          schedule: (id, when, edit) => {
            requireThat(!phone)
            return this.change({ op: 'team-schedule', id, when, edit }, prompt.id, phone, check)
          },
          remove: id => {
            requireThat(!phone)
            return removeRole(this.store, account, id, view.now, check)
          },
          connect: async agent => {
            const { profiles, signin } = this.options
            requireThat(!phone && profiles && signin, 'Connect the profile in Settings → Agents on this desktop.')
            check()
            const profile = await profiles.add(agent, nextAccountName(profiles.list, agent))
            check()
            await signin(profile)
            return geniWorkerId('local', profile.id)
          }
        })
      const result = local || await answer({
        onWork: work => { check(); turn.work = work; this.changed() },
        skillReads, preferredReads: preferredReads(this.store.data, account, prompt, view.now),
        check, view, phone: !!phone, prompt, history: live ? prompt.context ?? [] : history, live, workspace: this.workspace, native: phone ? undefined : this.options.readNative,
        catalog: !phone && prompt.mode === 'agents' && !prompt.session ? {
          available: () => this.workspace.catalogs?.() ?? [],
          older: async catalog => {
            check()
            await this.workspace.loadCatalog(catalog)
            check()
            return (await this.snapshot()).sessions
          }
        } : undefined,
        prep: id => this.history(id).slice(-4).map(m => asData(m.text, 400)),
        provider: this.chat().provider, signal: controller.signal, usage: u => this.usage(u, account),
        delta: !phone && !prompt.turn && this.options.stream ? text => {
          try { checkScope() } catch { return }
          this.options.stream!(prompt.id, text)
        } : undefined
      })
      check()
      if (!live) {
        await this.store.update(data => {
          check()
          if (event && result.work?.kind === 'prep') {
            const current = data.events.find(e => e.id === event.id)
            requireThat(current && current.version === event.version, 'The meeting changed. Ask again with the current sources.')
            current.prepared = true
          }
          const question: GeniMessage = { id: prompt.id, role: 'user', at: view.now, text: asData(prompt.text, 4000) }
          remember(data, account + '/' + thread, question, result)
          if (prompt.skill || !result.progress && result.work?.kind !== 'local') learnRequest(data, account, prompt, view.now, skillReads, skillVersion, history)
        })
      }
      check()
      completed = true
      return result
    } finally {
      clearTimeout(timeout)
      this.turns.delete(prompt.id)
      if (turn.work && this.epoch === epoch) {
        const result: Completion = { ...turn.work, ended: this.now(),
          outcome: completed ? 'completed' : controller.signal.aborted ? 'stopped' : 'failed' }
        if (turn.private) this.privateLatest = result
        else this.latest = result
        this.changed()
      }
    }
  }

  private write(request: GeniWrite, phone?: string): Promise<GeniResult> {
    const owner = phone ?? 'desktop'
    const key = owner + '/' + request.id
    const hash = digest(owner, request.epoch, request.change)
    const previous = this.inFlight.get(key)
    const saved = this.store.data.receipts.find(r => r.id === request.id && r.owner === owner)
    if (previous || saved) requireThat((previous ?? saved)?.hash === hash, 'This request ID was already used.')
    if (previous) return previous.promise
    if (saved) {
      requireThat(saved.result, saved.error || 'The previous request was interrupted. Check the current state before trying again.')
      return Promise.resolve(saved.result)
    }
    this.guard(request.epoch, phone, false)()
    const promise = this.apply(request, owner, hash, phone).finally(() => this.inFlight.delete(key))
    this.inFlight.set(key, { promise, hash })
    return promise
  }

  private async apply(request: GeniWrite, owner: string, hash: string, phone?: string): Promise<GeniResult> {
    const { change: c, id, epoch } = request
    const check = this.guard(epoch, phone, false)
    check()
    if (c.op === 'cancel') {
      const active = this.turns.get(c.id)
      if (active && active.phone === phone) {
        active.controller.abort()
        this.changed()
      }
      return { message: 'Stopped.' }
    }
    if (c.op === 'pause' && c.paused || c.op === 'enable' && !c.enabled) {
      // Revoke live capabilities before the encrypted write, not when it returns.
      this.invalidate()
    }
    const accept = this.guard(this.epoch, phone, false)
    const accepted = () => {
      accept()
      requireThat(this.options.focused?.(phone) !== false, stale)
    }
    await this.store.update(data => {
      accepted()
      data.receipts.push({ id, owner, hash, at: this.now() })
    })
    let result: GeniResult | undefined
    let failure: string | undefined
    try {
      accepted()
      result = await this.change(c, id, phone, accepted)
      return result
    } catch (error) {
      failure = asData(geniError(error), 360)
      throw new Error(failure)
    } finally {
      await this.store.update(data => {
        const saved = data.receipts.find(r => r.id === id && r.owner === owner)
        if (saved) { saved.result = result; saved.error = failure }
      })
    }
  }

  private async change(c: GeniWrite['change'], request: string, phone: string | undefined, accepted: Check): Promise<GeniResult> {
    const running = this.guard(this.epoch, phone)
    const tools = this.guard(this.epoch, phone, true, true)
    const active = () => { accepted(); running() }
    const acting = () => { accepted(); tools() }
    const now = this.now()
    const assistant = this.store.data.assistantNames?.[this.account]
    switch (c.op) {
      case 'team-save': {
        active()
        const view = await this.snapshot()
        active()
        const result = await saveRole(c, view, this.account, this.store, this.workspace, this.options.connectTeamService, active)
        this.invalidate()
        return result
      }
      case 'team-remove': {
        active()
        const result = await removeRole(this.store, this.account, c.id, now, active)
        this.invalidate()
        return result
      }
      case 'team-schedule':
      case 'team-run': {
        acting()
        const view = await this.snapshot(phone)
        acting()
        const member = view.team?.find(m => m.id === c.id)
        requireThat(member && teamWorker(view, member), 'Review the profile and working folder in Settings → Agents.')
        const when = c.op === 'team-schedule' ? c.when : undefined
        if (when) requireThat(view.runs.some(run => run.teamId === member.id && run.status === 'done' && run.reviewedService && !run.stale),
          'Run a first check and review the result before scheduling.')
        return this.jobs.submit(teamCall(member, when), acting, phone, c.op === 'team-schedule' ? c.edit : undefined)
      }
      case 'todo-checks': {
        active()
        const view = await this.snapshot(phone)
        active()
        return this.checks.configure(c, this.account, view, phone, c.batch ? acting : active)
      }
      case 'model': {
        active()
        const account = this.account
        if (c.model !== null) requireThat((await this.models(this.epoch, phone)).some(row => row.id === c.model),
          'Choose a model offered by this connection.')
        await this.store.update(data => {
          active()
          requireThat(!this.turns.size, 'Wait for the current answer before switching models.')
          const models = data.chatModels ??= {}
          requireThat((models[account] ?? null) === c.previous, 'The model changed on another device. Choose again.')
          if (c.model === null) delete models[account]
          else models[account] = c.model
          recordActivity(data, now, 'Changed chat model', c.model || 'Automatic')
        })
        return { message: 'Chat model updated.' }
      }
      case 'goal': {
        active()
        const account = this.account
        const view = await this.snapshot(phone)
        active()
        const members = c.sources.map(target => {
          const s = view.sessions.find(item => item.id === target.id && item.version === target.version)
          requireThat(s && eligibleForGoal(s), 'A session changed. Check your selection and try again.')
          return { id: s.id, identity: membership(s, view.workers) }
        })
        const goal = c.title && { id: newId(), title: c.title.trim(), members }
        await this.store.update(data => {
          active()
          const goals = data.goals ??= {}
          requireThat(goals[account]?.id === c.previous, goalChanged)
          if (goal) goals[account] = goal
          else delete goals[account]
          recordActivity(data, now, goal ? 'Goal saved' : 'Goal cleared', goal
            ? members.length + (members.length === 1 ? ' session' : ' sessions') + ' selected. No messages sent.'
            : 'Individual agents keep working.')
        })
        this.briefing?.abort()
        return { message: goal ? 'Goal saved.' : 'Goal cleared.', id: goal ? goal.id : undefined }
      }
      case 'pause':
      case 'enable': {
        const message = await this.store.update(data => {
          accepted()
          if (c.op === 'pause') {
            if (c.paused && !data.pausedAt) data.pausedAt = now
            if (!c.paused && data.pausedAt) {
              data.catchUp = { from: data.pausedAt, to: now }
              delete data.pausedAt
            }
          } else data.enabled = c.enabled
          for (const plan of Object.values(data.checks ?? {})) {
            if (plan.next && plan.next <= now) plan.next = nextCheck(plan.frequency, now)
            if (!data.enabled) { plan.items = []; ++plan.version }
          }
          const name = assistant || DEFAULT_ASSISTANT
          skipDue(data, now, name + (c.op === 'pause' ? ' was paused.' : ' was off.'))
          const label = name + (!data.enabled ? ' is off' : data.pausedAt ? ' paused' : ' resumed')
          recordActivity(data, now, label, this.workspace.host())
          return label
        })
        this.invalidate()
        void this.tick().catch(() => {})
        return { message }
      }
      case 'allow-phone': {
        requireThat(!c.allowed || this.options.phones().some(p => p.id === c.id && p.eligible), 'Allow this phone in Devices first.')
        await this.store.update(data => {
          accepted()
          const peer = this.options.phones().find(p => p.id === c.id)
          requireThat(!c.allowed || peer?.eligible, 'Allow this phone in Devices first.')
          const grant = peer && phoneGrant(peer)
          const previous = data.phones.find(p => p === c.id || p.startsWith(c.id + '/'))
          data.phones = data.phones.filter(p => p !== previous)
          if (c.allowed && grant) data.phones.push(grant)
          if (!c.allowed || previous && grant !== previous) {
            for (const plan of Object.values(data.checks ?? {})) if (plan.owner === c.id) {
              plan.items = []
              ++plan.version
            }
            for (const job of data.jobs) if (job.owner === c.id && !job.finished) { job.paused = true; ++job.version }
          }
          recordActivity(data, now, c.allowed ? 'Phone connected to ' + (assistant || DEFAULT_ASSISTANT) : 'Phone access removed',
            this.options.phones().find(p => p.id === c.id)?.name ?? 'Phone')
        })
        this.invalidate()
        return { message: c.allowed ? 'Ask ' + (assistant || DEFAULT_ASSISTANT) + ' is available on this phone.' : 'Phone access removed.' }
      }
      case 'assistant-name':
        await this.store.update(data => {
          accepted()
          if (c.name === DEFAULT_ASSISTANT) delete data.assistantNames?.[this.account]
          else (data.assistantNames ??= {})[this.account] = c.name
        })
        return { message: 'Assistant name saved.' }
      case 'proactive':
        await this.store.update(data => {
          accepted()
          data.proactive = c.enabled
          data.proactiveAccount = this.account
          delete data.observation
        })
        this.briefing?.abort()
        this.observation = undefined
        this.nextSuggestion = 0
        return { message: c.enabled ? 'AI suggestions on.' : 'AI suggestions off.' }
      case 'space-save':
      case 'space-archive':
      case 'space-restore':
      case 'space-switch': throw new Error('Open the workspace list on your desktop.')
      case 'meeting-setup': {
        await this.store.update(data => {
          active()
          requireThat(!phone && this.options.currentCall() === c.call &&
            (!data.callAccounts?.[digest(c.call)] || data.callAccounts[digest(c.call)] === this.account),
          'Review the meeting on its original desktop.')
          learnSetup(data, this.account, c.call, now, c.replies, c.screen)
        })
        return { message: 'Meeting choices updated.' }
      }
      case 'learn':
      case 'preference':
      case 'forget':
      case 'mute-habit':
      case 'reset-memory': {
        const message = await this.store.update(data => {
          accepted()
          return changeMemory(data, this.account, c, now)
        })
        return { message }
      }
      case 'profile-add':
      case 'profile-remove':
      case 'profile-signin': {
        const profiles = this.options.profiles
        requireThat(!phone && profiles, 'Manage profiles on this computer.')
        if (c.op === 'profile-add') {
          const profile = await profiles.add(c.agent, c.name, c.directory)
          this.invalidate()
          return { message: 'Added ' + profile.name + '.', id: profile.id }
        }
        const profile = profiles.list.find(p => p.id === c.id)
        requireThat(profile, 'Select a profile again.')
        if (c.op === 'profile-signin') {
          requireThat(this.options.signin, 'Open the agent to sign in.')
          await this.options.signin(profile)
          return { message: 'Finish signing in with the agent. Togle will check the account.' }
        }
        await profiles.remove(c.id)
        this.invalidate()
        return { message: 'Removed ' + profile.name + ' from Togle. Its files are still on this computer.' }
      }
      case 'worker': {
        const { workers } = await this.snapshot()
        const current = workers.find(w => w.id === c.worker.id)
        requireThat(current, 'Select a worker again.')
        const { id, login, project, folder, account, auto, mailbox, pool } = c.worker
        requireThat(!pool || pool === 'geni' || pool === current.pool ||
          workers.some(w => w.id !== id && w.login?.tag && !w.accountChanged && (w.pool ?? w.usageId) === pool),
        'The linked account changed. Choose it again.')
        const policy = await this.workspace.bindWorker({ id, login, project, folder, account, auto, mailbox,
          pool, manager: pool === 'geni' ? this.account : undefined }, current)
        await this.store.update(data => {
          accepted()
          data.policies = data.policies.filter(w => w.id !== policy.id)
          data.policies.push(policy)
        })
        this.invalidate()
        return { message: 'Worker settings saved.' }
      }
      case 'reserve': {
        await this.store.update(data => { accepted(); data.reserve = c.percent })
        return { message: 'Reserve set to ' + c.percent + '%.' }
      }
      case 'catch-up':
        await this.store.update(data => { accepted(); delete data.catchUp })
        return { message: 'Caught up.' }
      case 'dismiss':
        await this.store.update(data => {
          accepted()
          dismissedSuggestion(data, this.account, c.id, now)
          data.dismissed.push(c.id)
        })
        return { message: 'Dismissed.' }
      case 'seen':
        await this.store.update(data => {
          accepted()
          const run = data.runs.find(r => r.id === c.id)
          requireThat(run, 'That report is no longer available.')
          run.seen = true
        })
        return { message: 'Reviewed.' }

      case 'assignment':
      case 'create-folder': {
        acting()
        requireThat(!phone && this.options.desktop, 'Review this change on the desktop.')
        const message = await this.options.desktop(c)
        if (c.op === 'create-folder') await this.store.update(data => recordActivity(data, now, 'Created folder', c.name))
        return { message }
      }
      case 'session': {
        acting()
        const account = this.account
        const goal = c.decision.action === 'send' && c.decision.goalId
        const current = goal ? await this.snapshot(phone) : undefined
        const selected = (current?.sessions ?? await this.workspace.sessions(this.store.data.policies)).find(s => s.id === c.decision.id)
        const project = selected?.projectId
        const check = () => {
          acting()
          if (goal) {
            requireThat(this.store.data.goals?.[account]?.id === goal && current?.goal?.sources.includes(c.decision.id), goalChanged)
            requireThat(selected && selected.version === c.decision.version && canDraftForGoal(selected),
              'This session changed or is already working. Review the latest plan.')
          }
        }
        check()
        const label = await this.workspace.decide(c.decision, this.store.data.policies, check, assistant)
        const session = c.decision.id
        await this.store.update(data => {
          recordActivity(data, now, label, onBehalf(assistant), { session })
          if (project && account === this.account && ['reply','choose','decide','send'].includes(c.decision.action) && !this.reason())
            learnFocus(data, account, project, session, now)
        })
        return { message: label, session }
      }
      case 'answers': {
        acting()
        const sessions = await this.workspace.sessions(this.store.data.policies)
        const selected = c.decisions.map(d => sessions.find(s => s.id === d.id && s.version === d.version))
        const keys = new Set(selected.map(s => s && questionKey(s)))
        requireThat(!keys.has(undefined) && keys.size === 1, 'The questions no longer match. Review them separately.')
        const failed: string[] = []
        for (const d of c.decisions) {
          try {
            acting()
            const label = await this.workspace.decide(d, this.store.data.policies, acting, assistant)
            await this.store.update(data => recordActivity(data, now, label, onBehalf(assistant), { session: d.id }))
          } catch { failed.push(d.id) }
        }
        return { failed, message: failed.length ? 'Answered ' + (selected.length - failed.length) + ' of ' + selected.length +
          '. Review the remaining sessions.' : 'Answered the selected questions.' }
      }
      case 'todo': {
        acting()
        const intent = c.change
        const scope = this.options.isolated ? await this.snapshot(phone) : undefined
        const sessions = scope?.sessions ?? (intent.action === 'link' ? await this.workspace.sessions(this.store.data.policies) : [])
        if (scope && intent.action !== 'add') requireThat(scope.todos.some(t => t.line === intent.ref.line &&
          t.text === intent.ref.text), 'Choose a to-do in this workspace.')
        acting()
        const result = await this.todo(intent, sessions)
        await this.store.update(data => {
          if (scope) {
            const keys = new Set(data.todoKeys)
            if (intent.action !== 'add') keys.delete(todoKey(intent.ref))
            const current = intent.action === 'add' ? result.at(-1) : intent.action === 'remove' ? undefined :
              result.find(item => item.line === intent.ref.line)
            if (current && !current.task) keys.add(todoKey(current))
            data.todoKeys = [...keys].slice(-500)
          }
          recordActivity(data, now, 'Updated To-do', intent.action === 'add' ? geniShort(intent.text) : geniShort(intent.ref.text))
        })
        return { message: 'To-do updated.' }
      }
      case 'reschedule': return this.jobs.submit(c.call, acting, phone, { id: c.id, version: c.version })
      case 'call': return this.jobs.submit(c.call, acting, phone)
      case 'schedule': {
        const team = this.store.data.jobs.find(j => j.id === c.id)?.call.team
        if (team) requireThat(!phone && this.store.data.teams?.[this.account]?.some(m => m.id === team.id),
          'Manage this review on the desktop that set it up.')
        return this.jobs.change(c.id, c.version, c.action, c.action === 'resume' ? acting : accepted)
      }
      case 'sources': {
        const sessions = await this.workspace.sessions(this.store.data.policies)
        requireThat(c.ids.every(id => sessions.some(s => s.id === id)), 'A selected session is no longer shared.')
        return this.planner.change(c, active, request, this.account)
      }
      case 'calendar':
      case 'sync':
      case 'save-event':
      case 'cancel-event': return this.planner.change(c, accepted, request, this.account)

      case 'save-skill': {
        const id = c.id ?? newId()
        await this.store.update(data => {
          accepted()
          const index = data.skills.findIndex(s => s.id === id)
          if (c.id) requireThat(index >= 0 && data.skills[index].version === c.version, 'That skill changed. Open it again.')
          else requireThat(data.skills.length < GENI_SKILL_LIMIT, 'Remove an unused skill before creating another.')
          requireThat(!data.skills.some(s => s.key === c.key && s.id !== id), 'That shortcut is already in use.')
          const skill = { id, version: (c.version ?? 0) + 1, key: c.key, name: c.name.trim(), instructions: c.instructions.trim() }
          if (index >= 0) {
            forgetSkillPatterns(data, id)
            data.skills[index] = skill
          } else data.skills.unshift(skill)
        })
        return { message: 'Skill saved.', id }
      }
      case 'delete-skill': {
        await this.store.update(data => {
          accepted()
          const index = data.skills.findIndex(s => s.id === c.id && s.version === c.version)
          requireThat(index >= 0, 'This skill changed. Open it again.')
          forgetSkillPatterns(data, c.id)
          data.skills.splice(index, 1)
        })
        return { message: 'Skill removed.' }
      }
      case 'clear': {
        const key = threadOf(c.event, c.mode)
        for (const turn of this.turns.values()) if (turn.thread === key) turn.controller.abort()
        await this.store.update(data => {
          accepted()
          delete data.chats[this.account + '/' + key]
          const memory = data.learning?.[this.account]
          if (key === 'agents' && memory) memory.rows = memory.rows.filter(item => item.kind !== 'request')
          const event = data.events.find(e => e.id === c.event)
          if (event) event.prepared = false
        })
        return { message: 'Conversation cleared.' }
      }
      case 'cancel': return { message: 'Stopped.' }
    }
  }

  private async todo(change: GeniTodo, sessions: GeniSession[]) {
    const todo = this.options.todo
    switch (change.action) {
      case 'add': return todo.add(change.text)
      case 'done': return todo.setDone(change.ref, change.done)
      case 'edit': return todo.edit(change.ref, change.text)
      case 'remove': return todo.remove(change.ref)
      case 'link':
        requireThat(!change.task || sessions.some(s => s.id === change.task), 'Select a visible session.')
        return todo.link(change.ref, change.task)
    }
  }

  async dispose(): Promise<void> {
    this.stopped = true
    clearInterval(this.timer)
    clearTimeout(this.notifyTimer)
    this.invalidate()
    this.options.calendar.dispose()
    await this.store.flush()
  }
}
