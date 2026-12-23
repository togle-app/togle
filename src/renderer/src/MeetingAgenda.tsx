import { chatTurns } from '@shared/chat-turns'
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { calendarName, isAgentCalendar, type GeniEvent, type GeniSnapshot } from '@shared/geni'
import { agendaGroups, briefPrompt, calendarLabel, calendarNotice, clock, dayLabel, dayOf, editMeeting, eventStatus, newEvent,
  range, visibleEvents, type CalendarRoute } from '@shared/calendar'
import { chosenSources, meetingSources, sourceCount, sourceFilterFor, sourceIds } from '@shared/meeting-sources'
import type { CallSession } from '@shared/types'
import { Tool, CalendarSettings, EventEditor, Sheet, Week } from './Calendar'
import { SourcesSheet } from './MeetingSources'
import { proposalLabel } from '@shared/geni-review'
import { GeniMark } from './geni/Common'
import { useGeni } from './geni/desktop'
import { Icon } from './Icon'
import { Markdown } from './Markdown'
import { LinkTask } from './WorkLinks'
import './meeting-agenda.css'

type Props = {
  calendar: GeniSnapshot
  query: string
  setQuery(value:string):void
  list:RefObject<HTMLDivElement | null>
  onWriteDown():void
  onOpenLive():void
  liveId?:string
  openNotes(id:string):void
  children: ReactNode
}
const api=window.togle

export function MeetingAgenda({calendar,query,setQuery,list,liveId,onWriteDown,onOpenLive,openNotes,children}:Props) {
  const {client, state, nav, setOpen} = useGeni()
  const {zone,now} = calendar
  const today=dayOf(now,zone)
  const [date,changeDay]=useState<string>()
  const day=date ?? today
  const [searching,search]=useState(!!query)
  const [selected,select]=useState<string>()
  const [dialog,showDialog]=useState<CalendarRoute>()
  const [issue,problem]=useState('')
  const [saved,confirm]=useState<string>()
  const [explicit,openDetail]=useState(false)
  const groups=agendaGroups(calendar,day,query)
  const notice=calendarNotice(calendar,query.trim()?undefined:day)
  const rows=groups.flatMap(g=>g.rows)
  const events=visibleEvents(calendar)
  const current=events.find(e=>e.id===selected)
  const row=current ?? (query.trim()?undefined:rows.find(e=>!e.cancelled && (!e.past || e.live)))
  const editing=calendar.events.find(e=>e.id===dialog?.event)
  const connected=calendar.calendars.filter(c=>c.connected)
  const unavailable=state.offline || calendar.paused || !!calendar.setup?.locked || !!calendar.setup?.unreadable
  function pick(e?:GeniEvent) {
    select(e?.id)
    openDetail(!!e)
    if (e?.start) changeDay(dayOf(e.start,zone))
    if (e) setOpen(false)
  }
  function open(route:CalendarRoute) {
    problem('')
    const record=route.event && events.find(e=>e.id===route.event)
    if (route.event && (!record || (route.version !== undefined && record.version!==route.version))) {
      showDialog(undefined)
      return problem('This event changed or its calendar is hidden. Review Calendars and open it again.')
    }
    if (record) pick(record)
    if (route.mode==='agenda') {
      setQuery(''); search(false); select(undefined); openDetail(false); changeDay(route.day)
    }
    showDialog(['agenda','meeting'].includes(route.mode)?undefined:route)
  }
  const target=nav.work?.page==='meeting'?nav.work:undefined
  useEffect(()=>{
    if (target) open(target.route ?? {mode:target.sources?'sources':target.event?'meeting':'agenda',event:target.event})
  },[target])
  useEffect(()=>{
    if (!saved) return
    const updated=calendar.events.find(e=>e.id===saved)
    if (updated) {
      setQuery(''); search(false); pick(updated); confirm(undefined)
      if (!events.includes(updated)) problem('Meeting saved. Show its calendar in Calendars to see it here.')
    }
  },[saved,calendar.events])
  useEffect(()=>{
    if (selected && !current) {select(undefined);openDetail(false)}
    if (dialog?.event && !editing) showDialog(undefined)
  },[selected,current,dialog,editing])
  useEffect(()=>{
    if (!issue) return
    const timer=setTimeout(()=>problem(''),8000)
    return ()=>clearTimeout(timer)
  },[issue])
  useEffect(()=>{
    const timer=setInterval(()=>{if(!document.hidden) void client.refresh()},60_000)
    return ()=>clearInterval(timer)
  },[client])
  const close=()=>showDialog(undefined)
  const create=()=>open({mode:'new',draft:newEvent(calendar,day)})
  const askBrief=async(id:string)=>{
    const active=client.get()
    if (active.mode!=='meeting'||active.event!==id||active.live||active.after) return
    await client.ask(briefPrompt,{brief:true})
  }
  return <div className="meeting-browser" data-open={explicit && !!current}>
    <div className="meeting-list">
      <header><h2>Meetings</h2>
        <Tool icon="search" label="Search meetings" aria-expanded={searching}
          onClick={()=>{search(!searching);setQuery('')}}/>
        <button type="button" className="small" aria-label="New meeting" disabled={unavailable} onClick={create}>
          <Icon name="plus" size={14}/>New</button>
      </header>
      {searching && <label className="meeting-search"><Icon name="search" size={15}/>
        <input type="search" autoFocus aria-label="Search meetings and transcripts" placeholder="Search meetings and transcripts"
          value={query} onChange={e=>{setQuery(e.target.value);select(undefined);openDetail(false)}}
          onKeyDown={e=>{if(e.key==='Escape'){e.stopPropagation();setQuery('');search(false)}}}/>
      </label>}
      {!query.trim() && <Week calendar={calendar} events={events} day={day} setDay={next=>{
        changeDay(next);select(undefined);openDetail(false)
      }}/>}
      <div ref={list} className="cal-agenda">
        {!query.trim() && !connected.length && !notice && <div className="cal-onboarding">
          <strong>Bring your meetings into Togle</strong>
          <p>Use your agent’s calendar to see upcoming meetings and prepare with Geni.</p>
          <button className="primary small" disabled={unavailable} onClick={()=>open({mode:'calendars'})}>Connect calendar</button>
        </div>}
        {notice && <p className="meeting-empty" role="status">
          <button className="link" onClick={()=>open({mode:'calendars'})}>{notice}</button></p>}
        {!notice && !groups.length && (query.trim() || !!connected.length) && <p className="meeting-empty">
          {query.trim()?'No matching events.':'No meetings on this day.'}</p>}
        {groups.map(group=><section aria-label={group.title} key={group.title}>
          <h3 className="tasks-label">{group.title}</h3>
          {group.rows.map(e=><button key={e.id} type="button" className="meeting-pick" data-record={e.id}
            data-provider={e.calendar} aria-current={row?.id===e.id || undefined} title={e.title} onClick={()=>pick(e)}>
            <span className="cal-rail"/><span><strong>{e.title}</strong>
              <small>{isAgentCalendar(e.calendar) ? calendarLabel(e.calendar,calendar) : calendarName(e.calendar)} · {eventStatus(e)}</small></span>
            {e.start && <time>{query || e.past ? dayLabel(e.start,calendar):clock(e.start,zone)}</time>}
          </button>)}
        </section>)}
        {(day===today || query.trim()) && <div className="meeting-archive">{children}</div>}
      </div>
      <div className="cal-list-footer">
        <button type="button" className="cal-manage" aria-label="Manage calendars" disabled={unavailable} onClick={()=>open({mode:'calendars'})}>
          <Icon name="calendar" size={16}/>Calendars
          {connected.filter(c=>!c.hidden).map(c=><i key={c.id} className="cal-dot" data-provider={c.id}/>)}
        </button>
        <button type="button" className="small" onClick={liveId?onOpenLive:onWriteDown}>
          <Icon name="mic" size={14}/>{liveId?'Return to live':'Quick notes'}</button>
      </div>
    </div>
    {row ? <MeetingSheet key={row.id} {...{row,calendar,openNotes,open,liveId,onOpenLive}} prepare={()=>void askBrief(row.id)}
      back={()=>{select(undefined);openDetail(false)}}/> :
      <div className="cal-clear"><Icon name="calendar" size={28}/><h3>{calendar.paused?'Geni is paused':'Select a meeting'}</h3>
        {!unavailable && <button className="small" onClick={create}>New meeting</button>}
      </div>}
    {issue && <p role="alert" className="cal-feedback">{issue}</p>}
    {dialog?.mode==='calendars' && <CalendarSettings close={close}/>}
    {dialog?.mode==='sources' && editing && <SourcesSheet key={editing.id} row={editing} close={close}
      initialFilter={dialog.filter} done={()=>{close();void askBrief(editing.id)}}/>}
    {dialog && (dialog.mode==='new' || ((dialog.mode==='edit' || dialog.mode==='cancel') && editing)) &&
      <EventEditor key={dialog.mode+(editing?.id ?? '')} initial={dialog.draft ?? editing ?? newEvent(calendar,day)} event={editing}
        cancelling={dialog.mode==='cancel'} cancel={editing?()=>open({mode:'cancel',event:editing.id,version:editing.version}):undefined} close={close} save={id=>{close();if(id)confirm(id);else pick()}}/>}
  </div>
}

function MeetingSheet({row,calendar,openNotes,open,liveId,onOpenLive,back,prepare}:{
  row:GeniEvent; calendar:GeniSnapshot; open(route:CalendarRoute):void
  liveId?:string; onOpenLive():void; openNotes(id:string):void; back():void; prepare():void
}) {
  const {client,nav,status,state,show,open:panel,openTask} = useGeni()
  const log=useRef<HTMLDivElement>(null)
  const follow=useRef(false)
  const [recap,editRecap]=useState(false)
  const [followUpSources,editSources]=useState(false)
  const [notes,record]=useState<CallSession>()
  const current=!!row.live || !!row.call && row.call===liveId
  const ended=!!row.endedAt && !!row.call
  const ready=status==='online' && !state.offline
  const same=state.mode==='meeting' && state.event===row.id && !state.live && (ended?state.after===row.call:!state.after)
  const pending=same?state.pending:undefined
  const editable=!row.cancelled && !row.past && !current && !row.readOnly && !state.offline && !calendar.paused
  const sources=meetingSources(calendar,row)
  const approved=chosenSources(sources,row)
  const needsReview=approved.length!==sourceIds(row).length
  const openSources=()=>open({mode:'sources',event:row.id,version:row.version})
  const suggestions=calendar.work?.suggestions.filter(s=>s.event===row.id) ?? []
  function enter() {
    if (current || state.live || same) return
    if (ended && row.call) client.followUp(row.call,row.id)
    else client.meeting(row.id)
  }
  useLayoutEffect(()=>{
    if (!panel) enter()
  },[row.id,ended,current,state.live,panel])
  useEffect(()=>{
    const call=row.call
    if (!ended || !call) return
    let revision=0
    function refresh() {
      const token=++revision
      void api.callSession(call!).then(session=>{
        if (token===revision) record(session ?? undefined)
      },()=>{if (token===revision) record(undefined)})
    }
    refresh()
    const off=api.onCallSessions(update=>{if (!update.id || update.id===call) refresh()})
    return ()=>{revision++;off()}
  },[row.call,ended])
  const messages=same ? state.messages : []
  const previous=messages.filter(m=>m.phase!=='after')
  const after=messages.filter(m=>m.phase==='after')
  const last=messages.at(-1)
  useLayoutEffect(()=>{
    const el=log.current
    if (el && (follow.current || pending && !pending.answer)) {
      el.scrollTop=el.scrollHeight
      follow.current=true
    }
  },[pending?.id,pending?.answer,last?.id])
  function ask() {
    if (!same || !state.draft.trim() || pending || !ready) return
    const filter=sourceFilterFor(state.draft)
    if (filter) {
      client.setDraft('')
      if (ended) editSources(true)
      else open({mode:'sources',event:row.id,version:row.version,filter})
      return
    }
    follow.current=true
    void client.ask(state.draft)
  }
  function conversation(items:typeof messages) {
    return chatTurns(items,m=>m.role==='user').map(turn=>(
      <div className="meeting-turn" key={turn[0].id}>
        {turn.map(m=>m.role==='user'?<div className="meeting-you" key={m.id}>{m.text}</div>:<div className="meeting-answer" key={m.id}>
          <strong>{m.author || 'Geni'}</strong><div className="meeting-body"><Markdown text={m.text}/></div>
          {m.calendar?.items?.map(id=>{
            const event=calendar.events.find(e=>e.id===id)
            return event && <button className="link" key={id} onClick={()=>open({mode:'meeting',event:id})}>
              {event.start && clock(event.start,calendar.zone)} {event.title}</button>
          })}
          {m.calendar && <button className="small" onClick={()=>client.openCalendar(m.calendar!.route)}>{m.calendar.label}</button>}
          {ready && m.proposals?.map((proposal,index)=><button key={index} type="button" className="small"
            onClick={()=>{
              if (proposal.kind==='open') {
                if (calendar.sessions.some(s=>s.id===proposal.id)) openTask(proposal.id)
                else client.error('That session is no longer available.')
                return
              }
              nav.follow({page:'meeting',event:row.id})
              client.review(proposal,m.epoch)
            }}>{proposalLabel(proposal)}</button>)}
        </div>)}
      </div>
    ))
  }
  const note=notes?.summary || notes?.notes
  const past=ended || !!row.recap
  return <section className="meeting-sheet" aria-label={row.title} data-meeting={row.id}>
    <header>
      <button className="meeting-return" aria-label="Back to meetings" onClick={back}><Icon name="back" size={19}/></button>
      <div><h2 tabIndex={-1}>{row.title}</h2>
        <span className="cal-when" title={calendarLabel(row.calendar,calendar)}><i className="cal-dot" data-provider={row.calendar}/>
          {row.cancelled?'Saved in Togle · Off calendar':calendarName(row.calendar)+(row.start?
            ' · '+dayLabel(row.start,calendar)+' · '+range(row,calendar):' · Unscheduled')}</span>
      </div>
      {editable && <Tool icon="pencil" label="Edit meeting" onClick={()=>open(editMeeting(row))}/>}
      {current ? <button className="primary" onClick={onOpenLive}>Return to call</button>
        : !liveId && !row.cancelled && !row.past && <button className="primary" onClick={()=>nav.start(row.id)}>Start notes</button>}
    </header>
    <div className="meeting-scroll" ref={log} onScroll={e=>{
      const box=e.currentTarget
      follow.current=box.scrollHeight-box.clientHeight-box.scrollTop<60
    }}>
      <div>
        {!row.cancelled && <div className="meeting-guests">
          <Icon name="agents" size={16}/><span>{['You',...row.guests].join(', ')}</span>
          {row.readOnly && <small>{isAgentCalendar(row.calendar) ? 'Read only · Edit in your calendar' : 'Managed by the organizer'}</small>}
        </div>}
        <article className="meeting-brief">
          <div className="meeting-author"><GeniMark state={status}/><b>Geni</b>
            <small>{current?'Live meeting':past?'Meeting notes':row.brief?'Meeting brief':'Meeting chat'}</small></div>
          {current ? <p>This meeting is live. Return to the call for the transcript and private answers.</p> :
            past ? <div className="meeting-notes-preview">
              {row.recap || note ? <Markdown text={row.recap?.text || note || ''}/> : <p>Open the recording details to review the transcript and notes.</p>}
              <div className="meeting-links">
                {row.call && <button className="small" onClick={()=>openNotes(row.call!)}>Notes and transcript</button>}
                {ended && ready && same && <button type="button" className="small" onClick={()=>editSources(true)} disabled={!!pending}>
                  <Icon name="paperclip" size={14}/>{client.callSources()?.length?sourceCount(client.callSources()!.length):'Add sources'}</button>}
                {ended && !state.offline && <button className="link" onClick={()=>editRecap(true)}>{row.recap?'Edit shared recap':'Review and share recap'}</button>}
                <LinkTask source={{kind:'meeting',id:row.id}} create={false}/>
              </div>
              {suggestions.map(item=><div key={item.id} className="meeting-follow">
                <span>{item.text}</span><LinkTask source={{kind:'followup',id:item.id}}/>
              </div>)}
            </div> :
            <>
              {row.brief ? <div className="meeting-body"><Markdown text={row.brief.text}/></div>:
                <p>{row.cancelled?'This meeting was cancelled. Your saved preparation is still here.':'Prepare an agenda, check progress or decide what to ask.'}</p>}
              {!row.cancelled && <div className="meeting-links">
                <button className="meeting-sources small" disabled={!ready || !!state.live || !!pending} onClick={openSources}>
                  <Icon name="paperclip" size={14}/>{sourceIds(row).length?sourceCount(sourceIds(row).length):'Add sources'}<Icon name="chevron" size={13}/>
                </button>
                <button className={row.brief?'link':'primary small'} disabled={!ready || !same || !!pending} onClick={needsReview?openSources:prepare}>
                  {needsReview?'Review sources':row.brief?'Refresh brief':'Prepare brief'}</button>
                <LinkTask source={{kind:'meeting',id:row.id}} create={false}/>
              </div>}
              {(row.brief?.stale || needsReview) && <small role="status">Your sources changed. Review them before relying on this brief.</small>}
            </>}
        </article>
        {!current && <div role="log" className="meeting-thread" aria-label="Meeting conversation">
          {past && (!!previous.length || row.brief) && <details className="meeting-history-toggle">
            <summary>Preparation and live conversation</summary>
            {row.brief && !previous.some(m=>m.text===row.brief?.text) && <Markdown text={row.brief.text}/>}
            {conversation(previous)}
          </details>}
          {conversation(past?after:messages.filter((m,i)=>m.text!==row.brief?.text && !(m.text===briefPrompt && messages[i+1]?.text===row.brief?.text)))}
          {pending && <div className="meeting-turn">
            <div className="meeting-you">{pending.text}</div><strong>Geni</strong>
            {pending.answer?<Markdown text={pending.answer} streaming/>:<span role="status">Working…</span>}
          </div>}
        </div>}
      </div>
    </div>
    {!current && !row.cancelled && !(panel && same) && <footer>
      {same && state.error && <p role="alert">{state.error}</p>}
      {state.live?<div className="meeting-guidance">Finish the live meeting first.<button onClick={onOpenLive}>Return to call</button></div>:
        !ready?<div className="meeting-guidance">
          <span>{calendar.paused?'Geni is paused.':'Connect AI for meeting chat and live answers.'}</span>
          <button className="small" onClick={()=>show()}>{calendar.paused?'Open Geni':'Set up Geni'}</button>
        </div>:<>
          <form className="meeting-composer" onSubmit={e=>{e.preventDefault();ask()}}><div>
            <textarea rows={1} maxLength={6000} aria-label="Message Geni about this meeting" disabled={!same}
              placeholder={ended?'Ask Geni about the decisions…':'Ask Geni about this meeting…'}
              value={same?state.draft:''} onChange={e=>client.setDraft(e.target.value)}
              onKeyDown={e=>{if(e.key==='Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {e.preventDefault();ask()}}}/>
            {pending?<button type="button" aria-label="Stop Geni" onClick={client.stop}><Icon name="stop"/></button>:
              <button type="submit" aria-label="Send to Geni" disabled={!same || !state.draft.trim()}><Icon name="send"/></button>}
          </div></form>
          <small>{ended?'Follow-up stays on this computer.':'Your preparation continues in this meeting.'}</small>
        </>}
    </footer>}
    {followUpSources && same && ended && <SourcesSheet live row={row} done={()=>editSources(false)} close={()=>editSources(false)}/>}
    {recap && <Recap row={row} notes={note} close={()=>editRecap(false)}/>}
  </section>
}

function Recap({row,notes,close}:{row:GeniEvent;notes?:string;close():void}) {
  const {client,state,view}=useGeni()
  const [initial]=useState(row)
  const [text,write]=useState(row.recap?.text || (notes ?? '').slice(0,6000))
  const [lines,edit]=useState(()=>view?.work?.suggestions.filter(s=>s.event===row.id).map(s=>s.text).join('\n') || '')
  const followUps=lines.split(/\r?\n/).map(s=>s.trim()).filter(Boolean)
  const stale=initial.version!==row.version || initial.call!==row.call
  const error=stale?'This meeting changed. Reopen the recap to review the latest notes.':
    followUps.length>20 || followUps.some(s=>s.length>300)?'Add up to 20 follow-ups of 300 characters each.':''
  return <Sheet title="Review meeting recap" close={close}>
    <form className="cal-editor" onSubmit={async e=>{
      e.preventDefault()
      if (!error && text.trim() && initial.call && await client.change({op:'meeting-recap',call:initial.call,
        id:initial.id,version:initial.version,text,followUps},view?.epoch,true)) close()
    }}>
      <p>Only the text below appears on your paired devices. Guests receive nothing. Your transcript and live conversation stay on this computer.</p>
      <label>Recap<textarea rows={6} maxLength={6000} value={text} onChange={e=>write(e.target.value)} required/></label>
      <label>Suggested tasks · one per line<textarea rows={3} value={lines} onChange={e=>edit(e.target.value)} /></label>
      {(error || state.error) && <p role="alert">{error || state.error}</p>}
      <footer><button type="button" onClick={close}>Cancel</button>
        <button className="primary" type="submit" disabled={state.busy || !text.trim() || !!error}>Share recap</button></footer>
    </form>
  </Sheet>
}
