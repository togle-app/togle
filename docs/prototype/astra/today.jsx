import React,{useState} from 'react'
import {computers,deviceList,accounts,appointments,niceDate,time,states,visible} from './model'
import {attention,dependencies,releaseState} from './attention'
import {roles,iconFor} from './mcp'
import {problem} from './agents'
import {useDesk,MobileActions,Avatar,Badge,Btn,Dot,I,Orb,Status,ToolMark} from './ui'
import {geniAccess,geniHost} from './host-geni.js'
import {goalVisible,releaseGoal,goalRunning,isReleaseRequest,taskControl} from './goals.js'
import {GoalCard} from './goals.jsx'
import {sessionStatus,sessionVisible,taskTarget} from './coordination.js'
import {phoneMember} from './access.js'
import {serviceReady} from './plans.js'
import {TaskSessionLink} from './session-library'
import {routeText} from './intents'
import {normalCommand} from './assistant-commands.js'
import {useMonitorRequest} from './inbox'

export function DayComposer({welcome=false}){
 const requestMonitor=useMonitorRequest()
 const {s,device,narrow,ask,show,change,geni,geniMode,sourceRef,areaOverride,openedSession}=useDesk()
 const host=geniHost(s,device)
 const key=device+':goal:'+host
 const text=s.drafts[key]||''
 const setText=value=>change(d=>{d.drafts[key]=value})
 const name=s.assistants[host].name||'Geni'
 const enabled=geniAccess(s,device)==='online'
 const request=text.trim()
 // Let the same commands and timed requests through as in normal Geni.
 // Unrecognized questions should never become an implementation plan.
 const cmd=normalCommand(request,device)
 const {intent,account}=routeText(request)
 const planning=cmd?.kind==='planner'||!cmd&&(intent==='goal'||intent==='help'&&/^(?:please\s+)?(?:fix|implement|build|refactor|debug|improve|optimi[sz]e)\b/i.test(request))
 function plan(){
  const goal=request.replace(/^\/goal\s*/i,'')
  const check=releaseState(s,device)
  const release=!!(check&&s.access.work.mail&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)&&!s.replies.ship?.length&&isReleaseRequest(goal)&&account!=='personal')
  if(release&&(check.watching||check.complete||releaseGoal(s)))return show('goalDetails',{release:true})
  const existing=goal&&s.goals.find(g=>goalVisible(s,g,device)&&!['done','stopped'].includes(g.phase)&&g.title===goal&&(!account||g.account===account))
  if(existing)return show('goalDetails',{id:existing.id})
  show('planGoal',{text:goal,release,account,draftKey:key})
 }
 function send(){
  if(!request||!enabled)return
  if(cmd?.kind==='monitor'){if(requestMonitor())setText('');return}
  if(cmd?.kind==='newTask')show('newTask',{initialTitle:cmd.title,initialAccount:cmd.account,draftKey:key})
  else if(planning)plan()
  else {ask(request);setText('')}
 }
 const action=planning?'Review plan':cmd?.kind==='newTask'?'New task':cmd?.kind==='job'?'Schedule':cmd?.kind==='checks'&&!cmd.stop&&!cmd.cadence?'Start work':'Ask '+name
 // Keep a typed draft visible. Otherwise the open sidebar is the composer.
 if(!welcome&&geni&&!request&&geniMode==='normal'&&!sourceRef&&!areaOverride&&!openedSession)return null
 if(!enabled)return <button className="day-compose muted" onClick={()=>ask()}><Orb s={28}/>{name} is unavailable on {s.devices[host].name}<I n="right"/></button>
 return <div className={'day-compose'+(welcome?' welcome-compose':'')}>
  {!welcome&&<button className="day-orb" aria-label="Open conversation" onClick={()=>ask()}><Orb s={narrow?29:34}/></button>}
  <input aria-label="Ask Geni or give your agents a goal" autoComplete="off" maxLength={440} placeholder={narrow||welcome?'Ask '+name+'…':'Ask '+name+' to plan, schedule or do a task…'} value={text}
   onChange={e=>setText(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing){e.preventDefault();send()}}}/>
  {request&&!welcome&&<Btn label="Clear request" icon="smallX" kind="quiet" onClick={()=>setText('')}/>}
  {request||welcome?<Btn kind={narrow||welcome?'send':'primary'} label="Submit to Geni" disabled={!request} className={narrow||welcome?'':'day-plan'} icon={planning?'branch':cmd?.kind==='job'?'clock':'arrowUp'} onClick={send}>
    {!narrow&&!welcome&&action}
   </Btn>:<Btn kind="soft" className="day-plan" icon="branch" onClick={plan}>Plan a goal</Btn>}
 </div>
}

function Request({entry,expanded,toggle}){
 const {s,device,run,go,ask,show}=useDesk()
 const {task:t,mail:m,route:r}=entry
 const check=m?.id==='ship'&&releaseState(s,device)
 const offline=t&&(!s.live[t.host]||device==='phone'&&!s.live.phone)
 const open=()=>t?go('tasks',t.id):m?go('inbox',m.id):r.issue==='offline'?go('devices',r.host):show('agentRoute',{account:r.account,kind:r.kind})
 const target=t&&taskTarget(s,device,t)
 const session=sessionVisible(s,device,target?.session)?target.session:null
 const detail=t&&computers(s).length===1?accounts[t.account].name+' · '+(offline?'Offline':states[t.status]):entry.detail
 const allowed=!!session&&taskControl(s,device,t,'reply')
 return <article className={'request'+(expanded?' current':'')}>
 <button className="req-line" onClick={toggle} aria-expanded={expanded}>
 {m?<Avatar who={m.who} size={32}/>:<span className={'req-icon '+(r?'waiting':t.status)}>{r?<I n="plug"/>:<Status iconOnly value={t.status}/>}</span>}
 <span className="grow"><b>{entry.title}</b><small>{detail}</small></span>
 {m?.id==='ship'&&check&&<span className={'check-chip '+(check.complete?'green':'')}>{s.release.passed}/{s.release.total}</span>}
 <I n={expanded?'up':'chevron'} s={15}/></button>
 {expanded&&<div className="req-body">
 <p>{r?problem(s,r):m?m.summary:t.log?.at(-1)?.by==='agent'?t.log.at(-1).text:t.answer||t.prompt}</p>
 {t?.choices&&!allowed&&<small className="problem">{offline?'Reconnect to answer this request.':'This request is read only on this device.'}</small>}
 {check&&<button className="inline-proof" onClick={()=>go('agents',check.session.id)}>{check.online?<Status iconOnly value={check.complete?'ready':check.task.status}/>:<I n="offline"/>}{check.summary} · {s.devices[check.session.host].name}{!check.online&&' offline'}<I n="arrowNE" s={13}/></button>}
 <div className="row wrap">
 {t?.agent&&t.choices?.map((c,i)=><Btn key={c} kind={i?'outline':'primary'} disabled={!allowed} onClick={()=>{if(allowed)run(t.id,c,undefined,session.id)}}>{c}</Btn>)}
 <Btn kind={t?.choices?'text':'primary'} onClick={open}>{r?r.issue==='offline'?'View device':'Check connection':m?m.summaryOnly?'View summary':check?.complete?'Review reply':m.channel?'Open '+roles[m.kind]:'Open email':t.choices?'Open task':'Review task'}<I n="arrowRight" s={14}/></Btn>
 {t?.agent&&(!t.choices||target.action==='geni'||target.action==='plan')&&<TaskSessionLink task={t} target={target} compact/>}
 {m&&!m.summaryOnly&&<Btn kind="quiet" onClick={()=>ask('Draft a reply',{intent:'reply',mailId:m.id,account:m.account})}>Draft with Geni</Btn>}
 </div></div>}
 </article>
}
function Agenda({events,next}){
 const {s,device,go,ask,show}=useDesk()
 const hosts=computers(s).filter(h=>visible(s,device,h)).map(host=>{
  const {sessions,active}=dependencies(s,host,device)
  const online=s.live[host]&&(device!=='phone'||s.live.phone)
  const list=online?sessions.filter(x=>['working','waiting','paused'].includes(sessionStatus(s,device,x))):active
  const running=list.filter(x=>sessionStatus(s,device,x)==='working').length
  return {host,list,online,running}
 })
 const running=hosts.reduce((n,h)=>n+h.running,0)
 return <aside className="day-side">
 <div className="row"><h3 className="grow">On your calendar</h3><Btn kind="quiet" label="Open calendar" icon="arrowNE" onClick={()=>go('meetings')}/></div>
 {events.map(e=><button key={e.id} className={'day-event '+e.account} onClick={()=>go('meetings',e.id)}>
 <time>{time(e.at).replace(' ','\u00a0')}</time><span className="grow"><b>{e.title}</b><small>{e.duration} min · {accounts[e.account].name}</small></span></button>)}
 {!events.length&&<p className="meta">No upcoming meetings on the available calendars.</p>}
 <div className="next-tool row"><Orb s={22}/><button onClick={()=>next?ask('Prepare me for this meeting',{intent:'brief',eventId:next.id}):ask('Show today’s agenda',{intent:'agenda'})}>{next?'Prepare for the next meeting':'Check my agenda'}<I n="arrowRight" s={14}/></button></div>
 {!!hosts.length&&<details className="day-activity">
  <summary><span className="grow">{hosts.length>1?'Running on your devices':'Running here'}</span><small>{running} active</small><I n="chevron" s={15}/></summary>
  {hosts.map(h=><Activity key={h.host} {...h}/>)}
  <Btn kind="text" icon="arrowNE" onClick={()=>go('devices')}>All devices</Btn>
 </details>}
 <Btn icon="plus" kind="text" onClick={()=>show('newTask')}>New task</Btn>
 </aside>
}
function Activity({host,list,online,running}){
 const {s,device,go}=useDesk()
 return <div className="activity">
 <button className="row" onClick={()=>go('devices',host)}><I n={s.devices[host].icon} s={15}/><b>{s.devices[host].name}</b><span className="grow"/><small>{online?running+' active':'Offline'}</small></button>
 {list.map(x=><button key={x.id} className="row" onClick={()=>go('agents',x.id)}><Status value={sessionStatus(s,device,x)} iconOnly/><span className="ellipsis">{x.title}</span></button>)}
 </div>
}
export function Today(){
 const {s,device,narrow,show,go}=useDesk()
 const requests=attention(s,device)
 const check=releaseState(s,device)
 const plan=releaseGoal(s)
 const goals=s.goals.filter(g=>!g.release&&goalVisible(s,g,device))
 const active=goals.filter(g=>goalRunning(g)||g.phase==='ready')
 const featured=check&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)&&!s.handled.ship&&!s.snoozed.ship&&!s.replies.ship?.length&&
  (check.following||plan||check.failed||check.complete||!check.online||s.assistants[geniHost(s,device)].suggestions&&geniAccess(s,device)==='online')
 // Keep the approved work reachable even if its email source goes offline.
 if(!featured&&goalRunning(plan)&&goalVisible(s,plan,device))active.unshift(plan)
 const list=requests.filter(r=>!(featured&&r.mail?.id==='ship')&&!active.some(g=>g.id===r.task?.goalId||g.release&&r.task?.id==='api'))
 const releaseCard=featured&&<GoalCard g={goalVisible(s,plan,device)?plan:null} check={check}/>
 const afterUrgent=featured&&check.watching?Math.max(1,list.filter(r=>r.route||r.task?.status==='waiting').length):0
 const [picked,pick]=useState(null)
 const current=picked===''?'':list.some(r=>r.key===picked)?picked:list[0]?.key
 const events=appointments(s).filter(e=>!e.day&&e.at+e.duration>555)
 const next=events.find(e=>e.at>=555)
 const count=requests.length
 const sent=s.agentRuns.filter(r=>s.access[r.account][r.kind]?.id===r.agent)
 const done=s.tasks.filter(t=>t.status==='done'&&t.time==='now'&&!t.goalId&&visible(s,device,t.host))
 const finished=goals.filter(g=>g.phase==='done')
 return <div className="day-scroll scroller grow"><div className="today-view today-home">
 <div className="row day-stamp"><I n="sun" s={17}/>{niceDate(0,!narrow)}<span className="grow"/>{narrow?<><Btn icon="both" label="Devices" onClick={()=>go('devices')}/><Btn icon="settings" label="Settings" onClick={()=>show('settings')}/><MobileActions sessions/></>:'9:15 AM · Berlin'}</div>
 <div className="day-columns"><section className="day-queue">
 <div className="day-heading"><h1>Good morning, Alex</h1>
 <p><span aria-live="polite">{count?count===1?'One thing needs you':count+' things need you':'You’re all caught up'}</span>
 {next&&<><span aria-hidden="true"> · </span><button onClick={()=>go('meetings',next.id)}>{next.title}{next.at===555?' now':' in '+(next.at-555)+' min'}</button></>}</p></div>
 <DayComposer/>
 {active.map(g=><GoalCard g={g} key={g.id}/>)}
 {(!afterUrgent||!list.length)&&releaseCard}
 <div className="row"><h3 className="grow">Needs your attention</h3><small>All accounts</small></div>
 {list.map((entry,i)=><React.Fragment key={entry.key}>
  <Request entry={entry} expanded={current===entry.key} toggle={()=>pick(current===entry.key?'':entry.key)}/>
  {i+1===afterUrgent&&releaseCard}
 </React.Fragment>)}
 {!list.length&&<p className="meta">Replies, reviews and questions appear here.</p>}
 {(!!sent.length||!!done.length||!!finished.length)&&<section className="completed"><h3>Done today</h3>
 {finished.map(g=><button key={g.id} onClick={()=>show('goalDetails',{id:g.id})}><I n="checkCircle"/>{g.title}</button>)}
 {sent.map(r=><button key={r.id} onClick={()=>r.kind==='mail'?show('sent'):r.kind==='cal'?go('meetings',r.id):go('inbox',r.thread)}><I n="checkCircle"/>{r.kind==='mail'?'Sent email':r.kind==='cal'?'Updated calendar':r.kind==='jira'?'Commented on issue':'Replied in Slack'} · {accounts[r.account].name}</button>)}
 {done.map(t=><button key={t.id} onClick={()=>go('tasks',t.id)}><I n="checkCircle"/>{t.title}</button>)}
 </section>}
 </section><Agenda events={events} next={next}/></div>
 </div></div>
}

export function DevicePage(){
 const {s,v,device,narrow,go,show,ask}=useDesk()
 const order=deviceList(s).sort((a,b)=>Number(b===v.deviceId)-Number(a===v.deviceId))
 const ready=serviceReady(s)
 const add=()=>ready?show('settings',{tab:'devices',add:true}):show('plan',{feature:'remote'})
 return <div className="scroller grow day-scroll"><div className="today-view hardware">
 <div className="row wrap"><h1 className="grow">Devices</h1>{device==='desk'&&<Btn kind="soft" icon="plus" onClick={add}>Add device</Btn>}<Btn kind="outline" icon="usage" onClick={()=>show('usage')}>Agent usage</Btn><MobileActions/></div>
 <p>{order.length===1?'Your sessions run on this computer. Add a phone or another computer for remote access.':!ready?'Remote access is paused. Sessions keep running on their own computers.':'Open a session from any paired screen. It keeps running on its original computer.'}</p>
 {order.map(id=>{
 const paused=id!=='pc'&&!ready
 const absent=id==='phone'&&!phoneMember(s)
 const h=s.devices[id],online=!paused&&!absent&&s.live[id],{sessions,active,feeds,routines}=dependencies(s,id,device)
 const label=paused?'Access paused':absent?s.membership.pending?'Pending':'Unpaired':online?'Online':'Offline'
 return <section className="machine-card" key={id}>
 <div className="row"><span className="machine-logo"><I n={h.icon} s={22}/></span><span className="grow"><h3>{h.name}</h3><small>{h.os}</small></span>
 <span className="inline meta"><Dot color={online?'teal':'grey'}/>{label}</span>
 <Btn kind="outline" onClick={()=>show('settings',{tab:'devices',host:id})}>{online||absent||paused?'Manage':'Reconnect'}</Btn></div>
 {paused?null:absent?<p className="impact">No work is shared with this phone.</p>:id==='phone'?<div className="row wrap phone-access">{computers(s).map(k=><small key={k}>{s.devices[k].name} · {s.grants[k].terminal?'Tasks and terminal input':s.grants[k].tasks?'Tasks and viewing':'Task access off'}</small>)}</div>:<>
 <p className="impact">{online?'Going offline interrupts access to ':'Currently unavailable on '+h.name+' · '}{new Intl.ListFormat('en').format([active.length?active.length+' active session'+(active.length===1?'':'s'):'',...feeds.map(f=>f.label),routines.length?routines.length+' scheduled task'+(routines.length===1?'':'s'):''].filter(Boolean))||'remote input'}.</p>
 <div className="row wrap">{feeds.map(f=><Btn key={f.label} icon={iconFor(f.kind)} kind="soft" onClick={()=>show('agentRoute',f)}>{f.label}</Btn>)}
 {routines.map(r=><Btn key={r.id} kind="quiet" icon="clock" onClick={()=>go('tasks',null,{host:'all',taskTab:'scheduled',routineId:r.id,detail:true})}>{r.when} · {r.at}</Btn>)}</div>
 {sessions.map(x=>{
 const status=sessionStatus(s,device,x)
 return <button key={x.id} className="machine-session row" onClick={()=>go('agents',x.id)}><ToolMark name={x.tool}/><span className="grow ellipsis">{x.title}</span>{!narrow&&<Badge id={x.account} short/>}<Status value={status} iconOnly={narrow}/><I n="arrowNE" s={14}/></button>})}
 </>}</section>})}
 <Btn kind="text" onClick={()=>ask('Which agents handle my inbox and calendar?',{intent:'routes'})}><Orb/>Review my agents with Geni</Btn>
 </div></div>
}
