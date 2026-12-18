import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { geniDate, type GeniJob, type GeniSnapshot } from '@shared/geni'
import { scheduleInfo } from '@shared/schedules'
import { threadForReport } from '@shared/work'
import { taskAge, type TaskFeed, type TaskRow } from '@shared/task-list'
import { useGeni } from './geni/desktop'
import { LinkTask } from './WorkLinks'
import { Icon } from './Icon'
import './schedule.css'

type JobProps = {job:GeniJob;view:GeniSnapshot;close:()=>void}

function History({view,job,close}:JobProps) {
  const {nav,client} = useGeni()
  const dialog = useRef<HTMLDialogElement>(null)
  const {title,timing,next,target,records,member} = scheduleInfo(view,job)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  },[])
  return createPortal(<dialog className="jobs-history" ref={dialog} aria-labelledby="job-title"
    onCancel={close} onClick={e => {if (e.target === dialog.current) close()}}>
    <div className="jobs-history-body">
      <header>
        <h2 id="job-title">{title}</h2>
        <button type="button" aria-label="Close history" onClick={close}><Icon name="close" size={19}/></button>
        <p>{timing} · {next}<br/>{target}</p>
      </header>
      <section tabIndex={0} aria-label="Run history">
        {!records.length && !job.last && <p>No runs yet.</p>}
        {job.last && !records.some(r => r.id === job.last?.run) &&
          <div className="jobs-run"><time>{geniDate(job.last.at,view.zone)}</time>{job.last.detail}</div>}
        {records.map(run => {
          const thread = threadForReport(view,run)
          return <div className="jobs-run" key={run.id}>
            <Icon name={run.status === 'done' ? 'check' : 'clock'} size={14}/>
            <div><time dateTime={new Date(run.at).toISOString()}>{geniDate(run.at,view.zone)}</time> · {run.status}
              <div className="jobs-report">
                <p>{run.stale ? 'Review profile access to see this result.' : run.findings?.[0]?.title ||
                  (run.status === 'done' && member && !run.findings?.length ? 'No new messages' : run.result?.slice(0,240))}</p>
                {!run.stale && <div>
                  {thread && member && <button type="button" className="review-talk" onClick={() => {
                    close()
                    client.home()
                    nav.follow({page:'inbox',...thread})
                  }}>Chat with {member.role} agent</button>}
                  <button type="button" onClick={() => {close();client.push({page:'report',id:run.id})}}>View result</button>
                </div>}
              </div>
            </div>
          </div>
        })}
      </section>
      <footer><button type="button" onClick={close}>Close</button></footer>
    </div>
  </dialog>, document.body)
}

function JobMenu({job,view,anchor,close,history}: Omit<JobProps,'close'> & {
  anchor: HTMLButtonElement; close:(restore?: boolean)=>void; history:()=>void
}) {
  const menu = useRef<HTMLDivElement>(null)
  const {client,state} = useGeni()
  const {title,timing,next,records,status} = scheduleInfo(view,job)
  const last = records[0]?.at ?? job.last?.at
  const disabled = state.busy || state.offline
  const held = view.paused || !view.connection.available
  useLayoutEffect(() => {
    const element = menu.current!
    const rect = anchor.getBoundingClientRect()
    const left = Math.max(8,Math.min(innerWidth-element.offsetWidth-8,rect.right-element.offsetWidth))
    const top = rect.bottom+5+element.offsetHeight < innerHeight-8 ? rect.bottom+5 : rect.top-element.offsetHeight-5
    Object.assign(element.style,{left:left+'px',top:Math.max(8,top)+'px'})
    element.querySelector<HTMLButtonElement>('button:enabled')?.focus({preventScroll:true})
    const outside = (event:Event) => {
      if (event.target instanceof Node && !element.contains(event.target) && !anchor.contains(event.target)) close(false)
    }
    const dismiss = () => close(false)
    document.addEventListener('pointerdown',outside,true)
    document.addEventListener('focusin',outside,true)
    document.addEventListener('scroll',outside,true)
    window.addEventListener('resize',dismiss)
    return () => {
      document.removeEventListener('pointerdown',outside,true)
      document.removeEventListener('focusin',outside,true)
      document.removeEventListener('scroll',outside,true)
      window.removeEventListener('resize',dismiss)
    }
  },[anchor])
  function keydown(event: KeyboardEvent) {
    const items = Array.from(menu.current!.querySelectorAll<HTMLButtonElement>('button:enabled'))
    const index = items.indexOf(document.activeElement as HTMLButtonElement)
    if (event.key === 'Escape') close()
    else if (event.key === 'Tab') { close(); return }
    else if (event.key === 'ArrowDown') items[(index+1)%items.length].focus()
    else if (event.key === 'ArrowUp') items[(index+items.length-1)%items.length].focus()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  function change(action: 'run'|'pause'|'resume') {
    close()
    const ref = {id:job.id,version:job.version}
    void client.change(action === 'run' ? {op:'run-job',...ref} : {op:'schedule',action,...ref},view.epoch)
  }
  return createPortal(<div ref={menu} className="jobs-menu" role="menu" aria-label={title} onKeyDown={keydown}>
    <div className="jobs-meta"><div>{timing}</div><div>{next}</div>
      <div>{last ? 'Last ran '+geniDate(last,view.zone) : 'No runs yet'}</div></div>
    <button type="button" role="menuitem" disabled={disabled || held || !!status}
      onClick={() => change('run')}><Icon name="play"/>Run now</button>
    <button type="button" role="menuitem" onClick={history}><Icon name="history"/>View history</button>
    <hr/>
    <button type="button" role="menuitem" className={job.paused?'':'jobs-warn'} disabled={disabled || job.paused && held}
      onClick={() => change(job.paused?'resume':'pause')}><Icon name={job.paused?'play':'pause'}/>{job.paused?'Resume':'Pause'}</button>
  </div>,document.body)
}

/** Supply desktop-only data and actions to the common Tasks list. */
export function useTaskFeed():TaskFeed<ReactNode> {
  const {client,view,state,nav,open,status,show} = useGeni()
  const [menu,setMenu] = useState<{id:string;version:number;anchor:HTMLButtonElement}>()
  const [history,setHistory] = useState<string>()
  const calls = client.page.page==='calls' ? client.page : undefined
  const target = nav.work?.page==='tasks' ? nav.work : undefined
  useLayoutEffect(() => {
    setHistory(target?.job)
    setMenu(undefined)
  },[target,view?.context])
  const rows:TaskRow<ReactNode>[] = []
  const schedule = (text:string) => {
    if (status !== 'online' || state.offline) { show(); return }
    client.show('newJob',text)
  }
  const route = {schedule,destination:calls ?? target,tab:calls ? 'Scheduled' as const : target?.filter,context:view?.context}
  if (!view?.enabled || view.setup?.locked || view.setup?.unreadable || state.offline) return {
    ...route,rows,empty:{Scheduled:<p className="jobs-empty">{state.offline ? 'Reconnect to see schedules.' : 'Open Ask Geni to set up scheduling.'}</p>}
  }
  const jobs = view.schedules.filter(job => !job.finished).sort((a,b) => a.due-b.due)
  const current = jobs.find(job => job.id===menu?.id && job.version===menu.version)
  const selected = view.schedules.find(job => job.id===history)
  function close(restore=true) {
    setMenu(undefined)
    if (restore) menu?.anchor.focus({preventScroll:true})
  }
  for (const job of jobs) {
    const {title,timing,next,compact,target,status,search} = scheduleInfo(view,job)
    rows.push({id:'job/'+job.id,kind:job.paused?'paused':'scheduled',text:search,content:
      <div role="listitem" className="jobs-item" data-open={job===current}>
        <button type="button" className="jobs-open" title={title+' · '+target} aria-label={'History for '+title}
          onClick={() => setHistory(job.id)} aria-haspopup="dialog">
          <span className="jobs-clock"><Icon name={job.paused?'pause':'clock'} size={18}/></span>
          <span className="jobs-copy"><span>{title}</span>
            <small>{status && status+' · '}{timing} · <span className="jobs-next">{next}</span><span className="jobs-short">{compact}</span></small></span>
        </button>
        <button type="button" className="jobs-more" aria-label={'Options for '+title} aria-expanded={job===current}
          aria-haspopup="menu" onClick={event => job===current ? close() : setMenu({id:job.id,version:job.version,anchor:event.currentTarget})}>
          <Icon name="more"/>
        </button>
      </div>})
  }
  for (const offer of view.work?.suggestions ?? []) {
    const title = view.events.find(event => event.id===offer.event)?.title ?? 'Meeting'
    rows.push({id:'follow/'+offer.id,kind:'followup',text:offer.text+' '+title,content:
      <div role="listitem" className="todo-row task-suggestion">
        <Icon name="idea" size={16}/>
        <div className="todo-grow">
          <b>{offer.text}</b>
          <button type="button" className="link" onClick={() => {
            client.home()
            nav.follow({page:'meeting',event:offer.event})
          }}>{title}</button>
        </div>
        <div className="work-actions">
          <LinkTask source={{kind:'followup',id:offer.id}}/>
          <button type="button" className="link" disabled={state.busy} onClick={() =>
            void client.change({op:'dismiss-followup',id:offer.id},view.epoch)}>Dismiss</button>
        </div>
      </div>})
  }
  for (const run of view.runs) {
    if (run.teamId || run.discussion || jobs.some(job => job.id===run.job)) continue
    rows.push({id:'run/'+run.id,kind:'recent',text:[run.title,run.agent,run.host,run.status].join(' '),content:
      <div role="listitem" className="todo-row">
        <Icon name="history" size={16}/>
        <span className="todo-grow"><b>{run.title}</b><small>{run.agent} · {run.status} · {geniDate(run.at,view.zone)}</small></span>
        <span className="task-age">{taskAge(run.at)}</span>
        <button type="button" className="link" onClick={() => client.push({page:'report',id:run.id})}>View result</button>
      </div>})
  }
  return {...route,rows,overlays:<>
    {view.paused && !!jobs.length && <p className="jobs-empty">Schedules are on hold while Geni is paused.</p>}
    {current && menu && <JobMenu job={current} view={view} anchor={menu.anchor} close={close}
      history={() => {close();setHistory(current.id)}}/>}
    {selected && <History job={selected} view={view} close={() => setHistory(undefined)}/>}
    {!open && (state.error || state.notice) && <small role={state.error?'alert':'status'}>{state.error || state.notice}</small>}
  </>}
}
