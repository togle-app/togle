import {conversation,geniAccess,geniHost,postToGeni} from './host-geni'
import {LiveMeeting} from './live.jsx'
import React,{useEffect,useRef,useState} from 'react'
import {appointments,accounts,hosts,uid,visible,time,people,niceDate,scheduleDefaults} from './model'
import {useDesk,Btn,Orb,I,Seg,Avatar,Dot,Choice,Badge,Status,Host} from './ui'
import {TimeSuggestions} from './inbox'
import {briefFor} from './meetings'
import {mailGroup,releaseState,attention,dependencies,watchRelease} from './attention'
import {Connection,RoutinePlan,LaunchPlan} from './setup'

import {iconFor,inboxKinds,kindOf,roles} from './mcp'
import {AgentSummary,AgentTag} from './agents'
import {routeText} from './intents'
import {conflict,times,range} from './model'

export function Geni(){
 const {s,v,device,narrow,request,setRequest,plan,geni,setGeni,geniMode,setGeniMode,show,change}=useDesk()
 const phone=device==='phone'
 const host=geniHost(s,device)
 const prefs=s.assistants[host]
 const access=geniAccess(s,device),enabled=access==='online'
 const meeting=!phone&&geniMode==='meeting'
 const active=s.call?.device===device
 const [drafts,save]=useState({})
 const draft=drafts[host]||''
 const setDraft=value=>save(old=>({...old,[host]:value}))
 const thread=conversation(s,device)
 const [global,setGlobal]=useState(false)
 const item=s.inbox.find(m=>m.id===v.mailId)
 const event=appointments(s).find(e=>e.id===v.eventId)
 const task=s.tasks.find(t=>t.id===v.taskId&&visible(s,device,t.host))
 const session=s.sessions.find(e=>e.id===v.agentId&&visible(s,device,e.host))
 const textRef=useRef(null),scroll=useRef(null)
 let local=v.page==='inbox'?item?.subject:v.page==='meetings'?event?.title:v.page==='agents'?session?.title:v.page==='tasks'?task?.title:''
 if(narrow&&!v.detail||v.page==='tasks'&&v.taskTab!=='all')local=''
 const last=thread.at(-1)
 // Changing views changes the context of the next request, never the conversation.
 const useLocal=!!local&&!global
 const first=!phone&&plan&&!request&&!Object.values(s.bindings).some(b=>Object.values(b).some(Boolean))
 const fresh=!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean))
 function append(text,opts={}){
  if(!text.trim())return
  const typed=routeText(text,useLocal?v.page:'global')
  const o={id:uid(),text,...typed,
   mailId:useLocal&&v.page==='inbox'?item?.id:undefined,eventId:useLocal&&v.page==='meetings'?event?.id:undefined,agentId:useLocal&&v.page==='agents'?session?.id:undefined,taskId:useLocal&&v.page==='tasks'?task?.id:undefined,...opts}
  if(v.page==='agents'&&useLocal&&!o.paneId)o.paneId=v.paneId
  if(o.source&&o.mailId&&kindOf(s.inbox.find(m=>m.id===o.mailId))!==o.source)o.mailId=undefined
  if(o.account&&o.mailId&&s.inbox.find(m=>m.id===o.mailId)?.account!==o.account)o.mailId=undefined
  if(o.account&&o.eventId&&s.events.find(e=>e.id===o.eventId)?.account!==o.account)o.eventId=undefined
  if(!['schedule','move','thread','reply','revise','newTask'].includes(o.intent)&&!opts.mailId)o.mailId=undefined
  if(!['move','brief','schedule'].includes(o.intent)&&!opts.eventId)o.eventId=undefined
  if(!o.account&&o.intent!=='connect'&&o.intent!=='summary'&&o.intent!=='routine'){
   if(o.mailId)o.account=s.inbox.find(m=>m.id===o.mailId)?.account
   if(o.eventId)o.account=s.events.find(e=>e.id===o.eventId)?.account
  }
  const scope=v.page==='meetings'?v.calScope:v.scope
  if(['summary','agenda','schedule','free'].includes(o.intent)&&!o.account&&scope!=='all'&&!global&&['inbox','meetings'].includes(v.page))o.account=scope
  change(d=>postToGeni(d,device,host,o))
 }
 useEffect(()=>{if(request){if(enabled)append(request.text,request);setRequest(null)}},[request?.id])
 useEffect(()=>{if(geni&&scroll.current){const elem=scroll.current;const current=elem.querySelector('.current-turn');elem.scrollTop=current?current.offsetTop-12:0}},[geni,last?.id,meeting,host])
 useEffect(()=>{if(geni&&!narrow&&!meeting)textRef.current?.focus({preventScroll:true})},[geni,meeting])
 const suggestions=fresh?[['Use one agent for all my tools','plug','connect'],['Show me active tasks','tasks','work'],['Open a terminal','terminal','terminal']]:
  v.page==='devices'?[['What pauses if TSOL goes offline?','offline','impact'],['What depends on Studio PC?','monitor','impact'],['Check my agents','terminal','work']]:
  !useLocal?[['What needs my attention?','inbox','summary'],['Show today’s agenda','calendar2','agenda'],['Check my agents','terminal','work']]:
  v.page==='inbox'&&item.id==='ship'?[['Can we ship on Friday?','bolt','release'],['Draft a reply','reply','reply'],['Show agent activity','usage','work']]:
  v.page==='inbox'?[['Summarize this '+(item.channel?'thread':'email'),kindOf(item),'thread'],['Draft a reply','reply','reply'],item.channel?['Create a task','tasks','newTask']:['Find a meeting time','calendar2','schedule']]:
  v.page==='meetings'?[['Prepare me for this meeting','geniSpark','brief'],['Find a new time','clock','move'],['What’s on today?','calendar2','agenda']]:
  v.page==='tasks'?[['What needs me?','tasks','work'],['Open the linked terminal','terminal','terminal'],['Show my inbox priorities','inbox','summary']]:
  [['Explain the latest output','terminal','explain'],['Show agent activity','usage','work'],['Open linked task','tasks','linked']]
 function send(){if(!draft.trim())return;const skill=prefs.skills.find(x=>'/'+x.name===draft.trim());append(skill?.text||draft.trim());setDraft('')}
 return <aside className="geni" aria-label="Ask Geni">
  <header className="row"><Orb s={28}/><h2 className="grow ellipsis">Ask {enabled&&prefs.name||'Geni'}</h2>
   <Btn icon="settings" label="Geni settings" onClick={()=>show('settings',{tab:'geni',host})}/>
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)} size={19}/></header>
  {phone?<div className="geni-computer row">
   <Choice label="Geni computer" icon={hosts[host].icon} value={host} options={['pc','vps'].map(id=>[id,hosts[id].name])} set={id=>change(d=>{d.prefs.phone.geniHost=id})}/>
   <span className="grow"/><Dot color={enabled?'teal':'grey'}/><small>{enabled?'Connected':access==='offline'?'Offline':'Access off'}</small>
  </div>:<div className={'geni-modes'+(active?' in-call':'')}>
   <Seg label="Geni mode" className="fill" value={geniMode} set={setGeniMode} options={[['normal','Normal','geniSpark'],['meeting','Live meeting','mic']]}/>
  </div>}
  {!enabled&&!(meeting&&active)?<div className="live-body"><h3>{hosts[host].name}</h3><p>{access==='offline'?'Reconnect this computer to continue the same conversation.':access==='denied'?'Allow Geni access for this phone on the managing computer.':'Geni is turned off on this computer.'}</p>
   <Btn kind="soft" onClick={()=>show('settings',{tab:access==='disabled'?'geni':'devices',host})}>{access==='disabled'?'Geni settings':'Device access'}</Btn></div>:
   meeting?<LiveMeeting/>:first?<LaunchPlan/>:<>{!!local&&<div className="geni-context row"><I n={useLocal?'link':'globe'} s={14}/><span className="ellipsis">{useLocal?local:'My workspace'}</span><span className="grow"/><button className="context-toggle" onClick={()=>{setGlobal(!global)}}>{global?'Use current view':'Remove context'}</button></div>}
  <div className="grow scroller g-chat" ref={scroll}>
   {!thread.length?<div className="g-welcome">
    <Orb s={50}/><h2>{fresh?'What can I set up?':useLocal?'How can I help here?':'What do you need?'}</h2>
    <p>{fresh?'I can find an agent with access to email, Slack, Jira and your calendar.':prefs.suggestions?'Ask in your own words or start with one of these.':'Ask in your own words.'}</p>
    {prefs.suggestions&&suggestions.map(([title,icon,intent])=><button key={title} className="g-option" onClick={()=>append(title,{intent})}><I n={icon} s={17}/>{title}<span className="grow"/><I n="arrowNE" s={14}/></button>)}
    {!fresh&&prefs.suggestions&&<div className="extra-prompts"><button onClick={()=>append('Set up a morning briefing',{intent:'routine'})}><I n="sun" s={16}/>Set up a morning briefing</button></div>}
   </div>:<>{thread.map((entry,index)=><div key={entry.id} className={'g-turn '+(index===thread.length-1?'current-turn':'')}>
    <div className="ask-bubble">{entry.text}</div>
    {index===thread.length-1?<div className="answer" aria-live="polite"><div className="row bygeni"><Orb s={20}/>{prefs.name||'Geni'}</div><Answer entry={entry} append={append}/></div>:
    <button className="revisit" onClick={()=>append(entry.text,{...entry,id:uid()})}><I n="history" s={14}/>Show current result</button>}
   </div>)}</>}
  </div>
  <div className="g-compose"><div className="g-input"><textarea ref={textRef} rows={2} aria-label="Message Geni" value={draft} placeholder={phone?'Ask on '+hosts[host].name+'…':'Ask '+(prefs.name||'Geni')+' anything…'} onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();send()}}}/><div className="row"><Btn icon="plug" kind="quiet" label="Review connected tools" onClick={()=>append('Which agents handle my inbox and calendar?',{intent:'routes'})}>Tools</Btn><span className="grow"/><Btn label="Send to Geni" icon="arrowUp" kind="send" disabled={!draft.trim()} onClick={send}/></div></div><small>Preview · Sample responses and actions</small></div>
 </>}
 </aside>
}
function Answer({entry:q,append}){
 const {s,device,go,show,navigate,notify,change,v,setGeni}=useDesk()
 const {intent,account}=q
 const mails=s.inbox.filter(m=>(!account||m.account===account)&&(!q.source||kindOf(m)===q.source))
 const m=q.mailId?mails.find(m=>m.id===q.mailId):mails.find(m=>m.priority&&!s.handled[m.id]&&!s.snoozed[m.id])||mails[0]
 const cal=appointments(s).filter(e=>!account||e.account===account)
 const hint=q.hint||{}
 const day=hint.day??0
 const event=q.eventId?cal.find(e=>e.id===q.eventId):cal.find(e=>e.day===day)||cal[0]
 const tasks=s.tasks.filter(t=>visible(s,device,t.host)&&t.status!=='done')
 const task=s.tasks.find(t=>t.id===q.taskId&&visible(s,device,t.host))
 const session=s.sessions.find(x=>(x.id===(q.agentId||task?.agent))&&visible(s,device,x.host))
 const choose=(feature,resume=intent,a=account)=><Connection entry={{...q,feature,resume,account:a}} append={append}/>
 if(intent==='impact'){
  const id=/tsol|vps|server/i.test(q.text)?'vps':'pc'
  const {sessions,feeds,routines}=dependencies(s,id,device)
  return <><h3>{hosts[id].name} · {s.live[id]?'Online':'Offline'}</h3>
   <p>While this computer is offline, remote input and these checks are unavailable. Your other computers can keep working.</p>
   {feeds.map(f=><button key={f.label} className="g-result" onClick={()=>show('agentRoute',f)}><I n={iconFor(f.kind)}/><span className="grow">{f.label}</span><I n="right"/></button>)}
   {routines.map(r=><small key={r.id}>{r.title} · {r.when} at {r.at}</small>)}
   <p>{sessions.length} shared sessions</p>
   <Btn kind="soft" icon="both" onClick={()=>go('devices',id)}>View device</Btn></>
 }
 if(intent==='release'){
  const check=releaseState(s,device)
  const msg=mails.find(m=>m.id==='ship')
  if(!check||account==='personal')return <p>No shared release session is available for this request.</p>
  return <><h3>{check.summary}</h3><Host id={check.session.host}/>
   <p>{!check.online?'This is the last known result. Reconnect before relying on it.':check.complete?'The CSV export passed. Confirm the release date with the team before promising it.':check.ready?'One export check is still running. Wait for its result before confirming Friday.':'The last check is paused.'}</p>
   <Btn kind="outline" icon="terminal" onClick={()=>go('agents',check.session.id)}>View checks</Btn>
   {msg&&!s.replies.ship?.length&&<>
    {check.online&&check.ready&&!check.complete&&(check.watching?<p>I’m waiting for the last check. Nothing will be sent.</p>:<Btn kind="soft" onClick={()=>change(d=>watchRelease(d,device))}>Watch checks</Btn>)}
    <Btn kind="text" icon="mail" onClick={()=>go('inbox',msg.id)}>Open Maya’s email</Btn>
   </>}</>
 }
 if(intent==='routes')return <>
  <h3>Connected tools</h3>
  <p>One agent can handle email, Slack, Jira and calendar through its MCP tools. Choose which tools it uses for each account.</p>
  <AgentSummary account={account}/>
  <Btn kind="soft" icon="plug" onClick={()=>append('Find agents for my inbox and calendar',{intent:'connect',account,feature:'both'})}>Use one agent</Btn>
  <Btn kind="text" onClick={()=>show('settings',{tab:'accounts'})}>Manage</Btn></>
 if(intent==='connect')return <Connection entry={{...q,feature:q.feature||'both',resume:q.resume||'summary'}} append={append}/>
 if(intent==='routine')return <RoutinePlan entry={q} append={append}/>
 if(intent==='summary'||intent==='agenda'){
  const priority=mails.filter(m=>mailGroup(s,m,device)==='Your turn')
  const queue=attention(s,device).filter(x=>x.task&&(!account||x.task.account===account))
  const agenda=cal.filter(e=>e.day===day)
  const hasMail=Object.keys(s.access).some(id=>(!account||id===account)&&inboxKinds.some(k=>(!q.source||k===q.source)&&s.access[id][k]))
  const hasCal=Object.keys(s.access).some(id=>(!account||id===account)&&s.access[id].cal)
  if(intent==='agenda'&&!hasCal)return choose('cal')
  if(intent==='summary'&&q.source&&!hasMail&&account==='personal'&&q.source!=='mail')return <p>{roles[q.source]} isn’t available for Personal. Try your Work account.</p>
  if(intent==='summary'&&q.wantsMail&&!hasMail)return choose(q.source||'both')
  if(intent==='summary'&&!hasMail&&!hasCal)return choose('both')
  return <>
   {q.connected&&<div className="success-text"><I n="checkCircle" s={15}/>{accounts[account]?.name} tools ready</div>}
   <h3>{account?accounts[account].name+' · ':''}{niceDate(day,true)}</h3>
   {intent==='summary'&&!q.wantsMail&&queue.length>0&&<><p>Agent questions and reviews</p>{queue.map(({task:t})=><button className="g-result" key={t.id} onClick={()=>go('tasks',t.id)}><Status value={t.status} iconOnly/><span className="grow">{t.title}<small>{hosts[t.host].name}</small></span><I n="right"/></button>)}</>}
   {intent==='summary'&&hasMail&&<><p>{priority.length?(priority.length===1?'One message needs a reply.':priority.length+' messages need a reply.'):'You’re caught up on priority messages.'}</p>
   {priority.map(msg=><button className="g-result" key={msg.id} onClick={()=>go('inbox',msg.id)}><Avatar who={msg.who} size={29}/><div className="grow"><b>{msg.subject}</b><small>{people[msg.who].name} · {msg.channel||roles[kindOf(msg)]} · {accounts[msg.account].name}</small></div><I n="right" s={14}/></button>)}</>}
   {hasCal&&!q.source&&<><p>{agenda.length?'On your calendar':'No events on your connected calendars for this day.'}</p>
    {(intent==='agenda'?agenda:agenda.slice(0,2)).map(e=><button className="g-result" key={e.id} onClick={()=>go('meetings',e.id)}><span className="g-time">{time(e.at)}</span><span className="grow">{e.title}<small>{accounts[e.account].name}</small></span><I n="right" s={14}/></button>)}</>}
   {intent==='summary'&&m&&<Btn kind="soft" onClick={()=>go('inbox',(priority[0]||m).id)}>Open inbox<I n="arrowRight" s={14}/></Btn>}
   <AgentSummary account={account} kind={intent==='agenda'?'cal':q.source}/>
   {!q.source&&(!hasMail||!hasCal)&&<Btn kind="text" onClick={()=>append('Find my '+(!hasMail?'inbox':'calendar')+' agent',{account,intent:'connect',feature:!hasMail?'mail':'cal',resume:'summary'})}>Find {hasMail?'calendar':'inbox'} agent</Btn>}
   {!q.source&&hasMail&&hasCal&&<button className="subaction" onClick={()=>append('Send me a weekday brief',{intent:'routine',account})}>Make this a morning brief <I n="arrowRight" s={14}/></button>}
  </>
 }
 if(['schedule','move','free'].includes(intent)){
  const source=q.mailId?m:intent==='schedule'&&/maya/i.test(q.text)&&/leo/i.test(q.text)?mails.find(msg=>msg.id==='launch'):undefined
  const target=account||source?.account||(q.eventId&&event?.account)||Object.keys(s.access).find(id=>s.access[id].cal)
  if(!q.mailId&&!account&&!q.eventId&&intent==='schedule'&&Object.keys(s.bindings).some(id=>s.bindings[id].cal&&!s.access[id].cal))return choose('cal')
  if(!target||!s.access[target].cal)return choose('cal',intent,target)
  const duration=hint.duration||30
  const on=hint.day??(intent==='free'?0:1)
  const guests=hint.guests?.length?hint.guests.filter(k=>target==='personal'?k==='avery':k!=='avery'):source?.guests|| (source?[source.who]:[])
  const options=times(s,on,duration,null,guests).filter(t=>!t.reason)
  const at=hint.at??options.find(t=>t.at>=840)?.at??options[0]?.at??840
  const reason=conflict(s,on,at,duration,null,guests)
  const draft={...scheduleDefaults(source),account:target,title:hint.title||source?.subject||'New meeting',guests,day:on,at,duration}
  if(intent==='free')return <>
   <h3>{niceDate(on,true)} · Berlin</h3><AgentTag account={target} kind="cal"/>
   {hint.at!=null&&<p>{range(at,duration)} · {reason||'Free on available calendars'}</p>}
   {Object.keys(s.bindings).filter(id=>s.bindings[id].cal&&!s.access[id].cal).map(id=><p key={id} className="warning">{accounts[id].name} availability is missing. Check its calendar agent.</p>)}
   <p>{options.length?'Available for '+duration+' minutes':'No open slots during meeting hours.'}</p>
   {options.filter(t=>hint.at==null||t.at>=at).concat(options.filter(t=>hint.at!=null&&t.at<at)).slice(0,3).map(t=><button className="g-result" key={t.at} onClick={()=>show('invite',{event:{...draft,at:t.at}})}><I n="calendar2"/><span className="grow">{range(t.at,duration)}</span>Schedule here</button>)}
  </>
  if(intent==='move'){
   if(!event||!q.eventId)return <><p>Pick the meeting to move.</p>{cal.slice(0,6).map(e=><button className="g-result" key={e.id} onClick={()=>show('invite',{event:e,more:true})}><I n="calendar2"/><span className="grow">{e.title}<small>{niceDate(e.day)} · {time(e.at)}</small></span><I n="right"/></button>)}</>
   return <><p>Choose another time for <b>{event.title}</b>. I’ll check your calendars before you update guests.</p><Btn kind="soft" onClick={()=>show('invite',{event:{...event,at:hint.at??event.at,day:hint.day??event.day},more:true})}>Change time</Btn></>
  }
  if(source?.id==='launch'&&hint.at==null&&on===1&&duration===30&&!hint.title)return <><AgentTag account={source.account} kind="cal"/><p>Maya asked for 30 minutes with you and Leo. Here are times from your available calendar agents.</p><TimeSuggestions m={source} compact/></>
  return <><h3>{draft.title}</h3><AgentTag account={target} kind="cal"/><p>{niceDate(on,true)} · {range(at,duration)} · Berlin</p><p>{accounts[target].name} calendar{guests.length?' · '+guests.map(k=>people[k].name).join(', '):''}</p>{!!reason&&<p className="warning">{reason}. Pick another time before confirming.</p>}<Btn kind="soft" icon="calendar2" onClick={()=>show('invite',{event:draft,more:!!reason})}>{reason?'View available times':'Review meeting'}</Btn></>
 }
 if(intent==='brief'){
  if(!event)return choose('cal')
  const brief=briefFor(s,event,device)
  return <><h3>{event.title}</h3><AgentTag account={event.account} kind="cal"/><p>{niceDate(event.day)} · {time(event.at)}</p><p>{brief.text}</p><b>Ask the team</b><p>{brief.ask}</p>
   <Btn kind="outline" icon="calendar2" onClick={()=>{change(d=>{d.briefs[event.id]=true});go('meetings',event.id)}}>Open brief</Btn><Btn kind="text" icon="sliders" onClick={()=>show('sources',{event})}>Sources</Btn>{brief.mail&&<Btn kind="text" icon="link" onClick={()=>go('inbox',brief.mail.id)}>Source email</Btn>}</>
 }
 if(['thread','reply','revise','newTask'].includes(intent)){
  if(intent==='newTask')return <><p>Choose where the task should live. A coding agent is optional.</p><Btn kind="soft" onClick={()=>show('newTask',{mailId:q.mailId})}>Make task</Btn></>
  if(!m)return choose(q.source||'mail')
  const modified=intent==='revise'
  const check=m.id==='ship'&&releaseState(s,device)
  const draft=m.channel?modified?'Thanks for the heads-up. '+(s.drafts[m.id]||m.draft).trim():m.draft:modified?'Hi '+people[m.who].name.split(' ')[0]+',\n\n'+(s.drafts[m.id]||m.draft).replace(/^Hi [^,]+,\s*/,'').replace(/\n+Alex[.!]?$/,'').trim()+'\n\nThanks,\nAlex':check?.online&&check.ready?check.reply:m.draft
  return <><Badge id={m.account}/><AgentTag account={m.account} kind={kindOf(m)}/>{m.channel&&<small>{roles[m.kind]} · {m.channel}</small>}<p>{m.summary}</p>
   {check&&<button className="subaction" onClick={()=>go('agents',check.session.id)}>{check.online?check.summary:'Last known · '+check.summary}<I n="arrowNE"/></button>}
   {intent==='thread'?<Btn kind="soft" icon="reply" onClick={()=>append('Draft a reply',{intent:'reply',mailId:m.id,account:m.account})}>Draft a reply</Btn>:<>
   <div className="g-quote">{draft}</div>
   <Btn kind="soft" onClick={()=>{const prev=s.drafts[m.id];change(d=>{d.drafts[m.id]=draft});go('inbox',m.id);notify('Draft added',()=>change(d=>{d.drafts[m.id]=prev}))}}>{s.drafts[m.id]?'Replace my draft':'Use draft'}</Btn></>}
   {m.id==='launch'&&<Btn kind="text" onClick={()=>append('Find a time with Maya and Leo',{intent:'schedule',mailId:m.id,account:m.account})}>Find a time</Btn>}</>
 }
 if(intent==='work')return <>
 <p>{tasks.filter(t=>t.status==='working').length} working · {tasks.filter(t=>t.status==='waiting').length} need input</p>
 {tasks.slice(0,5).map(t=><button className="g-result" key={t.id} onClick={()=>go('tasks',t.id)}><Status value={t.status} iconOnly/><span className="grow"><b>{t.title}</b><small>{hosts[t.host].name} · {accounts[t.account].name}</small></span><I n="right" s={14}/></button>)}
 <Btn kind="text" onClick={()=>show('usage')}>View agent usage</Btn></>
 if(['terminal','explain','linked'].includes(intent)){
  if(!session&&!q.taskId&&!q.agentId)return <><p>Open a shell directly or choose a session to continue.</p><Btn kind="soft" icon="terminal" onClick={()=>show('newSession',{plain:true})}>New terminal</Btn>
  {s.sessions.filter(x=>visible(s,device,x.host)).slice(0,5).map(x=><button key={x.id} className="g-result" onClick={()=>go('agents',x.id)}><I n="terminal"/><span className="grow">{x.title}<small>{hosts[x.host].name} · {x.tool}</small></span><I n="right"/></button>)}</>
  if(!session&&task)return <><p>There’s no agent attached to {task.title} yet.</p><Btn kind="soft" onClick={()=>show('linkAgent',{task})}>Add agent</Btn></>
  if(!session)return <><p>No session is linked here. You can choose a device and open one.</p><Btn kind="soft" onClick={()=>show('newSession')}>New session</Btn></>
  const pane=session.tabs.find(t=>t.id===q.paneId)||session.tabs[0]
  const output=pane.log.at(-1)
  return <><Host id={session.host}/><h3>{session.title}</h3>
   <p>{!s.live[session.host]?'This computer is offline. The last screen is still here.':intent==='explain'?output?.occupied?'Another shell on '+hosts[session.host].name+' is using port '+output.occupied+'. Choose a free port to keep both running.':output?'The latest command in '+pane.type+' was “'+output.cmd+'”. Here’s its output.':session.id==='api'?releaseState(s,device)?.summary:session.id==='store'?'The last run passed all 18 tests, including Tokyo, Berlin and New York. The changes are still local.':'This tab has no recent output.':'The original session stays on this computer.'}</p>
   {intent==='explain'&&output&&<div className="g-quote">{output.lines.join('\n')}</div>}
   <Btn kind="soft" icon="terminal" onClick={()=>go('agents',session.id,{paneId:pane.id})}>Open terminal</Btn>
   {session.taskId&&<Btn kind="text" icon="tasks" onClick={()=>go('tasks',session.taskId)}>Open task</Btn>}</>
 }
 return <><p>This preview understands a few requests. Try one of these.</p>{['Which agents handle my inbox and calendar?','What needs my attention?','Find time with Maya','Show agent status'].map(t=><button className="subaction" key={t} onClick={()=>append(t)}>{t}<I n="arrowRight" s={14}/></button>)}</>
}
