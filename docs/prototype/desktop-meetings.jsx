import { useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { useGeni } from '@app/geni/desktop'
import { GeniMark } from '@app/geni/Common'
import { FormOver } from '@app/Rows'
import { CallTranscript } from '@app/CallTranscript'
import { Icon } from '@app/Icon'
import { selectWork, useSelection } from './LinkedWork'
import { MeetingComposer, MeetingHistory, Meetings, SetupLiveAI, Turns } from './Meetings'
import { sourceCount, SourcesSheet } from './MeetingSources'
import { plan } from './Calendar'
import { connected, meetingPrompt } from './fixtures/geni'
import { GENI_SOURCE_LIMIT } from '@shared/geni'
import { agentReply, approvedReferences, availableHelper, calendarEvent, helperFor, lastQuestion,
  liveAnswer, liveCue, preparation, prepareBrief, recallMeeting, sampleTranscript, sourcePickerIntent, stageOf } from './fixtures/meetings.mjs'
import { approveLive, disableLive, followUp, liveSnapshot, meetingForCall, savedTranscript, subscribeLive, updateLive } from './fixtures/meeting-call'

export { meetingForCall }
const preview=window.parent.preview
const usePreview=()=>useSyncExternalStore(preview.subscribe,preview.get)
export const useLive=()=>useSyncExternalStore(subscribeLive,liveSnapshot)
const model=connection=>connection==='api'?'API model':'ChatGPT'

function transcript(id) {
  const event=calendarEvent(id,preview.get().work)
  const since=event?.start || event?.endedAt-event?.minutes*60000
  const record=savedTranscript(id) || {id,startedAt:since,transcript:sampleTranscript(id,since),marks:[]}
  return <CallTranscript record={record}/>
}

export function DesktopMeetings({list,query,setQuery,openId,setOpenId,liveId,onOpenLive,onWriteDown,children}) {
  const {nav,setOpen}=useGeni()
  const chosen=useSelection()
  const lastChoice=useRef(chosen)
  useLayoutEffect(()=>{
    if (chosen!==lastChoice.current && calendarEvent(chosen,preview.get().work)) setOpen(false)
    lastChoice.current=chosen
  },[chosen])
  const saved=useSyncExternalStore(subscribeLive,()=>savedTranscript(chosen))
  useLayoutEffect(()=>{
    const event=meetingForCall(openId)
    if (event) {
      setQuery('')
      selectWork(event)
      setOpenId(undefined)
    }
  },[openId])
  function start(id) {
    if (liveId) return onOpenLive()
    setOpen(false)
    nav.start(id)
  }
  const desktop={transcript,privateTurns:saved?.questions,after:saved?.after,ask:followUp}
  return <Meetings {...{query,setQuery,start,desktop}} originalList={list} live={liveId}
    write={liveId?onOpenLive:onWriteDown}>{children}</Meetings>
}

export function MeetingConsent({event,onClose,onStart,ongoing=false}) {
  const state=usePreview()
  const row=calendarEvent(event,state.work)
  const [version]=useState(row?.version)
  const ready=connected(state.connection)
  const [useAI,setAI]=useState(ready)
  const [error,setError]=useState('')
  const [busy,setBusy]=useState(false)
  const prepared=event && preparation(event,state.work)
  const options=(prepared?.briefs || []).filter(ref=>!prepared.stale.includes(ref) && availableHelper(ref.key,state))
  const [include,setInclude]=useState(()=>ongoing?[]:options.map(ref=>ref.key))
  const enable=ready && (ongoing || useAI)
  const expired=!!event && (!row || row.version!==version || stageOf(event,state.work)!==(ongoing?'live':'upcoming'))
  async function begin() {
    if (busy || expired) return
    if (ongoing) {
      if (!ready) return onClose()
      if (liveSnapshot()?.event!==event) return onClose()
      updateLive({connection:state.connection,references:approvedReferences(event,state,include)})
      return onClose()
    }
    try {
      setBusy(true)
      const id=event || (await plan({op:'save-event',draft:{calendar:'local',title:'Quick meeting',
        start:state.work.calendar.now,minutes:30,guests:[]}})).id
      approveLive(enable?state.connection:null,id,enable?include:[])
      onStart({event:id,replies:false})
    } catch(error) {setError(error.message);setBusy(false)}
  }
  const title=ongoing?'Use Geni for live answers':'Before taking notes'
  return <FormOver label={title} className="meeting-consent g-dialog meeting-permission" onClose={onClose} onSubmit={begin}>
    <h2>{title}</h2>
    <p>{ongoing?'Ask everyone before using this call’s transcript for AI help.':
      'Ask everyone on the call for permission to transcribe'+(enable?' and use AI for live help':'')+'.'}</p>
    {ready?<div className="meeting-options">
      {!ongoing?<label><input type="checkbox" checked={useAI} onChange={e=>setAI(e.target.checked)}/>
        <span>Use Geni for live answers<small>{model(state.connection)} uses the live transcript. Replies stay private on this desktop.</small></span>
      </label>:<p>Geni uses the live transcript with {model(state.connection)}. Replies stay private on this desktop.</p>}
      {enable && !!options.length && <details className="meeting-consent-sources">
        <summary>{include.length?'Include '+sourceCount(include.length):'Transcript only · Add sources'}</summary>
        <button type="button" className="link" onClick={()=>setInclude(include.length?[]:options.map(ref=>ref.key))}>
          {include.length?'Clear all':'Select all'}</button>
        <div className="meeting-included">{options.map(ref=><label key={ref.key}>
          <input type="checkbox" aria-label={'Include '+ref.name} checked={include.includes(ref.key)} onChange={e=>setInclude(
            e.target.checked?[...include,ref.key]:include.filter(key=>key!==ref.key))}/>
          <span>{ref.name}<small>{ref.summary}</small></span>
        </label>)}</div>
      </details>}
      {enable && !!prepared?.stale.length && <small role="status">A source changed. Refresh the brief before including it.</small>}
    </div>:<p className="hint">Notes only. Connect AI to Geni for live answers.</p>}
    <p className="hint">This preview uses a sample transcript. Your microphone stays off.</p>
    {(error || expired) && <p role="alert">{error || 'The invitation changed. Reopen it to continue.'}</p>}
    <div className="row"><button type="button" onClick={onClose}>Cancel</button>
      <button type="submit" disabled={expired || busy || ongoing && !ready} className="primary">{ongoing?'Everyone agreed · Enable Geni':'Everyone agreed · Start notes'}</button></div>
  </FormOver>
}

// The live meeting and the general Geni panel never render competing inputs.
export function LiveTools() {
  const {open,setOpen}=useGeni()
  const state=usePreview()
  const live=useLive()
  const [enable,setEnable]=useState(false)
  if (!live) return null
  const enabled=connected(state.connection) && live.connection===state.connection
  return <>
    <div className="meeting-help">
      {enabled?<button className="small" aria-expanded={open} onClick={()=>setOpen(!open)}>
        <Icon name="sparkle" size={14}/>Geni live</button>:
        <span className="hint">Taking notes · Geni live is off</span>}
      {!connected(state.connection) && <SetupLiveAI connection={state.connection}/>}
      {connected(state.connection) && !enabled && <button className="small" onClick={()=>setEnable(true)}>Enable Geni live</button>}
      <small>Sample call · No audio captured</small>
    </div>
    {enable && <MeetingConsent event={live.event} ongoing onClose={()=>setEnable(false)}/>}
  </>
}

// A background check is one turn in the event conversation. The fixture gets
// the selected agent and typed question, never messages or transcript data.
function checkSource(live,key,text) {
  const agent=helperFor(key,preview.get().work)
  const id=crypto.randomUUID()
  const pending={id,question:text,key,agent:agent.name,waiting:true}
  updateLive({questions:[...live.questions,pending]})
  setTimeout(()=>{
    const active=liveSnapshot()
    if (active?.callId!==live.callId || active.event!==live.event || active.connection!==live.connection ||
      !active.questions.some(q=>q.id===id && q.waiting)) return
    const state=preview.get()
    const available=availableHelper(key,state) && preparation(live.event,state.work).choices.includes(key)
    const answer=available?agentReply(live.event,key,text,state.work):'This profile is offline. Nothing was shared.'
    updateLive({questions:active.questions.map(q=>q.id===id?{...q,answer,waiting:false,failed:!available}:q)})
  },950)
}

export function LivePanel() {
  const live=useLive()
  const state=usePreview()
  const {call,setOpen}=useGeni()
  const [choosing,choose]=useState(false)
  const [target,route]=useState('')
  const log=useRef()
  const footer=useRef()
  const prompt=live?.questions || []
  const last=lastQuestion(call.transcript)
  useLayoutEffect(()=>{
    if (log.current) log.current.scrollTop=log.current.scrollHeight
  },[prompt,last?.id])
  useLayoutEffect(()=>{
    if (target && !availableHelper(target,state)) route('')
    else if (target) footer.current?.querySelector('textarea')?.focus()
  },[target,state.work.sharedSessions,state.connection])
  if (!live) return null
  const row=calendarEvent(live.event,state.work)
  if (!row) return null
  const prep=preparation(live.event,state.work)
  const cue=liveCue(call.transcript)
  const choices=prep.choices.filter(key=>availableHelper(key,state))
  const agent=choices.includes(target)?helperFor(target,state.work):null
  const additional=live.references.map(ref=>helperFor(ref.key,state.work)?.sessionId).filter(Boolean)
  function ask(text,check=false) {
    if (!text || live.connection!==preview.get().connection || liveSnapshot()?.callId!==live.callId) return false
    const filter=!target && choices.length && sourcePickerIntent(text)
    if (filter) {
      choose(filter)
      return true
    }
    if (check && target) {
      if (!choices.includes(target)) return false
      checkSource(live,target,text)
      route('')
    } else {
      meetingPrompt(row.id,text,{live:live.callId,additional})
      const answer=recallMeeting(text,prep.log,prompt) ?? liveAnswer(text,call.transcript,live.references)
      updateLive({questions:[...prompt,{question:text,answer}]})
    }
    footer.current?.querySelector('textarea')?.focus({preventScroll:true})
  }
  function include(index) {
    const result=prompt[index]
    if (!choices.includes(result.key) || result.failed || result.waiting) return
    const session=helperFor(result.key,state.work)?.sessionId
    if (session && !additional.includes(session) && additional.length>=GENI_SOURCE_LIMIT) {
      choose('All')
      return
    }
    const reference={key:result.key,name:result.agent,text:result.answer,fromQuestion:result.id}
    updateLive({references:[...live.references.filter(item=>item.key!==result.key),reference],
      questions:prompt.map(q=>q.key===result.key?{...q,used:q===result}:q)})
  }
  function select(keys) {
    const references=keys.filter(key=>choices.includes(key)).map(key=>{
      const source=prepareBrief(row.id,key,state.work)
      return live.references.find(item=>item.key===key) || {key,name:source.name,text:source.summary}
    })
    updateLive({references,questions:prompt.map(q=>q.used && !keys.includes(q.key)?{...q,used:false}:q)})
    choose(false)
  }
  return <aside className="g-panel preview-chat meeting-geni" id="geni-panel" aria-label="Geni live"
    data-geni-session={row.id} onKeyDown={e=>{if(e.key==='Escape')target?route(''):setOpen(false)}}>
    <header className="g-head">
      <GeniMark state="online"/>
      <div className="g-identity g-grow"><b>Geni · Live</b><small title={row.title}>{row.title}</small></div>
      <button type="button" className="g-icon" onClick={()=>setOpen(false)} aria-label="Close Geni"><Icon name="close"/></button>
    </header>
    <div className="g-scroll" ref={log}>
      <div className="g-thread" role="log" aria-label="Meeting conversation">
        <MeetingHistory {...{row,prep}} work={state.work}/>
        <article className="g-message">
          <div className="g-line"><b>Geni</b><small>Private · {model(live.connection)}</small></div>
          <p className="g-body" aria-live="polite">{last?(last.voiceName || 'Someone')+' asked “'+last.text+'”':'I’m ready for a live question.'}</p>
          {cue && <p className="g-body meeting-cue">{cue}</p>}
          <div className="g-actions">
            <button className="small" onClick={()=>ask('What should I say?')}>What should I say?</button>
            <button className="small" onClick={()=>ask('Catch me up')}>Catch me up</button>
          </div>
        </article>
        <Turns items={prompt} onUse={include}/>
      </div>
    </div>
    <details className="meeting-context">
      <summary>{live.references.length?'Live transcript + '+sourceCount(live.references.length):'Live transcript only'}</summary>
      <div className="meeting-privacy">
        {!!prep.choices.length && <button className="small" onClick={()=>choose('All')}>Edit sources</button>}
        <button className="link" type="button" onClick={disableLive}>Turn off Geni live</button>
      </div>
      {live.references.map(ref=><p key={ref.key}><b>{ref.name}</b> · {ref.text}</p>)}
    </details>
    <footer ref={footer}>
      <MeetingComposer id={row.id} route={agent?.name} routeId={target} onSend={text=>ask(text,true)}
        label={agent?'Question for '+agent.name+'…':'Ask Geni about this call…'}
        tools={!!choices.length && <div className="meeting-route">
          <button type="button" className="route-select" aria-label="Check with an agent" aria-haspopup="dialog"
            title="Check once with an agent" onClick={()=>choose('check')}>
            <Icon name={agent?'agents':'sparkle'} size={14}/><span>{agent?.name || 'Geni live'}</span>
            <Icon name="chevron" size={13}/>
          </button>
          {agent && <><button type="button" className="link" onClick={()=>route('')}>Back to Geni</button>
            <small>Only this question goes to {agent.name} · {agent.profile.agent}.</small></>}
        </div>}/>
    </footer>
    {choosing && <SourcesSheet row={row} state={state} live={live} single={choosing==='check'} initialFilter={choosing==='check'?'All':choosing}
      close={()=>choose(false)} done={choosing==='check'?key=>{route(key);choose(false)}:select}/>}
  </aside>
}
