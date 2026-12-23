import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Icon } from '@app/Icon'
import { taskAge, taskListReducer, taskListState, taskSearch, taskSections, taskStatuses } from '@shared/task-list'
import { remoteTaskKey } from '@shared/reach'
import { useTaskFeed } from './TodoViews'
import { change } from './LinkedWork'
import { orderedTasks } from './fixtures/task-records.mjs'
import { TaskConversation, IconButton, StatusRing, Welcome } from './TaskConversation'
import './task-workspace.css'

const preview=window.parent.preview
const scopes=['All','Suggested','Scheduled']
const initial=tab=>({...taskListState(tab),folded:tab==='All'?{Resolved:true}:{}})
// Each device keeps its own place. Resetting the prototype remounts both frames.
const memory={filter:initial('All'),draft:'',top:0,stamps:new Map()}
// The prototype has more status choices than the released task list.
// Keep its task-specific labels here and use the native schedule filters.
const statusKinds={
  'Needs input':['waiting'],Working:['working'],'Ready for review':['result'],
  'Open tasks':['open','working','result'],Resolved:['resolved']
}
function filterRows(rows,state) {
  if(state.tab!=='All')return taskSections(rows,state)
  const {device,project,status,folded}=state
  const query=state.query.trim().toLocaleLowerCase()
  const matches=rows.filter(row=>
    (!device || row.session?.device===device) && (!project || row.session?.project.toLowerCase()===project) &&
    (!status || statusKinds[status].includes(row.kind)) && (!query || row.text.toLocaleLowerCase().includes(query)))
  const sections=['Important','Resolved'].flatMap(name=>{
    const items=matches.filter(row=>row.done===(name==='Resolved'))
    return items.length?[{name,items,closed:!!folded[name]}]:[]
  })
  return {sections,emptyText:device||project||status||query?'No matching tasks.':'Nothing on your list. Add a task to get started.'}
}
function TaskBar({filter,dispatch,select,rows,menu,toggle}){
  const {tab,status,query,searching}=filter
  const search=taskSearch[tab]
  const closeSearch=()=>dispatch({type:'search',open:false})
  function move(event){
    const index=scopes.indexOf(tab)
    const target={ArrowLeft:(index+2)%3,ArrowRight:(index+1)%3,Home:0,End:2}[event.key]
    if(target===undefined)return
    event.preventDefault()
    select(scopes[target])
    event.currentTarget.children[target].focus()
  }
  const options=key=>Array.from(new Map(rows.filter(r=>r.session).map(({session})=>key==='device'?
    [session.device,session.host]:[session.project.toLowerCase(),session.project])).entries()).filter(([id])=>id)
  const statuses=tab==='All'?Object.keys(statusKinds):taskStatuses[tab]
  const fields=[['status','Filter',statuses.map(value=>[value,value])]]
  if(tab==='All')fields.push(['device','Device',options('device')],['project','Project',options('project')])
  const active=fields.filter(([key])=>filter[key])
  function set(key,value){
    dispatch(key==='status'?{type:'status',status:value}:{type:'tag',tag:key,value})
    toggle(null)
  }
  return <>
    <div className="tw-bar jobs-bar" data-testid="task-toolbar">
      <div role="tablist" aria-label="Task views" onKeyDown={move}>
        {scopes.map(name=><button key={name} role="tab" aria-selected={name===tab} tabIndex={name===tab?0:-1}
          onClick={()=>select(name)}>{name}</button>)}
      </div>
      <IconButton name="filter" label="Filter tasks" aria-expanded={menu==='filters'} aria-pressed={active.length>0}
        onClick={()=>toggle(menu==='filters'?null:'filters')}/>
      <IconButton name={searching?'close':'search'} label={searching?'Close search':search} aria-expanded={searching}
        onClick={()=>{toggle(null); dispatch({type:'search',open:!searching})}}/>
      {menu==='filters' && <div className="tw-menu" aria-label="Task filters">
        {fields.map(([key,name,values])=>values.length>0 && <section key={key}>
          {key!=='status' && <h4>{name}</h4>}
          {[[undefined,key==='status'?'All statuses':'All '+name.toLowerCase()+'s'],...values].map(([id,label])=>
            <button key={id??'all'} role="checkbox" aria-label={label} aria-checked={filter[key]===id} onClick={()=>set(key,id)}>
              {label}{filter[key]===id && <Icon name="check" size={15}/>}
            </button>)}
        </section>)}
      </div>}
    </div>
    {!!active.length && <div className="tw-tags">{active.map(([key,name,values])=>{
      const label=values.find(([id])=>id===filter[key])?.[1] ?? filter[key]
      return <button key={key} aria-label={'Clear '+name.toLowerCase()+' · '+label} onClick={()=>set(key,undefined)}>{label}<Icon name="close" size={13}/></button>
    })}</div>}
    {searching && <input type="search" autoFocus className="tw-search jobs-search" placeholder={search} aria-label={search}
      value={query} onChange={e=>dispatch({type:'query',text:e.target.value})}
      onKeyDown={e=>{if(e.key==='Escape'){e.preventDefault();closeSearch()}}}/>}
  </>
}

function TaskRow({row,selected,choose,now}){
  return <div className="tw-item" data-feed-key={row.id} data-record={row.id} data-assignment={row.key} role="listitem">
    <button type="button" className="tw-row" data-kind={row.kind} onClick={()=>choose(row)} aria-current={selected}
      aria-label={'Open '+row.title} title={row.title}>
      <StatusRing kind={row.kind}/><strong>{row.title}</strong>
      <time>{taskAge(row.changed,now)}</time>
      <span className="tw-caption"><b>{row.label}</b>{row.summary && <><span>·</span><span>{row.summary}</span></>}</span>
    </button>
    {!row.done && row.title==='Review the onboarding copy' && <button type="button" className="tw-attachment" onClick={()=>choose(row)}
      aria-label="Read the welcome email"><Welcome/></button>}
  </div>
}

function useMovement(box,filter,sections){
  const previous=useRef()
  const scope=JSON.stringify(filter)
  const order=JSON.stringify(sections.flatMap(group=>group.closed?[]:group.items.map(row=>row.id)))
  useLayoutEffect(()=>{
    const container=box.current
    const before=previous.current
    const positions=new Map()
    const move=before?.scope===scope && !matchMedia('(prefers-reduced-motion: reduce)').matches
    for(const row of container.querySelectorAll('[data-feed-key]')){
      const key=row.dataset.feedKey
      const y=row.offsetTop
      positions.set(key,y)
      const delta=before?.positions.get(key)-y
      if(move && delta && row.offsetHeight){
        row.getAnimations().forEach(animation=>animation.cancel())
        row.animate([{transform:'translateY('+delta+'px)'},{transform:'none'}],{duration:310,easing:'cubic-bezier(.22,.76,.26,1)'})
      }
    }
    previous.current={scope,positions}
  },[scope,order])
}

export function TaskWorkspace({mobile=false,active=true,actions,waiting=[],devices=[],onOpen,openAgent,focus}){
  const data=useSyncExternalStore(preview.subscribe,preview.get)
  const feed=useTaskFeed(waiting,onOpen)
  const {rows,stamps}=orderedTasks(data,memory.stamps)
  const [filter,setFilter]=useState(memory.filter)
  const [draft,setDraft]=useState(memory.draft)
  const [selected,setSelected]=useState(memory.selected)
  const [narrow,setNarrow]=useState(mobile || innerWidth<=760)
  const [now,clock]=useState(Date.now)
  const [menu,toggle]=useState(null)
  const [message,setMessage]=useState(null)
  const [confirm,setConfirm]=useState(null)
  const [offers,setOffers]=useState([])
  const list=useRef(),root=useRef()
  const entry=rows.find(row=>row.id===selected)
  const chosen=entry || (narrow?undefined:rows.find(r=>!r.done))
  const tab=filter.tab
  const items=tab==='All'?rows:[...feed.rows,...offers]
  const {sections,emptyText}=filterRows(items,filter)
  const visible=sections.flatMap(g=>g.closed?[]:g.items).filter(item=>item.title)
  const target=tab==='All'?chosen:undefined
  const dispatch=action=>setFilter(state=>{
    if(action.type!=='tag')return taskListReducer(state,action)
    const next={...state,[action.tag]:action.value}
    const saved=state.beforeSearch ?? state.folded
    const active=!!(next.query.trim() || next.status || next.device || next.project)
    return {...next,folded:active?{}:saved,beforeSearch:active?saved:undefined}
  })
  function choose(row){
    setSelected(row?.id)
    toggle(null)
  }
  const notify=(label,undo)=>setMessage({label,undo})
  function select(tab){
    toggle(null)
    feed.changeTab(tab)
  }
  useMovement(list,filter,sections)
  useLayoutEffect(()=>{
    if(active && !narrow && !entry && chosen && data.todos && data.tasks?.length)setSelected(chosen.id)
  },[active,narrow,chosen?.id,data.todos,!!data.tasks?.length])
  useLayoutEffect(()=>{
    memory.filter=filter
    memory.draft=draft
    memory.selected=selected
    memory.stamps=stamps
  })
  useLayoutEffect(()=>{
    const el=list.current
    el.scrollTop=memory.top
    const observer=new ResizeObserver(()=>{
      if(root.current?.clientWidth)setNarrow(mobile || root.current.clientWidth<680)
    })
    observer.observe(root.current)
    return ()=>observer.disconnect()
  },[mobile])
  useLayoutEffect(()=>{
    if(!active || memory.destination===feed.destination)return
    const dest=feed.destination, id=dest?.history
    const row=id && rows.find(t=>t.id===id || t.key===id)
    if(id && dest.tab==='All' && !row)return
    memory.destination=dest
    if(row){
      choose(row)
      const key=row.done?'Resolved':'Important'
      if(filter.tab!=='All' || !filterRows([row],filter).sections.length)setFilter(initial('All'))
      setFilter(s=>({...s,folded:{...s.folded,[key]:false}}))
    } else {
      setFilter(initial(feed.tab))
      if(narrow)setSelected(undefined)
    }
  },[active,feed.destination,data.todos,data.work])
  useLayoutEffect(()=>{
    if(!focus?.seq || memory.focus===focus.seq)return
    const row=focus.key && rows.find(t=>t.key===focus.key)
    if(focus.destination?.view==='list' && !feed.destination?.history)choose()
    if(row && focus.destination?.view==='cards')choose(row)
    memory.focus=focus.seq
  },[focus])
  useEffect(()=>{
    if(!active)return
    const tick=setInterval(()=>clock(Date.now()),30000)
    return ()=>clearInterval(tick)
  },[active])
  useEffect(()=>{
    if(!message)return
    const timer=setTimeout(()=>setMessage(null),4000)
    return ()=>clearTimeout(timer)
  },[message])
  useEffect(()=>{
    if(!menu)return
    const outside=e=>{if(!e.target.closest('.tw-menu,[aria-expanded=true]'))toggle(null)}
    const close=e=>{if(e.key==='Escape')toggle(null)}
    document.addEventListener('pointerdown',outside,true)
    document.addEventListener('keydown',close)
    return ()=>{document.removeEventListener('pointerdown',outside,true);document.removeEventListener('keydown',close)}
  },[menu])
  useEffect(()=>{
    if(!active)return
    const key=e=>{
      if(e.key==='Enter'&&e.ctrlKey&&e.altKey&&target&&!document.querySelector('dialog[open]')){
        e.preventDefault();void mark(target)
      }
    }
    document.addEventListener('keydown',key)
    return ()=>document.removeEventListener('keydown',key)
  })
  useEffect(()=>{
    if(mobile || !window.togle?.meetingOffers)return
    let disposed=false
    const refresh=async()=>{
      const found=await window.togle.meetingOffers()
      if(!disposed)setOffers((found?.items ?? []).map(offer=>({
        id:'offer/'+offer.callId+'/'+offer.text,kind:'note',text:offer.text,
        content:<div className="todo-offer"><span>{offer.text}</span>
          <button onClick={async()=>{await window.togle.reviewMeetingTodo(offer.callId,offer.text,'add');refresh()}}>Add to Tasks</button>
        </div>
      })))
    }
    void refresh()
    return ()=>{disposed=true}
  },[mobile,data.todos])
  async function add(text){
    if(!text.trim())return
    try{
      const id=await preview.addTask(text.trim())
      setDraft('')
      setSelected(mobile?undefined:id)
      setFilter(initial('All'))
      list.current?.scrollTo(0,0)
    }catch(error){notify(error.message)}
  }
  useImperativeHandle(actions,()=>({add:text=>{void add(text);return !!text.trim()}}))
  async function mark(row,done=!row.done,undo=false){
    try{
      if(row.item)await preview.finishTodo({ref:row.item,done})
      else if(row.id==='office-translation')preview.finishOfficeTask(done)
      else change({type:'done',id:row.id,value:done})
      setFilter(current=>({...current,folded:{...current.folded,[done?'Resolved':'Important']:false}}))
      notify(done?'Marked as done':'Task reopened',undo?null:()=>mark(row,!done,true))
    }catch(error){notify(error.message)}
  }
  function edit(row,text){
    if(!text && !confirm){setConfirm(row);return}
    if(!text.trim() && !confirm){notify('Enter a task name.');return}
    setConfirm(null)
    preview.editTask(row.item,text.trim()).catch(error=>notify(error.message))
    if(!text)choose()
  }
  const start=mobile ? (feed.start && (row=>feed.start(row?.title || draft.trim()))) : row=>{
    const todo=row?.item
    window.togle.openTaskBox({newTask:true,prompt:row?.title || draft.trim(),...(todo&&{todo:{line:todo.line,text:todo.text}})})
  }
  function open(row){
    if(!mobile)return openAgent(row.device==='work'?row.key:remoteTaskKey(row.device,row.key))
    const device=devices.find(d=>d.device===row.device)
    const session=device?.tasks.find(t=>t.key===row.key)
    if(session)onOpen(device,session,'Agents')
    else notify('This device is unavailable.')
  }
  return <div ref={root} className="tasks task-workspace" inert={!active} aria-hidden={!active} data-section="todo" data-detail={!!target} data-narrow={narrow} data-mobile={mobile}>
    <aside className="tw-list todo" aria-label="Task list">
      <h1>Tasks</h1>
      <TaskBar {...{filter,dispatch,select,rows,menu,toggle}}/>
      {!filter.searching && tab==='All' && <form className="todo-add tw-add" onSubmit={e=>{e.preventDefault();void add(draft)}}>
        <IconButton name="plus" label="Task options" aria-expanded={menu==='add'} onClick={()=>toggle(menu==='add'?null:'add')}/>
        <input data-testid="todo-draft" value={draft} maxLength={240} aria-label="Add a task" placeholder="Add a task" onChange={e=>setDraft(e.target.value)}/>
        {!!draft.trim() && <button type="submit" className="tw-icon" aria-label="Add task"><Icon name="arrowUp" size={17}/></button>}
        {menu==='add' && <div className="tw-menu">
          {start && <button type="button" onClick={()=>{toggle(null);start()}}>Start with an agent</button>}
          <button type="button" onClick={()=>{toggle(null);feed.schedule(draft.trim())}}>Schedule a task</button>
        </div>}
      </form>}
      {tab==='Scheduled' && <button className="tw-schedule" onClick={()=>feed.schedule('')}><Icon name="plus" size={17}/>Schedule a task</button>}
      <div className="task-feed-scroll tw-scroll-list" ref={list} onScroll={e=>{memory.top=e.currentTarget.scrollTop}}>
        {sections.map(({name,items,closed})=><section key={name} className="task-section" data-testid={'task-group-'+name} data-group={name}>
          {tab==='All'&&<h3><button className="tw-heading" aria-expanded={!closed} aria-label={name+' · '+items.length}
            onClick={()=>dispatch({type:'fold',group:name,closed:!closed})}>{name}<span>· {items.length}</span><Icon name="chevron" size={13}/></button></h3>}
          {!closed && <div className={name==='Scheduled'?'jobs-list':'tw-rows'} role="list">
            {items.map(item=>item.content?<div key={item.id}>{item.content}</div>:<TaskRow key={item.id} row={item} selected={target?.id===item.id} choose={choose} now={now}/>)}
          </div>}
        </section>)}
        {!sections.length && <p className="jobs-empty">{emptyText}</p>}
      </div>
      {feed.overlays}
    </aside>
    {target?<TaskConversation key={target.id} row={target} rows={visible} choose={choose} back={()=>choose()} openAgent={open}
      {...{notify,mark,start,edit,now,active}}/>:<div className="tw-empty">
        <Icon name={tab==='Scheduled'?'clock':tab==='Suggested'?'sparkle':'todo'} size={28}/>
        <h2>{tab==='Scheduled'?'Scheduled tasks':tab==='Suggested'?'Suggested tasks':'Choose a task'}</h2>
        <p>{tab==='Scheduled'?'Choose a schedule to review its history.':tab==='Suggested'?'Add a follow-up to keep it in Tasks.':'Add a task or select one from your list.'}</p>
      </div>}
    {confirm && <div className="tw-toast">Remove this task?<button onClick={()=>edit(confirm,'')}>Remove</button><button onClick={()=>setConfirm(null)}>Cancel</button></div>}
    {message && <div className="tw-toast" role="status">{message.label}{message.undo && <button onClick={message.undo}>Undo</button>}</div>}
  </div>
}
