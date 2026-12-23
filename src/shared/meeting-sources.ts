import type { GeniCalendarInfo, GeniEvent, GeniSession, GeniSnapshot, GeniTarget, GeniWorker } from './geni'
import { GENI_SOURCE_LIMIT, geniShort } from './geni'
import { teamSkills, type TeamRole } from './geni-team'
import { memberName, profileName } from './work'

export const MEETING_REPORT_LIMIT = 24
export type MeetingKind = 'coding' | TeamRole
export type SourceFilter = 'all' | MeetingKind
export interface MeetingSource extends GeniTarget {
  kind: MeetingKind
  title: string
  detail: string
  summary: string
  at: number
  profile?: string
  canAsk?: boolean
}
export function permittedProfile(calendar: GeniCalendarInfo | undefined, worker: GeniWorker | undefined) {
  return !!(calendar?.connected && (calendar.agent ? calendar.agent.profileVerified : calendar.verified) && worker?.meetingKey && calendar.access?.profiles.includes(worker.meetingKey))
}
export function sessionWorker(view: GeniSnapshot, session: GeniSession) {
  return view.workers.find(w => w.device === session.device && w.runner === session.runner)
}

export const reportSource = (member: string) => 'report/' + member

/** Rebuild these from the same authorized snapshot on desktop, phone and host.
 * Only reviewed Inbox findings enter the selection, never private drafts. */
export function meetingSources(view: GeniSnapshot, event?: GeniEvent): MeetingSource[] {
  const shared = event && event.calendar !== 'local' ? view.calendars.find(c => c.id === event.calendar) : undefined
  const allow = (worker?: GeniWorker) => !worker?.accountChanged && worker?.login?.state !== 'signed-out' &&
    (!event || event.calendar === 'local' && !event.cancelled || permittedProfile(shared, worker))
  const choices: MeetingSource[] = []
  for (const s of view.sessions) {
    if (s.inbox || s.terminal || s.accountChanged || !s.online || !s.read) continue
    const worker = sessionWorker(view, s)
    if (!allow(worker)) continue
    choices.push({ id: s.id, kind: 'coding', title: s.title, at: s.at, version: worker?.meetingKey ? s.version + '.' + worker.meetingKey : s.version,
      detail: [...new Set([s.agent, s.profile || worker?.profile, s.project, s.host].filter(Boolean))].join(' · '),
      summary: geniShort(s.line.trim() || s.status, 500), profile: worker?.meetingKey,
      canAsk: s.send && s.state === 'idle' && !s.queue && !s.requests.length })
  }
  for (const member of view.team ?? []) {
    const worker = view.workers.find(w => w.id === member.worker && w.scope === member.scope)
    if (!worker || !allow(worker)) continue
    const run = view.runs.find(r => r.teamId === member.id && r.worker === member.worker && !r.discussion && r.reviewedService &&
      r.status === 'done' && !r.stale)
    if (!run) continue
    const findings = run.findings?.map(f => [f.sender, f.title, f.due, f.next].filter(Boolean).join(' · ')).join('\n')
    const summary = geniShort(findings || run.result || '', 1000)
    if (!summary) continue
    const agent = run.session && view.sessions.find(s => s.id === run.session && s.inbox && s.device === worker.device &&
      s.runner === worker.runner && s.read && s.online && s.send && !s.accountChanged && s.state === 'idle' && !s.queue && !s.requests.length)
    choices.push({ id: reportSource(member.id), kind: member.role, title: memberName(view, member),
      detail: [...new Set([worker.name, profileName(worker), worker.host].filter(Boolean))].join(' · '),
      summary, at: run.at, version: run.id, profile: worker.meetingKey, canAsk: !!agent && worker.online })
  }
  return choices
}

export const sourceLabel = (kind: SourceFilter) => kind === 'all' ? 'All' : kind === 'coding' ? 'Coding' : teamSkills[kind].name
export const sourceCount = (n: number) => n === 1 ? '1 source' : n + ' sources'
export const sourceIds = (event?: GeniEvent) => event ? [...event.sources, ...event.reports ?? []] : []
export const asTargets = (sources: MeetingSource[]): GeniTarget[] => sources.map(({id, version}) => ({id, version}))
export const sameTargets = (left: GeniTarget[], right: GeniTarget[]) => left.length === right.length &&
  left.every(a => right.some(b => b.id === a.id && b.version === a.version))
export const authorizedSources = (choices: MeetingSource[], targets: GeniTarget[]) => choices.filter(s =>
  targets.some(t => t.id === s.id && t.version === s.version))
export const chosenSources = (choices: MeetingSource[], event?: GeniEvent) => authorizedSources(choices, event?.approved ?? [])

export function sourceEdit(event: GeniEvent, selected: MeetingSource[]) {
  return {op:'sources' as const, id:event.id, version:event.version,
    ids:selected.filter(s => s.kind === 'coding').map(s => s.id),
    reports:selected.filter(s => s.kind !== 'coding').map(s => s.id), reviewed:asTargets(selected)}
}
export function sourceLimit(selected: MeetingSource[]) {
  const coding = selected.filter(s => s.kind === 'coding').length
  if (coding > GENI_SOURCE_LIMIT) return 'Choose up to ' + GENI_SOURCE_LIMIT + ' coding sessions.'
  if (selected.length - coding > MEETING_REPORT_LIMIT) return 'Choose up to ' + MEETING_REPORT_LIMIT + ' Inbox agents.'
}
export function sourceFilterFor(text: string): SourceFilter | undefined {
  const found = /^(?:please |can you )?(?:add|edit|choose|pick|review|select|change|show)(?: my| the)?(?: (email|slack|jira|github|coding))? (?:sources?|agents?|mailboxes|sessions?)[?.! ]*$/i.exec(text.trim())
  if (found) return (found[1]?.toLowerCase() || 'all') as SourceFilter
}
export function filterSources(rows: MeetingSource[], filter: SourceFilter, search: string, title = '') {
  const words = search.toLowerCase().trim().split(/\s+/)
  const suggested = title.toLowerCase().split(/[^\p{L}\d]+/u).filter(w => w.length > 3)
  const score = (s: MeetingSource) => suggested.filter(w => (s.title + ' ' + s.detail + ' ' + s.summary).toLowerCase().includes(w)).length
  return rows.filter(row => {
    const fields = [row.title, sourceLabel(row.kind), row.detail, row.summary].join(' ').toLowerCase()
    return (filter === 'all' || filter === row.kind) && words.every(w => fields.includes(w))
  }).sort((a,b) => score(b) - score(a) || b.at - a.at)
}
