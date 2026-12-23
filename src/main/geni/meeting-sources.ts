import { isAgentCalendar, type CalendarSource, type GeniEvent, type GeniSnapshot, type GeniTarget, type GeniWorker, type GeniWrite } from '@shared/geni'
import { asTargets, authorizedSources, meetingSources, sameTargets, sourceLimit, type MeetingSource } from '@shared/meeting-sources'
import type { CalendarService } from './planner'
import type { GeniData } from './store'
import { digest } from './workspace'
import { requireThat } from './validation'

export interface EvidenceGrant {
  binding: string
  rows: (GeniTarget & { profile?: string })[]
}
type MeetingRecord = {
  selection?: EvidenceGrant
  brief?: { scope: string; text: string; at: number }
  recap?: { text: string; at: number }
}
export interface MeetingData {
  hidden?: GeniEvent['calendar'][]
  grants?: Partial<Record<CalendarSource, { binding: string; profiles: string[] }>>
  events: Record<string, MeetingRecord>
}
export function meetingData(data: GeniData, owner: string): MeetingData {
  return (data.meetings ??= {})[owner] ??= { events: {} }
}

export function meetingProfile(owner: string, worker: GeniWorker) {
  if (worker.login?.state !== 'verified' || worker.accountChanged) return
  return digest('meeting-profile', owner, worker.id, worker.device, worker.runner, worker.login.tag, worker.scope)
}

// A fresh opaque ID is issued per agent connection. Its MCP account is pinned
// on the first check and cannot change without disconnecting and reauthorizing.
function bindingOf(service: CalendarService, id: CalendarSource) {
  return isAgentCalendar(id) ? id : service.binding?.(id)
}

function calendarGrant(data: GeniData, owner: string, service: CalendarService, calendar: CalendarSource) {
  const binding = bindingOf(service, calendar)
  if (!binding) return
  const grant = data.meetings?.[owner]?.grants?.[calendar]
  const profiles = grant?.binding === binding ? grant.profiles : []
  return { revision: digest('calendar', owner, binding, profiles), profiles }
}

export function calendarAccess(data: GeniData, owner: string, service: CalendarService, view: GeniSnapshot,
  change: Extract<GeniWrite['change'], { op: 'calendar-access' | 'calendar-visibility' }>) {
  const settings = meetingData(data, owner)
  if (change.op === 'calendar-visibility') {
    const hidden = new Set(settings.hidden)
    if (change.hidden) hidden.add(change.calendar)
    else hidden.delete(change.calendar)
    settings.hidden = [...hidden]
    return { message: change.hidden ? 'Hidden from the agenda. This calendar still counts toward availability.' : 'Shown on the agenda.' }
  }
  const { calendar, profiles, revision } = change
  if (isAgentCalendar(calendar)) {
    const source = view.calendars.find(c => c.id === calendar)
    requireThat(source?.connected && source.agent?.profileVerified, 'Verify the calendar profile first.')
  }
  const binding = bindingOf(service, calendar)
  requireThat(binding && calendarGrant(data, owner, service, calendar)?.revision === revision,
    'Calendar access changed. Review the current account.')
  requireThat(profiles.every(id => view.workers.some(w => w.meetingKey === id)), 'Choose the verified profiles again.')
  ;(settings.grants ??= {})[calendar] = { binding, profiles }
  return { message: 'Updated the profiles available to this calendar.' }
}

export function evidenceScope(event: GeniEvent | undefined, grant: EvidenceGrant): string {
  return digest('meeting', event?.id, grant.binding, [...grant.rows].sort((a,b) => a.id.localeCompare(b.id)))
}

function bindingFor(service: CalendarService, event?: GeniEvent): string {
  return event && event.calendar !== 'local' ? bindingOf(service,event.calendar) || '' : 'local'
}

export function selectionFor(service: CalendarService, event: GeniEvent | undefined, rows: MeetingSource[]): EvidenceGrant {
  return { binding: bindingFor(service, event),
    rows: rows.map(({id, version, profile}) => ({id, version, profile})) }
}

export function reviewSources(service: CalendarService, event: GeniEvent, view: GeniSnapshot,
  command: Extract<GeniWrite['change'], { op: 'sources' }>): EvidenceGrant {
  const reports = command.reports ?? []
  const choices = meetingSources(view, event)
  const selected = choices.filter(s => s.kind === 'coding' ? command.ids.includes(s.id) : reports.includes(s.id))
  requireThat(selected.length === command.ids.length + reports.length, 'A selected session is no longer shared. Review the sources.')
  requireThat(!sourceLimit(selected) && (!reports.length && event.calendar === 'local' && !command.reviewed ||
    command.reviewed && sameTargets(asTargets(selected), command.reviewed)), 'A source changed. Review the current summaries.')
  return selectionFor(service,event,selected)
}

/** Only project grants and summaries belonging to this workspace and Geni owner. */
export function prepareMeetings(view: GeniSnapshot, data: GeniData, owner: string, service: CalendarService) {
  const state = data.meetings?.[owner]
  view.localHidden = state?.hidden?.includes('local')
  view.workers = view.workers.map(w => ({...w, meetingKey:meetingProfile(owner,w)}))
  view.calendars = view.calendars.map(c => ({...c, hidden:state?.hidden?.includes(c.id),
    access:c.agent && (!c.connected || !c.agent.profileVerified) ? undefined : calendarGrant(data, owner, service, c.id)}))
  const catalogs = new Map<GeniEvent['calendar'], MeetingSource[]>()
  for (const event of view.events) {
    const record = state?.events[event.id]
    const selection = record?.selection
    const binding = bindingFor(service, event)
    const available = !event.cancelled && !!binding && selection?.binding === binding
    if (available && selection.rows.length) {
      const choices = catalogs.get(event.calendar) ?? meetingSources(view, event)
      catalogs.set(event.calendar, choices)
      const current = authorizedSources(choices, selection.rows).filter(s =>
        selection.rows.some(r => r.id === s.id && r.profile === s.profile))
      event.approved = asTargets(current)
      event.reports = selection.rows.filter(r => r.id.startsWith('report/')).map(r => r.id)
    } else if (selection && !available || !selection && event.calendar !== 'local') {
      event.sources = []
      event.reports = []
    }
    if (record?.brief) {
      const scope = evidenceScope(event,{ binding, rows: available ? selection.rows : [] })
      const stale = record.brief.scope !== scope || (event.approved?.length ?? 0) !== (selection?.rows.length ?? 0)
      event.brief = { text:record.brief.text, at:record.brief.at, stale }
    }
    if (record?.recap) event.recap = { ...record.recap }
  }
}
