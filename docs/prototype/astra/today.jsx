import React,{useState} from 'react'
import {accounts,appointments,hosts,niceDate,time,visible} from './model'
import {attention,dependencies,releaseState} from './attention'
import {roles,iconFor} from './mcp'
import {problem} from './agents'
import {useDesk,DesktopActions,MobileActions,Avatar,Badge,Btn,Dot,I,Orb,Status,ToolMark} from './ui'

function Request({entry,expanded,toggle}){
 const {s,device,run,go,ask,show}=useDesk()
 const {task:t,mail:m,route:r}=entry
 const check=m?.id==='ship'&&releaseState(s,device)
 const offline=t&&(!s.live[t.host]||device==='phone'&&!s.live.phone)
 const open=()=>t?go('tasks',t.id):m?go('inbox',m.id):r.issue==='offline'?go('devices',r.host):show('agentRoute',{account:r.account,kind:r.kind})
 const tool=t&&s.sessions.find(x=>x.id===t.agent)?.tool
 return <article className={'request'+(expanded?' current':'')}>
 <button className="req-line" onClick={toggle} aria-expanded={expanded}>
 {m?<Avatar who={m.who} size={32}/>:<span className={'req-icon '+(r?'waiting':t.status)}>{r?<I n="plug"/>:<Status iconOnly value={t.status}/>}</span>}
 <span className="grow"><b>{entry.title}</b><small>{entry.detail}</small></span>
 {tool&&<ToolMark name={tool} s={16}/>}
 {m?.id==='ship'&&check&&<span className={'check-chip '+(check.complete?'green':'')}>{s.release.passed}/{s.release.total}</span>}
 <I n={expanded?'up':'chevron'} s={15}/></button>
 {expanded&&<div className="req-body">
 <p>{r?problem(r):m?m.summary:t.log?.at(-1)?.by==='agent'?t.log.at(-1).text:t.answer||t.prompt}</p>
 {offline&&<small className="problem">Reconnect to answer this request.</small>}
 {check&&<button className="inline-proof" onClick={()=>go('agents',check.session.id)}><Status iconOnly value={check.complete?'ready':check.task.status}/>{check.summary} · {hosts[check.session.host].name}<I n="arrowNE" s={13}/></button>}
 <div className="row wrap">
 {t?.agent&&t.choices?.map((c,i)=><Btn key={c} kind={i?'outline':'primary'} disabled={offline} onClick={()=>run(t.id,c)}>{c}</Btn>)}
 <Btn kind={t?.choices?'text':'primary'} onClick={open}>{r?r.issue==='offline'?'View device':'Check agent':m?check?.complete?'Review reply':m.channel?'Open '+roles[m.kind]:'Open email':t.choices?'Open task':'Review task'}<I n="arrowRight" s={14}/></Btn>
 {t?.agent&&!t.choices&&<Btn kind="quiet" onClick={()=>go('agents',t.agent)}>Open agent</Btn>}
 {m&&<Btn kind="quiet" onClick={()=>ask('Draft a reply',{intent:'reply',mailId:m.id,account:m.account})}>Draft with Geni</Btn>}
 </div></div>}
 </article>
}
function Agenda({events}){
 const {go,ask,show}=useDesk()
 return <aside className="day-side">
 <div className="row"><h3 className="grow">On your calendar</h3><Btn kind="quiet" label="Open calendar" icon="arrowNE" onClick={()=>go('meetings')}/></div>
 {events.map(e=><button key={e.id} className={'day-event '+e.account} onClick={()=>go('meetings',e.id)}>
 <time>{time(e.at).replace(' ','\u00a0')}</time><span className="grow"><b>{e.title}</b><small>{e.duration} min · {accounts[e.account].name}</small></span></button>)}
 {!events.length&&<p className="meta">No upcoming meetings on the available calendars.</p>}
 <div className="next-tool row"><Orb s={22}/><button onClick={()=>events[0]?ask('Prepare me for this meeting',{intent:'brief',eventId:events[0].id}):ask('Show today’s agenda',{intent:'agenda'})}>{events.length?'Prepare for the next meeting':'Check my agenda'}<I n="arrowRight" s={14}/></button></div>
 <div className="row"><h3 className="grow">Running on your devices</h3><Btn kind="quiet" label="All devices" icon="arrowNE" onClick={()=>go('devices')}/></div>
 {['pc','vps'].map(h=><Activity key={h} host={h}/>)}
 <Btn icon="plus" kind="text" onClick={()=>show('newTask')}>New task</Btn>
 </aside>
}
function Activity({host}){
 const {s,device,go}=useDesk()
 if(!visible(s,device,host))return null
 const {active}=dependencies(s,host,device)
 return <div className="activity">
 <button className="row" onClick={()=>go('devices',host)}><I n={hosts[host].icon} s={15}/><b>{hosts[host].name}</b><span className="grow"/><small>{s.live[host]?active.length+' active':'Offline'}</small></button>
 {active.map(x=><button key={x.id} className="row" onClick={()=>go('agents',x.id)}><Status value={s.tasks.find(t=>t.agent===x.id).status} iconOnly/><span className="ellipsis">{x.title}</span></button>)}
 </div>
}
export function Today(){
 const {s,device,ask,narrow,show,go}=useDesk()
 const list=attention(s,device)
 const [picked,pick]=useState(null)
 const current=picked===''?'':list.some(r=>r.key===picked)?picked:list[0]?.key
 const events=appointments(s).filter(e=>!e.day&&e.at+e.duration>555)
 const waiting=list.filter(r=>r.task?.status==='waiting').length
 const sent=s.agentRuns.filter(r=>s.access[r.account][r.kind]?.id===r.agent)
 const done=s.tasks.filter(t=>t.status==='done'&&t.time==='now'&&visible(s,device,t.host))
 return <div className="day-scroll scroller grow"><div className="today-view">
 <div className="row day-stamp"><I n="sun" s={17}/>{niceDate(0,!narrow)}<span className="grow"/>{narrow?<><Btn icon="both" label="Devices" onClick={()=>go('devices')}/><Btn icon="settings" label="Settings" onClick={()=>show('settings')}/><MobileActions sessions/></>:<>9:15 AM · Berlin<DesktopActions/></>}</div>
 <div className="day-heading row wrap"><div className="grow"><h1>{list.length?list.length===1?'One thing needs you':list.length+' things need you':'You’re all caught up'}</h1>
 <p>{waiting?waiting===1?'One agent is waiting for an answer.':waiting+' agents are waiting for answers.':'No agents are waiting on you.'} {events[0]&&events[0].at>=555?events[0].title+' starts in '+(events[0].at-555)+' minutes.':''}</p></div>
 {!narrow&&<button className="brief-btn" onClick={()=>ask('What needs my attention?',{intent:'summary'})}><Orb s={21}/>Brief me</button>}</div>
 {narrow&&events[0]&&<button className="up-next row" onClick={()=>go('meetings',events[0].id)}><I n="calendar2"/><span className="grow ellipsis">{events[0].title}</span>{time(events[0].at)}<I n="right" s={15}/></button>}
 <div className="day-columns"><section className="day-queue">
 <div className="row"><h3 className="grow">Needs your attention</h3><small>All accounts</small></div>
 {list.map(entry=><Request key={entry.key} entry={entry} expanded={current===entry.key} toggle={()=>pick(current===entry.key?'':entry.key)}/>)}
 {!list.length&&<p className="meta">Replies, reviews and agent questions appear here.</p>}
 {(!!sent.length||!!done.length)&&<section className="completed"><h3>Done today</h3>
 {sent.map(r=><button key={r.id} onClick={()=>r.kind==='mail'?show('sent'):r.kind==='cal'?go('meetings',r.id):go('inbox',r.thread)}><I n="checkCircle"/>{r.kind==='mail'?'Sent email':r.kind==='cal'?'Updated calendar':r.kind==='jira'?'Commented on issue':'Replied in Slack'} · {accounts[r.account].name} · {r.tool}</button>)}
 {done.map(t=><button key={t.id} onClick={()=>go('tasks',t.id)}><I n="checkCircle"/>{t.title}</button>)}
 </section>}
 </section><Agenda events={events}/></div>
 </div></div>
}

export function DevicePage(){
 const {s,v,device,narrow,go,show,ask}=useDesk()
 const order=['pc','vps','phone'].sort((a,b)=>Number(b===v.deviceId)-Number(a===v.deviceId))
 return <div className="scroller grow day-scroll"><div className="today-view hardware">
 <div className="row wrap"><h1 className="grow">Devices</h1><Btn kind="outline" icon="usage" onClick={()=>show('usage')}>Agent usage</Btn><DesktopActions/>{narrow&&<MobileActions/>}</div>
 <p>Open a session from any paired screen. It keeps running on its original computer.</p>
 {order.map(id=>{
 const h=hosts[id],online=s.live[id],{sessions,active,feeds,routines}=dependencies(s,id,device)
 return <section className="machine-card" key={id}>
 <div className="row"><span className="machine-logo"><I n={h.icon} s={22}/></span><span className="grow"><h3>{h.name}</h3><small>{h.os}</small></span>
 <span className="inline meta"><Dot color={online?'teal':'grey'}/>{online?'Online':'Offline'}</span>
 <Btn kind="outline" onClick={()=>show('settings',{tab:'devices',host:id})}>{online?'Manage':'Reconnect'}</Btn></div>
 {id==='phone'?<div className="row wrap phone-access">{['pc','vps'].map(k=><small key={k}>{hosts[k].name} · {s.grants[k].terminal?'Tasks and terminal input':s.grants[k].tasks?'Tasks and viewing':'Access off'}</small>)}</div>:<>
 <p className="impact">{online?'Going offline interrupts access to ':'Currently unavailable on '+h.name+' · '}{new Intl.ListFormat('en').format([active.length?active.length+' active session'+(active.length===1?'':'s'):'',...feeds.map(f=>f.label),routines.length?routines.length+' scheduled check'+(routines.length===1?'':'s'):''].filter(Boolean))||'remote input'}.</p>
 <div className="row wrap">{feeds.map(f=><Btn key={f.label} icon={iconFor(f.kind)} kind="soft" onClick={()=>show('agentRoute',f)}>{f.label}</Btn>)}
 {routines.map(r=><Btn key={r.id} kind="quiet" icon="clock" onClick={()=>go('tasks',null,{host:'all',taskTab:'scheduled',detail:true})}>{r.when} · {r.at}</Btn>)}</div>
 {sessions.map(x=>{
 const status=s.tasks.find(t=>t.id===x.taskId)?.status||'idle'
 return <button key={x.id} className="machine-session row" onClick={()=>go('agents',x.id)}><ToolMark name={x.tool}/><span className="grow ellipsis">{x.title}</span>{!narrow&&<Badge id={x.account} short/>}<Status value={status} iconOnly={narrow}/><I n="arrowNE" s={14}/></button>})}
 </>}</section>})}
 <Btn kind="text" onClick={()=>ask('Which agents handle my inbox and calendar?',{intent:'routes'})}><Orb/>Review my agents with Geni</Btn>
 </div></div>
}
