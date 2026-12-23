import { noticeHabits, noticeInsights } from './geni-notices'

/** Shared interaction state for the desktop panel and native phone tab.
 * One instance per selected host. No localStorage copy of private drafts. */
import {
  geniError, geniTarget, geniRequestId, geniShort, type GeniCall, type GeniCommand, type GeniEventDraft, type GeniMessage, type GeniMode, type GeniEvidence, type GeniInsight,
  type GeniOwnerCommand, type GeniPrompt, type GeniProposal, type GeniQuery, type GeniResponse, type GeniResult,
  type GeniSnapshot, type GeniTarget
} from './geni'
import { newEvent, type CalendarRoute } from './calendar'
import { asTargets, authorizedSources, meetingSources, sourceLimit } from './meeting-sources'
import { teamShortcuts } from './geni-team'
import { assistantName } from './geni-presence'
import { nextAccountName } from './agent-account'
import { isPlace, validUI, type GeniPlace, type NativePlace } from './geni-navigation'
import type { ProfileAgent } from './agent-account'
import { builtins, GENI_PROGRESS_LIMIT, inboxCall, inboxIntent, orderSessions, progressText, reportSessions, safeSkillKey, suggestedCall, updateScope } from './geni-logic'

export type GeniPage =
  | { page: 'meeting-list' }
  | { page: 'profiles'; focus?: 'addCodex' | 'addClaude' | 'existingProfile' }
  | { page: 'checks'; frequency?: 'hourly' | 'daily' | 'off' }
  | { page: 'models' }
  | { page: 'goal'; initial?: string }
  | { page: 'home' | 'updates' | 'decisions' | 'usage' | 'sessions' | 'activity' | 'calls' | 'workers' | 'spaces' | 'calendars' | 'skills' | 'settings' }
  | { page: 'recordings'; play?: string }
  | { page: 'report' | 'session' | 'sources' | 'worker' | 'insight'; id: string }
  | { page: 'skill'; id?: string; name?: string; instructions?: string }
  | { page: 'space'; id?: string }
  | { page: 'memory'; initial?: string; edit?: string }
  | { page: 'call-sources'; call: string; hint?: string }
  | { page: 'event'; id?: string; draft: GeniEventDraft }
  | { page: 'review'; proposal: GeniProposal; epoch: string }
  | { page: 'delegate'; call: GeniCall; edit?: { id: string; version: number } }
  | { page: 'answers'; ids: string[] }
  | { page: 'pick'; action: 'message' | 'yolo' | 'stop' | 'review'; ids?: string[] }
export type GeniShortcutItem = { key: string; name: string; description: string; id?: string }
type Pending = { id: string; text: string; answer: string }
export interface GeniUI {
  view?: GeniSnapshot
  mode: GeniMode
  event?: string
  live?: string
  after?: string
  selected?: GeniTarget[]
  acceptedChecks?: string[]
  stack: GeniPage[]
  messages: GeniMessage[]
  latest?: GeniEvidence[]
  pending?: Pending
  draft: string
  busy: boolean
  error?: string
  notice?: string
  offline?: boolean
}

type Dispatch = (query: GeniQuery) => Promise<GeniResponse>
type LivePrompt = Pick<GeniPrompt, 'checkAgent' | 'brief' | 'answerTo' | 'choiceOf' | 'image' | 'intent' | 'turn' | 'session' | 'skill' | 'goalId'>
const home: GeniPage = { page: 'home' }

export function shortcutItems(state: GeniUI, search = ''): GeniShortcutItem[] {
  const items: GeniShortcutItem[] = builtins(state.mode, !!state.live, !!state.event, !!state.after)
    .filter(([key]) => !teamShortcuts.some(([slug]) => slug === key) ||
      state.view?.team !== undefined && !state.view.skills.some(skill => skill.key === key))
    .filter(([key]) => key !== 'checks' || !!state.view?.checks)
    .filter(([key]) => key !== 'models' || state.view?.connection.chatModel !== undefined)
    .filter(([key]) => key !== 'goal' || state.view?.goal !== undefined)
    .map(([key, name, description]) => ({ key, name: name.replace('Geni', assistantName(state.view)), description }))
  const mine = (state.view?.skills ?? []).map(s => ({ ...s, description: s.instructions }))
  const favorites = state.view?.memory?.favoriteSkills ?? []
  const top = favorites.map(id => mine.find(s => s.id === id)).filter(s => !!s).slice(0, 3)
  const match = search.replace(/^\//, '').toLowerCase()
  return [...top, ...items.slice(0, -4), ...mine.filter(s => !top.includes(s)), ...items.slice(-4)].filter(row =>
    !match || row.key.includes(match) || row.name.toLowerCase().includes(match))
}

export function meetingDraft(now: number, scheduled: boolean, title = ''): GeniEventDraft {
  return { title, guests: [], minutes: 30, calendar: 'local', start: scheduled ? Math.ceil((now + 600_000) / 900_000) * 900_000 : undefined }
}

export function displayState(view?: GeniSnapshot): 'online' | 'paused' | 'offline' {
  return !view?.enabled || view.setup?.locked || view.setup?.unreadable ? 'offline' : view.paused ? 'paused' : view.connection.available ? 'online' : 'offline'
}
export function otherNotices(view?: GeniSnapshot): number {
  return view?.spaces?.reduce((n, item) => n + (!item.current && item.status === 'online' ? item.count : 0), 0) || 0
}
export function noticeKeys(view: GeniSnapshot): string[] {
  const keys = noticeInsights(view)
    .map(i => {
      // Session versions also change on reconnect, permission and usage updates.
      // A still-pending decision only becomes unread for a new request.
      if (i.kind !== 'waiting' && i.kind !== 'question' && i.kind !== 'overlap' && i.kind !== 'failure') return i.id
      const sources = i.sources.slice().sort().map(id => {
        const session = view.sessions.find(s => s.id === id)
        if (!session) return id
        if (session.requests.length) return [id, session.requests.map(q => [q.id, q.kind, q.text])]
        return i.kind === 'overlap' ? id : [id, session.at, session.line]
      })
      return JSON.stringify([i.kind, sources])
    })
  const habits = noticeHabits(view)
  if (habits.length) keys.push('habits/' + habits.map(h => h.id).sort().join('/'))
  return keys
}
export function noticeCount(view?: GeniSnapshot): number {
  return !view || displayState(view) !== 'online' ? 0 : view.notices?.count ?? noticeKeys(view).length
}
export const agentScope = (view: GeniSnapshot) => {
  const devices = new Set([...view.workers, ...view.sessions].filter(s => s.online).map(s => s.device))
  const working = view.sessions.filter(s => s.online && s.state === 'working').length
  const waiting = view.sessions.filter(s => s.online && s.state === 'waiting').length
  return { devices: devices.size, working, waiting }
}

export class GeniClient {
  private state: GeniUI = { mode: 'agents', stack: [home], messages: [], draft: '', busy: false }
  private listeners = new Set<() => void>()
  private drafts = new Map<string, string>()
  private reconnect?: {scope:string; draft:string; until:number}
  private chats = new Map<string, GeniMessage[]>()
  private inflight?: Promise<void>
  private queuedRefresh?: Promise<void>
  private forceRefresh = false
  private disposed = false
  private historyRead = 0
  private deferredChat = false
  private loadingHistory?: number
  private toast?: ReturnType<typeof setTimeout>
  private request?: { thread: string; pending: Pending }
  private liveEvent?: string
  private suggestion?: { id: string; epoch: string }
  constructor(private readonly dispatch: Dispatch, private readonly readingChat?: () => boolean) {}

  // Only the foreground client may navigate, never a phone controlling its host window.
  private navigate?: (place: NativePlace | 'session', id?: string) => void
  private visible?: GeniPlace
  private calendar?: (route:CalendarRoute) => void
  connectCalendar = (navigate: (route:CalendarRoute) => void) => {
    this.calendar = navigate
    return () => { if (this.calendar === navigate) this.calendar = undefined }
  }
  openCalendar = (route:CalendarRoute) => {
    const { view, offline } = this.state
    if (!view || offline || view.paused) return
    const event = view.events.find(e => e.id === route.event)
    if (route.event && (!event || route.version && event.version !== route.version))
      return this.error('The meeting changed. Open it again to review the latest details.')
    if (this.calendar) return this.calendar(route)
    if (route.mode === 'calendars') this.push({page:'calendars'})
    else if (route.draft) this.push({page:'event',id:route.event,draft:route.draft})
    else if (route.event) this.meeting(route.event)
    else this.navigate?.('meetings')
  }
  connectNavigation = (navigate: NonNullable<GeniClient['navigate']>, visible?: GeniPlace) => {
    this.navigate = navigate
    this.visible = visible
    return () => {
      if (this.navigate === navigate) { this.navigate = undefined; this.visible = undefined }
    }
  }
  private screen(): GeniPrompt['screen'] {
    const p = this.page
    if (p.page === 'profiles') return p.focus ?? 'accounts'
    if (p.page === 'space') return 'newWorkspace'
    if (p.page === 'meeting-list') return 'meetings'
    if (p.page === 'event') return 'newMeeting'
    if (p.page === 'skill') return 'newSkill'
    if (p.page === 'delegate' && p.call.timing !== 'now') return 'newJob'
    if (p.page === 'review' && p.proposal.kind === 'todo') return 'newTodo'
    return isPlace(p.page) ? p.page : this.visible ?? 'chat'
  }
  show = (place: GeniPlace, draft?: string) => {
    const { view, offline } = this.state
    if (!view || offline || view.paused || !isPlace(place)) return
    if (place === 'models' && view.connection.chatModel === undefined || place === 'checks' && !view.checks)
      return this.error('Update the selected desktop to use this feature.')
    if (this.calendar && place === 'newMeeting') return this.openCalendar({mode:'new',draft:{...newEvent(view),title:draft ?? ''}})
    if (this.calendar && place === 'calendars') return this.openCalendar({mode:'calendars'})
    switch (place) {
      case 'newJob': return this.push({page:'delegate',call:{...suggestedCall('custom',view,[],draft),timing:'once'}})
      case 'newMeeting': return this.push({page:'event',draft:meetingDraft(view.now,true,draft)})
      case 'newTodo': return this.review({kind:'todo',change:{action:'add',text:draft ?? ''}})
      case 'newSkill': return this.push({page:'skill',name:draft})
      case 'goal': return this.push({page:'goal',initial:draft})
      case 'newWorkspace': return this.push({page:'space'})
      case 'addClaude': case 'addCodex': case 'existingProfile': return this.push({page:'profiles',focus:place})
      case 'calls': case 'models': case 'sessions': case 'checks': case 'updates': case 'settings': case 'skills':
      case 'workers': case 'spaces': case 'calendars': case 'usage': case 'activity': case 'decisions': case 'memory': case 'recordings':
        return this.push({page:place})
      default: this.navigate?.(place)
    }
  }

  models = async () => {
    const epoch = this.state.view?.epoch
    if (!epoch) return []
    const result = await this.dispatch({ op: 'models', epoch })
    return result.op === 'models' && this.state.view?.epoch === epoch ? result.data : []
  }

  subscribe = (fn: () => void) => { this.listeners.add(fn); return () => { this.listeners.delete(fn) } }
  get = () => this.state
  get page(): GeniPage { return this.state.stack[this.state.stack.length - 1] }
  private get thread(): string {
    const s = this.state
    return s.mode === 'agents' ? 'agents' : s.live ? 'live/' + s.live : s.after ? 'after/' + s.after : s.event || 'meeting'
  }
  private set(patch: Partial<GeniUI>): void {
    if (this.disposed) return
    this.state = { ...this.state, ...patch }
    if (this.page.page !== 'updates' || this.state.offline) this.state.latest = undefined
    for (const fn of this.listeners) fn()
  }
  error = (error?: unknown) => this.set({ error: error ? geniError(error) : undefined, notice: undefined })
  tell = (notice?: string) => {
    clearTimeout(this.toast)
    this.set({ notice, error: undefined })
    if (notice) this.toast = setTimeout(() => this.set({ notice: undefined }), 3800)
  }
  inboxDraft = (key: string, text?: string) => {
    const channel = 'inbox/' + key
    if (text !== undefined) {
      if (text) this.drafts.set(channel,text.slice(0,2000))
      else this.drafts.delete(channel)
    }
    return this.drafts.get(channel) ?? ''
  }

  setDraft = (text: string): void => {
    this.drafts.set(this.thread, text)
    this.set({ draft: text })
  }
  push = (page: GeniPage) => this.set({ stack: [...this.state.stack.slice(-11), page], error: undefined, notice: undefined })
  replace = (page: GeniPage) => this.set({ stack: [...this.state.stack.slice(0, -1), page], error: undefined })
  back = () => {
    if (this.state.stack.length <= 1) {
      if ((this.state.event || this.state.after) && !this.state.live && this.state.mode === 'meeting') this.meeting()
      else this.home()
    } else this.set({ stack: this.state.stack.slice(0, -1), error: undefined })
  }
  home = () => this.set({ stack: [home], error: undefined })
  settings = () => {
    const i = this.state.stack.findIndex(p => p.page === 'settings')
    if (i < 0) this.push({ page: 'settings' })
    else this.set({ stack: this.state.stack.slice(0, i).length ? this.state.stack.slice(0, i) : [home], error: undefined })
  }

  private setThread(patch: Partial<GeniUI>) {
    const before = this.state
    this.state = { ...before, ...patch, stack: [home], error: undefined, notice: undefined }
    const thread = this.thread
    this.set({ draft: this.drafts.get(thread) ?? '', messages: this.chats.get(thread) ?? [],
      pending: this.request?.thread === thread ? this.request.pending : undefined })
    void this.loadHistory()
  }

  mode = (mode: GeniMode) => this.setThread({ mode })
  private forgetPrivate(key: string) {
    if (key.startsWith('live/')) this.cancelPrivateReply()
    if (this.request?.thread === key) this.stop()
    this.chats.delete(key)
    this.drafts.delete(key)
  }
  meeting = (event?: string) => {
    const details = !this.state.view?.paused && ['event','sources','meeting-list'].includes(this.page.page)
    if (this.state.after) this.forgetPrivate('after/' + this.state.after)
    this.setThread({ mode: 'meeting', after: undefined, selected: this.state.live ? this.state.selected : undefined, event: this.state.live ? this.liveEvent : event })
    if (details) this.push({page:'meeting-list'})
  }
  selectCallSources = (selected: GeniTarget[]) => {
    if (!this.state.live && !this.state.after) return
    this.cancelPrivateReply()
    if (this.request?.thread === this.thread) this.stop()
    this.set({ selected, acceptedChecks: undefined })
  }
  includeAnswer = (message: GeniMessage) => {
    const { view, live, event, messages, acceptedChecks } = this.state
    if (!view || !live || !message.checked || !messages.some(m => m.id === message.id)) return
    const selected = [...this.callSources() ?? []].filter(s => s.id !== message.checked?.id)
    selected.push(message.checked)
    const choices = meetingSources(view,view.events.find(e => e.id === event))
    const rows = authorizedSources(choices,selected)
    if (selected.length !== rows.length) return this.error('A source changed. Review this call’s sources first.')
    const reason = sourceLimit(rows)
    if (reason) return this.error(reason)
    this.selectCallSources(selected)
    const kept = (acceptedChecks ?? []).filter(id => messages.find(m => m.id === id)?.checked?.id !== message.checked?.id)
    this.set({acceptedChecks:[...kept,message.id]})
  }
  private includedChecks() {
    const current = this.callSources()
    return this.state.acceptedChecks?.filter(id => {
      const source = this.state.messages.find(m => m.id === id)?.checked
      return source && current?.some(s => s.id === source.id && s.version === source.version)
    })
  }
  callSources = (): GeniTarget[] | undefined => {
    const { view, selected, event } = this.state
    if (!selected || !view) return selected
    return asTargets(authorizedSources(meetingSources(view, view.events.find(e => e.id === event)),selected))
  }
  followUp = (call: string, event?: string) => {
    if (this.state.live) return
    if (this.state.after && call !== this.state.after) this.forgetPrivate('after/' + this.state.after)
    const selected = (this.state.after === call ? this.state.selected : this.state.view?.events.find(e => e.id === event && e.call === call)?.callSelection) ?? []
    this.setThread({ mode: 'meeting', after: call, selected, acceptedChecks: this.state.after === call ? this.state.acceptedChecks : undefined, event })
  }
  startLive = (call: string, event?: string, selected: GeniTarget[] = []) => {
    if (this.state.after) this.forgetPrivate('after/' + this.state.after)
    if (this.state.live) this.forgetPrivate('live/' + this.state.live)
    this.liveEvent = event
    this.setThread({ mode: 'meeting', live: call, event, selected, acceptedChecks: undefined, after: undefined })
  }
  endLive = (followUp = false) => {
    const { live } = this.state
    if (!live) return
    this.forgetPrivate('live/' + live)
    this.setThread({ live: undefined, event: this.liveEvent, selected: followUp ? this.state.selected : undefined, after: followUp ? live : undefined })
    this.liveEvent = undefined
  }
  forgetMeeting = (id: string) => {
    if (this.state.after !== id) return
    this.forgetPrivate('after/' + id)
    this.setThread({ after: undefined, selected: undefined, event: undefined })
  }
  refresh = async (force = false): Promise<void> => {
    if (this.disposed) return
    if (this.inflight) {
      // A write can finish while an earlier snapshot is still travelling.
      // Its caller must wait for a read started after that write.
      this.forceRefresh ||= force
      return this.queuedRefresh ??= this.inflight.then(() => {
        const next = this.forceRefresh
        this.forceRefresh = false
        this.queuedRefresh = undefined
        return this.refresh(next)
      })
    }
    const run = async () => {
      try {
        const response = await this.dispatch({ op: 'snapshot', refresh: force })
        if (this.disposed || response.op !== 'snapshot') return
        const view = response.data
        const previous = this.state.view
        const switched = !!previous && (previous.context !== view.context ||
          previous.spaces?.find(s => s.current)?.id !== view.spaces?.find(s => s.current)?.id)
        const reset = previous && (switched || previous.epoch !== view.epoch)
        if (switched) this.liveEvent = undefined
        // A failed token refresh can rotate the host context before the user
        // can finish typing. Keep only the general draft, in memory, until
        // the same desktop confirms the original account is back.
        if (previous?.draftScope && previous.connection?.available && view.connection?.expired && this.drafts.get('agents'))
          this.reconnect = {scope:previous.draftScope,draft:this.drafts.get('agents')!,until:Date.now()+15*60000}
        if (reset) {
          ++this.historyRead
          this.chats.clear()
          this.drafts.clear()
          this.request = undefined
          this.suggestion = undefined
        }
        if (this.reconnect && (view.connection.available || Date.now() > this.reconnect.until)) {
          if (this.reconnect.scope === view.draftScope && view.connection.available && Date.now() <= this.reconnect.until &&
            !this.drafts.has('agents')) this.drafts.set('agents',this.reconnect.draft)
          this.reconnect = undefined
        }
        // Saving the first working folder refreshes worker permissions. Keep the
        // current checklist on this account and revalidate every selection there.
        const keepPage = !switched && (['settings', 'profiles'].includes(this.page.page) ||
          this.page.page === 'checks' && view.checks && !view.paused && view.enabled)
        this.set({ view, offline: false,
          ...(this.state.offline ? { error: undefined } : {}),
          ...(switched ? { event: undefined, after: undefined, notice: undefined, error: undefined } : {}),
          ...(reset ? { messages: [], acceptedChecks:undefined, selected: this.state.live || this.state.after ? [] : undefined, pending: undefined, draft: this.state.mode === 'agents' ? this.drafts.get('agents') ?? '' : '', stack: keepPage ? this.state.stack : [home] } : {}) })
        if (this.state.event && !view.events.some(e => e.id === this.state.event) && !this.state.live)
          this.setThread({ event: undefined })
        if (!previous || reset || view.historyVersion !== previous.historyVersion || view.goal?.id !== previous.goal?.id ||
            (this.deferredChat && this.state.mode === 'agents' && this.readingChat?.())) void this.loadHistory()
      } catch (error) {
        if (this.disposed) return
        const message = geniError(error)
        this.set({ error: message, offline: true })
      }
    }
    this.inflight = run().finally(() => { this.inflight = undefined })
    return this.inflight
  }

  updates = async (ids: string[]): Promise<GeniEvidence[]> => {
    const epoch = this.state.view?.epoch
    if (!epoch || !ids.length || this.disposed) return []
    const response = await this.dispatch({ op: 'updates', context: this.state.view?.context, ids })
    return !this.disposed && epoch === this.state.view?.epoch && response.op === 'updates' ? response.data : []
  }

  /** Track only the most recent, visible agent report. A changed
   * session needs one passive read. Nothing here sends a prompt or persists
   * edits to an answer. Older replies and meeting briefs stay as written. */
  watchProgress = (): (() => void) => {
    let closed = false
    let timer: ReturnType<typeof setTimeout> | undefined
    let reading = false
    let lastAttempt: object | undefined
    // The Get updates button never goes through chat. Fetch only changed,
    // readable excerpts while the report is actually on screen.
    let previous: GeniPage | undefined
    let previousView: GeniSnapshot | undefined
    let fetching = false
    const readReport = () => {
      const { view, offline, latest = [] } = this.state
      const page = this.page
      if (closed || fetching || this.disposed || page.page !== 'updates' || offline || !view ||
          displayState(view) !== 'online' || (page === previous && view === previousView)) return
      previous = page
      previousView = view
      const sessions = reportSessions(view.sessions)
      const ids = sessions.filter(session => session.online && session.read && !session.accountChanged && !session.inbox &&
        !latest.some(row => row.id === session.id && row.version === session.version)).map(session => session.id)
      if (!ids.length) return
      fetching = true
      void this.updates(ids).then(rows => {
        if (closed || this.page !== page || this.state.offline || this.state.view?.epoch !== view.epoch) return
        const current = reportSessions(this.state.view.sessions)
        this.set({ latest: [...latest, ...rows].filter(row =>
          current.some(session => session.id === row.id && session.version === row.version)) })
      }, () => {
        if (!closed && this.page === page) this.error('Couldn’t read all updates. Showing shared session summaries.')
      }).finally(() => { fetching = false; readReport() })
    }
    const plan = () => {
      const { messages, view, mode, offline, pending } = this.state
      const message = messages.at(-1)
      const progress = message?.progress
      if (!view || closed || this.disposed || this.page.page !== 'home' || pending || offline ||
          mode !== 'agents' || !view.enabled || view.paused || !progress || message?.epoch !== view.epoch) return
      const matches = updateScope(progress.query, view.sessions.filter(s => !progress.session || s.id === progress.session)).sort(orderSessions)
      const sessions = matches.slice(0, GENI_PROGRESS_LIMIT)
      if (progress.total === matches.length && sessions.length === progress.rows.length &&
          sessions.every((s, i) => message.sources?.[i] === s.id && progress.rows[i].version === s.version)) return
      return { view, progress, message, sessions, total: matches.length }
    }
    const refresh = async () => {
      timer = undefined
      const task = plan()
      if (!task || reading) return
      reading = true
      const { progress, message, sessions, total } = task
      lastAttempt = task.view
      try {
        const cached = new Map(message.sources?.map((id, index) => [id, progress.rows[index]]))
        const ids = sessions.filter(s => cached.get(s.id)?.version !== s.version).map(s => s.id)
        const evidence = await this.updates(ids)
        const latest = plan()
        if (!latest || latest.message.id !== message.id || latest.total !== total || latest.sessions.length !== sessions.length ||
            !latest.sessions.every((s, i) => sessions[i].id === s.id && sessions[i].version === s.version)) return
        for (const item of evidence) cached.set(item.id, { version: item.version, text: geniShort(item.text, 240) })
        if (sessions.some(s => cached.get(s.id)?.version !== s.version)) return
        const rows = sessions.map(s => cached.get(s.id)!)
        const result = { ...message, text: progressText(sessions, rows, total), sources: sessions.map(s => s.id),
          progress: { ...progress, rows, total } }
        this.set({ messages: [...this.state.messages.slice(0, -1), result] })
      } catch {
        // A newer snapshot will retry. The last known report stays visible.
      } finally {
        reading = false
        schedule()
      }
    }
    const schedule = () => {
      readReport()
      if (closed || this.disposed || reading || timer || lastAttempt === this.state.view || !plan()) return
      timer = setTimeout(() => { void refresh() }, 350)
    }
    const unsubscribe = this.subscribe(schedule)
    schedule()
    return () => { closed = true; clearTimeout(timer); unsubscribe() }
  }

  showMatches = (message: GeniMessage) => {
    const { progress } = message
    const { view } = this.state
    if (!view || !progress || this.state.mode !== 'agents') return
    const scope = view.sessions.filter(s => !progress.session || s.id === progress.session)
    this.push({ page: 'pick', action: 'review', ids: updateScope(progress.query, scope).map(s => s.id) })
  }

  insight = (item: GeniInsight) => {
    const { kind, sources, proposal } = item
    const first = sources.find(id => this.state.view?.sessions.some(s => s.id === id))
    if (item.run) this.push({ page: 'report', id: item.run })
    else if (item.job) this.push({ page: 'calls' })
    else if (kind === 'capacity' && proposal?.kind !== 'call') this.push({ page: 'usage' })
    else if (kind === 'meeting') this.meeting(item.event)
    else if (kind === 'question') this.push({ page: 'answers', ids: sources })
    else if (proposal) this.review(proposal)
    else if (first) this.push({ page: 'session', id: first })
    else this.push({ page: 'decisions' })
  }

  loadHistory = async () => {
    const thread = this.thread
    const id = ++this.historyRead
    if (this.disposed) return
    const { mode, event, live, after, view } = this.state
    if (mode === 'agents') {
      this.deferredChat = this.readingChat?.() === false
      if (this.deferredChat) return
    }
    const call = mode === 'meeting' ? live ?? after : undefined
    if (call && (!view?.context || !event || !view.events.some(e => e.id === event && e.call === call))) return
    this.loadingHistory = id
    try {
      const result = await this.dispatch({ op: 'history', context: this.state.view?.context, event: mode === 'meeting' ? event : undefined, mode, ...(call ? {call} : {}) })
      if (id !== this.historyRead || this.disposed || result.op !== 'history') return
      this.chats.set(thread, result.data)
      // A push can arrive before the direct reply. Never paint a second
      // copy of the pending exchange while the first is still streaming.
      const pending = this.request?.thread === thread && this.request.pending.id
      if (this.thread === thread && !result.data.some(m => m.id === pending)) this.set({ messages: result.data })
    } catch (e) { if (id === this.historyRead) this.error(e) }
    finally { if (this.loadingHistory === id) this.loadingHistory = undefined }
  }

  discussion = async (target: import('./work').InboxTarget) => {
    const context = this.state.view?.context
    if (!context || !this.state.view?.work || this.state.offline) throw new Error('Connect to the desktop that manages this Inbox.')
    const response = await this.dispatch({op:'discussion',context,member:target.member,thread:target.thread})
    if (this.disposed || this.state.view?.context !== context || this.state.offline || response.op !== 'discussion')
      throw new Error('The account changed. Open this conversation again.')
    return response.data
  }

  private readingNotices?: string
  /** A passive receipt must never lock the composer or block a UI tool. */
  readNotices = async () => {
    const { view, mode, offline } = this.state
    const version = view?.notices?.version
    if (!view || !version || !noticeCount(view) || offline || this.disposed || mode !== 'agents' ||
      this.readingNotices === version || this.readingChat?.() === false) return
    this.readingNotices = version
    try {
      const request = { id: geniRequestId(), epoch: view.epoch, change: { op: 'read-notices' as const, version } }
      await this.dispatch({ op: 'change', request })
      if (!this.disposed && this.state.view?.epoch === view.epoch) await this.refresh()
    } catch {
      // Leave the badge intact until the current client can confirm this view.
    } finally {
      if (this.readingNotices === version) this.readingNotices = undefined
    }
  }

  change = async (change: GeniCommand | GeniOwnerCommand, epoch?: string, quiet = false): Promise<GeniResult | undefined> => {
    const view = this.state.view
    if (!view) return
    const control = ['pause', 'cancel'].includes(change.op) ||
      change.op === 'calendar' && change.action === 'cancel'
    if (!control && this.state.busy) return
    if (!control) this.set({ busy: true, error: undefined })
    try {
      const response = await this.dispatch({ op: 'change', request: { id: geniRequestId(), epoch: epoch ?? view.epoch, change } })
      if (response.op !== 'change') throw new Error('The desktop did not confirm this change.')
      if (this.disposed) return
      await this.refresh()
      if (change.op === 'clear') await this.loadHistory()
      if (!quiet) this.tell(response.data.message)
      return response.data
    } catch (error) { this.error(error); void this.refresh() }
    finally { if (!control) this.set({ busy: false }) }
  }

  stream = ({ id, text }: { id: string; text: string }) => {
    if (this.request?.pending.id !== id) return
    this.request.pending = { ...this.request.pending, answer: text }
    if (this.thread === this.request.thread) this.set({ pending: this.request.pending })
  }
  stop = () => {
    const id = this.request?.pending.id
    if (id) void this.change({ op: 'cancel', id }, undefined, true)
    this.request = undefined
    this.set({ pending: undefined })
  }

  cancelPrivateReply = () => {
    const active = this.suggestion
    if (!active) return
    this.suggestion = undefined
    // A pause, disconnected account or ended call already aborts its turns.
    // There is no persistent change to refresh after cancelling a draft.
    void this.dispatch({ op: 'change', request: { id: geniRequestId(), epoch: active.epoch,
      change: { op: 'cancel', id: active.id } } }).catch(() => {})
  }

  /** Automatic answers stay separate from the composer and never overwrite
   * a private draft the user is editing. */
  privateReply = async (turn: string): Promise<GeniMessage | undefined> => {
    const { view, live, selected } = this.state
    if (!view || !live || displayState(view) !== 'online') return
    const prompt: GeniPrompt = { mode: 'meeting', text: 'Suggest a brief reply.', live, event: this.liveEvent,
      intent: 'reply', selected: this.callSources(), acceptedChecks:this.includedChecks(), turn, id: geniRequestId() }
    this.cancelPrivateReply()
    const request = this.suggestion = { id: prompt.id, epoch: view.epoch }
    try {
      const result = await this.dispatch({ op: 'ask', prompt, epoch: view.epoch })
      if (this.suggestion === request && result.op === 'ask' && !this.disposed && this.state.live === live &&
          this.state.selected === selected && this.state.view?.epoch === view.epoch) return result.data
    } catch (error) {
      if (this.suggestion === request) throw error
    } finally {
      if (this.suggestion === request) this.suggestion = undefined
    }
  }

  ask = async (text: string, details: LivePrompt = {}): Promise<GeniMessage | undefined> => {
    const { view, mode, live, after, event } = this.state
    if (!view || view.paused || this.state.offline || !text.trim()) return
    if (this.request) { this.error('Wait for the current answer or stop it.'); return }
    const thread = this.thread
    const foreground = !!this.navigate && !details.checkAgent && !details.intent && !details.session && !details.turn && !details.image
    const screen = foreground ? this.screen() : undefined
    const prompt: GeniPrompt = { id: geniRequestId(), mode, text: text.trim(), ...details, ...(screen ? {screen} : {}),
      ...(mode === 'meeting' ? { live, after, event: live ? this.liveEvent : event,
        selected: (live || after) && !details.checkAgent ? this.callSources() : undefined,
        acceptedChecks: (live || after) && !details.checkAgent ? this.includedChecks() : undefined } : {}) }
    const restore = !details.checkAgent && !details.choiceOf && this.state.draft.trim() === text.trim()
    if (restore) this.setDraft('')
    this.request = { thread, pending: { id: prompt.id, text, answer: '' } }
    const stack = foreground || this.page.page === 'meeting-list' ? this.state.stack : [home]
    this.set({ stack, pending: this.request.pending, notice: undefined, error: undefined })
    try {
      const response = await this.dispatch({ op: 'ask', epoch: view.epoch, prompt })
      if (response.op !== 'ask' || this.disposed || this.request?.pending.id !== prompt.id || this.state.view?.epoch !== view.epoch) return
      // A snapshot started before this reply can include new messages
      // from another device but lack ours. Reconcile from the owner once.
      const racing = this.thread === thread && this.loadingHistory === this.historyRead
      const question: GeniMessage = { id: prompt.id, at: view.now, role: 'user', text, phase: response.data.phase }
      const rows = [...(this.chats.get(thread) ?? [])]
      if (!rows.some(m => m.id === response.data.id)) rows.push(question, response.data)
      this.chats.set(thread, rows.slice(-60))
      if (this.thread === thread) this.set({ messages: this.chats.get(thread)!, pending: undefined })
      if (details.checkAgent || details.brief) await this.refresh()
      if (racing) void this.loadHistory()
      // A tool response belongs to the initiating surface. History, background
      // jobs and a reply arriving after the user moved on cannot navigate.
      if (response.data.calendar?.open && this.calendar && this.thread === thread && this.state.stack === stack &&
        !this.state.busy && !this.state.offline && this.state.view?.epoch === response.data.epoch) {
        this.openCalendar(response.data.calendar.route)
        return response.data
      }
      if (foreground && this.thread === thread && this.state.stack === stack && this.screen() === screen &&
          this.navigate && !this.state.offline && !this.state.view?.paused && !this.state.busy) {
        const { ui, place, proposals = [], epoch } = response.data
        if (ui && !validUI(ui)) return response.data
        if (ui?.action === 'back') this.back()
        else if (ui?.action === 'open') this.show(ui.screen,ui.draft)
        else if (place === 'todo' && response.data.openWork && this.state.view?.todos.some(t =>
          t.workId === response.data.openWork || t.task === response.data.openWork)) this.navigate('todo',response.data.openWork)
        else if (place === 'inbox' && response.data.inbox && this.state.view?.team?.some(m => m.id === response.data.inbox))
          this.navigate('inbox',response.data.inbox)
        else if (place && !proposals.length) this.show(place)
        else if (proposals.length === 1 && proposals[0].kind === 'open') {
          const { id } = proposals[0]
          if (this.state.view?.sessions.some(s => s.id === id && s.online && !s.accountChanged)) this.navigate('session', id)
        } else if (ui?.action === 'review' && proposals.length === 1) this.review(proposals[0],epoch)
      }
      return response.data
    } catch (error) {
      if (this.request?.pending.id !== prompt.id) return
      if (restore && !this.drafts.get(thread)) {
        if (this.thread === thread) this.setDraft(text)
        else this.drafts.set(thread, text)
      }
      this.error(error)
      if (details.choiceOf && this.thread === thread && !this.disposed) void this.loadHistory()
    } finally {
      if (this.request?.pending.id === prompt.id) {
        this.request = undefined
        this.set({ pending: undefined })
      }
    }
  }

  addAccount = async (agent: ProfileAgent, name?: string, directory?: string) => {
    const { view } = this.state
    if (!view?.profiles || this.state.busy) return
    const result = await this.change({ op: 'profile-add', name: name?.trim() || nextAccountName(view.profiles, agent), agent, directory },
      view.epoch, !directory)
    if (!result?.id || this.disposed || this.state.offline || this.state.view?.context !== view.context) return
    if (directory) { await this.refresh(true); return result.id }
    // Open the provider's own login only for the new, isolated profile.
    if (this.state.view?.profiles?.some(p => p.id === result.id && p.agent === agent))
      await this.change({ op: 'profile-signin', id: result.id })
    return result.id
  }

  planGoal = (id: string) => {
    const { view, mode } = this.state
    if (mode !== 'agents' || !view?.goal || view.goal.id !== id) return
    return this.ask('Plan next steps for “' + view.goal.title + '” and draft any useful handoffs for review.', { intent: 'goal', goalId: id })
  }

  saveGoal = async (previous: string | undefined, title: string | undefined, ids: string[], plan = false) => {
    const { view, mode } = this.state
    if (!view || view.paused || mode !== 'agents') return
    if (previous !== view.goal?.id) return this.error('The goal changed. Open it again.')
    const page = this.page
    const sources = view.sessions.filter(s => ids.includes(s.id)).map(geniTarget)
    if (sources.length !== ids.length) return this.error('A session changed. Choose available sessions.')
    const result = await this.change({ op: 'goal', previous, title, sources }, view.epoch, plan)
    if (this.disposed || !result || this.page !== page || this.state.view?.context !== view.context) return
    this.home()
    if (plan && result.id) await this.planGoal(result.id)
  }

  messageSession = (ids: string[]) => {
    const targets = this.state.view?.sessions.filter(s => s.online && s.send && ids.includes(s.id)) ?? []
    if (!targets.length) { this.error('No linked agent is available for messages.'); return }
    if (targets.length === 1) {
      this.review({ kind: 'session', decision: { ...geniTarget(targets[0]), action: 'send', text: '' } })
    } else this.push({ page: 'pick', action: 'message', ids })
  }

  review = (proposal: GeniProposal, epoch?: string) => {
    if (epoch && epoch !== this.state.view?.epoch) { this.error('This suggestion expired. Request a fresh one.'); return }
    if (proposal.kind === 'call') this.push({ page: 'delegate', call: proposal.call })
    else if (proposal.kind === 'meeting') {
      const { id, version, draft } = proposal
      if (id && !this.state.view?.events.some(e => e.id === id && e.version === version)) {
        this.error('The meeting changed. Open it to review the latest details.')
        return
      }
      if (this.calendar) this.openCalendar({mode:id?'edit':'new',event:id,version,draft})
      else this.push({ page: 'event', draft, id })
    }
    else this.push({ page: 'review', proposal, epoch: epoch ?? this.state.view?.epoch ?? '' })
  }
  habit = (habit: import('./geni-memory').GeniHabit) => {
    const action = this.state.view?.memory?.habits.find(h => h.id === habit.id)?.action
    if (action?.kind === 'call') this.push({ page: 'delegate', call: action.call, edit: action.edit })
    if (action?.kind === 'skill') this.push({ page: 'skill', name: action.name, instructions: action.instructions })
  }
  chooseReply = (row:GeniMessage, label:string) => {
    const last = this.state.messages.at(-1)
    if (last?.id !== row.id || !last.quickReplies?.includes(label) || this.state.pending || this.state.mode !== 'agents') return
    return this.ask(label,{choiceOf:row.id})
  }
  answerSchedule = (row:GeniMessage, confirm:boolean) => {
    if (this.state.messages.at(-1)?.id !== row.id || !row.confirmSchedule || this.state.pending || this.state.mode !== 'agents') return
    return this.ask(confirm ? 'Confirm' : 'Cancel',{answerTo:row.id})
  }
  reschedule = (job: import('./geni').GeniJob) => {
    const view = this.state.view
    if (!view || job.finished) return
    if (job.call.team) {
      this.show('todo')
      return
    }
    const when = job.due > view.now ? job.due : Math.ceil((view.now + 600_000) / 900_000) * 900_000
    this.push({ page: 'delegate', edit: { id: job.id, version: job.version }, call: { ...job.call, when } })
  }
  run = (text: string, details: LivePrompt = {}): Promise<GeniMessage | undefined> | undefined => {
    if (this.state.view?.paused || this.state.offline) return
    if (!details.intent && !details.skill && !details.image && !details.session && /^(?:please )?pause (?:geni|the assistant)$/i.test(text.trim())) {
      this.setDraft('')
      void this.change({op:'pause', paused:true})
      return
    }
    if (!text.trim().startsWith('/')) {
      if (this.state.mode === 'agents' && this.state.view?.checks && !details.intent && !details.skill && !details.session) {
        const request = text.trim().toLowerCase().replace(/^(?:please |can you )+/, '').replace(/[.!?]+$/, '')
        if (/^(check|review|finish|complete|work (?:through|on)|manage|stop checking) (my |the |our )?(to[ -]?dos?|tasks?)( list)?( (every hour|hourly|daily|every day|each day))?$/.test(request)) {
          const frequency = request.startsWith('stop') ? 'off' : request.includes('hour') ? 'hourly' :
            request.includes('day') || request.includes('daily') ? 'daily' : undefined
          if (this.state.draft.trim() === text.trim()) this.setDraft('')
          this.push({ page: 'checks', frequency })
          return
        }
      }
      const goal = this.state.mode === 'agents' && this.state.view?.goal !== undefined &&
        /^(?:my goal is|set (?:a |the )?goal(?: to)?)\s+(.+)$/i.exec(text.trim())
      if (goal && !details.image && !details.session && !details.intent) {
        if (this.state.draft.trim() === text.trim()) this.setDraft('')
        this.push({ page: 'goal', initial: goal[1] })
        return
      }
      const memory = this.state.view?.memory
      const teach = memory && !details.image && /^(?:please\s+)?remember (?:that )?(.+)$/i.exec(text.trim())
      if (teach && !text.trim().endsWith('?')) {
        this.setDraft('')
        this.push({ page: 'memory', initial: teach[1] })
        return
      }
      if (memory && /^(?:(?:what (?:do you (?:know|remember)|have you learned) about me)|(?:show|review) (?:my )?(?:habits|preferences))\??$/i.test(text.trim())) {
        this.setDraft('')
        this.push({ page: 'memory' })
        return
      }
      return this.ask(text, details)
    }
    const view = this.state.view
    if (!view) return
    const [slug, ...rest] = text.trim().split(/\s+/)
    const key = safeSkillKey(slug.slice(1))
    const item = shortcutItems(this.state).find(row => row.key === key)
    if (!item) { this.error('Choose a skill from the slash menu.'); return }
    const args = rest.join(' ')
    if (item.id) {
      if (!args && item.description.includes('{input}')) {
        this.setDraft('/' + key + ' ')
        this.tell('Add a detail after /' + key + '.')
        return
      }
      return this.ask(text, { ...details, skill: item.id })
    }
    if (this.state.draft.trim().startsWith('/')) this.setDraft('')
    const sources = this.state.mode === 'meeting' ? view.events.find(e => e.id === this.state.event)?.sources ?? [] : []
    const go = (page: GeniPage) => this.push(page)
    if (teamShortcuts.some(([slug]) => slug === key)) return this.ask(text, details)
    if (key === 'schedule-agent' && view.work && this.state.mode === 'agents' && !inboxIntent(args)) return this.ask(text,details)
    if (key === 'inbox' || key === 'schedule-agent' && inboxIntent(args)) {
      const call = inboxCall(view, args, key === 'schedule-agent')
      if (typeof call === 'string') { this.setDraft(text); this.error(call) }
      else go({ page: 'delegate', call })
      return
    }
    const ask = (words: string, intent?: GeniPrompt['intent']) => this.ask([words, args].filter(Boolean).join(' '), { ...details, intent })
    switch (key) {
      case 'pause': void this.change({op:'pause', paused:true}); break
      case 'settings': go({page:'settings'}); break
      case 'activity': go({page:'activity'}); break
      case 'meetings':
        this.mode('meeting')
        if (this.calendar && !this.state.live && !this.state.after) this.openCalendar({mode:'agenda'})
        else go({page:'meeting-list'})
        break
      case 'models': go({ page: 'models' }); break
      case 'checks': go({ page: 'checks' }); break
      case 'calls': go({ page: 'calls' }); break
      case 'goal': go({ page: 'goal', initial: args || undefined }); break
      case 'updates': {
        if (details.image) { this.error('Remove the screenshot to read agent updates.'); return }
        // A filter such as a project called “Urgent” is a literal search,
        // even when the same word in a chat could request prioritization.
        // Older desktops can interpret filters as AI questions. In that
        // case show the matching sessions directly on the paired phone.
        if (!view.presence && args) {
          const scope = this.state.mode === 'meeting' && this.state.event ? view.sessions.filter(s => sources.includes(s.id)) : view.sessions
          go({ page: 'pick', action: 'review', ids: updateScope('Get updates from ' + args, scope).map(s => s.id) })
          return
        }
        return ask(args ? 'Get updates from' : 'Get updates', view.presence ? 'updates' : undefined)
      }
      case 'agenda': return ask('Prepare a short agenda with the decisions we need and the evidence for each.')
      case 'risks': return ask('Which blockers and open questions should I raise in this meeting?')
      case 'recap': return ask('Catch me up on this discussion.', 'recap')
      case 'reply': return ask('Suggest a private reply.', 'reply')
      case 'compare': return ask('Compare the decisions here with linked agent work and identify gaps.', 'impact')
      case 'usage': go({ page: 'usage' }); break
      case 'decisions': go({ page: 'decisions' }); break
      case 'memory': go({ page: 'memory' }); break
      case 'remember': go({ page: 'memory', initial: args }); break
      case 'skills': return this.ask('Which skills can I use?', details)
      case 'create': go({ page: 'skill', name: args }); break
      case 'schedule-agent': go({ page: 'delegate', call: { ...suggestedCall(args ? 'custom' : 'release', view, sources, args), timing: 'once' } }); break
      case 'delegate': go({ page: 'delegate', call: suggestedCall(view.sessions.length || sources.length ? 'release' : 'custom', view, sources) }); break
      case 'task': go({ page: 'delegate', call: suggestedCall('custom', view, [], args) }); break
      case 'prepare': {
        this.meeting()
        const draft = meetingDraft(view.now, false, args)
        if (this.calendar) this.openCalendar({mode:'new',draft})
        else go({page:'event',draft})
        break
      }
      case 'schedule': {
        this.meeting()
        const draft = meetingDraft(view.now, true, args)
        const usual = view.memory?.enabled && view.memory.defaultMeeting
        if (usual) {
          draft.minutes = usual.minutes
          if (view.calendars.some(c => c.connected && !c.agent && c.id === usual.calendar)) draft.calendar = usual.calendar
        }
        if (this.calendar) this.openCalendar({mode:'new',draft})
        else go({page:'event',draft})
        break
      }
    }
  }

  private attachment?: object
  attach(): () => void {
    const attachment = this.attachment = {}
    this.disposed = false
    return () => {
      // A React strict-mode remount can reuse the same client immediately.
      void Promise.resolve().then(() => {
        if (this.attachment === attachment) this.dispose()
      })
    }
  }

  dispose(): void {
    this.cancelPrivateReply()
    this.disposed = true
    this.listeners.clear()
    this.reconnect = undefined
    this.chats.clear()
    this.drafts.clear()
    clearTimeout(this.toast)
  }
}
