import { GENI_LOCAL, geniWorkerName, isAgentCalendar, type AgentCalendarId, type GeniCalendarInfo,
  type GeniEvent, type GeniOwnerCommand, type GeniSnapshot, type GeniWorker } from '@shared/geni'
import { capacities } from '@shared/geni-logic'
import { runsInTerminal } from '@shared/runner'
import type { CalendarCheck } from '@shared/agent-request'
import { InvalidCheck, type calendarReply } from './agent-reply'
import { detachOrDrop, importEvents } from './planner'
import { prepareProfile } from './team'
import type { GeniData, GeniStore, RunRecord } from './store'
import { digest, newId, type Check, type GeniWorkspace } from './workspace'
import { requireThat } from './validation'

export type AgentCalendar = {
  id: AgentCalendarId
  account: string
  worker: string
  scope: string
  automatic: boolean
  run?: string
  attempted?: number
  binding?: string
  syncedAt?: number
  through?: number
  error?: string
}
type Change = Extract<GeniOwnerCommand, {op:'calendar-agent'}>
const minute = 60_000
const stale = 'The calendar profile changed. Choose the profile again.'
export const checkTimeout = 15 * minute

export function dueCalendar(link: AgentCalendar, now: number) {
  return link.automatic && !link.run && !!link.binding && now >= (link.attempted ?? 0) + 30 * minute
}

export function calendarWorker(link: AgentCalendar, workers: GeniWorker[]) {
  return workers.find(w => w.id === link.worker && w.scope === link.scope && !w.accountChanged && w.login?.state !== 'signed-out')
}

export function calendarSource(data: GeniData, account: string, id: AgentCalendarId) {
  return data.agentCalendars?.find(c => c.id === id && c.account === account)
}

// Agent calendars do not become native provider credentials. The account and
// exact worker scope govern visibility, including on paired clients.
export function visibleMeeting(data: GeniData, account: string, event: GeniEvent, workers?: GeniWorker[]) {
  if (!isAgentCalendar(event.calendar)) return !data.detachedOwners?.[event.id] || data.detachedOwners[event.id] === account
  const link = calendarSource(data, account, event.calendar)
  return !!link && (!workers || !!calendarWorker(link, workers))
}

export function agentCalendars(data: GeniData, account: string, view: Pick<GeniSnapshot, 'workers'|'now'|'reserve'|'connection'|'team'>): GeniCalendarInfo[] {
  const links = data.agentCalendars?.filter(c => c.account === account)
  if (!links?.length) return []
  const available = capacities(view)
  return links.map(link => {
    const w = calendarWorker(link, view.workers)
    const profileVerified = !!w && w.login?.state === 'verified' && !!w.confirmed
    const error = !w ? stale : !w.online ? 'The agent is offline.' : link.error
    const canSchedule = !!w && !!link.binding && !view.team?.some(m => m.worker === w.id && m.scope === w.scope && m.billing === 'api') &&
      !!available.find(item => item.worker === w)?.automatic
    return { id: link.id, account: w ? geniWorkerName(w) : 'Unavailable profile', connected: !!link.binding,
      configured: true, syncedAt: link.syncedAt, error, agent: { worker: link.worker, automatic: link.automatic,
        checking: !!link.run, canSchedule, profileVerified, through: link.through } }
  })
}

export async function connectAgentCalendar(change: Extract<Change, { action:'connect' }>, view: GeniSnapshot,
  account: string, store: GeniStore, workspace: GeniWorkspace, check: Check) {
  check()
  const worker = view.workers.find(w => w.id === change.worker && w.scope === change.scope)
  requireThat(worker && worker.online && !worker.accountChanged && !runsInTerminal(worker.runner) &&
    worker.login?.state !== 'signed-out' && (worker.start || worker.device === GENI_LOCAL && !worker.folder), stale)
  const { before, policy, scope } = await prepareProfile(worker, view, account, store, workspace, check, undefined, true)
  const link: AgentCalendar = { id: `agent-${newId()}`, account, worker: worker.id, scope, automatic: false }
  return store.update(data => {
    check()
    requireThat(digest(data.policies.find(p => p.id === worker.id)) === digest(before), stale)
    const links = data.agentCalendars ??= []
    requireThat(!links.some(c => c.account === account && c.worker === worker.id), 'This profile already has a calendar. Disconnect it first to change accounts.')
    requireThat(links.filter(c => c.account === account).length < 64, 'Disconnect an unused calendar first.')
    data.policies = data.policies.filter(p => p.id !== worker.id).concat(policy)
    links.push(link)
    return link
  })
}

export function configureAgentCalendar(change: Exclude<Change, { action:'connect' }>, view: GeniSnapshot,
  account: string, store: GeniStore, check: Check) {
  return store.update(data => {
    check()
    const link = calendarSource(data,account,change.calendar)
    requireThat(link, stale)
    if (change.action === 'disconnect') {
      requireThat(!data.events.some(e => e.calendar === link.id && e.call && !e.endedAt), 'Finish the live meeting before disconnecting its calendar.')
      for (const event of [...data.events]) if (event.calendar === link.id) detachOrDrop(data, event)
      const settings = data.meetings?.[account]
      if (settings?.grants) delete settings.grants[link.id]
      if (settings?.hidden) settings.hidden = settings.hidden.filter(id => id !== link.id)
      data.agentCalendars = data.agentCalendars!.filter(c => c.id !== link.id)
      // A reply already in flight may still arrive. It can no longer import.
      const run = link.run && data.runs.find(r => r.id === link.run)
      if (run && run.status !== 'sending') Object.assign(run, { status:'stopped', ended:view.now, seen:true })
      return {message:'Calendar disconnected. Your private preparation stays in Togle.'}
    }
    const automatic = change.action === 'automatic'
    requireThat(!automatic || link.binding && agentCalendars(data,account,view).find(c => c.id === link.id)?.agent?.canSchedule,
      'Run a successful check with a subscription profile that has a current allowance first.')
    link.automatic = automatic
    if (automatic) link.attempted = view.now
    return {message: automatic ? 'Checking every 30 minutes while Togle is running.' : 'Automatic calendar checks are off.'}
  })
}

export function checkRange(link: AgentCalendar, now: number): CalendarCheck {
  const day = 24 * 60 * minute
  return {method:'calendar.list', calendar:link.id, from:now - day, to:now + 7 * day}
}

export function pendingCalendar(data: GeniData, run: RunRecord) {
  if (run.rpc?.method !== 'calendar.list' || !run.account) return
  const link = calendarSource(data, run.account, run.rpc.calendar)
  if (link && link.run === run.id && link.worker === run.worker && link.scope === run.scope) return link
}

export function finishCalendar(data: GeniData, run: RunRecord, answer?: ReturnType<typeof calendarReply>) {
  const link = pendingCalendar(data,run)
  if (!link) return
  delete link.run
  run.seen = true
  if (!answer || !run.ended) {
    link.error = run.result || 'The check failed. Try again from Calendars.'
    return
  }
  if (link.binding && link.binding !== answer.binding) {
    link.automatic = false
    link.error = 'The MCP account changed. Reconnect this calendar to use the new account.'
    run.status = 'failed'
    run.result = link.error
    return
  }
  importEvents(data, link.id, answer.page)
  link.binding = answer.binding
  link.syncedAt = run.ended
  link.through = answer.page.complete ? answer.page.to : undefined
  link.error = answer.page.complete ? undefined : 'Only part of the calendar was returned. Some events may be missing.'
  run.result = 'Calendar checked.'
}

export function checkError(error: unknown) {
  return error instanceof InvalidCheck ? error.message : 'Couldn’t complete the calendar check. Review the profile and try again.'
}
