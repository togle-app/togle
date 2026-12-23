import React,{useState} from 'react'
import {hosts,accounts} from './model'
import {bind,candidates,inspect,repair,roles,unbind} from './mcp'
import {useDesk,ToolMark,Btn,I,Modal} from './ui'

export const agentLabel=r=>r?.name?r.name+' · '+hosts[r.host].name:'Choose an agent'
export function problem(r){
 if(r.issue==='offline')return hosts[r.host].name+' is offline'
 if(r.issue==='missing')return 'MCP tool missing'
 if(r.issue==='expired')return 'MCP needs attention'
 if(r.issue==='identity')return 'Profile or account changed'
 if(r.issue==='unassigned')return 'Choose an agent'
 if(r.tool.actions.length===1)return 'Read only'
 return r.kind==='mail'?'Read and send':'Read, create and edit'
}
export function AgentTag({account,kind,compact=false}){
 const {s,show}=useDesk()
 const r=inspect(s,account,kind)
 const label=agentLabel(r)
 return <button className="agent-via" title={roles[kind]+' · '+label+' · '+(r.tool?.name||'')+' MCP'} onClick={()=>show('agentRoute',{account,kind})}>
 {r.name?<ToolMark name={r.name} s={14}/>:<I n="plug" s={14}/>}
 {compact?r.name||label:label}<I n="chevron" s={12}/></button>
}
export function RouteLine({account,kind,write=false}){
 const {s}=useDesk()
 const r=inspect(s,account,kind)
 if(!r.ready)return null
 return <div className="via-line"><ToolMark name={r.name} s={16}/><div className="grow"><b>{agentLabel(r)}</b><small>{r.tool.name} MCP · {write&&r.tool.actions.length>1?'Confirm once for this action':problem(r)}</small></div></div>
}
export function AgentChoice({account,kind,value,set}){
 const {s,show}=useDesk()
 const options=candidates(s,account,kind)
 const r=inspect(s,account,kind,value)
 return <div className="route-choice">
 {options.length>1?<select aria-label={roles[kind]+' agent'} value={value||''} onChange={e=>set(e.target.value)}>
 <option disabled value="">Choose an agent</option>
 {options.map(x=><option key={x.id} value={x.id}>{agentLabel(x)}{x.issue?' · '+problem(x):x.tool.actions.length===1?' · Read only':''}</option>)}</select>:
 <div className="row"><ToolMark name={r.name}/><b>{agentLabel(r)}</b></div>}
 {r.tool&&<small className={r.issue?'problem':''}>{r.tool.name} MCP · {problem(r)}</small>}
 {r.issue&&r.issue!=='unassigned'&&<FixAgent route={r}/>}
 {!options.length&&<Btn kind="text" onClick={()=>show('settings',{tab:'devices'})}>Check agents on your computers</Btn>}
 </div>
}
export function FixAgent({route:r}){
 const {show}=useDesk()
 if(r.issue==='offline')return <Btn kind="soft" icon="monitor" onClick={()=>show('settings',{tab:'devices',host:r.host})}>Check {hosts[r.host].name}</Btn>
 if(['missing','expired'].includes(r.issue))return <Btn kind="soft" icon="plug" onClick={()=>show('repairAgent',{account:r.account,kind:r.kind,id:r.id})}>{r.issue==='missing'?'Set up in ':'Reconnect in '}{r.name}</Btn>
 return <p className="warning">Check which account this agent can reach before continuing.</p>
}
export function RepairAgent({account,kind,id}){
 const {s,change,notify,close}=useDesk()
 const r=inspect(s,account,kind,id)
 const [opened,setOpened]=useState(false)
 function verify(){
  change(d=>{repair(d,account,kind,id)})
  close();notify('Agent tools checked')
 }
 return <Modal title={r.tool?.name+' MCP'} close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 {!opened?<Btn kind="primary" disabled={!s.live[r.host]} onClick={()=>setOpened(true)}>Open {r.name} setup</Btn>:<Btn kind="primary" disabled={!s.live[r.host]} onClick={verify}>Recheck agent tools</Btn>}</>}>
 <div className="rows">
 <div className="via-line"><ToolMark name={r.name} s={22}/><div><b>{agentLabel(r)}</b><small>{accounts[account].name} · {accounts[account].address}</small></div></div>
 {opened?<><h3>Agent setup preview</h3><p>In {r.name} on {hosts[r.host].name}, enable {r.tool?.name} MCP for this profile and verify the address above. Return here to check its tools.</p>
 <div className="note"><I n="shield"/>This simulation assumes setup succeeded when you recheck. No credentials are requested.</div></>:<>
 <h3>{problem(r)}</h3><p>Geni will keep your request here. The connection belongs to {r.name} on {hosts[r.host].name}.</p><p className="note"><I n="shield"/>Your other agents and sessions keep running.</p></>}
 </div></Modal>
}
export function AgentRoute({account,kind}){
 const {s,change,close,notify}=useDesk()
 const r=inspect(s,account,kind)
 const [value,set]=useState(r.id||candidates(s,account,kind)[0]?.id||'')
 const [confirm,remove]=useState(false)
 const selected=inspect(s,account,kind,value)
 const last=s.agentRuns.find(a=>a.account===account&&a.kind===kind&&a.agent===value)
 const save=()=>{
  if(confirm)change(d=>{unbind(d,account,kind)})
  else if(!selected.issue)change(d=>{bind(d,account,{[kind]:value})})
  close();notify(confirm?'Agent unassigned':roles[kind]+' agent saved')
 }
 return <Modal title={accounts[account].name+' · '+roles[kind]+' agent'} close={close} footer={<>
 <Btn onClick={()=>confirm?remove(false):close()}>{confirm?'Back':'Cancel'}</Btn>
 <Btn kind={confirm?'danger':'primary'} disabled={!confirm&&!!selected.issue} onClick={save}>{confirm?'Unassign agent':r.id===value?'Done':'Use this agent'}</Btn>
 </>}>
 <div className="rows">
 <b>{accounts[account].address}</b>
 {confirm?<p>Remove this source from both previews and pause its briefing? The agent, its MCP connection and your tasks stay in place.</p>:<>
 <AgentChoice {...{account,kind,value,set}}/>
 {selected.profile&&<div className="source-info"><span>Profile</span><b>{selected.profile}</b><span>Service</span><b>{selected.tool.name} MCP</b><span>Available actions</span><b>{selected.issue?'Unavailable':selected.tool.actions.join(' · ')}</b></div>}
 {last&&<p className="note"><I n="checkCircle"/>Last approved action · {last.action==='send'?'Sent email':last.action==='update'?'Edited meeting':'Added meeting'} via {last.tool} MCP</p>}
 <p className="note"><I n="shield"/>Geni asks this agent on its computer. You review every send or calendar change. Changing agents pauses scheduled briefings.</p>
 {r.id&&<Btn kind="quiet" onClick={()=>remove(true)}>Unassign agent</Btn>}
 </>}
 </div></Modal>
}
export function AgentSettings(){
 const {s,show,ask}=useDesk()
 return <div className="settings-rows">
 <div><h3>Inbox & calendar agents</h3><p>Geni brings the results together. Each agent uses its own MCP tools on the computer shown.</p></div>
 {Object.values(accounts).map(a=><div className="block" key={a.id}><div className="row identity"><div className="grow"><b>{a.name}</b><small>{a.address}</small></div></div>
 {Object.keys(roles).map(kind=>{
  const r=inspect(s,a.id,kind)
  return <button className="route-row" key={kind} onClick={()=>show('agentRoute',{account:a.id,kind})} aria-label={a.name+' '+roles[kind]+' agent'}>
   <I n={kind==='mail'?'mail':'calendar2'}/><div className="grow"><b>{roles[kind]} · {agentLabel(r)}</b>
   <small className={r.id&&r.issue?'problem':''}>{r.issue?r.id?problem(r):'See available agents':r.tool.name+' MCP · '+problem(r)}</small></div>
   {r.name&&<ToolMark name={r.name} s={18}/>}<I n="right" s={15}/></button>
 })}</div>)}
 <Btn kind="soft" icon="geniSpark" onClick={()=>ask('Choose my inbox and calendar agents',{intent:'connect',feature:'both'})}>Ask Geni to find agents</Btn>
 <p className="note"><I n="lock"/>A paired phone can request actions. Credentials stay with the agent.</p>
 </div>
}
export function AgentSummary({account,kind}){
 const {s,show}=useDesk()
 return <div className="geni-routes">{Object.keys(accounts).filter(k=>!account||k===account).map(id=>{
  const rows=Object.keys(roles).filter(k=>!kind||k===kind).map(k=>inspect(s,id,k)).filter(r=>r.id)
  if(!rows.length)return null
  return <div className="g-route" key={id}><b>{accounts[id].name}</b>{rows.map(r=><button key={r.kind} onClick={()=>show('agentRoute',{account:id,kind:r.kind})}>
  <I n={r.kind==='mail'?'mail':'calendar2'} s={14}/><span className="grow">{roles[r.kind]}</span><ToolMark name={r.name} s={13}/><span className={r.issue?'problem':''}>{r.issue?problem(r):agentLabel(r)}</span></button>)}</div>
 })}</div>
}
