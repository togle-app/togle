import React,{useState} from 'react'
import {accounts,profilesFor} from './model'
import {DayComposer} from './today'
import {agentView,bind,briefReady,candidates,inspect,kindsFor,roles} from './mcp'
import {AgentChoice,AgentSummary,AgentPlan,useAgentPlan,SharedTools} from './agents'
import {useDesk,I,Btn,Field,Modal,ToolMark} from './ui'
import {savedSource,continueSaved} from './session-state.js'
import {useSetup} from './app-control.jsx'

export function RecentWork(){
 const {s,device,change,go,close,setPlan,setGeni}=useDesk()
 const [chosen,choose]=useState(null)
 const x=s.earlier?.find(row=>row.id===chosen?.id)
 const source=savedSource(s,device,x)
 const [changed,warn]=useState(false)
 if(device!=='desk'||!s.earlier?.length)return null
 function resume(){
  if(!change(d=>continueSaved(d,device,chosen.id,chosen.source)))return warn(true)
  setPlan(false);setGeni(false)
  go('agents',x.id,{terminalOnly:true})
 }
 return <Modal title="Recent conversations" close={close} footer={<>
  <Btn onClick={close}>Close</Btn>
  {source&&source===chosen.source&&!changed&&<Btn kind="primary" icon="terminal" onClick={resume}>Continue here</Btn>}
 </>}>
  <div className="recent-work">
   <small>On this computer · Previewing a conversation starts nothing.</small>
   {s.earlier.map(row=><button key={row.id} className="row" aria-pressed={row===x}
    onClick={()=>{warn(false);choose({id:row.id,source:savedSource(s,device,row)})}}>
    <ToolMark name={row.tool} s={20}/>
    <span className="grow"><b>{row.title}</b><small>{row.tool} · {row.project}</small></span>
    <small>{row.location==='saved'?'Saved':'Open elsewhere'}</small>
   </button>)}
   {x&&<section><b>{x.request}</b><p>{x.answer}</p>
    <small role="status">{x.location!=='saved'?'Reply in the original window. This preview is read only.':
     changed||!source||source!==chosen.source?'The session or its profile changed. Check the original before continuing.':
     'Continue in the same '+x.tool+' conversation on this computer.'}</small>
   </section>}
  </div>
 </Modal>
}

export function LaunchPlan(){
 const setup=useSetup()
 const {device,change,notify,setGeni,setPlan,go,show,s,locations}=useDesk()
 const [connecting,connect]=useState(false)
 const [account,setAccount]=useState('work')
 const [brief,setBrief]=useState(false)
 const [at,setAt]=useState('08:30')
 const plan=useAgentPlan(account)
 if(device==='phone')return <SharedTools/>
 const canBrief=!!(plan.selection.mail&&plan.selection.cal)
 const useBrief=canBrief&&brief
 function selectTool(kind,on){
  if(!on&&['mail','cal'].includes(kind))setBrief(false)
  plan.enable(kind,on)
 }
 const blocked=plan.blocked||useBrief&&!at
 const skip=()=>{setPlan(false);setGeni(false)}
 function accept(){
  if(blocked)return
  const saved=change(d=>{
   if(!bind(d,account,plan.selection))return false
   if(useBrief){
    const id='brief-'+account,versions={mail:d.bindings[account].mail.version,cal:d.bindings[account].cal.version}
    d.routines=[{id,account,versions,title:accounts[account].name+' morning brief',at,when:'Weekdays',active:true},...d.routines.filter(r=>r.id!==id)]
   }
   return true
  })
  if(!saved)return notify('A connection changed. Check the selected tools and try again.')
  skip();go('today')
  notify(accounts[account].name+' connected',()=>show('settings',{tab:'accounts'}),'Review')
 }
 if(!connecting)return <div className="launch-plan grow">
  <div className="scroller grow">
   <h2>What would you like to do?</h2>
   <DayComposer welcome/>
   <button className="launch-goal launch-setup" aria-label="Set up agents" onClick={()=>setup()}>
    <I n="bot"/><span className="grow"><b>Set up agents</b><small>Choose profiles for Work or Personal and open them together.</small></span><I n="arrowRight"/>
   </button>
   <div className="start-locally">
    <p>Start one session · {s.devices.pc.name}</p>
    <div className="row wrap">{profilesFor('pc','work',s).filter((p,i,rows)=>rows.findIndex(a=>a.tool===p.tool)===i).map(p=>
     <Btn kind="outline" key={p.id} onClick={()=>show('newSession',{host:'pc',profile:p.id,project:locations.find(p=>p.host==='pc'&&p.account==='work')})}><ToolMark name={p.tool}/>{p.tool}</Btn>)}</div>
   </div>
   {!!s.earlier?.length&&<Btn kind="text" icon="history" onClick={()=>show('recentWork')}>Open recent work</Btn>}
   <Btn kind="quiet" icon="branch" onClick={()=>show('roomSetup',{verified:true,text:'Improve checkout on small screens and check for clipped labels.'})}>Try a team</Btn>
   <Btn kind="quiet" icon="plug" onClick={()=>connect(true)}>Connect Inbox and Calendar</Btn>
   <Btn kind="quiet" icon="terminal" onClick={skip}>Only use the terminal</Btn>
  </div>
 </div>
 return <div className="launch-plan grow">
 <div className="scroller grow launch-options" key={account}>
 <h2>Connect Inbox and Calendar</h2>
 <p>I’ll ask before sending messages or changing your calendar.</p>
 <Field title="Account"><select value={account} onChange={e=>{setAccount(e.target.value);setBrief(false);setAt('08:30')}}>{Object.entries(accounts).map(([id,a])=><option key={id} value={id}>{a.name} · {a.address}</option>)}</select></Field>
 <AgentPlan plan={{...plan,enable:selectTool}} simple/>
 {canBrief&&<section className="plan-role"><label className="row"><input type="checkbox" checked={useBrief} onChange={e=>setBrief(e.target.checked)}/><b>Weekday briefing</b></label>
 {useBrief?<Field title="Berlin time"><input type="time" autoFocus value={at} onChange={e=>setAt(e.target.value)}/></Field>:<small>Priority email and today’s agenda.</small>}</section>}
 </div>
 <footer className="row wrap"><Btn kind="quiet" onClick={()=>connect(false)}>Back</Btn><Btn kind="primary" disabled={blocked} onClick={accept}>{useBrief?'Connect and schedule':'Connect selected tools'}</Btn></footer>
 </div>
}

export function Suggestions({select,kind}){
 const {s,device}=useDesk()
 if(device==='phone')return <SharedTools kind={kind}/>
 return Object.values(accounts).map(a=>{
  const list=kindsFor(a.id).filter(k=>!kind||kind==='both'||kind===k).map(k=>candidates(s,a.id,k).find(r=>r.selected)||candidates(s,a.id,k).find(r=>!r.issue)||candidates(s,a.id,k)[0]).filter(Boolean)
  if(!list.length)return null
  const labels=list.map(r=>r.tool?.name||roles[r.kind])
  return <button key={a.id} className="starter-account row account-option" onClick={()=>select(a.id)}>
   <span className="grow"><b>{a.name}</b><small>{a.address}</small>
   <small>{labels.join(' · ')}</small></span><I n="right" s={15}/></button>
 })
}

export function Connection({entry,append}){
 const {device,go,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||'')
 const [later,setLater]=useState(false)
 if(device==='phone')return <SharedTools account={id} kind={entry.feature}/>
 if(later)return <><h3>Setup paused</h3><p>Your tasks and terminal sessions are still available. Your request is still here.</p><Btn kind="soft" onClick={()=>setLater(false)}>Resume setup</Btn><Btn kind="text" onClick={()=>{setGeni(false);go('tasks')}}>Open Tasks</Btn></>
 if(!id)return <><h3>Which account should I use?</h3><p>Choose an account to see the email, chat and calendar tools available to you.</p>
 <Suggestions select={setId} kind={entry.feature}/><Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn></>
 return <Assign key={id} {...{entry,id,append,setId,setLater}}/>
}
function Assign({entry,id,append,setId,setLater}){
 const {s,change,notify}=useDesk()
 const plan=useAgentPlan(id)
 const briefing=entry.resume==='routine'
 const needed=briefing?['mail','cal']:kindsFor(id).filter(k=>entry.feature==='both'||entry.feature===k)
 // A briefing never needs chat and issue tracker access.
 const routes=plan.routes.filter(r=>needed.includes(r.kind))
 const selection=Object.fromEntries(routes.filter(r=>plan.selection[r.kind]).map(r=>[r.kind,r.id]))
 const multiple=needed.length>1
 const kind=needed[0]
 const options=kind?candidates(s,id,kind):[]
 const [selected,setSelected]=useState((options.find(r=>r.selected)||options.find(r=>!r.issue)||options[0])?.id)
 const route=kind&&inspect(s,id,kind,selected)
 const missing=needed.some(k=>!selection[k])||routes.some(r=>r.issue)
 const blocked=briefing?missing:multiple?plan.blocked:!route||!!route.issue
 function next(){
  if(blocked)return
  if(!change(d=>bind(d,id,multiple?selection:{[kind]:selected})))return notify('A connection changed. Check the selected tools and try again.')
  const intent=entry.resume||'summary'
  const label=({summary:'What needs my attention?',agenda:'Show my agenda',routine:'Set up my morning briefing',schedule:'Find a meeting time',brief:'Prepare me for this meeting',move:'Reschedule this meeting',reply:'Draft a reply'})[intent]||entry.text
  append(entry.intent==='connect'?label:entry.text,{intent,connected:true,account:id,source:entry.source,mailId:entry.mailId,eventId:entry.eventId,hint:entry.hint,at:entry.at})
 }
 return <div className="setup">
  <div className="row"><b>{accounts[id].name}</b><span className="grow"/>{!entry.account&&<Btn kind="text" onClick={()=>setId('')}>Switch</Btn>}</div>
  <small>{accounts[id].address}</small>
  {briefing&&<p>Choose both email and calendar for your briefing.</p>}
  {multiple?<AgentPlan plan={{...plan,selection,routes}} simple/>:kind?<><h3>{route?.tool?.name||roles[kind]}</h3>
   <details className="tool-detail" open={!!route?.issue||undefined}><summary>Connection settings</summary>
    <AgentChoice account={id} kind={kind} value={selected} set={setSelected}/></details></>:<p>This account has no matching tools. Try another account.</p>}
  <p className="note"><I n="shield"/>You review every message, comment and calendar change.</p>
  <Btn kind="primary wide-btn" disabled={blocked} onClick={next}>Connect {multiple?'selected tools':roles[kind]||'account'}<I n="arrowRight"/></Btn>
  <Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn>
 </div>
}

export function RoutinePlan({entry,append}){
 const {s,device,change,go,notify,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||Object.keys(accounts).find(k=>s.access[k].mail&&s.access[k].cal)||Object.keys(accounts).find(k=>s.access[k].mail||s.access[k].cal)||'work')
 const existing=s.routines.find(r=>r.id==='brief-'+id)
 const [at,setAt]=useState(entry.at||existing?.at||'08:30')
 const [done,setDone]=useState(false)
 const ready=briefReady(s,id)
 function save(){
  if(!at||!ready)return
  const item={id:'brief-'+id,account:id,versions:{mail:s.access[id].mail.version,cal:s.access[id].cal.version},title:accounts[id].name+' morning brief',at,when:'Weekdays',active:true}
  if(!change(d=>{
   if(!briefReady(agentView(d,device),id,item.versions))return false
   d.routines=[item,...d.routines.filter(r=>r.id!==item.id)]
   return true
  }))return notify('The connections changed. Review your briefing again.')
  setDone(true)
 }
 if(done)return <><h3>Weekdays at {at}</h3><p>Your {accounts[id].name} brief will appear in Scheduled.</p><Btn kind="soft" onClick={()=>{setGeni(false);go('tasks',null,{taskTab:'scheduled',host:'all',routineId:'brief-'+id,detail:true})}}>View schedule</Btn></>
 return <div className="rows plan">
 <h3>Morning briefing</h3><p>Priority email and the day’s agenda in one private summary. No automatic replies or invites.</p>
 <Field title="Account"><select value={id} onChange={e=>{const k=e.target.value;setId(k);setAt(s.routines.find(r=>r.id==='brief-'+k)?.at||'08:30')}}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name} · {accounts[k].address}</option>)}</select></Field>
 {(s.access[id].mail||s.access[id].cal)&&<details className="tool-detail"><summary>Connected sources</summary><AgentSummary account={id}/></details>}
 <Field title="Weekdays · Berlin time"><input type="time" value={at} onChange={e=>setAt(e.target.value)}/></Field>
 {!ready?<><p>Connect {accounts[id].name} email and calendar to schedule a brief.</p><Btn kind="soft" onClick={()=>append('Connect email and calendar for '+accounts[id].name,{intent:'connect',account:id,feature:'both',resume:'routine',at})}>Connect sources</Btn></>:<Btn kind="primary" disabled={!at} onClick={save}>{existing?'Update briefing':'Schedule briefing'}</Btn>}
 </div>
}
