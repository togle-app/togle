import { serviceRequest, type ServiceCheck } from '@shared/agent-request'
import { calendarSource, calendarWorker, checkError, checkRange, checkTimeout, dueCalendar, finishCalendar,
  pendingCalendar, type AgentCalendar } from './agent-calendar'
import { calendarReply, inboxReply, InvalidCheck } from './agent-reply'
import { teamInstructions, teamCall, type TeamAgent } from '@shared/geni-team'
import { finishDiscussion, instructions as discuss, nativeIdentity, receiveReport, startDiscussion, type Question } from './work'
import { setupSkill } from './skills'
import { learnRun, scheduleReviewed } from './learning'
import { geniError, geniJobTitle, geniShort, geniWorkerName, type GeniCall, type GeniEvidence, type GeniFinding,
  type GeniJob, type GeniResult, type GeniSession, type GeniSnapshot } from '@shared/geni'
import { callInstructions, capacities, routeCall, recurringAt } from '@shared/geni-logic'
import { RemoteStartUnconfirmed } from '../reach/start-receipts'
import { recordActivity, type GeniData, type GeniStore, type RunRecord, type Schedule } from './store'
import { asData, digest, newId, type Check, type GeniWorkspace } from './workspace'
import { checkCall, requireThat } from './validation'

type Snapshot = Pick<GeniSnapshot, 'sessions' | 'workers' | 'reserve' | 'now' | 'connection' | 'events' | 'assistant'> &
  Partial<Pick<GeniSnapshot, 'todos' | 'team'>>
type CalendarReview = { link: AgentCalendar; automatic: boolean }
type Dispatch = {
  scheduled?: Schedule
  verifyTodo?: (view: Snapshot) => void
  discussion?: { member: TeamAgent; question: Question }
  manualJob?: string
  calendar?: CalendarReview
}
export type JobHost = {
  store: GeniStore
  workspace: Pick<GeniWorkspace, 'start' | 'checkStart' | 'evidence' | 'refreshUsage'>
  view(): Promise<Snapshot>
  now(): number
  check(owner?: string): Check
  reason(): string | undefined
  account?(): string
}
// Legacy work without a binding keeps its previous visibility. Profile-backed
// results require both the owning Geni account and the exact current CLI scope.
export function reportAllowed(data: GeniData, account: string | undefined, run: RunRecord, workers: Snapshot['workers']) {
  if (!run.teamId && !run.rpc) return true
  if (account !== run.account || !workers.some(w => w.id === run.worker && w.scope === run.scope &&
    !w.accountChanged && w.login?.state !== 'signed-out')) return false
  return !run.teamId || !!account && !!data.teams?.[account]?.some(m => m.id === run.teamId && m.scope === run.scope)
}

const MAX_DELAY = 60_000
const MINUTE = 60_000
const running = (run: RunRecord) => ['sending', 'working', 'waiting'].includes(run.status)
const privateError = (error: unknown) => asData(geniError(error), 240)
// Reordering the same source selection does not change the investigation.
// Preserve the original order on the run itself for numbered worker findings.
const inputId = (sources: GeniSession[]) => digest(sources.map(s => [s.id, s.version]).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0))
const taskKey = (call: GeniCall) => digest(call.kind, call.target, Object.entries(call.scopes!).sort(),
  call.team?.id || call.instructions?.trim() || '', [...call.sources].sort())

/** A worker can take time to appear in the next device report. Count
 * accepted starts during that gap so equal allowances favor the lighter
 * workload, including across two workers billing the same account. */
function withPending(view: Snapshot, runs: RunRecord[], except?: string): Snapshot {
  const visible = new Set(view.sessions.map(s => s.id))
  const pending = new Map<string, number>()
  for (const run of runs) {
    if (run.id === except || run.session && visible.has(run.session)) continue
    if (run.status !== 'sending' && !(running(run) && view.now - run.at < 2 * MINUTE)) continue
    pending.set(run.worker, (pending.get(run.worker) ?? 0) + 1)
  }
  if (!pending.size) return view
  return { ...view, workers: view.workers.map(w => ({ ...w, busy: w.busy + (pending.get(w.id) ?? 0) })) }
}
const clean = (value: unknown, size: number) => typeof value === 'string' ?
  geniShort(asData(value, size * 2).replace(/[\w.+-]+@[\w.-]+\.[a-z]{2,}/ig, '[email]'), size) : ''

/** Worker output is evidence only. No tool, URL or action is executed from a report. */
export function readResult(run: Pick<RunRecord, 'kind' | 'sources' | 'teamId' | 'rpc'> & {id?:string}, evidence: GeniEvidence, identities?: Map<GeniFinding,string>):
  { result: string; findings?: GeniFinding[]; reviewedService?: boolean; invalid?: true; retryable?: boolean } {
  if (evidence.kind !== 'agent') return { result: 'No final reply was shared. Check the session.', ...(run.rpc ? { invalid:true } : {}) }
  if (run.kind === 'custom') return { result: geniShort(evidence.text, 1600) }
  const mail = run.kind === 'inbox'
  try {
    // Legacy arrays are accepted only for work already dispatched by older versions.
    const data: unknown = run.rpc ? inboxReply(run.id!, evidence) : JSON.parse(evidence.text.trim().replace(/^```(?:json)?\s*/i, '').replace(/\s*```$/, ''))
    if (Array.isArray(data)) {
      const findings: GeniFinding[] = []
      for (const item of data.slice(0, mail ? 5 : 3)) {
        if (!item || typeof item !== 'object') continue
        const title = clean(item.title, 120)
        const next = clean(item.next, 480)
        if (!title || !next) continue
        const source = Number.isSafeInteger(item.source) ? run.sources[item.source - 1] : undefined
        const finding: GeniFinding = { title, next, urgent: item.urgent === true }
        if (mail) {
          const native = run.teamId && nativeIdentity(item)
          if (native) identities?.set(finding,native)
          finding.sender = clean(item.sender, 80)
          finding.due = clean(item.due, 80)
          finding.draft = clean(item.draft, 700)
        } else if (source) finding.source = source
        findings.push(finding)
      }
      const service = run.teamId ? { reviewedService: true } : {}
      if (!data.length) return { ...service, result: mail ? 'The worker reported no open decisions.' : 'The worker reported no gaps.' }
      findings.sort((a, b) => Number(b.urgent) - Number(a.urgent))
      if (findings.length) return { ...service, result: findings.map(f => f.title).join(' · '), findings }
    }
  } catch (error) {
    if (error instanceof InvalidCheck) return { result: error.message, invalid: true, retryable: error.retryable }
    // Some older workers answer in prose. Never retain an unstructured inbox dump.
  }
  if (run.rpc) return { result: 'No usable inbox report was returned. Check the MCP sign-in.', invalid: true }
  if (run.teamId) return { result: 'No structured report. Check the service sign-in in this CLI profile and try again.' }
  return { result: mail ? 'No structured inbox summary was returned. Check access on the work agent.' : geniShort(evidence.text, 900) }
}

function consume(job: Schedule, now: number, last: NonNullable<GeniJob['last']>): void {
  if (job.call.timing === 'weekdays' || job.call.timing === 'daily') job.due = recurringAt(job.call.when!, now, job.call.timing)
  else job.finished = true
  if (last.status === 'skipped') job.misses = (job.misses ?? 0) + 1
  else if (last.status === 'reused' || last.status === 'started') delete job.misses
  job.last = last
  ++job.version
}

export function skipDue(state: GeniData, now: number, reason: string): void {
  for (const job of state.jobs) {
    if (job.paused || job.finished || job.due > now) continue
    consume(job, now, { at: now, status: 'skipped', detail: reason })
    recordActivity(state, now, 'Skipped ' + geniJobTitle(job.call), reason)
  }
}

function reviewed(call: GeniCall, view: Snapshot, scheduled: boolean, calendar?: CalendarReview) {
  if (calendar) {
    const worker = calendarWorker(calendar.link,view.workers)
    requireThat(worker?.online && worker.start && worker.id === call.target, 'Review the calendar profile and its working folder.')
    const choice = capacities(view).find(c => c.worker === worker)
    requireThat(choice && !choice.limited, 'This profile is at its reserve or plan limit.')
    requireThat(!calendar.automatic || choice.automatic &&
      !view.team?.some(m => m.worker === worker.id && m.scope === worker.scope && m.billing === 'api'),
      'Automatic checks need a current subscription allowance.')
    return { sources: [], route: { choice, reason: undefined } }
  }
  if (call.team) {
    const member = view.team?.find(m => m.id === call.team!.id && m.role === call.team!.role)
    requireThat(member && member.worker === call.target && member.scope === call.scopes?.[call.target],
      'The team or profile changed. Review this agent again.')
    requireThat(call.timing === 'now' || member.billing === 'subscription',
      'This profile needs a separate review for each check.')
  }
  const sources = call.sources.map(id => {
    const source = view.sessions.find(s => s.id === id)
    requireThat(source?.online, 'A selected session is unavailable. Check the source device.')
    requireThat(scheduled || source.version === call.sourceVersions?.[id], 'A source changed. Review its current status.')
    return source
  })
  const choices = call.target === 'auto' ? call.candidates! : [call.target]
  const workers = view.workers.filter(w => choices.includes(w.id) && w.scope === call.scopes?.[w.id])
  if (!scheduled) requireThat(choices.length === workers.length, 'A worker or its folder changed. Review the call again.')
  requireThat(workers.length, 'The approved agent or project is unavailable.')
  if (call.event) requireThat(view.events.some(e => e.id === call.event && !e.cancelled && !e.endedAt && !e.past),
    'The linked meeting has ended or is no longer available.')
  const allowed = new Set(workers)
  const scoped = { ...view, workers: view.workers.map(w => allowed.has(w) ? w : { ...w, start: false }) }
  const route = routeCall(scoped, call, !scheduled && call.timing !== 'now')
  return { sources, route }
}

function alreadyStarted(runs: RunRecord[], key: string, input: string, call: GeniCall, view: Snapshot, manual = false): RunRecord | undefined {
  return runs.find(run => {
    if (run.key !== key || run.input !== input || run.stale) return false
    if (running(run) || run.status === 'unknown' && !run.seen) return true
    if (manual || run.status !== 'done' || run.kind === 'custom' || run.teamId && !run.reviewedService || !run.ended) return false
    const worker = view.sessions.find(s => s.id === run.session)
    if (!worker?.online || worker.version !== run.workerVersion) return false
    if (run.kind === 'inbox' && call.timing !== 'now') return false
    return view.now - run.ended < (run.kind === 'inbox' ? 2 : 15) * MINUTE
  })
}

export class GeniJobs {
  private checking = new Set<string>()
  private lastLookup = new Map<string, number>()
  constructor(private readonly host: JobHost) {}

  async recover(): Promise<void> {
    const { store, now } = this.host
    const reason = this.host.reason()
    if (!store.data.runs.some(r => r.status === 'sending') && !store.data.jobs.some(j => !j.finished &&
      (j.last?.status === 'pending' || j.due <= now())) && !store.data.jobs.some(j => j.last?.status === 'pending')) return
    await store.update(data => {
      for (const run of data.runs) if (run.status === 'sending') {
        run.status = 'unknown'
        run.result = 'The desktop closed before delivery was confirmed. Check the worker before trying again.'
      }
      for (const job of data.jobs) if (job.last?.status === 'pending')
        job.last = { ...job.last, status: 'skipped', detail: 'Delivery could not be confirmed. Check the worker.' }
      skipDue(data, now(), reason || 'Togle was closed at the scheduled time.')
    })
  }

  async submit(call: GeniCall, check: Check, owner?: string, edit?: { id: string; version: number },
    verifyTodo?: (view: Snapshot) => void): Promise<GeniResult> {
    checkCall(call)
    requireThat(!edit || call.timing !== 'now', 'Choose a future time.')
    if (call.timing === 'now') return this.dispatch(call, check, owner, {verifyTodo})
    await this.host.workspace.refreshUsage()
    const view = await this.host.view()
    const { route } = reviewed(call, view, false)
    requireThat(route.choice && !route.reason, route.reason)
    const job: Schedule = {
      id: newId(), version: 1, owner, call, paused: false,
      due: call.timing === 'weekdays' || call.timing === 'daily' ? recurringAt(call.when!,view.now,call.timing,true) : call.when!
    }
    return this.host.store.update(data => {
      check()
      const now = this.host.now()
      requireThat(call.when! > now && job.due > now, 'Choose a future time.')
      const previous = edit && data.jobs.find(j => j.id === edit.id)
      if (edit) {
        requireThat(previous && previous.version === edit.version && !previous.finished, 'The schedule changed. Review it again.')
        requireThat(previous.call.team?.id === call.team?.id, 'Manage team reviews in Tasks.')
        requireThat(!owner || previous.owner === owner, 'Edit this schedule on its original device.')
      }
      requireThat(previous || data.jobs.filter(j => !j.finished).length < 60, 'Remove a scheduled call first.')
      requireThat(!data.jobs.some(j => j !== previous && !j.finished && j.due === job.due && taskKey(j.call) === taskKey(call)),
      'This call is already scheduled.')
      if (call.team) requireThat(!data.jobs.some(j => j !== previous && !j.finished && j.call.team?.id === call.team!.id),
        'This agent already has a weekday review.')
      scheduleReviewed(data, this.host.account?.(), call, now)
      if (previous) {
        scheduleReviewed(data, this.host.account?.(), previous.call, now)
        Object.assign(previous, { due: job.due, call, version: previous.version + 1 })
        delete previous.misses
        recordActivity(data, now, 'Updated ' + geniJobTitle(call), previous.paused ? 'Still paused' : 'Schedule changed')
        return { message: previous.paused ? 'Schedule updated. Still paused.' : 'Schedule updated.', id: previous.id }
      }
      data.jobs.unshift(job)
      recordActivity(data, now, 'Scheduled ' + geniJobTitle(call), call.timing === 'weekdays' ? 'Every weekday' : call.timing === 'daily' ? 'Daily' : 'Once')
      return { message: 'Job scheduled in Tasks.', id: job.id }
    })
  }

  change(id: string, version: number, action: 'pause' | 'resume' | 'remove', check: Check): Promise<GeniResult> {
    return this.host.store.update(data => {
      check()
      const now = this.host.now()
      const job = data.jobs.find(j => j.id === id)
      requireThat(job && job.version === version, 'The schedule changed. Check the latest time.')
      scheduleReviewed(data, this.host.account?.(), job.call, now)
      if (action === 'remove') data.jobs.splice(data.jobs.indexOf(job), 1)
      else {
        requireThat(!job.finished, 'That call has already ended.')
        job.paused = action === 'pause'
        if (!job.paused && job.due <= now) consume(job, now, { at: now, status: 'skipped', detail: 'This schedule was paused.' })
        ++job.version
      }
      const message = action === 'remove' ? 'Schedule removed' : job.paused ? 'Schedule paused' : job.finished ? 'Missed call skipped' : 'Schedule resumed'
      recordActivity(data, now, message, geniJobTitle(job.call))
      return { message }
    })
  }

  async due(): Promise<void> {
    const { store } = this.host
    const now = this.host.now()
    const jobs = store.data.jobs.filter(j => !j.finished && !j.paused && j.due <= now && !this.checking.has(j.id))
    if (!jobs.length) return
    const reason = this.host.reason()
    if (reason) return store.update(data => skipDue(data, this.host.now(), reason))
    for (const job of jobs) {
      if (this.checking.has(job.id)) continue
      this.checking.add(job.id)
      try {
        requireThat(this.host.now() - job.due <= MAX_DELAY, 'The desktop was asleep or unavailable at the scheduled time.')
        const check = this.host.check(job.owner)
        await this.dispatch(job.call, check, job.owner, {scheduled:job})
      } catch (error) {
        await store.update(data => {
          const current = data.jobs.find(row => row.id === job.id)
          if (!current || current.version !== job.version || current.finished || current.paused) return
          const at = this.host.now()
          const detail = privateError(error)
          consume(current, at, { at, status: 'skipped', detail })
          recordActivity(data, at, 'Skipped ' + geniJobTitle(current.call), detail)
        })
      } finally { this.checking.delete(job.id) }
    }
  }

  chat(member: TeamAgent, question: Question, check: Check, owner?: string) {
    return this.dispatch(teamCall(member),check,owner,{discussion:{member,question}})
  }

  /** A manual check records a run for the reviewed job without advancing
   * its next occurrence, changing its paused flag, or replacing its target. */
  async runNow(id: string, version: number, check: Check, owner?: string) {
    const current = () => this.host.store.data.jobs.find(j => j.id === id && j.version === version && !j.finished)
    const job = current()
    requireThat(job, 'Choose the current schedule on its managing desktop.')
    // A paired client may trigger the exact reviewed job, never replace its worker,
    // project or sources. Revoking the original phone also invalidates its job.
    const authorized = job.owner ? this.host.check(job.owner) : check
    authorized()
    const source = job.call
    requireThat(source.target !== 'auto' || source.kind === 'release', 'Select the approved worker first.')
    const view = await this.host.view()
    const call = {...source, timing:'now' as const, when:undefined, sourceVersions:Object.fromEntries(source.sources.map(s =>
      [s, view.sessions.find(row => row.id === s)?.version])) } as GeniCall
    requireThat(call.sources.every(s => call.sourceVersions?.[s]), 'Review the current sources before running this job.')
    const guard = () => { check(); authorized(); requireThat(current(),'The schedule changed. Review the job again.') }
    guard()
    return this.dispatch(call,guard,owner,{manualJob:id})
  }

  async calendar(link: AgentCalendar, check: Check, owner?: string, automatic = false): Promise<GeniResult> {
    const {store} = this.host
    const guard = () => {
      check()
      const current = calendarSource(store.data,link.account,link.id)
      requireThat(this.host.account?.() === link.account && current && (!automatic || current.automatic),
        'Review this calendar connection again.')
    }
    guard()
    const call: GeniCall = {kind:'inbox', target:link.worker, scopes:{[link.worker]:link.scope}, sources:[], timing:'now'}
    try {
      return await this.dispatch(call, guard, owner, {calendar:{link,automatic}})
    } catch (error) {
      await store.update(data => {
        const current = calendarSource(data, link.account, link.id)
        if (!current || current.run || current.attempted !== link.attempted) return
        current.attempted = this.host.now()
        current.error = checkError(error)
      })
      throw error
    }
  }

  async monitor(account: string) {
    for (const link of this.host.store.data.agentCalendars ?? []) {
      if (link.account !== account || !dueCalendar(link,this.host.now()) || this.checking.has(link.id)) continue
      this.checking.add(link.id)
      try { await this.calendar(link,this.host.check(),undefined,true) }
      catch { /* the failed check is shown in Calendars */ }
      finally { this.checking.delete(link.id) }
    }
  }

  private async dispatch(call: GeniCall, check: Check, owner?: string,
    {scheduled, verifyTodo, discussion, manualJob, calendar}: Dispatch = {}): Promise<GeniResult> {
    const { store, workspace } = this.host
    check()
    await workspace.refreshUsage(true)
    const view = await this.host.view()
    check()
    const { sources } = reviewed(call, view, !!scheduled, calendar)
    verifyTodo?.(view)
    const id = newId()
    const rpc: ServiceCheck | undefined = calendar ? checkRange(calendar.link,view.now) :
      !discussion && call.kind === 'inbox' ? {method:'inbox.list'} : undefined
    const key = calendar ? digest('calendar',calendar.link.id) : discussion ? digest('discussion',id) :
      rpc ? digest('inbox',this.host.account?.(),taskKey(call)) : taskKey(call)
    const input = inputId(sources)
    const title = calendar ? 'Calendar check' : geniJobTitle(call)
    // Atomically claim a scheduled occurrence or reuse an existing dispatch.
    const claim = await store.update(data => {
      check()
      const job = scheduled && data.jobs.find(j => j.id === scheduled.id)
      const at = this.host.now()
      if (scheduled) {
        requireThat(job && !job.paused && !job.finished && job.version === scheduled.version, 'Schedule changed.')
        requireThat(at - job.due <= MAX_DELAY, 'The worker was unavailable at the scheduled time.')
      }
      const link = calendar && calendarSource(data,calendar.link.account,calendar.link.id)
      if (calendar) {
        requireThat(link, 'This calendar was disconnected.')
        if (link.run) return { message:'This calendar check is already running.', reused:true }
        requireThat(!calendar.automatic || dueCalendar(link,at), 'Calendar check no longer due.')
      }
      const existing = !calendar && alreadyStarted(data.runs, key, input, call, view, !!manualJob)
      if (existing) {
        if (existing.status === 'unknown') throw new Error('The last delivery is unconfirmed. Check the worker and mark the report reviewed first.')
        if (job) consume(job, at, { at, status: 'reused', detail: 'Existing check on ' + existing.host, run: existing.id })
        data.reused++
        recordActivity(data, at, 'Reused ' + title, existing.agent + ' · ' + existing.host, { run: existing.id, session: existing.session })
        return { message: running(existing) ? 'This check is already running.' : 'Reused the recent report.', id: existing.id,
          session: existing.session, reused: true }
      }
      const { route } = reviewed(call, withPending(view, data.runs), !!scheduled, calendar)
      requireThat(route.choice && !route.reason, route.reason)
      requireThat(data.runs.filter(running).length < 40, 'Review active calls before starting another.')
      const worker = route.choice.worker
      const run: RunRecord = { id, key, input, account: this.host.account?.(), scope: worker.scope, at, owner, title, agent: worker.name, worker: worker.id, host: worker.host,
        teamId: call.team?.id, rpc,
        status: 'sending', job: job?.id ?? manualJob, kind: call.kind, sources: call.sources,
        completeTitle: call.kind === 'custom' && title === call.instructions?.trim() || undefined }
      if (link) {
        link.run = id
        link.attempted = at
        delete link.error
      }
      if (discussion) startDiscussion(data,run,discussion.question)
      data.runs.unshift(run)
      if (job) consume(job, at, { at, status: 'pending', detail: 'Confirming delivery', run: id })
      return { worker }
    })
    if (!claim.worker) return claim
    const { worker } = claim
    let session: string
    let attempted = false
    try {
      const guard = () => {
        check()
        requireThat(!scheduled || store.data.jobs.some(job => job.id === scheduled.id && !job.paused && job.last?.run === id),
          'The schedule changed before dispatch.')
      }
      guard()
      // Disk and permission checks can take time. Compare against the exact
      // source versions and the current account budget just before dispatch.
      const latest = await this.host.view()
      verifyTodo?.(latest)
      const current = reviewed(call, withPending(latest, store.data.runs, id), !!scheduled, calendar)
      requireThat(inputId(current.sources) === input, 'A source changed while preparing the call.')
      requireThat(!current.route.reason && current.route.choice?.worker.id === worker.id, current.route.reason || 'The recommended agent changed. Review the call again.')
      guard()
      attempted = true
      const instructions = discussion ? discuss(store.data,this.host.account!(),discussion.question,discussion.member) :
        rpc?.method === 'calendar.list' ? serviceRequest(id, rpc) :
        call.team ? teamInstructions(call.team.role, setupSkill(call.team.role).review!, id) : callInstructions(call, sources, id)
      const background = call.kind === 'inbox'
      session = await workspace.start(worker, title, instructions, id, guard, view.assistant, !!verifyTodo || background, background)
    } catch (error) {
      const unknown = error instanceof RemoteStartUnconfirmed
      const detail = unknown ? 'Waiting for the host to confirm delivery. Check the worker before retrying.' : privateError(error)
      await store.update(data => {
        const run = data.runs.find(r => r.id === id)!
        run.status = unknown ? 'unknown' : 'failed'
        run.result = detail
        run.ended = this.host.now()
        if (!attempted) run.seen = true
        if (calendar && !pendingCalendar(data,run)) run.seen = true
        if (calendar && !unknown) {
          run.result = checkError(error)
          finishCalendar(data,run)
        }
        if (discussion && !unknown) finishDiscussion(data,run,run.ended)
        const job = data.jobs.find(j => j.last?.run === id)
        if (job) { job.misses = (job.misses ?? 0) + 1; job.last = { at: run.ended, status: 'skipped', detail, run: id } }
        recordActivity(data, run.ended, unknown ? 'Unconfirmed delivery' : 'Couldn’t start ' + title, detail, { run: id })
      })
      throw new Error(detail)
    }
    await store.update(data => {
      const run = data.runs.find(r => r.id === id)!
      run.session = session
      if (calendar && !pendingCalendar(data,run)) {
        run.status = 'stopped'
        run.seen = true
        return
      }
      run.status = 'working'
      const job = data.jobs.find(j => j.last?.run === id)
      if (job) { delete job.misses; job.last = { at: run.at, status: 'started', detail: geniWorkerName(worker), run: id } }
      if (!calendar) recordActivity(data, this.host.now(), 'Delegated ' + title, geniWorkerName(worker), { run: id, session })
    })
    if (calendar) return {message: 'Checking the calendar on ' + geniWorkerName(worker) + '.'}
    return { message: 'Started on ' + geniWorkerName(worker) + '.', id, session }
  }

  async reconcile(view: Snapshot): Promise<void> {
    const runs = this.host.store.data.runs.filter(r => r.status !== 'sending' && (running(r) || r.status === 'unknown' && !r.seen ||
      !r.stale && r.status === 'done' && !r.seen))
    for (const run of runs) {
      if (this.host.reason() || this.checking.has(run.id)) continue
      this.checking.add(run.id)
      try { await this.collect(run, view) } finally { this.checking.delete(run.id) }
    }
  }

  private async collect(run: RunRecord, view: Snapshot): Promise<void> {
    const { workspace, store } = this.host
    const now = this.host.now()
    const worker = view.workers.find(w => w.id === run.worker)
    const calendar = run.rpc?.method === 'calendar.list' ? run.rpc : undefined
    const current = calendar && pendingCalendar(store.data,run)
    if (calendar && (!current || this.host.account?.() !== run.account)) return
    if (current && now - run.at >= checkTimeout) {
      await store.update(data => {
        const saved = data.runs.find(r => r.id === run.id)
        const link = saved && pendingCalendar(data,saved)
        if (!link || !saved) return
        link.automatic = false
        saved.status = 'failed'
        saved.ended = now
        saved.result = 'The calendar check timed out. Check the agent before retrying.'
        finishCalendar(data,saved)
      })
      return
    }
    const valid = (workers = view.workers) => (!calendar || !!pendingCalendar(store.data,run)) &&
      reportAllowed(store.data, this.host.account?.(), run, workers)
    if (!valid()) return
    if (run.status === 'unknown') {
      if (!worker?.online || !this.canProbe(run.id, 60_000)) return
      const session = await workspace.checkStart(worker, run.id).catch(() => undefined)
      if (!session) return
      await store.update(data => {
        const saved = data.runs.find(r => r.id === run.id)
        if (!saved || saved.status !== 'unknown' || !valid()) return
        saved.status = 'working'
        saved.session = session
        saved.result = undefined
        saved.ended = undefined
        const job = data.jobs.find(j => j.last?.run === saved.id)
        if (job) { delete job.misses; job.last = { at: saved.at, status: 'started', detail: geniWorkerName(worker), run: saved.id } }
        recordActivity(data, now, 'Delivery confirmed', saved.title, { session, run: run.id })
      })
      return
    }
    const session = view.sessions.find(s => s.id === run.session)
    if (!session?.online) return
    const sources = run.sources.map(id => view.sessions.find(s => s.id === id))
    const stale = run.sources.length > 0 && (sources.some(s => !s) || inputId(sources as GeniSession[]) !== run.input)
    const identities = new Map<GeniFinding,string>()
    const update = async (patch: Partial<RunRecord>, {answer, page, stopChecks}: {
      answer?: GeniEvidence; page?: ReturnType<typeof calendarReply>; stopChecks?: boolean
    } = {}) => {
      await store.update(data => {
        const saved = data.runs.find(r => r.id === run.id)
        if (!saved || saved.status !== run.status || !valid()) return
        Object.assign(saved, patch)
        if (stopChecks) {
          const link = pendingCalendar(data, saved)
          if (link) link.automatic = false
          // Only pause the schedule that actually produced this reply. A
          // manual check or a new schedule must not change an unrelated job.
          const job = data.jobs.find(j => j.id === saved.job && j.last?.run === saved.id)
          if (job && !job.paused && !job.finished && saved.key === digest('inbox',saved.account,taskKey(job.call))) {
            job.paused = true
            ++job.version
            recordActivity(data, now, 'Schedule paused', 'Review the MCP connection before resuming.', {run:saved.id})
          }
        }
        if (calendar) {
          if (patch.ended) finishCalendar(data, saved, page)
          return
        }
        if (patch.ended && saved.discussion) finishDiscussion(data,saved,now,answer)
        else if (patch.status === 'done' && saved.teamId) receiveReport(data,saved,now,identities)
        if (patch.status === 'done' && !saved.teamId) learnRun(data, saved, now)
        if (patch.ended) recordActivity(data, patch.ended, run.title, patch.status === 'done' ? 'Report ready' : session.status,
          { run: run.id, session: session.id })
      })
    }
    if (run.status === 'done') {
      if (stale || session.version !== run.workerVersion) await update({ stale: true })
      return
    }
    if (session.state === 'waiting' || session.state === 'working') {
      if (run.status !== session.state) await update({ status: session.state })
      return
    }
    if (session.state === 'failed' || session.state === 'stopped') {
      await update({ status: session.state, result: run.kind === 'inbox' ? session.status : asData(session.line || session.status, 500), ended: now })
      return
    }
    if (!this.canProbe(run.id, 5_000)) return
    const check = this.host.check()
    const evidence = await workspace.evidence(session, calendar ? 24_001 : 10_000)
    check()
    // A saved native history can lag the status event by a few seconds.
    if (evidence.kind !== 'agent' && now - Math.max(session.at, run.at) < 30_000) return
    if (run.teamId || run.rpc) {
      const latest = await this.host.view()
      check()
      if (!valid(latest.workers)) return
    }
    if (calendar) {
      let page: ReturnType<typeof calendarReply>
      try { page = calendarReply(run.id,calendar,evidence) }
      catch (error) {
        await update({status:'failed', result:checkError(error), ended:now},
          {stopChecks: !(error instanceof InvalidCheck && error.retryable)})
        this.lastLookup.delete(run.id)
        return
      }
      await update({status:'done', ended:now}, {page})
      this.lastLookup.delete(run.id)
      return
    }
    const { invalid, retryable, ...result } = run.discussion ? {result:'Private reply in Inbox.', invalid:false} : readResult(run, evidence, identities)
    await update({ ...result, stale, status: invalid ? 'failed' : 'done', ended: now, workerVersion: session.version,
      hasReply: evidence.kind === 'agent' && !!evidence.text.trim() }, {answer:evidence, stopChecks:!!invalid && !retryable})
    this.lastLookup.delete(run.id)
  }

  private canProbe(id: string, interval: number): boolean {
    const now = this.host.now()
    const previous = this.lastLookup.get(id)
    if (previous && now - previous < interval) return false
    if (this.lastLookup.size >= 150) this.lastLookup.delete(this.lastLookup.keys().next().value!)
    this.lastLookup.set(id, now)
    return true
  }
}
