import { useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Icon } from '@app/Icon'
import { GENI_TEXT_LIMIT } from '@shared/geni'
import { calendarNotice } from '@shared/calendar'
import { fromLocalFields } from '@shared/geni-logic'
import { change, navigate, selectWork, useSelection } from './LinkedWork'
import { linkedTask, sources } from './fixtures/work.mjs'
import { availableHelper, calendarEvent, combinedBrief, meetingChange, meetings, preparation, sourcePickerIntent, stageOf } from './fixtures/meetings.mjs'
import { attendees, calendarIntent, calendarLabel, clock, dayLabel, dayOf, names, newDraft, offset, range, rowsFor } from './fixtures/agenda'
import { connected, meetingPrompt } from './fixtures/geni'
import { CalendarActions, Calendars, EventEditor, Tool, Week } from './Calendar'
import { SourcesSheet, sourceCount } from './MeetingSources'
import './meetings.css'

const preview=window.parent.preview
const phone=window.frameElement.id==='phone'
const drafts=new Map()

export function focusMeetingInput() {
  const input=document.querySelector('.meeting-sheet .meeting-composer textarea')
  if (!input?.offsetWidth) return false
  input.focus()
  return true
}

export function SetupLiveAI({connection}) {
  const offline=connection==='offline'
  return <button type="button" className="small" onClick={offline?preview.retry:preview.setup}>
    {offline?'Try again':connection==='expired'?'Reconnect ChatGPT':'Set up AI'}
  </button>
}

function MeetingList({work,chosen,day,setDay,hidden,query,setQuery,children,write,live,originalList,open,create}) {
  const {calendar}=work
  const [searching,setSearching]=useState(false)
  const {events,zone,now}=calendar
  const today=dayOf(now,zone)
  const unlinked=!calendar.calendars.some(info=>info.connected)
  const term=query.trim().toLowerCase()
  const notice=calendarNotice({...calendar,calendars:calendar.calendars.filter(c=>!hidden.includes(c.id))},term?undefined:day)
  const visible=events.filter(e=>!hidden.includes(e.calendar) && !e.cancelled)
  const matches=e=>{
    const body=sources[e.id]?.body
    const transcript=!phone && stageOf(e.id,work)==='ended'?meetings[e.id]?.turns.flat().join(' '):''
    return [e.title,body,calendarLabel(e.calendar),...e.guests,transcript].join(' ').toLowerCase().includes(term)
  }
  const rows=visible.filter(matches).sort((a,b)=>a.start-b.start)
  const saved=events.filter(e=>e.cancelled && (e.prepared || e.call || work.meetings?.[e.id]?.turns?.length) && matches(e))
  const current=rows.filter(e=>stageOf(e.id,work)!=='ended')
  const onDay=date=>current.filter(e=>dayOf(e.start,zone)===date)
  const active=onDay(day)
  const next=onDay(offset(today,1))
  const recent=rows.filter(e=>stageOf(e.id,work)==='ended').reverse()
  const dateTitle=dayLabel(fromLocalFields(day,'12:00',zone),calendar)
  function group(title,items) {
    if (!items.length) return null
    return <section aria-label={title}>
      <h3 className="tasks-label">{title}</h3>
      {items.map(e=>{
        const stage=stageOf(e.id,work)
        const history=stage==='ended'
        const context=e.cancelled?'Saved locally':stage==='live'?'Live on Work laptop':history?'Notes':
          preparation(e.id,work).ready?'Brief ready':e.minutes+' min'
        const when=e.cancelled?'Off calendar':history || term?dayLabel(e.start,calendar):clock(e.start,zone)
        return <button key={e.id} type="button" className="meeting-pick" data-provider={e.calendar}
          data-record={e.id} data-stage={stage} aria-current={chosen===e.id || undefined} onClick={()=>selectWork(e.id)}>
          <span className="cal-rail"/>
          <span><strong>{e.title}</strong><small>{names[e.calendar]} · {context}</small></span>
          <time>{when}</time>
        </button>
      })}
    </section>
  }
  const searchable=searching || query
  return <div className="meeting-list">
    <header><h2>Meetings</h2>
      <Tool icon="search" label="Search meetings" aria-expanded={!!searchable} onClick={()=>{setSearching(!searchable);setQuery('')}}/>
      <button type="button" className="small" aria-label="New meeting" onClick={create}>
        <Icon name="plus" size={14}/>New</button>
    </header>
    {searchable && <label className="meeting-search"><Icon name="search" size={15}/>
      <input type="search" autoFocus aria-label="Search calendar" placeholder="Search meetings" value={query}
        onChange={event=>setQuery(event.target.value)} onKeyDown={event=>{
          if (event.key==='Escape') {event.preventDefault();event.stopPropagation();setQuery('');setSearching(false)}
        }}/>
    </label>}
    {!term && <Week calendar={calendar} day={day} setDay={setDay} events={visible}/>}
    <div className="cal-agenda" ref={originalList}>
      {notice && <p className="meeting-empty" role="status">{notice}</p>}
      {!term && !notice && unlinked && <div className="cal-onboarding">
        <strong>Bring your meetings into Togle</strong>
        <p>{phone?'Choose a calendar agent on Work laptop.':'Use your agent’s calendar to see upcoming meetings and prepare with Geni.'}</p>
        {!phone && <button type="button" className="small primary" onClick={()=>open({mode:'calendars'})}>Connect calendar</button>}
      </div>}
      {term?group('Events',rows):<>
        {group(day===today?'Today':dateTitle,active)}
        {!notice && !unlinked && !active.length && <p className="meeting-empty">No upcoming meetings {day===today?'today':'on this day'}.</p>}
        {day===today && group('Tomorrow',next)}
        {group('Recent',day===today?recent:recent.filter(e=>dayOf(e.start,zone)===day))}
      </>}
      {!!term && !notice && !rows.length && !saved.length && <p className="meeting-empty">No matching meetings.</p>}
      {children && (!!term || day===today) && <div className="meeting-archive">{children}</div>}
      {group('Saved',saved)}
    </div>
    <div className="cal-list-footer">
      <button type="button" className="cal-manage" aria-label="Manage calendars" onClick={()=>open({mode:'calendars'})}>
        <Icon name="calendar" size={16}/>Calendars
        {calendar.calendars.filter(info=>info.connected && !hidden.includes(info.id)).map(info=>
          <i key={info.id} className="cal-dot" data-provider={info.id}/>)}
      </button>
      {write && <button type="button" className="small" onClick={write}><Icon name="mic" size={14}/>
        {live?'Return to live':'Quick notes'}</button>}
    </div>
  </div>
}

export function MeetingFollowUp({id,work}) {
  const event=meetings[id]
  const task=linkedTask(work,id)
  return <div className="meeting-follow">
    <div><strong>{event.followUp}</strong><small>You · {calendarEvent(id,work)?.title || sources[id].title}</small></div>
    {task?<button type="button" className="small" onClick={()=>navigate('tasks',task.id)}>View task</button>:
      <button type="button" className="primary small" onClick={()=>change({type:'make',id,followUp:event.followUp})}>Add to Tasks</button>}
  </div>
}

export function useMeetingSuggestions() {
  const {work}=useSyncExternalStore(preview.subscribe,preview.get)
  const ids=Object.keys(meetings).filter(id=>work && stageOf(id,work)==='ended' && meetings[id].followUp && !linkedTask(work,id))
  return ids.map(id=>({id:'follow/'+id,kind:'followup',
    text:[meetings[id].followUp,calendarEvent(id,work)?.title || sources[id].title].join(' '),
    content:<div className="meeting-suggestions" aria-label="Meeting follow-ups"><MeetingFollowUp id={id} work={work}/></div>}))
}

export function GeniLabel({suffix}) {
  return <div className="meeting-author">
    <span className="g-mark" data-state="online" aria-hidden><span/><span/><span/><Icon name="geniSpark" size={15}/></span>
    <b>Geni</b>{suffix && <small>{suffix}</small>}
  </div>
}

export function Turns({items,onUse}) {
  if (!items?.length) return null
  return items.map(({question,answer,agent,waiting,used,failed},i)=><div className="meeting-turn" key={i}>
    <div className="meeting-you">{question}</div>
    <strong>{agent?'Geni · '+agent:'Geni'}</strong>
    {waiting?<p role="status">Checking with {agent}…</p>:<p>{answer}</p>}
    {agent && onUse && !waiting && !failed && (used?<small>Included for this meeting</small>:
      <button type="button" className="small" onClick={()=>onUse(i)}>Use with Geni</button>)}
  </div>)
}

export function MeetingComposer({id,onSend,label='Ask Geni about this meeting…',tools,route,routeId}) {
  const draftKey=id+'/'+(routeId || '')
  const [draft,setDraft]=useState(()=>drafts.get(draftKey)||'')
  const [error,setError]=useState('')
  const box=useRef()
  useLayoutEffect(()=>{setDraft(drafts.get(draftKey)||'')},[draftKey])
  function input(value) {
    setError('')
    setDraft(value)
    if(value) drafts.set(draftKey,value)
    else drafts.delete(draftKey)
  }
  function ask(e) {
    e.preventDefault()
    if (!draft.trim()) return
    try {
      if (onSend(draft.trim())!==false) input('')
    } catch(error) {setError(error.message)}
    box.current?.focus({preventScroll:true})
  }
  return <form className="meeting-composer" onSubmit={ask}>
    {tools}
    {error && <small role="alert">{error}</small>}
    <div>
      <textarea ref={box} value={draft} rows={1} maxLength={GENI_TEXT_LIMIT} aria-label={route?'Question for '+route:'Ask Geni about this meeting'}
        placeholder={label} onChange={e=>input(e.target.value)} onKeyDown={e=>{
          if (e.key==='Enter' && !e.shiftKey && !e.nativeEvent.isComposing) ask(e)
        }}/>
      <button type="submit" aria-label={route?'Ask '+route:'Send to Geni'} disabled={!draft.trim()}>
        <Icon name="arrowUp" size={18}/></button>
    </div>
  </form>
}

export function MeetingHistory({row,prep,work,privateTurns=[],includeBrief=true}) {
  const old=includeBrief && prep.ready
  if (!prep.log.length && !old && !privateTurns.length) return null
  return <details className="meeting-prior">
    <summary>{privateTurns.length?'Earlier in this meeting':'Before the meeting'}</summary>
    {old && <p>{combinedBrief(row.id,prep.briefs,work).summary}</p>}
    <Turns items={prep.log}/>
    {!!privateTurns.length && <><small>During the call · Private to this desktop</small><Turns items={privateTurns}/></>}
  </details>
}

function Notes({row,work,transcript,showTranscript,setTab}) {
  const event=meetings[row.id]
  return <>
    {transcript && <div className="tabs meeting-note-tabs" role="tablist" aria-label="Meeting details">
      {['Notes','Transcript'].map((title,index)=><button type="button" role="tab" key={title} aria-selected={showTranscript===!!index}
        onClick={()=>setTab(!!index)}>{title}</button>)}
    </div>}
    {showTranscript?transcript:<div className="meeting-notes-preview">
      <h3>{event?'Decision':'Meeting notes'}</h3>
      <p>{event?.decision || 'You discussed the next steps. No owner or due date was confirmed.'}</p>
      {event?.owner && <p>{event.owner}</p>}
      {event?.followUp && <>
        <h3>Your follow-up</h3>
        <MeetingFollowUp id={row.id} work={work}/>
      </>}
      {event && <div className="meeting-links">
        <button className="link" onClick={()=>navigate('tasks',event.target)}>View task · {event.target==='export'?'EXP-42':'#18'}</button>
        <button className="link" onClick={()=>navigate('inbox',event.message)}>Open {sources[event.message].from}’s email</button>
      </div>}
    </div>}
  </>
}

function MeetingSheet({row,state,start,live,desktop,open,back,requestSources}) {
  const {work,connection}=state
  const {id}=row
  const stage=stageOf(id,work)
  const {calendar}=work
  const prep=preparation(id,work)
  const [showTranscript,setTab]=useState(false)
  const [choosing,choose]=useState(false)
  useLayoutEffect(()=>{
    if (requestSources && stage==='upcoming' && !row.cancelled) choose('All')
  },[requestSources,stage,row.cancelled])
  const [problem,setProblem]=useState('')
  const [lookup,setLookup]=useState()
  const log=useRef()
  const current=stage==='live'
  const archived=!!row.cancelled
  const past=stage==='ended' || archived && !!(row.endedAt || row.call || work.meetings?.[id]?.stage==='ended')
  const enabled=connected(connection)
  const privateTurns=past?desktop?.privateTurns || []:[]
  const after=past?desktop?.after || []:[]
  const total=prep.log.length+after.length
  const count=useRef(total)
  const permitted=prep.briefs.filter(source=>availableHelper(source.key,state))
  const changed=prep.stale.filter(row=>permitted.includes(row)).map(row=>row.name)
  const brief=combinedBrief(id,permitted,work)
  const guests=attendees(row)
  const available=prep.choices.filter(key=>availableHelper(key,state))
  function apply(action) {
    try {
      preview.updateWork(()=>meetingChange(preview.get(),id,action))
      setProblem('')
      return true
    } catch(error) {setProblem(error.message);return false}
  }
  function showCalendar(destination) {
    setLookup()
    if (typeof destination==='string' || destination.mode==='agenda') selectWork(destination)
    else open(destination)
  }
  function ask(question) {
    const filter=!past && prep.choices.length && sourcePickerIntent(question)
    if (filter) {
      choose(filter)
      return true
    }
    const proposal=calendarIntent(question,work,row)
    // Keep availability and draft links local. They can change on the next
    // calendar sync and should never be copied into the meeting brief.
    setLookup()
    if (proposal) {
      if (proposal.open) showCalendar(proposal.open)
      else setLookup({question,proposal})
      return true
    }
    if (past) return desktop?.ask(id,question)
    const prompt=meetingPrompt(id,question)
    return apply({type:'ask',id:prompt.id,at:Date.now(),question,version:row.version})
  }
  function prepare() {
    if (available.length && (!prep.keys.length || permitted.length!==prep.keys.length)) return choose('All')
    apply({type:'prepare',version:row.version})
  }
  useLayoutEffect(()=>{
    if (log.current) log.current.scrollTop=lookup || total>count.current?log.current.scrollHeight:0
    count.current=total
  },[total,showTranscript,lookup])
  return <section className="meeting-sheet" aria-label={row.title} data-meeting={id} data-stage={stage} data-geni-session={id}>
    <header>
      <button type="button" className="meeting-return" aria-label="Back to meetings" onClick={back}><Icon name="back" size={19}/></button>
      <div>
        <h2 tabIndex={-1}>{row.title}</h2>
        <span className="cal-when"><i className="cal-dot" data-provider={row.calendar}/>
          {archived?'Saved in Togle · Off calendar':names[row.calendar]+' · '+dayLabel(row.start,calendar)+' · '+range(row,calendar)}</span>
      </div>
      {!archived && !past && !current && !row.readOnly && <Tool icon="pencil" label="Edit meeting" onClick={()=>open({mode:'edit',event:row})}/>}
      {!!start && !archived && !past && (!live || current) &&
        <button type="button" className="primary" onClick={()=>start(id)}>{current?'Return to call':'Start notes'}</button>}
    </header>
    <div className="meeting-scroll" ref={log}>
      <div>
        {!archived && <div className="meeting-guests">
          <Icon name="agents" size={16}/><span>You{guests?', '+guests:''}</span>
          {row.readOnly && <small>Managed by the organizer</small>}
        </div>}
        {past?<Notes row={row} work={work} transcript={desktop?.transcript(id)} showTranscript={showTranscript} setTab={setTab}/>:
          current?<p role="status" className="meeting-point">This meeting is live on Work laptop. The transcript and live chat stay on the desktop.</p>:
          <article className="meeting-brief">
            <GeniLabel suffix={prep.ready?enabled?'Meeting brief':'Saved brief':'Meeting chat'}/>
            {prep.ready?<><h3>{brief.title}</h3><p>{brief.summary}</p>
              <div className="meeting-point"><strong>Ask in the meeting</strong><p>{brief.question}</p></div></>:
              <p>{sources[id]?.body || 'I can help you prepare an agenda and identify what needs a decision.'}</p>}
            {!archived && <div className="meeting-links">
              {!!prep.choices.length && <button type="button" className="meeting-sources small" aria-haspopup="dialog"
                title="Choose agents for this meeting" onClick={()=>choose('All')}>
                <Icon name="paperclip" size={14}/>{permitted.length?sourceCount(permitted.length):'Add sources'}<Icon name="chevron" size={13}/></button>}
              {changed.length?<button type="button" className="link" onClick={prepare}>
                {changed.length===1?changed[0]:sourceCount(changed.length)} updated · Refresh brief</button>:
                prep.ready?!!permitted.length && <Tool icon="refresh" label="Refresh brief" onClick={prepare}/>:
                <button type="button" className="primary small" disabled={!enabled && !available.length} onClick={prepare}>Prepare brief</button>}
              {meetings[id]?.target && <button className="link" onClick={()=>navigate('tasks',meetings[id].target)}>
                View task · {meetings[id].target==='export'?'EXP-42':'#18'}</button>}
            </div>}
            {permitted.length<prep.keys.length && <small role="status">Some sources are unavailable. Geni will use only the available ones.</small>}
          </article>}
        {past && !showTranscript && <MeetingHistory row={row} prep={prep} work={work} privateTurns={privateTurns}/>}
        {!current && !showTranscript && <div role="log" className="meeting-thread" aria-label="Meeting conversation">
          <Turns items={past?after:prep.log}/>
          {lookup && <div className="meeting-turn">
            <div className="meeting-you">{lookup.question}</div>
            <strong>Geni · Calendar</strong>
            <p>{lookup.proposal.summary || lookup.proposal.response}</p>
            <CalendarActions result={lookup.proposal} work={work} show={showCalendar}/>
          </div>}
        </div>}
      </div>
    </div>
    {!archived && !current && !showTranscript && <footer>
      {problem && <p role="alert">{problem}</p>}
      {past && phone?<p className="meeting-guidance">Private follow-up questions are available on Work laptop.</p>:
        enabled?<><MeetingComposer id={id} onSend={ask} label={past?'Ask Geni about the decisions…':undefined}/>
          <small>{past?'Follow-ups stay on this desktop.':phone?'Geni live is available on Work laptop.':'This chat continues when you start notes.'}</small></>:
        <div className="meeting-guidance"><span>{connection==='offline'?'Geni is offline.':'Connect AI for Geni chat and live answers.'}</span>
          {phone?<small>Set up on Work laptop.</small>:<SetupLiveAI connection={connection}/>}</div>}
    </footer>}
    {choosing && <SourcesSheet initialFilter={choosing} row={row} state={state} close={()=>choose(false)}
      done={()=>{apply({type:'prepare'});choose(false)}}/>}
  </section>
}

export function Meetings({query:search,setQuery:changeQuery,children,start,write,live,desktop,originalList}) {
  const [local,setLocal]=useState('')
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  const selection=useSelection()
  const calendar=state.work?.calendar
  if (!calendar) return null
  return <CalendarView {...{state,selection,children,start,write,live,desktop,originalList}}
    query={search ?? local} setQuery={changeQuery || setLocal}/>
}

function CalendarView({state,selection,query,setQuery,children,start,write,live,desktop,originalList}) {
  const {work}=state
  const {calendar}=work
  const today=dayOf(calendar.now,calendar.zone)
  const [day,show]=useState(today)
  const [hidden,setHidden]=useState([])
  const [dialog,open]=useState(null)
  const [feedback,setFeedback]=useState('')
  const container=useRef()
  const last=useRef()
  const requested=selection?.type==='calendar'?selection:null
  const selected=calendarEvent(requested?requested.event?.id:selection,work)
  const detail=!!(selected?.start || selected?.cancelled)
  const active=detail?selected:rowsFor(work).find(item=>dayOf(item.start,calendar.zone)===day && !hidden.includes(item.calendar))
  const id=active?.id
  function create() {
    const provider=calendar.calendars.find(info=>info.connected && !info.agent && !hidden.includes(info.id))?.id || 'local'
    open({mode:'new',draft:newDraft(calendar,day,provider)})
  }
  function setDay(next) {
    setQuery('')
    selectWork()
    show(next)
    setFeedback('')
  }
  function toggle(provider) {
    setHidden(list=>list.includes(provider)?list.filter(value=>value!==provider):[...list,provider])
    if (active?.calendar===provider) selectWork()
  }
  function saved(next,message) {
    open(null)
    setQuery('')
    setFeedback(message)
    const event=calendarEvent(next,preview.get().work)
    if (event) setHidden(list=>list.filter(value=>value!==event.calendar))
    selectWork(next)
  }
  useLayoutEffect(()=>{
    if (!requested) return
    if (requested.day) show(requested.day)
    if (!['agenda','sources'].includes(requested.mode)) open(requested)
    selectWork(requested.event?.id)
  },[requested])
  useLayoutEffect(()=>{
    const previous=last.current
    last.current=detail?id:null
    if (detail) {
      if (selected.start) show(dayOf(selected.start,calendar.zone))
      if (container.current.querySelector('.meeting-return')?.offsetWidth)
        container.current.querySelector('.meeting-sheet h2')?.focus({preventScroll:true})
    } else if (previous) container.current.querySelector('[data-record="'+previous+'"]')?.focus({preventScroll:true})
  },[id,selected?.start,detail])
  useLayoutEffect(()=>{
    if (!feedback) return
    const timer=setTimeout(()=>setFeedback(''),3000)
    return ()=>clearTimeout(timer)
  },[feedback])
  return <section className={'meeting-browser'+(phone?' meeting-phone':'')} aria-label="Meetings" ref={container}
    data-open={!!detail} onKeyDown={event=>{
      if (event.key==='Escape' && detail && !event.defaultPrevented && !dialog) {
        event.stopPropagation()
        selectWork()
      }
    }}>
    <MeetingList {...{work,query,setQuery,write,live,originalList,day,setDay,hidden,open,create}} chosen={id}>{children}</MeetingList>
    {active?<MeetingSheet key={id+'-'+stageOf(id,work)} row={active} requestSources={requested?.mode==='sources'} {...{state,start,live,desktop,open}} back={()=>selectWork()}/>:
      <div className="cal-clear"><Icon name="calendar" size={28}/><h3>No meetings selected</h3>
        <button onClick={create}>New meeting</button></div>}
    {feedback && <div className="cal-feedback" role="status">{feedback}</div>}
    {dialog?.mode==='calendars'?<Calendars {...{calendar,hidden,toggle}} close={()=>open(null)}/>:
      dialog && <EventEditor work={work} day={day} initial={dialog} close={()=>open(null)} save={saved}/>}
  </section>
}
