import { useEffect, useRef, useState, type RefObject } from 'react'
import type { DictationState } from '@shared/dictation'
import { taskAge, type TaskRecord } from '@shared/task-list'
import { WaitLine } from './kept'
import { Icon } from './Icon'
import { StatusRing } from './TaskSessionRow'
import { TaskSources } from './WorkLinks'
import './task-review.css'

export type TaskReview = {
  row:TaskRecord
  rows:TaskRecord[]
  now:number
  busy:boolean
  choose(row:TaskRecord):void
  back():void
  mark():void
  edit(title:string):void
  remove():void
  start():void
}

function Account({row}:{row:TaskRecord}) {
  if (!row.session) return null
  const {host,account} = row.session
  return <div className="tw-who">
    <span title={'Device · '+host}><Icon name="monitor" size={15}/><bdi>{host}</bdi></span>
    <span title={'Account · '+account}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" aria-hidden="true">
        <circle cx="12" cy="7" r="4"/><path d="M4 21a8 7 0 0 1 16 0"/>
      </svg>
      <bdi>{account}</bdi>
    </span>
  </div>
}

export function ReviewHeader({review,openAgent}:{review:TaskReview;openAgent?:()=>void}) {
  const {row,rows,choose,back,mark,busy} = review
  const index = rows.findIndex(item=>item.id===row.id)
  const primary = row.item.done ? 'Reopen task' : 'Mark as done'
  const header = useRef<HTMLElement>(null)
  const [scrolled,scroll] = useState(false)
  useEffect(()=>{
    const panel = header.current?.parentElement
    const log = panel?.querySelector<HTMLElement>('.tw-scroll, .task-log')
    if (!log) return
    const move = () => scroll(log.scrollTop>56)
    move()
    log.addEventListener('scroll',move)
    return ()=>log.removeEventListener('scroll',move)
  },[row.id])
  return <header className="tw-toolbar" ref={header} data-scrolled={scrolled}>
    <button className="tw-back" aria-label="Back to Tasks" onClick={back}>
      <Icon name="back" size={17}/><span>{scrolled ? row.item.text : 'Tasks'}</span>
    </button>
    {!scrolled && <Account row={row}/>}
    <strong className="tw-sticky">{scrolled ? row.item.text : ''}</strong>
    {index>=0 && rows.length>1 && <div className="tw-pager"><span>{index+1} of {rows.length}</span>
      <button className="tw-icon" aria-label="Previous task" disabled={!index} onClick={()=>choose(rows[index-1])}><Icon name="chevron" size={18}/></button>
      <button className="tw-icon" aria-label="Next task" disabled={index===rows.length-1} onClick={()=>choose(rows[index+1])}><Icon name="chevron" size={18}/></button>
    </div>}
    {openAgent && <button className="tw-open-agent" onClick={openAgent}>Open agent<Icon name="geniExternal" size={15}/></button>}
    <button className="tw-icon" aria-label={primary} title={primary+'   Ctrl+Alt+Enter'} aria-keyshortcuts="Control+Alt+Enter" disabled={busy} onClick={mark}>
      <Icon name={row.item.done?'refresh':'check'} size={18}/>
    </button>
  </header>
}

export function ReviewIntro({review,brief}:{review:TaskReview;brief?:string}) {
  const {row,now,busy,edit} = review
  const [title,setTitle] = useState<string>()
  const age = taskAge(row.changed,now)
  return <div className="tw-intro">
    {title!==undefined ?
      <form onSubmit={event=>{
        event.preventDefault()
        if (title.trim()) { edit(title.trim()); setTitle(undefined) }
      }}>
        <input aria-label="Task name" autoFocus value={title} required onChange={event=>setTitle(event.target.value)}
          onKeyDown={event=>{ if (event.key==='Escape') setTitle(undefined) }}/>
        <button className="tw-secondary" disabled={busy || !title.trim()}>Save</button>
        <button type="button" onClick={()=>setTitle(undefined)}>Cancel</button>
      </form> :
      <h2 dir="auto">{row.item.text}
        {!row.link && <button className="tw-icon" aria-label="Edit task" onClick={()=>setTitle(row.item.text)}><Icon name="pencil" size={16}/></button>}
      </h2>}
    {brief && brief!==row.item.text && <p className="tw-brief" dir="auto" data-quotable="" data-copy-text={brief}>{brief}</p>}
    <div className="tw-status">
      <b data-kind={row.kind}><StatusRing kind={row.kind}/>{row.label}</b>
      {age && <span>· &nbsp;{age==='now'?'Updated just now':'Updated '+age+' ago'}</span>}
    </div>
    <Account row={row}/>
    <TaskSources item={row.item}/>
  </div>
}

export function ReviewActions({review}:{review:TaskReview}) {
  const {row,mark,busy,start,remove} = review
  const [confirm,setConfirm] = useState(false)
  if (row.kind==='working' || row.kind==='waiting') return null
  return <div className="tw-actions">
    {confirm ? <>
      <span>Remove this task?</span>
      <button className="tw-secondary" onClick={()=>setConfirm(false)}>Cancel</button>
      <button className="tw-secondary" disabled={busy} onClick={remove}>Remove task</button>
    </> : <>
      <button className={row.item.done?'tw-secondary':'tw-primary'} disabled={busy} onClick={mark}>
        <Icon name={row.item.done?'refresh':'check'} size={17}/>{row.item.done?'Reopen task':'Mark as done'}
      </button>
      {!row.link && !row.item.done && <button className="tw-start" onClick={start}>Start with an agent<Icon name="geniExternal" size={15}/></button>}
      {!row.link && <button className="tw-delete" aria-label={'Remove '+row.item.text} onClick={()=>setConfirm(true)}>Remove</button>}
    </>}
  </div>
}

export function PersonalTask({review,loading}:{review:TaskReview;loading:boolean}) {
  return <div className="task-panel">
    <ReviewHeader review={review}/>
    <div className="tw-scroll thread-place" tabIndex={0}>
      <WaitLine waiting={loading} label="Reading the conversation" words="Reading the conversation…"/>
      <article>
        <ReviewIntro review={review}/>
        {review.row.link && !loading && <p className="tw-note">This session is unavailable. Your task is still here.</p>}
        <ReviewActions review={review}/>
      </article>
    </div>
  </div>
}

export function ReplyMic({field,shortcut}:{field:RefObject<HTMLTextAreaElement | null>;shortcut:string}) {
  const [phase,setPhase] = useState<DictationState['phase']>('idle')
  const [error,setError] = useState('')
  const api = window.togle
  useEffect(()=>{
    let current = true
    const off = api.onDictation?.(state=>{ current=false; setPhase(state.phase) })
    void api.dictationStatus?.().then(value=>{ if (current && value) setPhase(value.phase) },()=>{})
    return ()=>{ current=false; off?.() }
  },[api])
  const recording = phase==='recording'
  const label = recording ? 'Stop dictation' : 'Voice input'
  return <>
    {error && <span className="reply-note" role="alert">{error}</span>}
    <button type="button" className="tw-icon tw-mic" title={label+' · '+shortcut} aria-label={label} aria-pressed={recording}
      disabled={!recording && !['idle','done','ready','error'].includes(phase)}
      onClick={()=>{
        field.current?.focus()
        setError('')
        void api.toggleDictation().catch(()=>setError('Could not start dictation. Check microphone access.'))
      }}><Icon name={recording?'stop':'mic'} size={18}/></button>
  </>
}
