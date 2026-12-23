import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Icon } from '@app/Icon'
import { Markdown } from '@app/Markdown'
import { taskAge } from '@shared/task-list'
import { connectorSignIn, validSignInRequest } from '@shared/connector-signin'
import { sources } from './fixtures/work.mjs'
import { dinnerKey } from './fixtures/task-records.mjs'
import { navigate } from './LinkedWork'

const preview=window.parent.preview
// Drafts, scroll positions and expanded items belong to this device frame.
const saved=new Map()
export function StatusRing({kind}){
  return <span aria-hidden="true" className="tw-ring" data-kind={kind}>
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7">
      <circle cx="10" cy="10" r="8" />
      {kind==='resolved' ? <path d="m6 10 2.7 2.7L14 7" strokeLinecap="round"/> :
        <circle cx="10" cy="10" r="8" strokeLinecap="round" transform="rotate(-90 10 10)"/>}
    </svg>
  </span>
}
export function IconButton({name,label,...props}){
  return <button type="button" className="tw-icon" title={label} aria-label={label} {...props}><Icon name={name} size={18}/></button>
}
export function Account({row}) {
  if(!row.agent)return null
  return <div className="tw-who">
    <span title={'Device · '+row.host}><Icon name="monitor" size={15}/>{row.host}</span>
    <span title={'Account · '+row.agent.agent}><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" aria-hidden="true"><circle cx="12" cy="7" r="4"/><path d="M4 21a8 7 0 0 1 16 0"/></svg>{row.agent.agent}</span>
  </div>
}
export function Welcome({full=false}){
  return <span className={'tw-paper'+(full?' tw-full':'')}>
    <svg viewBox="0 0 220 78" aria-hidden="true">
      <rect width="220" height="78" fill="#e0e5ff"/><circle cx="165" cy="29" r="17" fill="#ffbb61"/>
      <path d="M10 81 79 45Q97 34 117 45L143 60Q152 65 171 54L220 27V81" fill="#abb6f4"/>
      <path d="M61 81 124 55Q136 49 151 55L220 81" fill="#737fdb"/><path d="M0 33Q37 31 81 58T164 81H0" fill="#2d5d5c"/>
      <path d="M111 81Q161 51 220 50V81Z" fill="#67b49a"/><path d="M18 81Q44 56 90 69L131 81Z" fill="#4b8c78"/>
      <path d="m104 22 5 2 5-4m4 8 4 1 4-3" stroke="#444872" fill="none" strokeWidth="1.8" strokeLinecap="round"/>
    </svg>
    <span><b>Welcome to the team!</b>{full?<span>We’re glad you’re here. Meet us in the kitchen at 9 for coffee. Maya will show you around and introduce you to the team.</span>:<><i/><i/></>}</span>
  </span>
}
// Like the rest of the preview this only updates sample data. Never open
// sign-in links or contact a service from a reviewer’s browser.
function SignIn({session,request,notify}){
  const [started,setStarted]=useState(false)
  const name=connectorSignIn(request.appSignIn).app
  return <>
    <div className="tw-message tw-answer">{request.question}</div>
    <div className="tw-choices">
      {!started && <button className="tw-secondary" onClick={()=>setStarted(true)}>Sign in to {name}</button>}
      {request.choices.map((answer,index)=>(started || index>0) && <button key={answer} className="tw-secondary"
        onClick={()=>preview.answerSample(session,request.id,index).catch(error=>notify(error.message))}>{answer}</button>)}
    </div>
  </>
}
function Context({row,ui}){
  const refs=row.refs || []
  const steps=row.key===dinnerKey?['Checked private rooms for 14 people','Compared Friday menus','Checked walking times from the office']:[]
  if(!steps.length && !refs.length)return null
  return <details className="tw-context" open={!!ui.expanded} onToggle={event=>{ui.expanded=event.currentTarget.open}}>
    <summary><Icon name="chevron" size={14}/>{steps.length?steps.length+' earlier steps':'Related messages and meetings'}</summary>
    {steps.map(step=><div key={step}><Icon name="check" size={14}/>{step}</div>)}
    {refs.map(id=>{
      const item=sources[id]
      return <button key={id} className="source-ref" data-link={id} onClick={()=>navigate(item.kind==='meeting'?'meetings':'inbox',id)}>
        <Icon name={item.kind==='meeting'?'calendar':'inbox'} size={15}/><span>{item.title}</span><Icon name="geniExternal" size={14}/>
      </button>
    })}
  </details>
}
export function TaskConversation({row,rows,choose,back,openAgent,mark,start,edit,notify,now,active}){
  const index=rows.findIndex(item=>item.id===row.id)
  const ui=useRef(saved.get(row.id) || {text:''}).current
  const scroll=useRef(),reply=useRef(),file=useRef()
  const [draft,setDraft]=useState(ui.text)
  const [filename,setFilename]=useState(ui.filename)
  const [sending,setSending]=useState(false)
  const [scrolled,setScrolled]=useState(false)
  const [more,setMore]=useState(false)
  const count=useRef(row.messages.length)
  const [editing,setEditing]=useState(false)
  const job=row.agent
  const personal=!row.key && !row.source
  const ask=row.pending?.kind==='question'?row.pending:null
  const working=row.kind==='working'
  const time=taskAge(row.changed,now)
  const canReply=job?.canSend && !row.done && (row.kind!=='waiting' || ask && !ask.appSignIn)
  function update(text) {
    setDraft(text)
    ui.text=text
  }
  function position() {
    const el=scroll.current
    if(!el)return
    setScrolled(el.scrollTop>56)
    setMore(el.scrollHeight-el.clientHeight-el.scrollTop>45)
    ui.top=el.scrollTop
  }
  function latest(){
    scroll.current.scrollTop=scroll.current.scrollHeight
    position()
  }
  useLayoutEffect(()=>{
    saved.set(row.id,ui)
    const el=scroll.current
    el.scrollTop=ui.top ?? (row.messages.length>3 ? el.scrollHeight : 0)
    const observer=new ResizeObserver(position)
    observer.observe(el)
    observer.observe(el.firstElementChild)
    position()
    return ()=>observer.disconnect()
  },[])
  useLayoutEffect(()=>{
    const el=reply.current
    if(!el)return
    const container=scroll.current
    const pinned=container.scrollHeight-container.clientHeight-container.scrollTop<16
    el.style.height='auto'
    el.style.height=el.scrollHeight+'px'
    if(pinned && draft)latest()
  },[draft,filename,canReply])
  useLayoutEffect(()=>{
    if(!more && row.messages.length>count.current)latest()
    count.current=row.messages.length
  },[row.messages.length])
  useEffect(()=>{if(active && working)preview.reviewProgress?.(row.key)},[active,working,row.key])
  async function send(){
    if(sending || (!draft.trim()&&!filename))return
    setSending(true)
    try{
      const text=[draft.trim(),filename && 'Attachment · '+filename].filter(Boolean).join('\n')
      await preview.replyToTask(row.key,text,ask?.id)
      update('')
      setFilename(ui.filename=undefined)
      if(file.current)file.current.value=''
      if(scroll.current)latest()
    }catch(error){notify(error.message)}
    finally{setSending(false)}
  }
  function suggest(text){
    update((draft.trim()?draft.trim()+' ':'')+text)
    reply.current?.focus()
  }
  const primary=row.done?'Reopen task':'Mark as done'
  const markButton=<button className={row.done?'tw-secondary':'tw-primary'} onClick={()=>mark(row)}>
    <Icon name={row.done?'refresh':'check'} size={17}/>{primary}
  </button>
  return <section className="tw-detail" aria-label="Task conversation" data-task={row.id} data-session={row.key} data-scrolled={scrolled}>
    <header className="tw-toolbar">
      <button className="tw-back" aria-label="Back to Tasks" onClick={back}><Icon name="back" size={17}/><span>{scrolled?row.title:'Tasks'}</span></button>
      <Account row={row}/>
      <strong className="tw-sticky">{scrolled?row.title:''}</strong>
      {index>=0 && rows.length>1 && <div className="tw-pager"><span>{index+1} of {rows.length}</span>
        <IconButton name="chevron" label="Previous task" disabled={!index} onClick={()=>choose(rows[index-1])}/>
        <IconButton name="chevron" label="Next task" disabled={index===rows.length-1} onClick={()=>choose(rows[index+1])}/>
      </div>}
      {job && <button className="tw-open-agent" onClick={()=>openAgent(row)}>Open agent<Icon name="geniExternal" size={15}/></button>}
      <IconButton name={row.done?'refresh':'check'} label={primary} title={primary+'   Ctrl+Alt+Enter'} aria-keyshortcuts="Control+Alt+Enter" onClick={()=>mark(row)}/>
    </header>
    <div className="tw-scroll" tabIndex={0} ref={scroll} onScroll={position}>
      <article>
        {editing?<form onSubmit={event=>{event.preventDefault();edit(row,event.currentTarget.titleInput.value);setEditing(false)}}>
          <input name="titleInput" aria-label="Task name" defaultValue={row.title} autoFocus maxLength={240} required/>
          <button className="tw-secondary">Save</button><button type="button" onClick={()=>setEditing(false)}>Cancel</button>
        </form>:<h2>{row.title}{personal && <IconButton name="pencil" label="Edit task" onClick={()=>setEditing(true)}/>}</h2>}
        {row.brief && <p className="tw-brief">{row.brief}</p>}
        <div className="tw-status"><b data-kind={row.kind}><StatusRing kind={row.kind}/>{row.label}</b>
          {time && <span>· &nbsp;{time==='now'?'Updated just now':'Updated '+time+' ago'}</span>}
        </div>
        <Account row={row}/>
        <Context row={row} ui={ui}/>
        <div className="tw-thread" aria-label="Conversation">
          {row.messages.map((message,index)=><div key={message.id ?? index} className={'tw-message '+(message.kind==='you'?'tw-mine':'tw-answer')}>
            {message.kind==='you'?message.text:<Markdown text={message.text}/>}
          </div>)}
          {personal && row.title==='Review the onboarding copy' && <Welcome full/>}
          {working && <div className="chat-progress" role="status"><span aria-hidden="true"><i/><i/><i/></span>{row.progress || 'Working…'}</div>}
          {row.kind==='waiting' && (ask && !ask.appSignIn ? <>
            <div className="tw-message tw-answer">{ask.question}</div>
            <div className="tw-choices">{ask.choices?.map(choice=><button key={choice} className="tw-secondary" onClick={()=>suggest(choice)}>{choice}</button>)}</div>
          </> : ask?.appSignIn && validSignInRequest(ask) ?
            <SignIn key={ask.id} session={row.key} request={ask} notify={notify}/> :
            <p className="tw-note">Open the agent to review this request.</p>)}
          {row.key && !job && <p className="tw-note">This session is unavailable. Your task is still here.</p>}
          {job && !job.canSend && <p className="tw-note">Read only on this device. Continue on {row.host}.</p>}
        </div>
        <div className="tw-actions">
          {!working && row.kind!=='waiting' && markButton}
          {personal && !row.done && start && <button className="tw-start" onClick={()=>start(row)}>Start with an agent<Icon name="geniExternal" size={15}/></button>}
          {personal && <button className="tw-delete" aria-label={'Remove '+row.title} onClick={()=>edit(row,'')}>Remove</button>}
        </div>
      </article>
    </div>
    {canReply && <footer className="tw-bottom">
      {more && <IconButton name="down" label="Jump to latest reply" onClick={latest}/>}
      <div className="tw-composer">
        {filename && <div className="tw-file"><Icon name="paperclip" size={15}/><span>{filename}</span>
          <IconButton name="close" label="Remove attachment" onClick={()=>{file.current.value='';setFilename(ui.filename=undefined)}}/></div>}
        <div className="tw-compose-line">
          <input type="file" hidden ref={file} onChange={event=>setFilename(ui.filename=event.target.files[0]?.name)}/>
          <IconButton name="plus" label="Attach file" onClick={()=>file.current.click()}/>
          <textarea ref={reply} rows={1} aria-label="Reply to task" placeholder="Reply to task" value={draft} disabled={sending}
            onChange={e=>update(e.target.value)} onKeyDown={e=>{
              if(e.key==='Enter'&&!e.shiftKey&&!e.altKey&&!e.nativeEvent.isComposing){e.preventDefault();void send()}
            }}/>
          {!draft && <IconButton name="mic" label="Voice input" onClick={()=>notify('Voice input is off in the prototype.')}/>}
          <IconButton name="arrowUp" label="Send reply" onClick={send} disabled={sending||(!draft.trim()&&!filename)}/>
        </div>
      </div>
    </footer>}
  </section>
}
