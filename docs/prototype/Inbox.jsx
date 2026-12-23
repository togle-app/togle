import { chatTurns } from '@shared/chat-turns'
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { change, navigate, selectWork, TaskButton, useSelection, WorkIcon } from './LinkedWork'
import { initialWork, linkedTask, sources } from './fixtures/work.mjs'
import {
  backgroundAgents, canDiscuss, conversation, discuss, latestReview, openReports,
  reviewForJob, reviewForMessage, reviews
} from './fixtures/reviews.mjs'
import { stamp, timeOf } from './schedule-view'
import './inbox.css'

const preview=window.parent.preview
const mobile=window.frameElement.id==='phone'
const drafts=new Map()
const icons={
  Email:'M5 5h14q2 0 2 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 2-2ZM4 7l8 6 8-6',
  Slack:'M10 3 6 21M18 3l-4 18M4 8h17M3 16h17',
  Jira:'M12 3 21 10 12 17 3 10ZM5 16l7 5 7-5',
  schedule:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M12 7v5l3 2',
  check:'m4 12 5 5L20 6',
  back:'M20 12H4m7 7-7-7 7-7',
  up:'M12 20V4m-7 7 7-7 7 7',
  lock:'M7 11V8a5 5 0 0 1 10 0v3M6 11h12q1 0 1 1v8H5v-8q0-1 1-1Z',
  copy:'M8 8h12v13H8zM4 16V4h12',
  quote:'M4 7h6v6l-4 5M14 7h6v6l-4 5'
}
function Glyph({icon,size=16}) {
  return <svg aria-hidden="true" width={size} height={size} fill="none" stroke="currentColor" viewBox="0 0 24 24"
    strokeLinecap="round" strokeLinejoin="round" strokeWidth="1.8"><path d={icons[icon]}/></svg>
}
const nameOf=agent=>agent.service+' · '+agent.profile.name
export function Mark({agent}) {
  return <span className="inbox-mark" data-service={agent.service} data-profile={agent.profile.name}>
    <Glyph icon={agent.service} size={18}/>
  </span>
}
function day(at) {
  const label=stamp(at).split(' at ')[0]
  return label[0].toUpperCase()+label.slice(1)
}

function InboxList({state,selected}) {
  const work=state.work ?? initialWork
  const alerts=reviews.map(row=>latestReview(row,work))
  const at=row=>row.received || state.reported?.[row.source]
  alerts.sort((a,b)=>at(b)-at(a))
  return <div className="inbox-list">
    <h2>Inbox</h2>
    <h3 className="tasks-label">Background agents</h3>
    {backgroundAgents.filter(agent=>!agent.onDemand || !state.accountCase).map(agent=>{
      const count=openReports(agent,work).length
      const active=agent.agentKey===selected
      return <button type="button" key={agent.agentKey} className="inbox-agent" data-agent={agent.id}
        aria-current={active || undefined} onClick={()=>selectWork(agent.agentKey)}
        aria-label={'Chat with '+agent.profile.name+' '+agent.role.replace('Email','email')}>
        <Mark agent={agent}/><span>{agent.service} <span>· {agent.profile.name}</span></span>
        {!!count && <span className="inbox-total">{count}</span>}
      </button>
    })}
    <div className="inbox-updates">
      {alerts.map((row,index)=>{
        const handled=work.handled.includes(row.source)
        const current=selected===row.source
        return <div key={row.source} data-record={row.source}>
          {(!index || day(at(row))!==day(at(alerts[index-1]))) &&
            <h3 className="tasks-label">{day(at(row))}</h3>}
          <button type="button" className="inbox-alert" data-handled={handled} aria-current={current || undefined}
            onClick={()=>selectWork(row.source)}>
            <span className="inbox-alert-meta">
              <span>{nameOf(row)}</span>
              <time dateTime={new Date(at(row)).toISOString()}>{timeOf(at(row))}</time>
            </span>
            <span>{row.headline}</span>
            {handled && <small><Glyph icon="check" size={12}/>Handled</small>}
          </button>
        </div>
      })}
    </div>
  </div>
}

function Topics({rows}) {
  return <div className="inbox-topics">{rows.map(row=>
    <button type="button" key={row.source} onClick={()=>selectWork(row.source)}>
      {row.headline}<WorkIcon name="more" size={15}/>
    </button>)}</div>
}

function Overview({agent,work}) {
  if (agent.onDemand) return <div className="inbox-overview">
    <strong>{agent.mailbox}</strong>
    <p>{agent.note}</p>
  </div>
  const reports=openReports(agent,work)
  const item={Email:'email',Slack:'mention',Jira:'ticket'}[agent.service]
  return <div className="inbox-overview">
    <strong>{agent.role}</strong>
    <p>{reports.length?'You have '+reports.length+' '+item+(reports.length===1?'':'s')+' to review.':
      'You’ve handled everything here. You can still ask me a question.'}</p>
    <Topics rows={reports}/>
  </div>
}

function Source({review,at,children,quote}) {
  const item=sources[review.source]
  return <article className="inbox-report">
    <div className="inbox-byline"><strong>{review.role}</strong><time>{stamp(at)}</time>
      <TurnTools text={review.note} quote={quote}/>
    </div>
    <p>{review.note}</p>
    <blockquote>
      <strong>{[item.from,item.channel || item.key || item.title,item.status].filter(Boolean).join(' · ')}</strong>
      <p>{review.body ?? item.body}</p>
    </blockquote>
    {children}
  </article>
}

function Actions({review,send,work,hasDraft,available}) {
  const id=review.source
  const handled=work.handled.includes(id)
  const session=linkedTask(work,id)?.related.find(key=>sources[key].kind==='session')
  const ticket=review.service==='Jira'
  const prompt=ticket?'Draft update':'Draft reply'
  return <div className="inbox-actions">
    {!hasDraft && available && <button className="primary small" type="button" onClick={()=>send(prompt)}>{prompt}</button>}
    <TaskButton id={id}/>
    {ticket && session && <button type="button" className="small"
      onClick={()=>navigate('session',sources[session].key)}>Open {sources[session].title} session</button>}
    <button type="button" className="inbox-handle" onClick={()=>change({type:'handled',id,value:!handled})}>
      <Glyph icon="check" size={14}/>{handled?'Mark unhandled':'Mark handled'}
    </button>
  </div>
}

function TurnTools({text,quote}) {
  const [copied,setCopied]=useState('')
  async function copy() {
    try {
      await navigator.clipboard.writeText(text)
      setCopied('Copied')
    } catch {
      setCopied('Select text to copy')
    }
  }
  return <div className="inbox-tools">
    <span role="status">{copied}</span>
    <button type="button" aria-label="Quote the answer" title="Quote" onClick={()=>quote(text)}><Glyph icon="quote"/></button>
    <button type="button" aria-label="Copy the answer" title="Copy" onClick={copy}><Glyph icon="copy"/></button>
  </div>
}

function Turn({entry,agent,quote,work}) {
  const mine=entry.kind==='you'
  const links=entry.links?.map(id=>latestReview(reviewForMessage(id),work))
  return <article className={'inbox-turn'+(mine?' from-me':'')}>
    <div className="inbox-byline">
      <strong>{mine?'You':entry.draft?'Private draft':agent.role}</strong><time>{timeOf(entry.at)}</time>
      {!mine && <TurnTools text={entry.text} quote={quote}/>}
    </div>
    <p>{entry.text}</p>
    {links && <Topics rows={links}/>}
  </article>
}

function Discussion({state,review,general,back}) {
  const work=state.work ?? initialWork
  const key=general?review.agentKey:review.key
  const available=canDiscuss(review,state)
  const [draft,setDraft]=useState(()=>drafts.get(key) ?? '')
  const [problem,setProblem]=useState('')
  const input=useRef(null)
  const log=useRef(null)
  const atBottom=useRef(true)
  const bottom=useRef(0)
  const item=sources[review.source]
  const placeholder=general?'Ask your '+review.role.replace('Email','email')+'…':
    'Ask about '+(item.key || item.from+'’s '+(item.service==='Slack'?'message':'email'))+'…'
  const schedule=state.jobs.find(job=>reviewForJob(job)?.agentKey===review.agentKey)
  const current=latestReview(review,work)
  const entries=conversation(work,review,general)
  const hasDraft=entries.some(row=>row.draft && row.at>=(current.received || 0))
  const action=<Actions review={current} work={work} hasDraft={hasDraft} available={available} send={send}/>
  const updated=!general && current.received
  const before=updated?entries.filter(row=>row.at<updated):entries
  const after=updated?entries.slice(before.length):[]
  function changeDraft(value) {
    setDraft(value)
    if (value) drafts.set(key,value)
    else drafts.delete(key)
  }
  function quote(text) {
    changeDraft((draft?draft+'\n':'')+'> '+text+'\n')
    input.current.focus()
  }
  function send(words) {
    try {
      preview.updateWork(()=>discuss(preview.get(),review,general,words))
      setProblem('')
      if (!mobile) input.current?.focus({preventScroll:true})
      return true
    } catch(error) {setProblem(error.message)}
  }
  function submit(event) {
    event.preventDefault()
    if (available && draft.trim() && send(draft)) changeDraft('')
  }
  function followLatest() {
    const box=log.current
    if (!box?.clientHeight) return
    bottom.current=box.scrollHeight-box.clientHeight
    if (atBottom.current) box.scrollTop=bottom.current
  }
  useLayoutEffect(()=>{
    atBottom.current=true
    followLatest()
  },[entries.length,updated])
  // A hidden phone has no height until the reviewer opens Both. Follow the
  // latest turn across resizes unless the reader scrolled up to an earlier one.
  useLayoutEffect(()=>{
    const box=log.current
    const observer=new ResizeObserver(followLatest)
    observer.observe(box)
    observer.observe(box.firstElementChild)
    window.addEventListener('resize',followLatest)
    return ()=>{
      window.removeEventListener('resize',followLatest)
      observer.disconnect()
    }
  },[])
  useLayoutEffect(()=>{
    if (!input.current) return
    input.current.style.height='auto'
    input.current.style.height=input.current.scrollHeight+'px'
  },[draft,available])
  function turns(entries) {
    return chatTurns(entries,entry=>entry.kind==='you').map((group,index)=>
      <div key={index} className="inbox-exchange">{group.map((entry,i)=>
        <Turn key={i} entry={entry} agent={review} quote={quote} work={work}/>)}</div>)
  }
  return <section className="inbox-chat" aria-label={'Private chat with '+nameOf(review)} data-review={review.id}
    data-topic={general?'overview':review.source}>
    <header>
      <button type="button" className="inbox-back" aria-label="Back to Inbox" onClick={back}><Glyph icon="back" size={20}/></button>
      <Mark agent={review}/>
      <div className="inbox-heading">
        <h2 tabIndex={-1}>{nameOf(review)}</h2>
        <span><Glyph icon="lock" size={12}/>Private chat · {review.profile.agent}<span> on {review.profile.host}</span></span>
      </div>
      {schedule && <button type="button" className="inbox-schedule" aria-label="View schedule"
        title={schedule.call.instructions} onClick={()=>navigate('scheduled',schedule.id)}>
        <Glyph icon="schedule"/><span>{schedule.paused?'Paused':'Schedule'}</span>
      </button>}
    </header>
    <div className="inbox-log" ref={log} role="log" aria-label="Conversation" tabIndex={0}
      onScroll={({currentTarget:box})=>{
        // A pending scroll event can arrive after the columns resize but
        // before the observer runs. It still belongs to the previous layout.
        if (box.clientHeight && bottom.current===box.scrollHeight-box.clientHeight)
          atBottom.current=bottom.current-box.scrollTop<12
      }}>
      <div>
        {general?<Overview agent={review} work={work}/>:
          <Source quote={quote} review={review} at={state.reported[review.source]}>{!updated && action}</Source>}
        {turns(before)}
        {updated && <Source quote={quote} review={current} at={updated}>{action}</Source>}
        {turns(after)}
      </div>
    </div>
    <footer>
      {problem && <p role="alert">{problem}</p>}
      {available?<form className="inbox-composer" onSubmit={submit}>
        <textarea ref={input} rows={1} placeholder={placeholder}
          aria-label={'Message '+review.role} value={draft} onChange={event=>changeDraft(event.target.value)}
          onKeyDown={event=>{
            if (event.key==='Enter' && !event.shiftKey && !event.nativeEvent.isComposing) submit(event)
          }}/>
        <button type="submit" disabled={!draft.trim()} aria-label="Send message"><Glyph icon="up" size={18}/></button>
      </form>:<p role="status">{state.connection==='offline'?review.profile.host+' is offline.':
        'Reconnect '+review.profile.name+' · '+review.profile.agent+' to continue.'}</p>}
    </footer>
  </section>
}

export function Inbox({active=true}) {
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  const selected=useSelection()
  const agent=backgroundAgents.find(row=>row.agentKey===selected)
  const topic=reviewForMessage(selected)
  const review=agent || topic || reviews[0]
  const general=!!agent
  const detail=!!(agent || topic)
  const root=useRef(null)
  const last=useRef(null)
  useLayoutEffect(()=>{
    if (!active || !root.current) return
    const previous=last.current
    last.current=detail?selected:null
    const narrow=root.current.querySelector('.inbox-back')?.offsetWidth
    if (detail && narrow) root.current.querySelector('.inbox-heading h2')?.focus({preventScroll:true})
    else if (!detail && previous) {
      const id=backgroundAgents.find(row=>row.agentKey===previous)?.id
      root.current.querySelector(id?'[data-agent="'+id+'"]':'[data-record="'+previous+'"] button')?.focus()
    }
  },[selected,active,detail])
  if (!active || !state.reported) return null
  return <section className={'inbox-page'+(mobile?' inbox-phone':'')} data-detail={detail} ref={root}
    aria-label="Inbox" onKeyDown={event=>{
      if (event.key==='Escape' && detail && !event.defaultPrevented) {
        event.stopPropagation()
        selectWork()
      }
    }}>
    <InboxList state={state} selected={detail?selected:review.source}/>
    <Discussion key={general?review.agentKey:review.key} state={state} review={review} general={general} back={()=>selectWork()}/>
  </section>
}
