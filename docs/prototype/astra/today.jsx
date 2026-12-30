import {teamDestination,teamWork} from './team-entry.js'
import {ResultCopy} from './result-copy.jsx'
import {answered,followDue,dismissReminder,reminderKey,threadReminder,reminderDue} from './follow-up.js'
import React,{useState} from 'react'
import {computers,deviceList,accounts,appointments,niceDate,time,states,visible} from './model'
import {attention,checkAttention,dependencies,releaseState} from './attention'
import {roles,iconFor,dismissThreadReminder} from './mcp'
import {problem} from './agents'
import {useDesk,MobileActions,Avatar,Badge,Btn,Dot,I,Orb,Status,ToolMark} from './ui'
import {geniAccess,geniHost} from './host-geni.js'
import {goalVisible,releaseGoal,goalRunning,isReleaseRequest,taskControl} from './goals.js'
import {GoalCard} from './goals.jsx'
import {sessionStatus,sessionVisible,taskTarget} from './session-state.js'
import {phoneMember} from './access.js'
import {serviceReady} from './plans.js'
import {TaskSessionLink} from './conversation-history'
import {routeText} from './intents'
import {normalCommand} from './assistant-commands.js'
import {useMonitorRequest} from './inbox'
import {useSetup,PendingActions} from './app-control.jsx'
import {setupIntent} from './app-setup.js'
import {pendingRequests} from './app-requests.js'
import {deliveryAlerts} from './terminal-talk.js'
import {accountOverview} from './account-overview.js'

export function DayComposer({welcome=false}){
 const setup=useSetup()
 const requestMonitor=useMonitorRequest()
 const {s,device,narrow,ask,show,change,geni,geniMode,sourceRef,areaOverride}=useDesk()
 const host=geniHost(s,device)
 const key=device+':goal:'+host
 const text=s.drafts[key]||''
 const setText=value=>change(d=>{d.drafts[key]=value})
 const name=s.assistants[host].name||'Geni'
 const enabled=geniAccess(s,device)==='online'
 const tooLong=text.length>440
 const request=text.trim()
 // Let the same commands and timed requests through as in normal Geni.
 // Unrecognized questions should never become an implementation plan.
 const cmd=normalCommand(request,device)
 const {intent,account}=routeText(request)
 const team=device==='desk'&&teamDestination(s,device,request,account)
 const agents=!team&&setupIntent(request)
 const planning=team||cmd?.kind==='team'||!cmd&&(intent==='goal'||intent==='help'&&/^(?:please\s+)?(?:fix|implement|build|refactor|debug|improve|optimi[sz]e)\b/i.test(request))
 function plan(){
  const goal=request.replace(/^\/goal\s*/i,'')
  const check=releaseState(s,device)
  const release=!!(check&&s.access.work.mail&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)&&!answered(s)&&isReleaseRequest(goal)&&account!=='personal')
  if(release&&(check.watching||check.complete||releaseGoal(s)))return show('goalDetails',{release:true})
  const existing=goal&&s.goals.find(g=>goalVisible(s,g,device)&&!['done','stopped'].includes(g.phase)&&g.title===goal&&(!account||g.account===account))
  if(existing)return show('goalDetails',{id:existing.id})
  show('roomSetup',{...teamWork(goal,release),account,draftKey:key})
 }
 function send(){
  if(tooLong||!request||!enabled)return
  if(team)return show('roomSetup',{...team,account,draftKey:key})
  if(agents)return setup(agents,()=>setText(''))
  if(cmd?.kind==='monitor'){if(requestMonitor())setText('');return}
  if(cmd?.kind==='newTask')show('newTask',{initialTitle:cmd.title,initialAccount:cmd.account,draftKey:key})
  else if(planning)plan()
  else {ask(request);setText('')}
 }
 const action=agents?'Review setup':planning?'Review team':cmd?.kind==='newTask'?'New task':cmd?.kind==='job'?'Schedule':cmd?.kind==='checks'&&!cmd.stop&&!cmd.cadence?'Start work':'Ask '+name
 // Keep a typed draft visible. Otherwise the open sidebar is the composer.
 if(!welcome&&geni&&!request&&geniMode==='normal'&&!sourceRef&&!areaOverride)return null
 if(!enabled)return <button className="day-compose muted" onClick={()=>ask()}><Orb s={28}/>{name} is unavailable on {s.devices[host].name}<I n="right"/></button>
 return <div className={'day-compose'+(welcome?' welcome-compose':'')}>
  {!welcome&&<button className="day-orb" aria-label="Open conversation" onClick={()=>ask()}><Orb s={narrow?29:34}/></button>}
  <textarea rows={welcome?2:1} aria-label="Ask Geni or give your agents a goal" autoComplete="off" aria-invalid={tooLong} placeholder={welcome?'Try “Open Claude and ChatGPT for Work”':narrow?'Ask '+name+'…':'Ask '+name+' to create a team, schedule or do a task…'} value={text}
   onChange={e=>setText(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();send()}}}/>
  {text.length>=400&&<small role="status" className="day-length">{tooLong&&"Shorten · "}{text.length} / 440</small>}
  {request&&!welcome&&<Btn label="Clear request" icon="smallX" kind="quiet" onClick={()=>setText('')}/>}
  {request||welcome?<Btn kind={narrow||welcome?'send':'primary'} label="Submit to Geni" disabled={!request||tooLong} className={narrow||welcome?'':'day-plan'} icon={planning?'branch':cmd?.kind==='job'?'clock':'arrowUp'} onClick={send}>
    {!narrow&&!welcome&&action}
   </Btn>:null}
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
 <Btn kind={t?.choices?'text':'primary'} onClick={open}>{r?r.issue==='offline'?'View device':'Check connection':m?m.summaryOnly?'View summary':checkAttention(s,m)?'Review check':check?.complete||threadReminder(s,m)?'Review reply':m.channel?'Open '+roles[m.kind]:'Open email':t.choices?'Open task':'Review task'}<I n="arrowRight" s={14}/></Btn>
 {t?.agent&&(!t.choices||target.action==='plan')&&<TaskSessionLink task={t} target={target} compact/>}
 {m&&!m.summaryOnly&&<Btn kind="quiet" onClick={()=>ask('Draft a reply',{intent:'reply',mailId:m.id,account:m.account})}>Draft with Geni</Btn>}
 </div></div>}
 </article>
}
function Agenda({events,next,overview}){
 const {s,device,go,ask,show}=useDesk()
 return <aside className="day-side">
 {overview&&<AccountOverview overview={overview}/>}
 <div className="row"><h3 className="grow">On your calendar</h3><Btn kind="quiet" label="Open calendar" icon="arrowNE" onClick={()=>go('meetings')}/></div>
 {events.map(e=><button key={e.id} className={'day-event '+e.account} onClick={()=>go('meetings',e.id)}>
 <time>{time(e.at).replace(' ','\u00a0')}</time><span className="grow"><b>{e.title}</b><small>{e.duration} min · {accounts[e.account].name}</small></span></button>)}
 {!events.length&&<p className="meta">No upcoming meetings on the available calendars.</p>}
 <div className="next-tool row"><Orb s={22}/><button onClick={()=>next?ask('Prepare me for this meeting',{intent:'brief',eventId:next.id}):ask('Show today’s agenda',{intent:'agenda'})}>{next?'Prepare for the next meeting':'Check my agenda'}<I n="arrowRight" s={14}/></button></div>
 <Btn icon="plus" kind="text" onClick={()=>show('newTask')}>New task</Btn>
 </aside>
}
function AccountOverview({overview:{rows,hosts,active}}){
 const {s,go,device}=useDesk()
 const [selected,select]=useState('')
 if(!rows.length)return null
 return <section className="day-accounts" aria-label="Accounts and agents">
 <div className="row"><h3 className="grow">{hosts.length===1?'Running here':'Across accounts'}</h3>
  <button className="inline" onClick={()=>go('devices')}>{active} active<I n="arrowNE" s={13}/></button>
 </div>
 {rows.map(({account,items,address,needs,reminders})=>{
  const open=account===selected,name=accounts[account].name
  return <div key={account} className={'day-account '+account}>
   <button className="row account-head" aria-expanded={open} aria-label={name+' activity'} onClick={()=>select(open?'':account)}>
    <span className="grow"><b>{name}</b><small>{[needs?needs+' to review':'Up to date',reminders?reminders+' follow-up'+(reminders>1?'s':''):null,
      items.length?items.length+' agent'+(items.length>1?'s':''):null].filter(Boolean).join(' · ')}</small></span>
    <I n={open?'up':'chevron'} s={14}/>
   </button>
   {open&&<div className="day-account-items">
    {s.inbox.some(m=>m.account===account)&&<button className="row" onClick={()=>go('inbox',null,{scope:account,source:'all',mailQuery:'',mailbox:'focus',detail:false})}>
     <I n="inbox" s={15}/><span className="grow">{address||name+' inbox'}</span><I n="arrowNE" s={12}/></button>}
    {items.map(item=><button key={item.id} className="row" aria-label={'Open '+item.title+' on '+s.devices[item.host].name} onClick={()=>go('agents',item.id)}>
     <ToolMark name={item.tool} s={16}/><span className="grow"><b>{item.title}</b>
      <small>{[item.tool,item.profile,s.devices[item.host].name].filter(Boolean).join(' · ')}</small>
      {item.identity&&<small>{item.identity}</small>}
      <small className={item.low?'low':''}>{[states[item.status],item.status!=='offline'&&item.allowance].filter(Boolean).join(' · ')}</small>
     </span><Status iconOnly value={item.status}/></button>)}
    {!items.length&&<small>No open agents{device==='phone'?' shared here':''}.</small>}
   </div>}
  </div>
 })}
 </section>
}
function FollowUps({entries}){
 const {s,device,change,go,show,notify}=useDesk()
 const rows=Object.values(s.followUps||{}).map(row=>({row,m:s.inbox.find(m=>reminderKey(s,m)===row.key)}))
  .filter(({m})=>!entries.some(e=>m&&e.mail?.id===m.id&&e.mail.account===m.account))
  .sort((a,b)=>a.row.at-b.row.at)
 if(!rows.length)return null
 return <section className="thread-follow" aria-label="Follow-ups">
  <h3>Follow-ups</h3>
  {rows.map(({row,m})=><div key={row.key} className="row">
   <button className="grow" onClick={()=>m?go('inbox',m.id):show('settings',{tab:'accounts'})}>
    <time>{reminderDue(s,row)?'Now':time(row.at)}</time>
    <span className="grow"><b>{m?m.subject:accounts[row.account].name+' · '+roles[row.kind]+' unavailable'}</b>
     <small>{m?accounts[row.account].name+' · '+(m.channel||roles[row.kind])+(s.drafts[m.id]?' · Draft saved':''):'Reconnect the original source'}</small></span><I n="arrowRight" s={14}/>
   </button>
   {!m&&device==='desk'&&<Btn kind="text" onClick={()=>{
    if(!change(d=>dismissThreadReminder(d,device,row)))notify('This reminder changed. Check Today.')
   }}>Dismiss reminder</Btn>}
  </div>)}
 </section>
}
export function Today(){
 const {s,device,narrow,show,go,change}=useDesk()
 const requests=attention(s,device)
 const overview=accountOverview(s,device,requests)
 const check=releaseState(s,device)
 const plan=releaseGoal(s)
 const goals=s.goals.filter(g=>!g.release&&goalVisible(s,g,device))
 const active=goals.filter(g=>goalRunning(g)||g.phase==='ready')
 const featured=check&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)&&!s.handled.ship&&(!s.snoozed.ship||s.release.followUp||s.release.watch)&&!answered(s)&&
  (s.release.followUp||check.following||plan||check.failed||check.complete||!check.online||s.assistants[geniHost(s,device)].suggestions&&geniAccess(s,device)==='online')
 // Keep the approved work reachable even if its email source goes offline.
 if(!featured&&goalRunning(plan)&&goalVisible(s,plan,device))active.unshift(plan)
 const list=requests.filter(r=>!(featured&&r.mail?.id==='ship')&&!active.some(g=>g.id===r.task?.goalId||g.release&&r.task?.id==='api'))
 const savedReminder=device==='desk'&&s.release.followUp&&!s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)
 const releaseCard=featured&&<GoalCard g={goalVisible(s,plan,device)?plan:null} check={check}/>
 const afterUrgent=featured&&check.watching&&!followDue(s)?Math.max(1,list.filter(r=>r.route||r.task?.status==='waiting').length):0
 const [picked,pick]=useState(null)
 const current=picked===''?'':list.some(r=>r.key===picked)?picked:list[0]?.key
 const now=s.previewTime||555
 const events=appointments(s).filter(e=>!e.day&&e.at+e.duration>now)
 const next=events.find(e=>e.at>=now)
 const deliveries=deliveryAlerts(s,device)
 const count=requests.length+pendingRequests(s).length+deliveries.length
 const sent=s.agentRuns.filter(r=>s.access[r.account][r.kind]?.id===r.agent)
 const done=s.tasks.filter(t=>t.status==='done'&&t.time==='now'&&!t.goalId&&visible(s,device,t.host))
 const finished=goals.filter(g=>g.phase==='done')
 return <div className="day-scroll scroller grow"><div className="today-view today-home">
 <div className="row day-stamp"><I n="sun" s={17}/>{niceDate(0,!narrow)}<span className="grow"/>{narrow?<><Btn icon="both" label="Devices" onClick={()=>go('devices')}/><Btn icon="settings" label="Settings" onClick={()=>show('settings')}/><MobileActions sessions/></>:time(now)+' · Berlin'}</div>
 <div className="day-columns"><section className="day-queue">
 <div className="day-heading"><h1>Good {now>=720?'afternoon':'morning'}, Alex</h1>
 <p><span aria-live="polite">{count?count===1?'One thing needs you':count+' things need you':active.length||featured&&check?.coordinating||check?.watching?'Work in progress · No action needed':!Object.values(s.access).some(a=>a.mail)?'No pending decisions · Email disconnected':Object.keys(s.followUps||{}).length?'No decisions due yet':'You’re all caught up'}</span>
 {next&&<><span aria-hidden="true"> · </span><button onClick={()=>go('meetings',next.id)}>{next.title}{next.at===now?' now':' in '+(next.at-now)+' min'}</button></>}</p></div>
 {narrow&&<AccountOverview overview={overview}/>}
 {s.resultCopy&&<ResultCopy/>}
 <DayComposer/>
 <PendingActions/>
 {deliveries.map(row=><article key={row.key} className="request">
  <button className="req-line" aria-label={'Check delivery to '+row.title}
   onClick={()=>go('agents',row.id,{terminalOnly:true,openMail:row.id})}>
   <span className="req-icon waiting"><I n="message"/></span>
   <span className="grow"><b>{row.title} may already have this request</b>
   <small>{row.from} · {row.computer} · Check delivery</small></span>
   <I n="arrowNE" s={15}/>
  </button>
 </article>)}
 {device==='desk'&&<div className="row wrap"><Btn kind="text" icon="plus" onClick={()=>show('privateQuestion')}>Ask without a project</Btn></div>}
 {savedReminder&&<article className="follow-card waiting" aria-label="Saved follow-up">
   <div className="row follow-label"><I n="bell" s={16}/><b>{followDue(s)?'Follow up now':'Follow up at 2:45 PM'}</b></div>
   <h2>Update Maya before 3 PM</h2>
   <p>Work email is unavailable. Your reminder is saved here. Reconnect the original mailbox to review the conversation.</p>
   <div className="row wrap"><Btn kind="soft" onClick={()=>show('settings',{tab:'accounts'})}>Review connections</Btn>
    <Btn kind="text" onClick={()=>change(d=>dismissReminder(d))}>Dismiss reminder</Btn></div>
  </article>}
 {active.map(g=><GoalCard g={g} key={g.id}/>)}
 {(!afterUrgent||!list.length)&&releaseCard}
 {!!list.length&&<div className="row"><h3 className="grow">Needs your attention</h3><small>All accounts</small></div>}
 {list.map((entry,i)=><React.Fragment key={entry.key}>
  <Request entry={entry} expanded={current===entry.key} toggle={()=>pick(current===entry.key?'':entry.key)}/>
  {i+1===afterUrgent&&releaseCard}
 </React.Fragment>)}
 <FollowUps entries={list}/>
 {!list.length&&!featured&&!active.length&&!savedReminder&&!Object.keys(s.followUps||{}).length&&<p className="meta">Replies, reviews and questions appear here.</p>}
 {(!!sent.length||!!done.length||!!finished.length)&&<section className="completed"><h3>Done today</h3>
 {finished.map(g=><button key={g.id} onClick={()=>show('goalDetails',{id:g.id})}><I n="checkCircle"/>{g.title}</button>)}
 {sent.map(r=><button key={r.id} onClick={()=>r.kind==='mail'?show('sent'):r.kind==='cal'?go('meetings',r.id):go('inbox',r.thread)}><I n="checkCircle"/>{r.kind==='mail'?'Sent email':r.kind==='cal'?'Updated calendar':r.kind==='jira'?'Commented on issue':'Replied in Slack'} · {accounts[r.account].name}</button>)}
 {done.map(t=><button key={t.id} onClick={()=>go('tasks',t.id)}><I n="checkCircle"/>{t.title}</button>)}
 </section>}
 </section><Agenda events={events} next={next} overview={!narrow&&overview}/></div>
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
