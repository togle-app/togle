import {StagingRequest} from './staging-request.jsx'
import {Observation} from './work-evidence.jsx'
import {Question} from './private-question.jsx'
import {Continuation} from './continuation.jsx'
import {ChangeReview} from './release-evidence.jsx'
import React,{useState,useLayoutEffect,useRef} from 'react'
import {useDesk,MobileActions,Top,Empty,Host,Orb,Btn,Choice,Seg,Field,Modal,Badge,ToolMark,Status,I} from './ui'
import {briefReady} from './mcp'
import {AgentSummary} from './agents'
import {computers,accounts,visible,canWrite,canControlTask} from './model'
import {sessionVisible,taskTarget} from './session-state.js'
import {TaskSessionLink} from './conversation-history'
import {canLinkRecap,canReadRecap,changeRoutine,changeTask,goalRunning,linkRecap,setRecapDone,stepAvailable,taskControl} from './goals.js'
import {taskStatus} from './goal-access.js'
import {canResumeRelease,resumeRelease} from './attention.js'
import {jobVisible} from './scheduled-job.js'
import {ScheduledDetails,ScheduleRequest} from './scheduled-job.jsx'
import {taskTabs,taskView,decideSuggestion,restoreSuggestion,scheduleTiming} from './task-views.js'
import {SourceCheckDetails} from './check-status.jsx'
import {taskMessageText,taskQuote,taskTextLimit,validTaskQuote} from './task-chat.js'

export function Devices({onSelect,includePhone=false}){
 const {v,navigate,s,device}=useDesk()
 const choices=includePhone&&device==='phone'?[...computers(s),'phone']:computers(s)
 if(choices.filter(h=>visible(s,device,h)).length<2)return null
 return <Choice label="Filter by device" value={choices.includes(v.host)?v.host:'all'} options={[['all','All devices'],...choices.filter(h=>visible(s,device,h)).map(h=>[h,h==='phone'?'This phone only':s.devices[h].name+(s.live[h]?'':' · Offline')])]} icon="monitor" set={id=>onSelect?onSelect(id):navigate({host:id})}/>
}
function TaskRows({rows,title,view,multiple}){
 const {navigate,narrow,v,s,device}=useDesk()
 const {current,tab,field}=view
 const [closed,setClosed]=useState(false)
 const ref=useRef(null),prev=useRef({})
 useLayoutEffect(()=>{
  const nodes=ref.current?.querySelectorAll('[data-task]')||[]
  const positions={}
  for(const el of nodes){
   const key=el.dataset.task
   positions[key]=el.offsetTop
   const delta=prev.current[key]-el.offsetTop
   if(delta&&!matchMedia('(prefers-reduced-motion: reduce)').matches)el.animate([{transform:'translateY('+delta+'px)'},{transform:'translateY(0px)'}],{duration:280,easing:'cubic-bezier(.2,.75,.2,1)'})
  }
  prev.current=positions
 },[rows,closed])
 const selected=rows.includes(current)&&(!narrow||v.detail)
 useLayoutEffect(()=>{
  if(!selected)return
  setClosed(false)
  const node=ref.current?.querySelector('[aria-current=true]')
  const list=ref.current?.parentElement
  if(!node||!list||narrow)return
  const box=node.getBoundingClientRect(),bounds=list.getBoundingClientRect()
  if(box.bottom>bounds.bottom)list.scrollTop+=box.bottom-bounds.bottom+6
  else if(box.top<bounds.top)list.scrollTop-=bounds.top-box.top+6
 },[selected,current?.id,narrow])
 return <section ref={ref} className="taskgroup"><button className="sectionCap" aria-expanded={!closed} onClick={()=>setClosed(!closed)}>{title}<span>{rows.length}</span><I n={closed?'right':'chevron'} s={13}/></button>
 {!closed&&rows.map(t=>{
  const active=selected&&current===t
  const host=t.host==='phone'?'This phone only':s.devices[t.host]?.name
  const owner=tab==='all'&&!multiple&&t.agent?taskTarget(s,device,t):null
  const context=multiple||t.host==='phone'?host:owner?.action==='plan'?'Geni':owner?.action==='agent'?owner.session.tool:accounts[t.account]?.name
  const sub=tab==='suggested'?t.origin:tab==='scheduled'?[scheduleTiming(t,true),host].filter(Boolean).join(' · '):context
  const icon=tab==='scheduled'?'clock':t.meeting?'calendar2':'mail'
  return <button data-task={t.id} key={t.id} className={'taskrow '+(active?'selected':'')} aria-current={active||undefined} onClick={()=>navigate({[field]:t.id,detail:true})}>
   {tab==='all'?<Status iconOnly value={taskStatus(s,t)}/>:<I n={icon} s={17}/>}
   <div className="grow"><b title={t.title}>{t.title}</b>{tab==='all'?<div className="row"><Status value={taskStatus(s,t)}/><span className="ellipsis meta" title={sub}>{sub}</span></div>:<span className="meta" title={sub}>{sub}</span>}</div>
   {tab==='all'&&<time>{t.time}</time>}
  </button>
 })}</section>
}
function TaskNav({view}){
 const {narrow,select}=useDesk()
 const {current,rows,item,field}=view
 const i=rows.indexOf(current)
 return <><span className="grow"/>{!narrow&&<>
  <span className="counter">{i+1} of {rows.length}</span>
  <Btn icon="left" label={'Previous '+item} disabled={i===0} onClick={()=>select(field,rows[i-1].id)}/>
  <Btn icon="right" label={'Next '+item} disabled={i===rows.length-1} onClick={()=>select(field,rows[i+1].id)}/>
 </>}</>
}

export function Tasks({width,divider}){
 const {s,device,v,show,navigate,narrow,ask,taskManager,setGeni}=useDesk()
 const [search,setSearch]=useState(false)
 const view=taskView(s,device,v)
 const {current,tab,field,groups}=view
 const all=tab==='all',scheduled=tab==='scheduled'
 const multiple=computers(s).filter(h=>visible(s,device,h)).length>1||device==='phone'
 const open=()=>show('newTask',{host:v.host==='all'?undefined:v.host})
 const filter=!!v.taskQuery.trim()||v.host!=='all'
 function reset(){setSearch(false);navigate({host:'all',taskQuery:''})}
 React.useEffect(()=>{
  if(!v.taskQuery&&v[field]!==current?.id)navigate({[field]:current?.id})
 },[field,current?.id,v[field],v.taskQuery])
 return <>
 <section className="listcol task-list" aria-label="Task list" style={narrow?undefined:{width,maxWidth:'none'}}>
 <header className="listhead">
  <div className="row"><h1 className="grow">Tasks</h1>
   <Btn icon="search" label="Search tasks" aria-pressed={search} onClick={()=>{setSearch(!search);navigate({taskQuery:''})}}/>
   <Btn icon="plus" label="New task" className="task-create" kind="outline" onClick={open}><span>New task</span></Btn>
   <MobileActions sessions/>
  </div>
  <Btn kind="soft" className="manage-area" aria-expanded={taskManager} onClick={()=>taskManager?setGeni(false):ask(null,{manageTasks:true})}>
   <Orb s={19}/>Manage Tasks<I n="arrowNE" s={14}/>
  </Btn>
  <Devices includePhone={all}/>
  {search&&<label className="inline-search"><I n="search" s={15}/><input autoFocus value={v.taskQuery} aria-label="Search tasks" placeholder={'Search '+view.item+'s'} onChange={e=>navigate({taskQuery:e.target.value})} onKeyDown={e=>{if(e.key==='Escape'){setSearch(false);navigate({taskQuery:''})}}}/><button aria-label="Close search" onClick={()=>{setSearch(false);navigate({taskQuery:''})}}><I n="smallX"/></button></label>}
  <div className="tabs" role="group" aria-label="Task views">{Object.entries(taskTabs).map(([id,meta])=><button aria-pressed={id===tab} title={meta.hint} className={id===tab?'active':''} key={id} onClick={()=>{
   if(id===tab)return
   setSearch(false)
   navigate({taskTab:id,detail:!narrow,taskQuery:'',host:v.host==='phone'?'all':v.host})
  }}>{meta.label}</button>)}</div>
 </header>
 <div className="scroller grow task-items" key={tab}>
  {scheduled&&<ScheduleRequest key={v.host}/>}
  {groups.map(([title,items])=><TaskRows key={title} title={title} rows={items} view={view} multiple={multiple}/>)}
  {!current&&<div className="empty-list">{filter?'No matching '+view.item+'s':view.empty}{filter&&<Btn kind="text" onClick={reset}>Clear filters</Btn>}</div>}
 </div>
 </section>
 {divider}
 <section className="detail">
 {current?all?<Task key={current.id} t={current} view={view}/>:<>
  <Top><span className="mini-context">{current.host&&<Host id={current.host}/>}<Badge id={current.account} short/></span><TaskNav view={view}/></Top>
  <article key={current.id} className="content scroller grow rows task-detail">
   <h1>{current.title}</h1>
   {!scheduled?<Suggestion card={current}/>:current.kind==='source'?<SourceCheckDetails row={current}/>:current.kind==='job'?<ScheduledDetails job={current}/>:<Routine card={current}/>}
  </article>
 </>:<><Top><span className="grow">{all?'Tasks':view.label}</span></Top>
  <Empty icon={all?'tasks':scheduled?'clock':'geniSpark'} title={filter?'No matching '+view.item+'s':view.empty}
   text={filter?'Try a different search or device.':all?'Add a task or accept one from Suggested.':scheduled?'Tell Geni what to do and when to run it.':'Follow-ups from Inbox and Calendar will appear here.'}>
   {filter?<Btn kind="soft" onClick={reset}>Clear filters</Btn>:all&&<Btn kind="soft" onClick={open}>Add task</Btn>}
  </Empty></>}
 </section>
 </>
}
function Suggestion({card}){
 const {s,device,change,notify,navigate,narrow,go}=useDesk()
 const allowed=canWrite(s,card.host,device)
 function decide(action){
  const result=change(d=>decideSuggestion(d,device,card,action))
  if(!result)return notify('Suggestion changed. Check its source and try again.')
  if(action==='add'){
   go('tasks',result)
   notify('Added to All as a to-do')
  }else{
   if(narrow)navigate({detail:false})
   notify('Suggestion dismissed',()=>{
    if(change(d=>restoreSuggestion(d,device,card)))navigate({suggestionId:card.id})
    else notify('This suggestion is no longer available.')
   })
  }
 }
 return <>
  <section className="task-reason">
   <div className="row"><Orb s={20}/><b>Why Geni suggested this</b></div>
   <p className="bodytext">{card.reason}</p>
   <div className="row wrap">
    {card.source&&<Btn kind="quiet" icon="mail" onClick={()=>go('inbox',card.source)}>{card.subject}<I n="arrowNE" s={13}/></Btn>}
    {card.meeting&&(s.events.some(e=>e.id===card.meeting)?<Btn kind="quiet" icon="calendar2" onClick={()=>go('meetings',card.meeting)}>{card.origin}<I n="arrowNE" s={13}/></Btn>:<b>{card.origin}</b>)}
    {card.when&&<small>{card.when}</small>}
   </div>
  </section>
  <div className="row wrap">
   <Btn kind="primary" icon="plus" disabled={!allowed} onClick={()=>decide('add')}>Add to Tasks</Btn>
   {card.meeting&&canLinkRecap(s,device,card.meeting)&&<Btn kind="soft" icon="link" onClick={()=>{
    if(change(d=>linkRecap(d,device,card.meeting)))go('tasks','api')
    else notify('Meeting changed. Reopen the recap.')
   }}>Link to Friday release</Btn>}
   <Btn disabled={!allowed} onClick={()=>decide('dismiss')}>Dismiss</Btn>
  </div>
  <small>{allowed?'This adds a to-do to All. You decide when to start it.':'Check your connection and task access on '+s.devices[card.host].name+'.'}</small>
 </>
}
function Routine({card}){
 const {change,s,ask,notify,device}=useDesk()
 const missing=card.host?!s.live[card.host]:!briefReady(s,card.account,card.versions)
 const allowed=card.host?canWrite(s,card.host,device):!missing
 return <>
 <div className="row"><Status value={missing?'waiting':card.active?'working':'idle'} iconOnly/><b>{missing?'Needs attention':card.active?'Active':'Paused'}</b>{card.host?<Host id={card.host}/>:<Badge id={card.account}/>}</div>
 <p>{scheduleTiming(card)}</p>{!card.host&&<details className="task-options-toggle"><summary>Connected sources</summary><AgentSummary account={card.account}/></details>}
 <p className="bodytext">{card.host?'The release agent checks project changes on '+s.devices[card.host].name+'. Its summary appears here for review.':'One brief brings together priority email and today’s agenda. It follows this account across your devices. Geni won’t send replies or change your calendar.'}</p>
 <div className="row wrap">{missing&&!card.host?<Btn kind="soft" onClick={()=>ask('Reconnect my morning briefing',{intent:'connect',feature:'both',resume:'routine',account:card.account})}>Review agents</Btn>:<Btn kind="outline" disabled={!allowed} onClick={()=>{change(d=>changeRoutine(d,device,card));notify(card.active?'Schedule paused':'Schedule resumed')}}>{card.active?'Pause':'Resume'}</Btn>}
 {!card.host&&<><Btn kind="soft" onClick={()=>ask('Update morning brief',{intent:'routine',account:card.account})}>Edit time</Btn><Btn disabled={missing} onClick={()=>ask('Show my brief',{intent:'summary',account:card.account})}>Preview brief</Btn></>}</div>
 </>
}
function AgentReply({task,source,canReply,onQuote,children}){
 const {notify}=useDesk()
 const [menu,setMenu]=useState(null)
 const [manual,setManual]=useState(null)
 const raw=taskMessageText(task,source)
 const enabled=!!raw&&task.commandReview?.state!=='pending'&&(source!=='answer'||!task.choices?.length)
 const quote=canReply&&taskQuote(task,source)
 const open=enabled&&menu===raw
 async function copy(){
  setMenu(null)
  try{await navigator.clipboard.writeText(raw);notify('Reply copied')}
  catch{setManual(raw)}
 }
 return <div className={'bubble agent'+(enabled?' task-message':'')}>
  {children}
  {enabled&&<div className="task-options"
   onBlur={e=>{if(!e.currentTarget.contains(e.relatedTarget))setMenu(null)}}
   onKeyDown={e=>{if(open&&e.key==='Escape'){e.stopPropagation();setMenu(null);e.currentTarget.firstElementChild.focus()}}}>
   <Btn kind="quiet" label="Message options" aria-expanded={open} onClick={()=>setMenu(open?null:raw)}><span aria-hidden="true">•••</span></Btn>
   {open&&<div className="task-actions row" role="group" aria-label="Reply actions">
    <Btn kind="quiet" onClick={copy}>Copy</Btn>
    <Question task={task} source={source} text={raw}/>
    {quote&&<Btn kind="quiet" icon="reply" onClick={()=>{setMenu(null);onQuote(quote)}}>Quote</Btn>}
   </div>}
  </div>}
  {enabled&&manual===raw&&<div className="manual-copy">
   <small>Clipboard unavailable. Select and copy the reply here.</small>
   <textarea readOnly autoFocus aria-label="Original reply" value={raw} onFocus={e=>e.target.select()}/>
   <Btn kind="text" onClick={()=>setManual(null)}>Close</Btn>
  </div>}
 </div>
}
function Task({t,view}){
 const {s,v,device,change,go,show,notify,run}=useDesk()
 const [expanded,setExpanded]=useState(false)
 const target=taskTarget(s,device,t)
 const {goal,action}=target
 const session=sessionVisible(s,device,target.session)?target.session:null
 const local=t.host==='phone'
 const schedule=t.scheduleId&&s.routines.find(r=>r.id===t.scheduleId&&r.host===t.host&&r.account===t.account&&jobVisible(s,device,r))
 const report=schedule?.history?.find(r=>r.id===t.runId)
 const copy=local&&s.tasks.find(x=>x.id===t.copyId&&visible(s,device,x.host))
 const paused=t.handoff&&!t.handoff.finished
 const allowed=action!=='hidden'&&canControlTask(s,device,t)
 const reply=allowed&&taskControl(s,device,t,'reply')
 const stop=allowed&&taskControl(s,device,t,'stop')
 const markable=allowed&&taskControl(s,device,t,'mark')
 const stopped=t.id==='api'&&!!s.release.stopped
 const pending=t.commandReview?.state==='pending'
 const managed=goalRunning(goal)
 const busy=t.status==='working',done=t.status==='done'
 const key=device+':task:'+t.id
 const text=s.drafts[key]||''
 const quote=s.taskQuotes?.[key]||null
 const staleQuote=!!quote&&!validTaskQuote(t,quote)
 const composer=useRef(null)
 function selectQuote(value){
  const changed=change(d=>{
   const current=d.tasks.find(row=>row.id===t.id)
   if(value&&(!taskControl(d,device,t,'reply')||!validTaskQuote(current,value)))return false
   if(value)d.taskQuotes={...d.taskQuotes,[key]:value}
   else if(d.taskQuotes)delete d.taskQuotes[key]
  })
  if(changed!==false)composer.current?.focus()
 }
 const online=s.live[t.host]&&(device!=='phone'||s.live.phone)
 const scroll=useRef(null)
 useLayoutEffect(()=>{if(scroll.current&&t.log?.length)scroll.current.scrollTop=scroll.current.scrollHeight},[t.log?.length,busy])
 function mark(){
  if(!markable)return
  const next={...t,status:done?t.before||'todo':'done',before:done?null:t.status}
  change(d=>changeTask(d,device,t,'mark'))
  notify(done?'Task reopened':'Marked as done',()=>change(d=>changeTask(d,device,next,'mark')))
 }
 function post(value,choice=false){
  if(!value.trim()||value.length>taskTextLimit||!reply||!choice&&staleQuote)return
  if(!session){show('linkAgent',{task:t,text:value});return}
  if(run(t.id,value,undefined,session.id,choice?undefined:quote)===false)notify('The task changed. Review the current reply and access.')
 }
 return <>
 <Top>
 <span className="mini-context"><Host id={t.host}/><span className="inline">{session&&<ToolMark name={session.tool}/>}{accounts[t.account].name}</span></span>
 <TaskNav view={view}/>
 {!local&&(action!=='add'||reply)&&<TaskSessionLink task={t} target={target}/>}
 </Top>
 <div className="scroller grow" ref={scroll}><article className="content conversation">
 <h1>{t.title}</h1>
 <div className="row wrap task-meta"><Status value={taskStatus(s,t)}/><span className="muted">·</span><span className="meta">{t.time==='now'?'Updated now':'Updated '+t.time+' ago'}</span></div>
 {t.prompt&&<p className="bodytext">{t.prompt}</p>}
 {t.handoff&&<Continuation task={t}/>}
 {t.proof&&<Observation proof={t.proof}/>}
 {report&&<p className="bodytext">{report.summary}</p>}
 {local&&<div className="rows">
  <p className="note"><I n="lock"/>This checklist stays on your phone. Only a reviewed copy goes to a computer.</p>
  {copy?<Btn kind="soft" icon="tasks" onClick={()=>go('tasks',copy.id)}>Open computer task</Btn>:
   t.copyId?<small>The computer task is unavailable on this phone.</small>:
   <Btn kind="soft" icon="monitor" disabled={!allowed} onClick={()=>show('newTask',{localTaskId:t.id})}>Send to computer</Btn>}
 </div>}
 {goal&&action!=='plan'&&<Btn kind="soft" icon="branch" onClick={()=>show('goalDetails',{id:goal.id})}>View plan</Btn>}
 {t.id==='api'&&session&&<>
  {action!=='plan'&&<Btn kind="soft" icon="branch" onClick={()=>show('goalDetails',{release:true})}>Friday release plan</Btn>}
  {s.release.meetings.map(id=>{
   const meeting=s.events.find(e=>e.id===id)
   if(!meeting||!s.recaps[id])return null
   return <div key={id} className="task-followup">
    <Btn kind="text" icon="calendar2" onClick={()=>go('meetings',id)}>{meeting.title}</Btn>
    <label><input type="checkbox" checked={!!s.recaps[id].done} disabled={!allowed} onChange={e=>{const done=e.target.checked;change(d=>setRecapDone(d,device,id,!!s.recaps[id].done,done))}}/>{s.recaps[id].action}</label>
    <StagingRequest id={id}/>
   </div>
  })}
 </>}
 <div className="row wrap task-links">
 {action==='plan'&&session&&<Btn kind="quiet" icon="terminal" onClick={()=>go('agents',session.id,{terminalOnly:true})}>Open terminal</Btn>}
 {schedule&&<Btn kind="quiet" icon="clock" onClick={()=>go('tasks',null,{taskTab:'scheduled',host:'all',routineId:t.scheduleId,detail:true})}>View schedule</Btn>}
 {t.link&&s.inbox.some(m=>m.id===t.link&&m.account===t.account)&&<Btn kind="quiet" icon="link" onClick={()=>go('inbox',t.link)}>Source</Btn>}{t.meeting&&s.events.some(e=>e.id===t.meeting&&e.account===t.account)&&<Btn kind="quiet" icon="calendar2" onClick={()=>go('meetings',t.meeting)}>Meeting</Btn>}</div>
 {session&&<button className="steps" onClick={()=>setExpanded(!expanded)} aria-expanded={expanded}><I n={expanded?'chevron':'right'} s={14}/>Earlier steps</button>}
 {expanded&&session&&<div className="steps-detail"><p>Opened the {session.project} project on {s.devices[t.host].name}.</p><p>{t.id==='export'?'Checked three time zones and ran the export tests.':'Checked the task description and project context.'}</p></div>}
 {t.answer&&!t.proof&&<AgentReply task={t} source="answer" canReply={reply} onQuote={selectQuote}>{t.answer}{t.result&&<ul>{t.result.map(line=><li key={line}>{line}</li>)}</ul>}</AgentReply>}
 {t.id==='export'&&session&&<ChangeReview session={session}/> }
 {t.log?.map((line,i)=>line.by==='agent'?<AgentReply task={t} source={i} canReply={reply} onQuote={selectQuote} key={i}>{line.text}</AgentReply>:
  <div className={'bubble '+line.by} key={i}>{line.quote&&<blockquote className="task-citation">{line.quote.text}</blockquote>}{line.text}</div>)}
 {t.choices&&!done&&<div className="row wrap">{t.choices.map(c=><Btn kind="outline" key={c} disabled={!reply} onClick={()=>post(c,true)}>{c}</Btn>)}</div>}
 {busy&&online&&(managed&&!stepAvailable(s,goal)?<p className="warning">The plan is paused. Open the plan to check its status.</p>:<div className="progress"><span className="typing"><i/><i/><i/></span><span>{t.progress}</span></div>)}
 {!online&&<p className="warning">{s.devices[device==='phone'&&!s.live.phone?'phone':t.host].name} is offline. Your draft stays here until it reconnects.</p>}
 {!paused&&online&&!allowed&&<p className="warning">This task is read only on this device. Your draft stays here.</p>}
 {pending?<div className="row wrap"><p className="warning">Review the command in the agent terminal before continuing.</p>
  {allowed&&session&&action==='agent'&&<Btn kind="soft" icon="terminal" onClick={()=>go('agents',session.id,{terminalOnly:true})}>Review command</Btn>}
 </div>:allowed&&!stopped&&!busy&&!markable&&<p className="warning">Check the linked plan before changing this task.</p>}
 {stopped&&!busy?<div className="rows">
  <p className="warning">Staging checks stopped. Resume the same session on {s.devices[s.release.host].name} to verify the remaining result. Watching stays off.</p>
  <Btn kind="primary" icon="retry" disabled={!canResumeRelease(s,device,s.release.version)} onClick={()=>change(d=>resumeRelease(d,device,s.release.version))}>Resume checks</Btn>
 </div>:!paused&&!busy&&<div className="row wrap donebar"><Btn kind={done?'outline':'primary'} icon={done?'retry':'check'} disabled={!markable} onClick={mark}>{done?'Reopen task':'Mark as done'}</Btn></div>}
 </article></div>
 {!paused&&!local&&!pending&&(!stopped||busy)&&action!=='hidden'&&(!done||session||quote)&&<div className="reply-foot">
 {quote&&<div className="task-quote row" role="group" aria-label="Quoted reply">
  <I n="reply" s={16}/><div className="grow">{staleQuote?<small role="alert">The quoted reply changed. Remove it before sending.</small>:<blockquote>{quote.text}</blockquote>}</div>
  <Btn icon="smallX" label="Remove quote" kind="quiet" onClick={()=>selectQuote(null)}/>
 </div>}
 <div className="replybox taskbox row">
 <textarea aria-label="Reply to task" ref={composer} rows={1} value={text} aria-invalid={text.length>taskTextLimit} placeholder={session?'Reply to task…':'Give instructions to an agent…'} onChange={e=>{const value=e.target.value;change(d=>{d.drafts[key]=value})}} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();post(text)}}}/>
 {busy?<Btn icon="stop" kind="stop" label="Stop working" disabled={!stop} onClick={()=>{change(d=>changeTask(d,device,t,'stop'));notify(managed?'Stopped this plan':'Stopped this task')}}/>:<Btn icon="arrowUp" kind="send" disabled={!text.trim()||text.length>taskTextLimit||!reply||staleQuote} label="Send task reply" onClick={()=>post(text)}/>}
 </div>
 {(quote||text.length>=taskTextLimit-200)&&<small role="status" className={text.length>taskTextLimit?"task-length over":"task-length"}>{text.length>taskTextLimit&&"Shorten your reply · "}{text.length.toLocaleString('en-US')} / 4,000{quote?' · Quote excluded':''}</small>}
 </div>}
 </>
}
