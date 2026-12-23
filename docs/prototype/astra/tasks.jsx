import React,{useState,useLayoutEffect,useRef} from 'react'
import {useDesk,MobileActions,Top,Empty,Host,Orb,Btn,Choice,Seg,Field,Modal,Badge,ToolMark,Status,I} from './ui'
import {briefReady} from './mcp'
import {AgentSummary} from './agents'
import {hosts,accounts,uid,visible,taskGroup,updateTask} from './model'

export function Devices({onSelect}){
 const {v,navigate,s,device}=useDesk()
 return <Choice label="Filter by device" value={v.host} options={[['all','All devices'],...['pc','vps'].filter(h=>visible(s,device,h)).map(h=>[h,hosts[h].name+(s.live[h]?'':' · Offline')])]} icon="monitor" set={id=>onSelect?onSelect(id):navigate({host:id})}/>
}
function TaskRows({rows,title,current}){
 const {navigate,narrow,v,s}=useDesk()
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
 if(!rows.length)return null
 return <section ref={ref} className="taskgroup"><button className="sectionCap" aria-expanded={!closed} onClick={()=>setClosed(!closed)}>{title}<span>{rows.length}</span><I n={closed?'right':'chevron'} s={13}/></button>
 {!closed&&rows.map(t=><button data-task={t.id} key={t.id} className={'taskrow '+(current?.id===t.id&&(!narrow||v.detail)?'selected':'')} onClick={()=>navigate({taskId:t.id,detail:true})}>
 <Status iconOnly value={t.status}/><div className="grow"><b>{t.title}</b><div className="row"><Status value={t.status}/><span className="ellipsis meta">{s.live[t.host]?hosts[t.host].name:'Offline'}</span></div></div><time>{t.time}</time>
 </button>)}</section>
}
export function Tasks(){
 const {s,device,v,show,navigate,narrow,go,ask}=useDesk()
 const [search,setSearch]=useState(false)
 const [picked,setPicked]=useState('')
 const visibleTasks=s.tasks.filter(t=>visible(s,device,t.host)&&(v.host==='all'||v.host===t.host)&&t.title.toLowerCase().includes(v.taskQuery.toLowerCase()))
 const current=visibleTasks.find(t=>t.id===v.taskId)||visibleTasks[0]
 const groups=new Map()
 for(const t of visibleTasks.filter(t=>t.status!=='done')){
  const subject=!s.prefs[device].bySubject?'Open':t.meeting?'Meeting follow-ups':t.account==='personal'?'Personal':
   /release|csv|checkout|storefront/i.test(t.title)?'Storefront':/welcome|design|copy/i.test(t.title)?'Design':'Other tasks'
  if(!groups.has(subject))groups.set(subject,[])
  groups.get(subject).push(t)
 }
 const all=v.taskTab==='all',scheduled=v.taskTab==='scheduled'
 React.useEffect(()=>{if(all&&v.taskId!==current?.id)navigate({taskId:current?.id})},[all,current?.id,v.taskId])
 const rows=scheduled?s.routines.filter(r=>(!r.host||visible(s,device,r.host))&&(!r.host||v.host==='all'||r.host===v.host)):s.suggestions.filter(i=>!s.applied[i.id]&&(!i.source||s.access[i.account].mail)&&(!i.meeting||s.access[i.account].cal))
 const card=rows.find(r=>r.id===picked)||rows[0]
 const open=()=>show('newTask',{host:v.host==='all'?'pc':v.host})
 return <>
 <section className="listcol">
 <header className="listhead">
 <div className="row"><h1 className="grow">Tasks</h1>{all&&<Btn icon="search" label="Search tasks" onClick={()=>{setSearch(!search);navigate({taskQuery:''})}}/>}<Btn icon="plus" label="New task" kind="soft" onClick={open}/><MobileActions sessions/></div>
 {search&&all?<label className="inline-search"><I n="search"/><input autoFocus value={v.taskQuery} aria-label="Search tasks" placeholder="Search tasks" onChange={e=>navigate({taskQuery:e.target.value})}/><button aria-label="Close search" onClick={()=>{setSearch(false);navigate({taskQuery:''})}}><I n="smallX"/></button></label>:<div className="row">{all||scheduled?<Devices/>:<span className="meta">From connected accounts</span>}</div>}
 <div className="tabs">{[['all','All'],['suggested','Suggested'],['scheduled','Scheduled']].map(([id,label])=><button className={id===v.taskTab?'active':''} key={id} onClick={()=>{navigate({taskTab:id,detail:!narrow,taskQuery:''});setPicked('')}}>{label}</button>)}</div>
 </header>
 <div className="scroller grow">
 {all?<><button className="add-task" onClick={open}><I n="plus"/>Add a task</button>
 {[...groups].map(([title,items])=><TaskRows key={title} title={title} rows={items} current={current}/>)}
 <TaskRows title="Done" rows={visibleTasks.filter(t=>t.status==='done')} current={current}/>
 {!current&&<p className="empty-list">No matching tasks</p>}</>:<>
 {scheduled&&<button className="add-task" onClick={()=>ask('Set up a morning briefing',{intent:'routine'})}><Orb s={19}/>Schedule a daily brief</button>}
 <div className="sectionCap">{scheduled?'Routines':'For you'} <span>{rows.length}</span></div>
 {rows.map(t=><button className={'taskrow '+(card===t&&(!narrow||v.detail)?'selected':'')} key={t.id} onClick={()=>{setPicked(t.id);navigate({detail:true})}}><I n={scheduled?'clock':'geniSpark'}/><div className="grow"><b>{t.title}</b><span className="meta">{scheduled?(t.active?t.when+' · '+t.at:'Paused'):t.detail}</span></div></button>)}
 {!rows.length&&<p className="empty-list">Nothing here right now.</p>}</>}
 </div>
 </section>
 <section className="detail">
 {all&&current?<Task key={current.id} t={current} rows={visibleTasks}/>:!all&&card?<><Top><Badge id={card.account} short/><span className="grow"/></Top><article className="content scroller grow rows">
 <h1>{card.title}</h1>{scheduled?<Routine card={card}/>:<>
 <p>{card.detail}</p><div className="row wrap"><Btn kind="primary" icon="plus" onClick={()=>show('newTask',{suggestion:card})}>Add to Tasks</Btn>{card.source&&<Btn icon="mail" onClick={()=>go('inbox',card.source)}>Source email</Btn>}{card.meeting&&s.events.some(e=>e.id===card.meeting)&&<Btn icon="calendar2" onClick={()=>go('meetings',card.meeting)}>Open meeting</Btn>}<Dismiss id={card.id}/></div></>}</article></>:<><Top><span className="grow">Tasks</span></Top><Empty icon="tasks" title="Nothing here yet" text="Switch views or create a task."><Btn kind="soft" onClick={open}>Add task</Btn></Empty></>}
 </section>
 </>
}
function Dismiss({id}){
 const {change,notify,navigate,narrow}=useDesk()
 return <Btn onClick={()=>{change(d=>{d.applied[id]='dismissed'});notify('Suggestion hidden',()=>change(d=>{delete d.applied[id]}));if(narrow)navigate({detail:false})}}>Dismiss</Btn>
}
function Routine({card}){
 const {change,s,ask,notify}=useDesk()
 const missing=card.host?!s.live[card.host]:!briefReady(s,card.account,card.versions)
 return <>
 <div className="row"><Status value={missing?'waiting':card.active?'working':'idle'} iconOnly/><b>{missing?'Needs attention':card.active?'Active':'Paused'}</b>{card.host?<Host id={card.host}/>:<Badge id={card.account}/>}</div>
 <p>{card.when} at {card.at} · Berlin</p>{!card.host&&<AgentSummary account={card.account}/>}
 <p className="bodytext">{card.host?'The release agent checks project changes on TSOL. Its summary appears here for review.':'One brief brings together priority email and today’s agenda. It follows this account across your devices. Geni won’t send replies or change your calendar.'}</p>
 <div className="row wrap">{missing&&!card.host?<Btn kind="soft" onClick={()=>ask('Reconnect my morning briefing',{intent:'connect',feature:'both',resume:'routine',account:card.account})}>Review agents</Btn>:<Btn kind="outline" onClick={()=>{change(d=>{d.routines.find(r=>r.id===card.id).active=!card.active});notify(card.active?'Schedule paused':'Schedule resumed')}}>{card.active?'Pause':'Resume'}</Btn>}
 {!card.host&&<><Btn kind="soft" onClick={()=>ask('Update morning brief',{intent:'routine',account:card.account})}>Edit time</Btn><Btn disabled={missing} onClick={()=>ask('Show my brief',{intent:'summary',account:card.account})}>Preview brief</Btn></>}</div>
 </>
}
function Task({t,rows}){
 const {s,v,device,change,select,go,show,notify,run,narrow}=useDesk()
 const [expanded,setExpanded]=useState(false)
 const session=taskGroup(s,t)
 const i=rows.indexOf(t),busy=t.status==='working',done=t.status==='done'
 const key=device+':task:'+t.id
 const text=s.drafts[key]||''
 const online=s.live[t.host]&&(device!=='phone'||s.live.phone)
 const scroll=useRef(null)
 useLayoutEffect(()=>{if(scroll.current&&t.log?.length)scroll.current.scrollTop=scroll.current.scrollHeight},[t.log?.length,busy])
 function mark(){
  const next=done?(t.before||'todo'):'done'
  change(d=>updateTask(d,t.id,{status:next,before:done?null:t.status}))
  notify(done?'Task reopened':'Marked as done',()=>change(d=>updateTask(d,t.id,{status:t.status,before:t.before})))
 }
 function post(value){
  if(!value.trim()||!online||busy)return
  if(!session){show('linkAgent',{task:t,text:value});return}
  change(d=>{delete d.drafts[key]})
  run(t.id,value)
 }
 return <>
 <Top>
 <span className="mini-context"><Host id={t.host}/><span className="inline">{session&&<ToolMark name={session.tool}/>}{accounts[t.account].name}</span></span>
 <span className="grow"/>
 {!narrow&&<><span className="counter">{i+1} of {rows.length}</span><Btn icon="left" label="Previous task" disabled={i===0} onClick={()=>select('taskId',rows[i-1].id)}/><Btn icon="right" label="Next task" disabled={i===rows.length-1} onClick={()=>select('taskId',rows[i+1].id)}/></>}
 {(!done||session)&&<Btn kind="text" onClick={()=>session?go('agents',session.id):show('linkAgent',{task:t})}>{session?'Open agent':'Add agent'}<I n="arrowNE" s={14}/></Btn>}
 </Top>
 <div className="scroller grow" ref={scroll}><article className="content conversation">
 <h1>{t.title}</h1><p className="bodytext">{t.prompt}</p>
 <div className="row wrap"><Status value={t.status}/><span className="muted">·</span><span className="meta">{t.time==='now'?'Updated now':'Updated '+t.time+' ago'}</span>{t.link&&s.inbox.some(m=>m.id===t.link&&m.account===t.account)&&<Btn kind="quiet" icon="link" onClick={()=>go('inbox',t.link)}>Source</Btn>}{t.meeting&&s.events.some(e=>e.id===t.meeting&&e.account===t.account)&&<Btn kind="quiet" icon="calendar2" onClick={()=>go('meetings',t.meeting)}>Meeting</Btn>}</div>
 {session&&<button className="steps" onClick={()=>setExpanded(!expanded)} aria-expanded={expanded}><I n={expanded?'chevron':'right'} s={14}/>Earlier steps</button>}
 {expanded&&session&&<div className="steps-detail"><p>Opened the {session.project} project on {hosts[t.host].name}.</p><p>{t.id==='export'?'Checked three time zones and ran the export tests.':'Checked the task description and project context.'}</p></div>}
 {t.answer&&<div className="bubble">{t.answer}{t.result&&<ul>{t.result.map(line=><li key={line}>{line}</li>)}</ul>}</div>}
 {t.log?.map((line,i)=><div className={'bubble '+line.by} key={i}>{line.text}</div>)}
 {t.choices&&!done&&<div className="row wrap">{t.choices.map(c=><Btn kind="outline" key={c} disabled={!online} onClick={()=>post(c)}>{c}</Btn>)}</div>}
 {busy&&online&&<div className="progress"><span className="typing"><i/><i/><i/></span><span>{t.progress}</span></div>}
 {!online&&<p className="warning">{hosts[t.host].name} is offline. Your draft stays here until it reconnects.</p>}
 {!busy&&<div className="row wrap donebar"><Btn kind={done?'outline':'primary'} icon={done?'retry':'check'} onClick={mark}>{done?'Reopen task':'Mark as done'}</Btn></div>}
 </article></div>
 {(!done||session)&&<div className="reply-foot"><div className="replybox taskbox row">
 <textarea aria-label="Reply to task" rows={1} value={text} placeholder={session?'Reply to task…':'Give instructions to an agent…'} onChange={e=>change(d=>{d.drafts[key]=e.target.value})} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();post(text)}}}/>
 {busy?<Btn icon="stop" kind="stop" label="Stop working" disabled={!online} onClick={()=>{change(d=>updateTask(d,t.id,{job:null,progress:null,status:'waiting'}));notify('Stopped this task')}}/>:<Btn icon="arrowUp" kind="send" disabled={!text.trim()||!online} label="Send task reply" onClick={()=>post(text)}/>}
 </div></div>}
 </>
}
