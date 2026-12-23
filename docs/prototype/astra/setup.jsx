import React,{useState} from 'react'
import {accounts} from './model'
import {bind,briefReady,candidates,inspect,kindsFor,roles} from './mcp'
import {AgentChoice,AgentSummary,agentLabel,AgentPlan,useAgentPlan} from './agents'
import {useDesk,I,Btn,Field,ToolMark} from './ui'

export function LaunchPlan(){
 const {change,notify,setGeni,setPlan,go,ask}=useDesk()
 const [account,setAccount]=useState('work')
 const [brief,setBrief]=useState(false)
 const [at,setAt]=useState('08:30')
 const plan=useAgentPlan(account)
 const canBrief=!!(plan.selection.mail&&plan.selection.cal)
 const useBrief=canBrief&&brief
 const blocked=plan.blocked||useBrief&&!at
 const skip=()=>{setPlan(false);setGeni(false)}
 function accept(){
  if(blocked)return
  change(d=>{
   if(!bind(d,account,plan.selection))return
   if(useBrief){
    const id='brief-'+account,versions={mail:d.bindings[account].mail.version,cal:d.bindings[account].cal.version}
    d.routines=[{id,account,versions,title:accounts[account].name+' morning brief',at,when:'Weekdays',active:true},...d.routines.filter(r=>r.id!==id)]
   }
  })
  skip();go('today');notify(accounts[account].name+' plan applied',()=>ask('Which agents handle my inbox and calendar?',{intent:'routes',account}),'Review')
 }
 return <div className="launch-plan grow">
 <div className="scroller grow">
 <h2>Your terminal is ready.</h2>
 <p>Pick one agent and I’ll use its existing MCP connections across your devices.</p>
 <Field title="Set up one account"><select value={account} onChange={e=>setAccount(e.target.value)}>{Object.entries(accounts).map(([id,a])=><option key={id} value={id}>{a.name} · {a.address}</option>)}</select></Field>
 <AgentPlan plan={plan}/>
 <section className="plan-role"><label className="row"><input type="checkbox" disabled={!canBrief} checked={useBrief} onChange={e=>setBrief(e.target.checked)}/><b>Weekday briefing</b></label>
 {useBrief?<Field title="Berlin time"><input type="time" value={at} onChange={e=>setAt(e.target.value)}/></Field>:<small>Combine priority mail and your agenda.</small>}</section>
 <p className="note"><I n="shield"/>I’ll ask before sending a message or changing your calendar.</p>
 </div>
 <footer className="row wrap"><Btn kind="primary" disabled={blocked} onClick={accept}>Apply plan<I n="arrowRight" s={15}/></Btn><Btn kind="quiet" onClick={skip}>Only use the terminal</Btn></footer>
 </div>
}

export function Suggestions({select,kind}){
 const {s}=useDesk()
 return Object.values(accounts).map(a=>{
  const list=kindsFor(a.id).filter(k=>!kind||kind==='both'||kind===k).map(k=>candidates(s,a.id,k).find(r=>r.selected)||candidates(s,a.id,k).find(r=>!r.issue)||candidates(s,a.id,k)[0]).filter(Boolean)
  if(!list.length)return null
  const unique=list.filter((r,i)=>list.findIndex(x=>x.id===r.id)===i)
  return <button key={a.id} className="starter-account row account-option" onClick={()=>select(a.id)}>
   <span className="grow"><b>{a.name}</b><small>{a.address}</small>
   <span className="agent-pair">{unique.map(r=><span key={r.id}><ToolMark name={r.name} s={14}/>{agentLabel(r)}</span>)}</span></span><I n="right" s={15}/></button>
 })
}

export function Connection({entry,append}){
 const {s,go,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||'')
 const [later,setLater]=useState(false)
 if(later)return <><h3>Setup paused</h3><p>Your tasks and terminal sessions are still available. Your request is still here.</p><Btn kind="soft" onClick={()=>setLater(false)}>Resume setup</Btn><Btn kind="text" onClick={()=>{setGeni(false);go('tasks')}}>Open Tasks</Btn></>
 if(!id)return <><h3>Which account should I use?</h3><p>One agent can handle email, Slack, Jira and your calendar. I’ll show you what’s available.</p>
 <Suggestions select={setId} kind={entry.feature}/><Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn></>
 return <Assign key={id} {...{entry,id,append,setId,setLater}}/>
}
function Assign({entry,id,append,setId,setLater}){
 const {s,change}=useDesk()
 const plan=useAgentPlan(id)
 const needed=kindsFor(id).filter(k=>entry.feature==='both'||entry.feature===k)
 const multiple=needed.length>1
 const kind=needed[0]
 const options=kind?candidates(s,id,kind):[]
 const [selected,setSelected]=useState((options.find(r=>r.selected)||options.find(r=>!r.issue)||options[0])?.id)
 const route=kind&&inspect(s,id,kind,selected)
 const blocked=multiple?plan.blocked:!route||!!route.issue
 function next(){
  if(blocked)return
  change(d=>bind(d,id,multiple?plan.selection:{[kind]:selected}))
  const intent=entry.resume||'summary'
  const label=({summary:'What needs my attention?',agenda:'Show my agenda',routine:'Set up my morning briefing',schedule:'Find a meeting time',brief:'Prepare me for this meeting',move:'Reschedule this meeting',reply:'Draft a reply'})[intent]||entry.text
  append(entry.intent==='connect'?label:entry.text,{intent,connected:true,account:id,source:entry.source,mailId:entry.mailId,eventId:entry.eventId,hint:entry.hint,at:entry.at})
 }
 return <div className="setup">
  <div className="row"><b>{accounts[id].name}</b><span className="grow"/>{!entry.account&&<Btn kind="text" onClick={()=>setId('')}>Switch</Btn>}</div>
  <small>{accounts[id].address}</small>
  {multiple?<AgentPlan plan={plan}/>:kind?<><h3>{roles[kind]} agent</h3><AgentChoice account={id} kind={kind} value={selected} set={setSelected}/></>:<p>This account has no matching tools. Try another account.</p>}
  <p className="note"><I n="shield"/>You review every message, comment and calendar change.</p>
  <Btn kind="primary wide-btn" disabled={blocked} onClick={next}>Use {(multiple?plan.agent:route)?.name||'agent'}<I n="arrowRight"/></Btn>
  <Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn>
 </div>
}

export function RoutinePlan({entry,append}){
 const {s,change,go,notify,navigate,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||Object.keys(accounts).find(k=>s.access[k].mail&&s.access[k].cal)||Object.keys(accounts).find(k=>s.access[k].mail||s.access[k].cal)||'work')
 const existing=s.routines.find(r=>r.id==='brief-'+id)
 const [at,setAt]=useState(entry.at||existing?.at||'08:30')
 const [done,setDone]=useState(false)
 const ready=briefReady(s,id)
 function save(){
  if(!at||!ready)return
  const item={id:'brief-'+id,account:id,versions:{mail:s.access[id].mail.version,cal:s.access[id].cal.version},title:accounts[id].name+' morning brief',at,when:'Weekdays',active:true}
  change(d=>{d.routines=[item,...d.routines.filter(r=>r.id!==item.id)]})
  setDone(true)
 }
 if(done)return <><h3>Weekdays at {at}</h3><p>Your {accounts[id].name} brief is on the schedule. Both devices see the same routine.</p><Btn kind="soft" onClick={()=>{setGeni(false);go('tasks',null,{taskTab:'scheduled',host:'all',detail:true})}}>View schedule</Btn></>
 return <div className="rows plan">
 <h3>Morning briefing</h3><p>Priority email and the day’s agenda in one private summary. No automatic replies or invites.</p>
 <Field title="Account"><select value={id} onChange={e=>{const k=e.target.value;setId(k);setAt(s.routines.find(r=>r.id==='brief-'+k)?.at||'08:30')}}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name} · {accounts[k].address}</option>)}</select></Field>
 <AgentSummary account={id}/>
 <Field title="Weekdays · Berlin time"><input type="time" value={at} onChange={e=>setAt(e.target.value)}/></Field>
 {!ready?<><p>Choose available agents for the {accounts[id].name} inbox and calendar.</p><Btn kind="soft" onClick={()=>append('Find agents for '+accounts[id].name,{intent:'connect',account:id,feature:'both',resume:'routine',at})}>Find agents</Btn></>:<Btn kind="primary" disabled={!at} onClick={save}>{existing?'Update briefing':'Schedule briefing'}</Btn>}
 </div>
}
