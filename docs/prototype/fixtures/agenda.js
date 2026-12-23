import { conflicts, fromLocalFields, localFields } from '@shared/geni-logic'
import { GENI_CALENDARS, isAgentCalendar } from '@shared/geni'
import { profiles, profileEntries, targetOf } from './work.mjs'
import { stageOf } from './meetings.mjs'

const profileIndex=Object.keys(profiles)
export const sampleSource=key=>'agent-'+(profileIndex.indexOf(key)+1).toString().padStart(24,'0')
export const calendarProfiles=state=>profileEntries(state).map(([key,p])=>({
  ...p,key,name:p.agent+' · '+p.name,id:targetOf(p),scope:sampleSource(key).slice(6),folder:'sample'
}))
export const names={outlook:'Work',google:'Personal',local:'Togle',
  ...Object.fromEntries(Object.entries(profiles).map(([key,p])=>[sampleSource(key),p.name+' · '+p.agent]))}
export const providers=GENI_CALENDARS
export const calendarLabel=id=>isAgentCalendar(id)?names[id]:id==='local'?'Togle · This device':names[id]+' · '+(id==='outlook'?'Outlook':'Google Calendar')
export const dayOf=(at,zone)=>localFields(at,zone).day
export const offset=(day,n)=>new Date(Date.parse(day+'T12:00Z')+86400000*n).toISOString().slice(0,10)
export const clock=(at,zone)=>new Date(at).toLocaleTimeString('en-US',{timeZone:zone,hour:'numeric',minute:'2-digit'})
export function dayLabel(at,{now,zone}) {
  const day=dayOf(at,zone),today=dayOf(now,zone)
  if (day===today) return 'Today'
  if (day===offset(today,1)) return 'Tomorrow'
  if (day===offset(today,-1)) return 'Yesterday'
  return new Date(at).toLocaleDateString('en-US',{timeZone:zone,weekday:'short',month:'short',day:'numeric'})
}
export function range(row,{zone}) {
  if (!row.start) return 'Off calendar'
  const end=row.start+row.minutes*60000
  const from=clock(row.start,zone),to=clock(end,zone)
  const extra=dayOf(row.start,zone)!==dayOf(end,zone)?' (+1 day)':''
  return (from.slice(-2)===to.slice(-2)?from.slice(0,-3):from)+' – '+to+extra
}
export function attendees(event) {
  return event.guests.map(email=>{
    const user=email.split('@')[0].split(/[._-]/)[0]
    return user[0]?.toUpperCase()+user.slice(1)
  }).join(', ')
}
export const rowsFor=work=>work.calendar.events.filter(row=>row.start && !row.cancelled &&
  stageOf(row.id,work)!=='ended').sort((a,b)=>a.start-b.start)

// Availability checks never include the meeting being moved. Look on all
// connected calendars, even when only one is shown in the agenda.
export function suggestion(draft,events,skip,calendar) {
  const {start,minutes}=draft
  if (!start || !Number.isFinite(minutes) || minutes<5) return
  const day=dayOf(start,calendar.zone)
  for (let at=start;dayOf(at,calendar.zone)===day;) {
    const clashes=conflicts({start:at,minutes},events,skip)
    if (!clashes.length) return at
    at=Math.ceil(Math.max(...clashes.map(row=>row.start+row.minutes*60000))/900000)*900000
  }
}
export function newDraft(calendar,day,provider) {
  const {zone,now,events}=calendar
  const earliest=fromLocalFields(day,'09:00',zone)
  const start=Math.max(earliest,Math.ceil((now+600000)/900000)*900000)
  const minutes=30
  const id=provider && !isAgentCalendar(provider)?provider:calendar.calendars.find(info=>info.connected && !info.agent)?.id || 'local'
  return {title:'',calendar:id,start:suggestion({start,minutes},events,null,calendar) || start,minutes,guests:[]}
}

export const calendarSelection=(mode,event,draft)=>({type:'calendar',mode,event,draft})
const withTime=/\b(?:at|to|from)\s*(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\b/i
const atTime=(match,day,zone)=>{
  if (!match) return
  const [,h,m='00',meridiem]=match
  if (+h>23 || +m>59 || meridiem && (!+h || +h>12)) return NaN
  const hour=meridiem?+h%12+(meridiem.toLowerCase()==='pm'?12:0):+h
  return fromLocalFields(day,String(hour).padStart(2,'0')+':'+m,zone)
}

// Natural-language examples create drafts only. Saving always goes through
// the event editor and the host's version and guest checks.
export function calendarIntent(question,work,current) {
  if (!work?.calendar) return
  const {calendar}=work
  const {now,zone}=calendar
  const value=question.trim().replace(/[.?!]+$/,'')
  const rows=rowsFor(work)
  const today=dayOf(now,zone)
  const day=/\btomorrow\b/i.test(value)?offset(today,1):today
  const provider=/\b(personal|google)\b/i.test(value)?'google':/\b(work|outlook)\b/i.test(value)?'outlook':current?.calendar
  const time=value.match(withTime)
  const outside=current && provider!==current.calendar
  const switchCalendar={response:'Open the calendar to work with a different account.',proposal:calendarSelection('agenda'),openLabel:'View calendar'}
  const linked=provider==='local' || calendar.calendars.some(info=>info.connected && (!provider || info.id===provider))
  const connect={response:'Connect a calendar on Work laptop to check your schedule.',openLabel:'Manage calendars',proposal:calendarSelection('calendars')}
  if (/^(?:manage|connect|sync|set ?up|configure)\b.*\bcalendars?\b/i.test(value))
    return {open:calendarSelection('calendars',current)}
  if (/^(?:open|show)(?: me)? (?:my )?calendars?$/i.test(value))
    return {open:calendarSelection('agenda')}
  if (/\b(calendar|meetings|free|available)\b/i.test(value) && /\b(today|tomorrow|free|available|what.s on|what is on)\b/i.test(value) &&
    !/^(schedule|create|move|reschedule|cancel|book|add)\b/i.test(value)) {
    if (outside) return switchCalendar
    if (!linked) return connect
    const hits=rows.filter(row=>dayOf(row.start,zone)===day && (!provider || row.calendar===provider))
    if (/\b(free|available)\b/i.test(value)) {
      const start=atTime(time,day,zone) ?? newDraft(calendar,day).start
      const minutes=Number(value.match(/(\d+)\s*(?:min|minutes)\b/i)?.[1] || 30)
      if (!start || start<now || minutes<5 || minutes>1440) return {response:'Choose a future time and a length between 5 minutes and a day.'}
      const slot=suggestion({start,minutes},rows,null,calendar)
      if (!slot) return {response:'I couldn’t find another opening that day.',openLabel:'View calendar'}
      return {response:(slot!==start?'That time overlaps another event. ':'')+'You have '+minutes+' minutes free '+(day===today?'today':'tomorrow')+' at '+clock(slot,zone)+'.',
        proposal:calendarSelection('new',undefined,{...newDraft(calendar,day,provider),start:slot,minutes}),openLabel:'Schedule here'}
    }
    const date=day===today?'today':'tomorrow'
    const items=hits.map(e=>({id:e.id,title:e.title,calendar:e.calendar,time:clock(e.start,zone)}))
    const which=provider?' on '+names[provider]:''
    const summary=hits.length?'You have '+hits.length+' meeting'+(hits.length===1?'':'s')+which+' '+date+'.':
      'Your '+(provider?names[provider]+' ':'')+'calendar is clear '+date+'.'
    return {items,summary,response:[summary,...items.map(e=>e.time+'  '+e.title+' · '+names[e.calendar])].join('\n'),
      openLabel:'View calendar',proposal:{...calendarSelection('agenda'),day}}
  }
  if (/^(?:move|reschedule|cancel)\b/i.test(value) && !/\b(job|schedule|reminder|task|daily|every)\b/i.test(value)) {
    if (outside) return switchCalendar
    const named=rows.filter(row=>value.toLowerCase().includes(row.title.toLowerCase()) && (!provider || row.calendar===provider))
    const dated=/\b(today|tomorrow)\b/i.test(value)
    const event=/\bthis (?:meeting|event|call)\b/i.test(value)?current:named.length===1?named[0]:
      named.find(row=>row.id===current?.id) || (dated?named.find(row=>dayOf(row.start,zone)===day):undefined)
    if (!event) {
      if (!named.length && !/\b(meeting|calendar|call)\b/i.test(value)) return
      return {response:'Choose the exact meeting on your calendar to review changes.',openLabel:'View calendar'}
    }
    if (stageOf(event.id,work)!=='upcoming') return {response:'This meeting has ended. You can schedule another meeting from the calendar.',openLabel:'View calendar'}
    if (event.readOnly) return {response:'The organizer manages this invitation. Open the original calendar to change it.'}
    if (/^cancel/i.test(value)) return {open:calendarSelection('cancel',event)}
    const dest=dated?day:dayOf(event.start,zone)
    const start=atTime(time,dest,zone) ?? fromLocalFields(dest,localFields(event.start,zone).time,zone)
    if (!start) return {response:'Please specify a valid time for the meeting.'}
    return {open:calendarSelection('edit',event,{...event,start})}
  }
  if (!/^(?:schedule|book|create|add)\b/i.test(value) || /\b(every|daily|weekdays?|recurring|job|reminder|task)\b/i.test(value) ||
      !/\b(meeting|meet|event|call|sync|review|calendar)\b/i.test(value)) return
  if (outside) return switchCalendar
  if (!linked && (provider || /\bwith\b/i.test(value))) return connect
  const who=value.match(/\bwith\s+(.+?)(?=\s+(?:on|at|today|tomorrow|for)\b|$)/i)?.[1]
  const attendees=who?.split(/\s+and\s+|[,;]\s*/i) || []
  const guests=[]
  let explicit=provider
  for (const name of attendees) {
    if (name.includes('@')) {guests.push(name.trim());continue}
    // Only resolve unambiguous names already known on this sample calendar.
    const matches=new Map()
    for (const event of rows) for (const address of event.guests) {
      if (explicit && event.calendar!==explicit) continue
      if (address.split('@')[0].toLowerCase()===name.trim().toLowerCase()) matches.set(address,event.calendar)
    }
    if (matches.size!==1) return {response:'Which email address should I use for '+name+'? I haven’t scheduled anything.'}
    const [address,calendarId]=[...matches][0]
    explicit=calendarId
    guests.push(address)
  }
  const draft=newDraft(calendar,day,explicit)
  if (guests.length && draft.calendar==='local') return {response:'Connect a calendar before inviting guests.',
    openLabel:'Manage calendars',proposal:calendarSelection('calendars')}
  const minutes=Number(value.match(/(\d+)[ -]?(?:minute|min)s?\b/i)?.[1] || 30)
  const start=atTime(time,day,zone) ?? draft.start
  if (!start) return {response:'Please specify a valid time for the meeting.'}
  const title=value.replace(/^(?:schedule|book|create|add)\s+(?:a\s+|an\s+)?(?:\d+[ -]?(?:minute|min)s?\s+)?/i,'')
    .split(/\s+(?:today|tomorrow|at|with|on|for)\b/i)[0].replace(/^(?:work|personal)\s+/i,'')
  const name=/^(?:meeting|call|sync)$/i.test(title) && who && !who.includes('@')?title+' with '+who:title
  return {open:calendarSelection('new',undefined,{...draft,title:name.charAt(0).toUpperCase()+name.slice(1),start,minutes,guests})}
}
