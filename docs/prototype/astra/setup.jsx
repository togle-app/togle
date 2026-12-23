import React,{useState} from 'react'
import {accounts} from './model'
import {bind,briefReady,candidates,inspect,roles} from './mcp'
import {AgentChoice,AgentSummary,agentLabel} from './agents'
import {useDesk,I,Btn,Field,ToolMark} from './ui'

export function Suggestions({select,kind}){
 const {s}=useDesk()
 return Object.values(accounts).map(a=>{
  const list=Object.keys(roles).filter(k=>!kind||kind==='both'||kind===k).map(k=>candidates(s,a.id,k).find(r=>r.selected)||candidates(s,a.id,k).find(r=>!r.issue)||candidates(s,a.id,k)[0]).filter(Boolean)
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
 if(later)return <><h3>Setup paused</h3><p>You can keep working in Tasks and Agents. Your request is still here.</p><Btn kind="soft" onClick={()=>setLater(false)}>Resume setup</Btn><Btn kind="text" onClick={()=>{setGeni(false);go('tasks')}}>Open Tasks</Btn></>
 if(!id)return <><h3>Which account should I use?</h3><p>I found agents with mail or calendar tools on your computers.</p>
 <Suggestions select={setId} kind={entry.feature}/><Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn></>
 return <Assign key={id} {...{entry,id,append,setId,setLater}}/>
}
function Assign({entry,id,append,setId,setLater}){
 const {s,change}=useDesk()
 const needed=Object.keys(roles).filter(k=>entry.feature==='both'||entry.feature===k)
 const [choice,setChoice]=useState(()=>Object.fromEntries(needed.map(k=>[k,true])))
 const [chosen,pick]=useState(()=>Object.fromEntries(needed.map(k=>{
  const options=candidates(s,id,k)
  const preferred=options.find(r=>r.selected)||options.find(r=>!r.issue&&r.tool.actions.length>1)||options.find(r=>!r.issue)||options[0]
  return [k,preferred?.id]
 })))
 const active=needed.filter(k=>choice[k])
 const routes=active.map(k=>inspect(s,id,k,chosen[k]))
 const blocked=!routes.length||routes.some(r=>!!r.issue)
 const only=routes[0]&&routes.every(r=>r.id===routes[0].id)
 function next(){
  if(blocked)return
  const selection=Object.fromEntries(active.map(k=>[k,chosen[k]]))
  change(d=>{bind(d,id,selection)})
  const intent=entry.resume||'summary'
  const label=({summary:'What needs my attention?',agenda:'Show my agenda',routine:'Set up my morning briefing',schedule:'Find a meeting time',brief:'Prepare me for this meeting',move:'Reschedule this meeting',reply:'Draft a reply'})[intent]||entry.text
  append(entry.intent==='connect'?label:entry.text,{intent,connected:true,account:id,mailId:entry.mailId,eventId:entry.eventId,hint:entry.hint,at:entry.at})
 }
 return <div className="setup">
  <div className="row"><b>{accounts[id].name}</b><span className="grow"/>{!entry.account&&<Btn kind="text" onClick={()=>setId('')}>Switch</Btn>}</div>
  <small>{accounts[id].address}</small>
  {needed.length===1&&<h3>Your {roles[needed[0]].toLowerCase()} agent</h3>}
  {needed.map(k=><div className="agent-slot" key={k}>
   {needed.length>1?<label className="permission"><input type="checkbox" checked={choice[k]} onChange={()=>setChoice({...choice,[k]:!choice[k]})}/><b>{roles[k]}</b></label>:null}
   {choice[k]&&<AgentChoice account={id} kind={k} value={chosen[k]} set={v=>pick({...chosen,[k]:v})}/>}
  </div>)}
  <p className="note"><I n="shield"/>You approve each send or calendar change.</p>
  <Btn kind="primary wide-btn" disabled={blocked} onClick={next}>{only?'Use '+routes[0].name:'Use these agents'}<I n="arrowRight"/></Btn>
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
