import { calendarName, isAgentCalendar, type GeniEvent, type GeniEventDraft, type GeniSnapshot } from './geni'
import { conflicts, fromLocalFields, localFields } from './geni-logic'
import type { SourceFilter } from './meeting-sources'

export type CalendarRoute = {
  mode:'agenda' | 'meeting' | 'new' | 'edit' | 'cancel' | 'calendars' | 'sources'
  event?:string
  version?:number
  day?:string
  draft?:GeniEventDraft
  filter?:SourceFilter
}
export type CalendarAnswer = { items?:string[]; label:string; route:CalendarRoute; open?:boolean }
type TimeView = Pick<GeniSnapshot,'zone'|'now'>
export type CalendarId = GeniEventDraft['calendar']

export const dayOf = (at:number,zone:string) => localFields(at,zone).day
export const offset = (day:string,n:number) => new Date(Date.parse(day+'T12:00Z')+86400000*n).toISOString().slice(0,10)
export const clock = (at:number,zone:string) => new Date(at).toLocaleTimeString(undefined,{timeZone:zone,hour:'numeric',minute:'2-digit'})
export function dayLabel(at:number,{now,zone}:TimeView) {
  const day=dayOf(at,zone),today=dayOf(now,zone)
  if (day===today) return 'Today'
  if (day===offset(today,1)) return 'Tomorrow'
  if (day===offset(today,-1)) return 'Yesterday'
  return new Date(at).toLocaleDateString(undefined,{timeZone:zone,weekday:'short',month:'short',day:'numeric'})
}
export function range(row:Pick<GeniEventDraft,'start'|'minutes'>,{zone}:TimeView) {
  if (!row.start) return 'Off calendar'
  const end=row.start+row.minutes*60000
  return clock(row.start,zone)+' – '+clock(end,zone)+(dayOf(row.start,zone)!==dayOf(end,zone)?' (+1 day)':'')
}
export function calendarLabel(id: CalendarId, view?: Pick<GeniSnapshot,'calendars'>, host = 'This device') {
  if (id === 'local') return 'Togle · '+host
  const account = view?.calendars.find(c => c.id === id)?.account
  return [calendarName(id),account].filter(Boolean).join(' · ')
}
/** An empty local agenda cannot establish that the provider is empty.
 * Both clients use the host's zone, including on a different local day. */
export function calendarNotice(view: Pick<GeniSnapshot,'calendars'|'zone'|'now'>, day?: string) {
  const visible = view.calendars.filter(c => !c.hidden)
  if (visible.some(c => c.agent?.checking)) return 'Checking calendar…'
  if (visible.some(c => c.agent && (!c.connected || !c.syncedAt || !c.agent.through) || c.connected && c.error))
    return 'Some meetings may be missing. Review calendar sync.'
  if (day && visible.some(c => c.agent?.through && c.syncedAt &&
    (day < dayOf(c.syncedAt,view.zone) || day >= dayOf(c.agent.through,view.zone))))
    return 'The last agent check did not cover this entire day.'
  if (visible.some(c => c.agent && c.syncedAt && view.now - c.syncedAt > 60 * 60_000))
    return 'The agent calendar may be out of date. Check it again in Calendars.'
}

export function visibleEvents(view:GeniSnapshot) {
  return view.events.filter(e => e.calendar === 'local' ? !view.localHidden : !view.calendars.find(c => c.id === e.calendar)?.hidden)
}
export function happeningOn(event:GeniEvent, day:string, zone:string) {
  return !!event.start && !event.cancelled && dayOf(event.start,zone)<=day && dayOf(event.start+event.minutes*60000-1,zone)>=day
}
export function agenda(view:GeniSnapshot,day:string,query:string) {
  const search = query.toLowerCase().trim()
  return visibleEvents(view).filter(e => search ?
    [e.title,e.recap?.text,e.brief?.text,calendarLabel(e.calendar,view),...e.guests].join(' ').toLowerCase().includes(search)
    : !e.start || happeningOn(e,day,view.zone))
    .sort((a,b) => (a.start ?? Infinity)-(b.start ?? Infinity))
}
/** The agenda on every device uses the managing desktop’s clock and zone. */
export function agendaGroups(view:GeniSnapshot, day:string, query:string) {
  const today=dayOf(view.now,view.zone)
  const all=visibleEvents(view)
  const grouped:{title:string;rows:GeniEvent[]}[]=[]
  const add=(title:string,rows:GeniEvent[])=>{ if (rows.length) grouped.push({title,rows}) }
  const matches=agenda(view,day,query)
  if (query.trim()) {
    add('Meetings',matches.filter(e=>!e.cancelled))
    add('Saved',matches.filter(e=>e.cancelled))
    return grouped
  }
  const onDay=matches.filter(e=>e.start && !e.cancelled)
  const upcoming=onDay.filter(e=>!e.past || e.live)
  const date=fromLocalFields(day,'12:00',view.zone)
  add(day===today?'Today':date?dayLabel(date,view):day,upcoming)
  if (day===today) {
    const tomorrow=offset(today,1)
    add('Tomorrow',agenda(view,tomorrow,'').filter(e=>e.start && !e.past && !upcoming.some(row=>row.id===e.id)))
  }
  add('Recent',(day===today?all:onDay).filter(e=>e.past && !e.live && !e.cancelled)
    .sort((a,b)=>(b.start ?? 0)-(a.start ?? 0)))
  if (day===today) {
    add('Unscheduled',all.filter(e=>!e.start && !e.past && !e.cancelled))
    add('Saved',all.filter(e=>e.cancelled && (e.hasChat || e.prepared || e.recap || e.call)))
  }
  return grouped
}
export function eventStatus(e:GeniEvent) {
  if (e.live) return 'Live'
  if (e.cancelled) return 'Off calendar'
  if (e.recap || e.endedAt) return 'Notes'
  if (e.brief) return e.brief.stale?'Brief needs review':'Brief ready'
  return e.minutes+' min'
}
export const briefPrompt = 'Prepare a concise meeting brief. Summarize the context, decisions needed and questions to ask.'
export function week(day:string) {
  const first = 1-(new Date(day+'T12:00Z').getUTCDay() || 7)
  return Array.from({length:7},(_,i)=>offset(day,first+i))
}
export function timeSuggestion(draft:Pick<GeniEventDraft,'start'|'minutes'>,view:Pick<GeniSnapshot,'zone'|'events'>,skip?:string) {
  const {start,minutes}=draft
  if (!start || !Number.isFinite(minutes) || minutes<5 || minutes>1440) return
  const day=dayOf(start,view.zone)
  for (let at=start;dayOf(at,view.zone)===day;) {
    const clashes=conflicts({start:at,minutes},view.events,skip)
    if (!clashes.length) return at
    const next = Math.ceil(Math.max(...clashes.map(row=>row.start!+row.minutes*60000))/900000)*900000
    if (!(next>at)) break
    at=next
  }
}
export function newEvent(view:GeniSnapshot,day?:string,provider?:CalendarId):GeniEventDraft {
  const {zone,now}=view
  const earliest=fromLocalFields(day || dayOf(now,zone),'09:00',zone)
  const start=Math.max(earliest,Math.ceil((now+600000)/900000)*900000)
  const minutes=30
  const calendar=provider && !isAgentCalendar(provider) ? provider :
    view.calendars.find(info=>info.connected && !info.hidden && !info.agent)?.id || 'local'
  return {title:'',calendar,start:timeSuggestion({start,minutes},view) || start,minutes,guests:[]}
}
export const draftFor = ({title,calendar,start,minutes,guests}:GeniEventDraft):GeniEventDraft => ({title,calendar,start,minutes,guests:[...guests]})
export function editMeeting(event:GeniEvent,mode:'edit'|'cancel'='edit',draft=draftFor(event)):CalendarRoute {
  return {mode,event:event.id,version:event.version,draft}
}
export function guestReview(previous:GeniEvent | undefined, draft:GeniEventDraft, cancelling=false) {
  const old=previous?.guests ?? []
  const guests=cancelling ? [] : draft.guests
  return {invite:guests.filter(g=>!old.includes(g)),update:guests.filter(g=>old.includes(g)),remove:old.filter(g=>!guests.includes(g))}
}
export function eventError(draft:GeniEventDraft, now:number) {
  if (!draft.title.trim() || draft.title.trim().length>160) return 'Enter a meeting title of up to 160 characters.'
  if (!Number.isSafeInteger(draft.minutes) || draft.minutes<5 || draft.minutes>1440) return 'Choose a length between 5 minutes and a day.'
  if (draft.start !== undefined && (!Number.isFinite(draft.start) || draft.start+draft.minutes*60000<=now)) return 'Choose a valid time that hasn’t passed.'
  if (draft.calendar!=='local' && !draft.start) return 'Choose a date and time.'
  if (draft.calendar==='local' && draft.guests.length) return 'Choose a connected calendar to invite guests.'
  if (draft.guests.length>50 || draft.guests.some(g=>!/^\S+@[^\s@]+\.[^\s@]+$/.test(g))) return 'Use up to 50 complete guest email addresses.'
}
export function addresses(text:string) {
  return [...new Set(text.split(/[;,\s]+/g).map(s=>s.trim().toLowerCase()).filter(Boolean))]
}
