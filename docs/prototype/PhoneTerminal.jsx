
import { useLayoutEffect, useRef, useState } from 'react'
import { Icon } from '@app/Icon'
import { AgentMark } from '@app/AgentMark'
import { SessionTask, OpenTask } from './LinkedWork'
import { accountLabel } from '@shared/agent-account'
import { useTerminals } from './terminal-state'
import { Symbol, TerminalExample } from './Terminal'
import './phone-terminal.css'

const preview=window.parent.preview

function Yolo({task}) {
  const [confirm,setConfirm]=useState()
  const dialog=useRef()
  const enabled=!!task.yolo?.enabled
  const version=task.yolo?.version
  useLayoutEffect(()=>{
    if (confirm && confirm===version) dialog.current?.showModal()
    else {dialog.current?.close();setConfirm(undefined)}
  },[confirm,version])
  function change(next) {
    setConfirm(undefined)
    void preview.setYolo(task.key,next,version)
  }
  return <>
    <button type="button" aria-label="YOLO mode" aria-pressed={enabled} disabled={!version}
      className={'small yolo-control'+(enabled?' danger':'')} onClick={()=>enabled?change(false):setConfirm(version)}>
      {enabled?'YOLO on':'YOLO off'}
    </button>
    <dialog className="phone-yolo-dialog" aria-label="Enable YOLO mode" ref={dialog}
      onCancel={()=>setConfirm(undefined)} onClick={e=>{if(e.target===dialog.current)setConfirm(undefined)}}>
      <div>
        <h3>Enable YOLO for this session?</h3>
        <p>Togle will approve eligible commands, file access, and Claude Code connector calls in <strong>{task.title}</strong>, including requests already waiting.</p>
        <p>You’ll still handle sign-ins, questions and prompts that require a person.</p>
        <footer>
          <button type="button" autoFocus onClick={()=>setConfirm(undefined)}>Cancel</button>
          <button type="button" className="danger" onClick={()=>change(true)}>Enable YOLO</button>
        </footer>
      </div>
    </dialog>
  </>
}

// The workspace owns task conversations. This panel stays on the session’s terminal.
export function PhoneSession({task,host,onBack,status,details,terminalShown:terminal,onTerminal,unavailable}) {
  const key=task?.key
  const opened=useRef(false)
  if(terminal && onTerminal) opened.current=true
  const [info,setInfo]=useState(false)
  if (!task) return unavailable ?? null
  return <div className="phone-session" data-session={key} data-view="terminal">
    <header className="phone-session-head">
      <div className="phone-crumbs">
        <button type="button" aria-label="Back to Agents" className="link"
          onClick={onBack}><Icon name="back" size={17}/></button>
        <div className="phone-session-title">
          <h2 title={task.title}>{task.title}</h2>
          <span className="phone-path" title={task.folder}>{host.name} · {task.folder}</span>
        </div>
        <SessionTask sessionKey={key}/>
        <AgentMark runner={task.runner} name={task.agent} quiet={!!accountLabel(task.agent)}/>
        <button type="button" aria-label="Session details" aria-expanded={info}
          onClick={()=>setInfo(!info)}><Icon name="more" size={18}/></button>
      </div>
      <div className="phone-session-status">
        {status}
        <div className="task-status-controls">
          <Yolo task={task}/>
          <OpenTask sessionKey={key} device={host.device}/>
        </div>
      </div>
      {info && <div className="phone-session-info">
        <div>{host.name} · {task.agent}</div>
        <div>{task.folder}</div>
        <div>Updated {new Date(task.updatedAt).toLocaleString()}</div>
        <div>This session · {details?.usage.readings.join(' · ') || 'Not reported'}</div>
      </div>}
    </header>
    {opened.current && onTerminal && <LiveTerminal task={task} visible={terminal} onClose={onBack}/>}
    {terminal && !onTerminal && unavailable}
  </div>
}

export function LiveTerminal({task,onClose,visible=true}) {
  const layout=useTerminals(task.key,true)
  const {active,panes,focus,add,close,canSplit,folder}=layout
  const strip=useRef()
  const drafts=useRef(new Map())
  useLayoutEffect(()=>{
    if(!visible) return
    strip.current?.querySelector('[aria-selected=true]')?.scrollIntoView({block:'nearest',inline:'nearest'})
  },[active.key,visible])
  return <section className="phone-terminal" hidden={!visible} inert={!visible} aria-label="Terminal" onKeyDown={event=>{
    if (event.key==='Escape') {event.preventDefault();onClose()}
  }}>
    <section role="tabpanel" id="phone-terminal-pane" className="term-pane" data-cwd={folder}
      data-primary={!!active.primary} data-active="true" aria-label={active.title}>
      <div className="phone-terminal-area" onClick={event=>event.currentTarget.querySelector('textarea')?.focus()}>
        <TerminalExample task={task} pane={active} folder={folder}>
          <textarea placeholder=" " key={active.key}
        defaultValue={drafts.current.get(active.key) ?? ''} onInput={event=>drafts.current.set(active.key,event.currentTarget.value)}
        aria-label="Terminal input preview" onClick={event=>event.currentTarget.focus()} spellCheck={false} autoCorrect="off" autoCapitalize="off"
        onKeyDown={event=>{
          event.stopPropagation()
          if(event.key==='Escape') event.currentTarget.blur()
          if(event.key==='Enter') {event.preventDefault();event.currentTarget.value='';drafts.current.delete(active.key)}
        }} />
        </TerminalExample>
      </div>
    </section>
    <footer>
      <div role="tablist" aria-label="Session terminals" ref={strip}>
        {panes.map((tab,i)=><button key={tab.key} role="tab" aria-label={tab.title} aria-controls="phone-terminal-pane"
          aria-selected={tab===active} tabIndex={tab===active?0:-1} onClick={()=>focus(tab.key)}
          title={tab.title+' · '+folder} onKeyDown={event=>{
            const dir=event.key==='ArrowLeft'?-1:event.key==='ArrowRight'?1:0
            if(!dir)return
            event.preventDefault()
            const index=(i+dir+panes.length)%panes.length
            focus(panes[index].key)
            strip.current.children[index].focus()
          }}>
          {tab.primary?<AgentMark runner={task.runner} name={tab.title}/>:<><Symbol name="terminal"/>{tab.title.replace(/^Terminal /,'')}</>}
        </button>)}
      </div>
      {canSplit && <button type="button" aria-label="Add terminal" title={'New terminal in '+folder}
        onClick={()=>add('x')}><Icon name="plus" size={17}/></button>}
      {!active.primary && <button type="button" aria-label="Close pane" title={'Close '+active.title} onClick={close}>
        <Icon name="close" size={15}/></button>}
    </footer>
  </section>
}
