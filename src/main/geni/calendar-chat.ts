import { type GeniEvent, type GeniMessage, type GeniPrompt, type GeniSnapshot } from '@shared/geni'
import { assistantName } from '@shared/geni-presence'
import { calendarNotice, clock, dayOf, draftFor, editMeeting, happeningOn, newEvent, offset, timeSuggestion, type CalendarAnswer, type CalendarId } from '@shared/calendar'
import { fromLocalFields, localFields } from '@shared/geni-logic'
import { sourceFilterFor } from '@shared/meeting-sources'
import { newId } from './workspace'

function parseTime(input:string,day:string,zone:string) {
  const match = /\b(?:at|to|from)\s*(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\b/i.exec(input)
  if (!match) return
  const [,h,m='00',suffix]=match
  if (+h>23 || +m>59 || suffix && (!+h || +h>12)) return NaN
  const hour=suffix?+h%12+(suffix.toLowerCase()==='pm'?12:0):+h
  return fromLocalFields(day,String(hour).padStart(2,'0')+':'+m,zone)
}

/** A request can open a pre-filled editor. Only the reviewed save/cancel
 * commands can write to a calendar or notify participants. */
export function calendarChat(prompt:GeniPrompt,view:GeniSnapshot,current?:GeniEvent):GeniMessage|undefined {
  if (prompt.live || prompt.after || prompt.intent || prompt.skill || prompt.session || prompt.brief) return
  const text=prompt.text.trim().replace(/[.?!]+$/,'').replace(/^(?:(?:can|could) you |please )+/i,'')
  const reply=(text:string,calendar?:CalendarAnswer):GeniMessage=>({
    id:newId(),at:view.now,author:assistantName(view),role:'assistant',text,calendar,epoch:view.epoch,work:{kind:'local',at:view.now}
  })
  const agenda:CalendarAnswer={label:'View calendar',route:{mode:'agenda'}}
  const manage:CalendarAnswer={label:'Manage calendars',route:{mode:'calendars'}}
  const connect=()=>reply('Choose an agent with calendar access in Meetings on '+view.host+' first.',manage)
  if (/^(?:(?:i want to|help me|let['’]s) )?(?:set ?up|configure|connect) (?:my |the )?(?:(?:meetings|calendars?)(?: tabs?)?|calendar agent|agent calendar)$/i.test(text))
    return reply('Choose a profile with calendar MCP access and select Check calendar. You can turn on repeat checks after it works.',{...manage,open:true})
  if (/^(?:manage|connect|sync|refresh)(?: my| the)? (?:google |outlook )?calendars?$/i.test(text))
    return reply('Review your calendar connections.',{...manage,open:true})
  if (/^(?:open|show)(?: me)? (?:my )?calendars?$/i.test(text)) return reply('Here’s your calendar.',{...agenda,open:true})
  const filter = current && sourceFilterFor(text)
  if (current && filter) return reply('Choose what to include in this meeting.',{
    label:'Edit sources', route:{mode:'sources',event:current.id,filter},open:true})
  const {now,zone}=view
  const upcoming=view.events.filter(e=>e.start && !e.cancelled && !e.endedAt).sort((a,b)=>a.start!-b.start!)
  const today=dayOf(now,zone)
  const dated=/\b(today|tomorrow)\b/i.test(text)
  const day=/\btomorrow\b/i.test(text)?offset(today,1):today
  const provider:CalendarId|undefined=/\bgoogle(?: calendar)?\b/i.test(text)?'google':
    /\boutlook\b/i.test(text)?'outlook':current?.calendar
  const linked=provider==='local'||view.calendars.some(c=>c.connected && (!provider || provider===c.id))
  const minutes=Number(text.match(/(\d+)[ -]?(?:minute|min)s?\b/i)?.[1] || 30)
  const date=day===today?'today':'tomorrow'
  if (/\b(calendar|meetings|free|available)\b/i.test(text) && /\b(today|tomorrow|free|available|what.s on|what is on)\b/i.test(text)
    && !/^(schedule|create|move|reschedule|cancel|book|add)\b/i.test(text) &&
      (/\b(calendar|meetings)\b/i.test(text) || /^(?:am i|are we|when (?:am i|are we)|is .*|do i have|find)\b/i.test(text))) {
    const availability=/\b(free|available)\b/i.test(text)
    const hits=upcoming.filter(row=>happeningOn(row,day,zone) && (!provider || row.calendar===provider))
    const notice=calendarNotice({now,zone,calendars:view.calendars.filter(c=>!provider || provider===c.id)},day)
    if (notice && !availability) {
      const result=hits.length?'I found '+hits.length+' saved meeting'+(hits.length===1?'':'s')+' '+date+'. ':''
      return reply(result+notice,manage)
    }
    if (availability) {
      if (view.calendars.some(c=>c.agent?.checking)) return reply('A calendar check is still running. Check availability again when it finishes.',manage)
      if (view.calendars.some(c=>c.agent && (!c.connected || !c.agent.through || c.agent.through <= now ||
        !c.syncedAt || now - c.syncedAt > 60 * 60_000))) return reply('Refresh your agent calendar before checking availability.',manage)
      if (view.calendars.some(c=>c.connected && c.error)) return reply('Sync the calendar that couldn’t refresh before checking your availability.',manage)
      if (!linked && (provider || !upcoming.length)) return connect()
      const initial = newEvent(view,day,provider)
      const start=parseTime(text,day,zone) ?? initial.start!
      if (!start || start<now || dayOf(start,zone)!==day || minutes<5 || minutes>1440)
        return reply('Choose a future time and a length between 5 minutes and a day.',agenda)
      const slot=timeSuggestion({start,minutes},view)
      if (!slot) return reply('I couldn’t find another opening that day.',agenda)
      return reply((slot!==start?'That time overlaps another event. ':'')+'Your calendar has '+minutes+' minutes free '+date+' at '+clock(slot,zone)+'.',
        {label:'Schedule here',route:{mode:'new',draft:{...initial,start:slot,minutes}}})
    }
    if (!linked && (provider || !upcoming.length)) return connect()
    return reply(hits.length?'You have '+hits.length+' meeting'+(hits.length===1?'':'s')+' '+date+'.':
      'I don’t see any meetings '+date+'.',{label:'View calendar',items:hits.slice(0,20).map(e=>e.id),route:{mode:'agenda',day}})
  }
  if (/^(?:move|reschedule|cancel)\b/i.test(text) && !/\b(job|reminder|task|daily|every)\b/i.test(text)) {
    const named=upcoming.filter(row=>text.toLowerCase().includes(row.title.toLowerCase()) &&
      (!provider || row.calendar===provider) && row.start!+row.minutes*60000>now)
    const todays=named.filter(row=>happeningOn(row,day,zone))
    const event=/\bthis (?:meeting|event|call)\b/i.test(text)?current:named.length===1?named[0]:
      named.find(row=>row.id===current?.id) || (dated && todays.length===1?todays[0]:undefined)
    if (!event) {
      if (!named.length && !/\b(meeting|calendar|call)\b/i.test(text)) return
      return reply('Choose the exact meeting to review changes.',{...agenda,items:named.slice(0,10).map(e=>e.id)})
    }
    if (event.past || event.cancelled || event.call) return reply('Choose an upcoming meeting to make changes.',agenda)
    if (event.readOnly) return reply('Open this invitation in the original calendar to change it.',agenda)
    if (/^cancel/i.test(text)) return reply('Review who will receive the cancellation.',{
      label:'Review cancellation',open:true,route:editMeeting(event,'cancel')})
    const dest=dated?day:event.start?dayOf(event.start,zone):day
    const start=parseTime(text,dest,zone) ?? fromLocalFields(dest,event.start?localFields(event.start,zone).time:'09:00',zone)
    if (!start) return reply('Please specify a valid time for the meeting.')
    return reply('Review the new time before saving.',{label:'Review change',open:true,
      route:editMeeting(event,'edit',{...draftFor(event),start})})
  }
  if (!/^(?:schedule|book|create|add)\b/i.test(text) || /\b(every|daily|weekdays?|recurring|job|reminder|task)\b/i.test(text) ||
      !/\b(meeting|meet|event|call|sync|review|calendar)\b/i.test(text)) return
  if (!linked && (provider || /\bwith\b/i.test(text))) return connect()
  const who=text.match(/\bwith\s+(.+?)(?=\s+(?:on|at|today|tomorrow|for)\b|$)/i)?.[1]
  const guests:string[]=[]
  let calendar=provider
  for (const name of who?.split(/\s+and\s+|[,;]\s*/i) ?? []) {
    if (name.includes('@')) { guests.push(name.trim()); continue }
    // Resolve only an exact unambiguous local part in the owner's own invitations.
    const matches=new Map<string,CalendarId>()
    for (const event of upcoming) for (const address of event.guests) {
      if (calendar && event.calendar!==calendar) continue
      if (address.split('@')[0].toLowerCase()===name.trim().toLowerCase()) matches.set(address,event.calendar)
    }
    if (matches.size!==1) return reply('Which email address should I use for '+name+'? I haven’t scheduled anything.',agenda)
    const [address,id]=[...matches][0]
    calendar=id
    guests.push(address)
  }
  const draft=newEvent(view,day,calendar)
  if (guests.length && draft.calendar==='local') return reply('Agent calendars are read only. Connect Google or Outlook directly to send invitations.',manage)
  const start=parseTime(text,day,zone) ?? draft.start
  if (!start || minutes<5 || minutes>1440) return reply('Please specify a valid time and duration.',agenda)
  const title=text.replace(/^(?:schedule|book|create|add)\s+(?:(?:a|an|the)\s+)?/i,'')
    .replace(/\s+(?:with|at|today|tomorrow|for|on)\b.*$/i,'').replace(/^\d+[ -]?(?:minute|min)s?\s+/i,'').trim()
  return reply('Review the time and guests. Nothing has been sent.',{label:'Review meeting',open:true,
    route:{mode:'new',draft:{...draft,title:title.charAt(0).toUpperCase()+title.slice(1),minutes,start,guests:[...new Set(guests)]}}})
}
