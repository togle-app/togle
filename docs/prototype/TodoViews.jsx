import { useEffect, useLayoutEffect, useState, useRef, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { useTodoView, showTodo, timing, nextRun, compactNext, stamp } from './schedule-view'
import { profileFor } from './fixtures/work.mjs'
import { reviewForJob, reportAt } from './fixtures/reviews.mjs'
import { useTaskFeed as useAppFeed } from '@app-feed'
import { ChatWith } from './LinkedWork'
import { useMeetingSuggestions } from './Meetings'
import './schedule.css'

const preview=window.parent.preview
const paths={
  clock:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M12 7v5l3 2',
  more:'M6 12h.1M12 12h.1M18 12h.1',
  close:'m5 5 14 14M19 5 5 19',
  check:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M8 12l3 3 5-6',
  play:'M6 4.5v15L19 12Z',
  pause:'M6 5h4v14H6zM14 5h4v14h-4z',
  history:'M3 5v5h5M3.5 10a9 9 0 1 1 2 8M12 7v5l3 1.8'
}
function Glyph({icon,size=17}) {
  return <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor"
    strokeWidth={icon==='more'?3:1.65} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={paths[icon]}/>
  </svg>
}
function History({job,close}) {
  const dialog=useRef(null)
  const owner=profileFor(job.call.target)
  const review=reviewForJob(job)
  const {work}=useSyncExternalStore(preview.subscribe,preview.get)
  useLayoutEffect(()=>{
    const el=dialog.current
    el.showModal()
    return ()=>el.close()
  },[])
  return createPortal(<dialog className="jobs-history" ref={dialog} aria-labelledby="job-title"
    onCancel={close} onClick={event=>{if(event.target===dialog.current) close()}}>
    <div className="jobs-history-body">
      <header>
        <h2 id="job-title">{job.call.instructions}</h2>
        <button type="button" aria-label="Close history" onClick={close}><Glyph icon="close" size={19}/></button>
        <p>{timing(job)} · {nextRun(job)}
          {owner && <><br/>{owner.name} · {owner.agent} on {owner.host}</>}
        </p>
      </header>
      <section tabIndex={0} aria-label="Run history">
        {job.runs.length===0 && <p>No runs yet.</p>}
        {job.runs.map((at,index)=>{
          const date=stamp(at)
          const report=reportAt(job,work,at)
          return <div className="jobs-run" key={at+'-'+index}>
            <Glyph icon="check" size={13}/>
            <div><time dateTime={new Date(at).toISOString()}>{date[0].toUpperCase()+date.slice(1)}</time>
              {report?<div className="jobs-report">
                <p>{report.headline}</p>
                <div>
                  <ChatWith review={report} close={close}/>
                </div>
              </div>:<small>{review?'No new messages':'Resolved'}</small>}
            </div>
          </div>
        })}
      </section>
      <footer><button type="button" onClick={close}>Close</button></footer>
    </div>
  </dialog>,document.body)
}

function JobMenu({job,anchor,close,history,change}) {
  const menu=useRef(null)
  useLayoutEffect(()=>{
    const element=menu.current
    const bounds=anchor.getBoundingClientRect()
    const left=Math.max(8,Math.min(innerWidth-element.offsetWidth-8,bounds.right-element.offsetWidth))
    const top=bounds.bottom+5+element.offsetHeight<innerHeight-8 ? bounds.bottom+5 : bounds.top-element.offsetHeight-5
    Object.assign(element.style,{left:left+'px',top:Math.max(8,top)+'px'})
    element.querySelector('button').focus({preventScroll:true})
    const outside=event=>{if(!element.contains(event.target) && !anchor.contains(event.target)) close(false)}
    const dismiss=()=>close(false)
    document.addEventListener('pointerdown',outside,true)
    document.addEventListener('focusin',outside,true)
    document.addEventListener('scroll',outside,true)
    window.addEventListener('resize',dismiss)
    return ()=>{
      document.removeEventListener('pointerdown',outside,true)
      document.removeEventListener('focusin',outside,true)
      document.removeEventListener('scroll',outside,true)
      window.removeEventListener('resize',dismiss)
    }
  },[anchor])
  function keydown(event) {
    const items=[...menu.current.querySelectorAll('button')]
    const idx=items.indexOf(document.activeElement)
    if (event.key==='Escape') close()
    else if (event.key==='Tab') { close(); return }
    else if (event.key==='ArrowDown') items[(idx+1)%items.length].focus()
    else if (event.key==='ArrowUp') items[(idx+items.length-1)%items.length].focus()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  return createPortal(<div ref={menu} className="jobs-menu" role="menu" aria-label={job.call.instructions} onKeyDown={keydown}>
    <div className="jobs-meta">
      <div>{timing(job)}</div><div>{nextRun(job)}</div>
      <div>{job.runs.length?'Last ran '+stamp(job.runs[0]):'No runs yet'}</div>
    </div>
    <button type="button" role="menuitem" onClick={()=>change('run')}><Glyph icon="play"/>Run now</button>
    <button type="button" role="menuitem" onClick={history}><Glyph icon="history"/>View history</button>
    <hr/>
    <button type="button" role="menuitem" className={job.paused?'':'jobs-warn'}
      onClick={()=>change(job.paused?'resume':'pause')}>
      <Glyph icon={job.paused?'play':'pause'}/>{job.paused?'Resume':'Pause'}
    </button>
  </div>,document.body)
}

export function useTaskFeed(...args) {
  const {start,schedule,rows,destination,remaining}=useAppFeed(...args)
  useLayoutEffect(()=>{
    if (destination?.page==='calls') showTodo('Scheduled')
  },[destination])
  const shared=rows.filter(row=>row.kind==='recent')
  const {jobs}=useSyncExternalStore(preview.subscribe,preview.get)
  const offers=useMeetingSuggestions()
  const [menu,setMenu]=useState(null)
  const [history,setHistory]=useState(null)
  const view=useTodoView()
  useLayoutEffect(()=>{setHistory(view.history)},[view])
  function closeHistory() {
    setHistory(null)
    if (view.history) showTodo(view.tab)
  }
  const [notice,setNotice]=useState('')
  const [completed,setCompleted]=useState(null)
  useEffect(()=>{
    if (!completed) return
    const timer=setTimeout(()=>setCompleted(null),2500)
    return ()=>clearTimeout(timer)
  },[completed])
  const current=jobs.find(job=>job.id===menu?.id)
  const selected=jobs.find(job=>job.id===history)
  function close(restore=true) {
    setMenu(null)
    if (restore) menu?.anchor.focus({preventScroll:true})
  }
  function change(action) {
    try {
      const review=reviewForJob(current)
      setNotice('')
      const result=preview.change({op:'schedule',id:current.id,version:current.version,action})
      const label=result.received?'New reply in Inbox':review?'No new messages':'Run complete'
      setCompleted(action==='run'?{id:current.id,label}:null)
    } catch(error) { setNotice(error.message) }
    close()
  }
  const schedules=jobs.map(job=>{
    const title=job.call.instructions
    const owner=profileFor(job.call.target)
    const open=job===current
    const text=[title,timing(job),nextRun(job),owner?.name,owner?.agent,owner?.host].join(' ')
    return {id:'job/'+job.id,kind:job.paused?'paused':'scheduled',text,
      content:<div role="listitem" className="jobs-item" data-open={open}>
        <button type="button" className="jobs-open" title={title} aria-label={'History for '+title}
          onClick={()=>setHistory(job.id)} aria-haspopup="dialog">
          <span className="jobs-clock"><Glyph icon={job.paused?'pause':'clock'} size={18}/></span>
          <span className="jobs-copy"><span>{title}</span>
            <small aria-live="polite">{completed?.id===job.id?completed.label:timing(job)} · <span className="jobs-next">{nextRun(job,true)}</span><span className="jobs-short">{compactNext(job)}</span></small></span>
        </button>
        <button type="button" className="jobs-more" aria-label={'Options for '+title} aria-expanded={open}
          aria-haspopup="menu" onClick={event=>open?close():setMenu({id:job.id,anchor:event.currentTarget})}>
          <Glyph icon="more"/>
        </button>
      </div>}
  })
  return {
    destination:view,tab:view.tab,changeTab:tab=>showTodo(tab),schedule,start,
    remaining,rows:[...shared,...offers,...schedules],
    overlays:<>
      {current && <JobMenu job={current} anchor={menu.anchor} close={close}
        history={()=>{close(); setHistory(current.id)}} change={change}/>}
      {selected && <History job={selected} close={closeHistory}/>}
      {notice && <p role="alert">{notice}</p>}
    </>
  }
}
