import {SourceNotice} from './source-recovery.jsx'
import React,{useState} from 'react'
import {accounts} from './model'
import {accountAgents,bind,candidates,connectionOwner,iconFor,inspect,kindsFor,repair,roles,unbind} from './mcp'
import {useDesk,ToolMark,Btn,I,Modal} from './ui'

export const agentLabel=(s,r)=>r?.name?r.name+' · '+s.devices[r.host].name:'Choose an agent'
export function problem(s,r){
 if(r.summaryOnly)return 'Summaries only'
 if(r.issue==='denied')return 'Not shared with this phone'
 if(r.issue==='offline')return s.devices[r.host].name+' is offline'
 if(r.issue==='missing')return 'Tool setup required'
 if(r.issue==='expired')return 'Connection expired'
 if(r.issue==='identity')return 'Profile or account changed'
 if(r.issue==='unassigned')return 'Choose an agent'
 if(r.tool.actions.length===1)return 'Read only'
 return {mail:'Read and send',cal:'Read, create and edit',slack:'Read and reply',jira:'Read and comment'}[r.kind]
}

// The computer owns its connections. Phone access to a feed or its actions
// never grants permission to change the account, profile or worker.
export function SharedTools({account,kind}){
 const {s}=useDesk()
 const routes=Object.keys(accounts).filter(id=>!account||id===account)
  .flatMap(id=>kindsFor(id).filter(k=>!kind||kind==='both'||k===kind).map(k=>inspect(s,id,k)))
  .filter(r=>r.id&&r.issue!=='denied')
 return <div className="rows">
  <h3>{routes.length?'Shared connections':'No shared connections'}</h3>
  {routes.map(r=><div className="row" key={r.account+r.kind}>
   <I n={iconFor(r.kind)} s={16}/><div className="grow"><b>{accounts[r.account].name} · {roles[r.kind]}</b>
   <small>{s.devices[r.host]?.name||'Computer unavailable'} · {r.issue?'Check on desktop':problem(s,r)}</small></div>
  </div>)}
  <p className="note"><I n="lock"/>On your desktop, open Settings to connect tools and choose what to share with this phone.</p>
 </div>
}
function SharedToolsDialog({account,kind}){
 const {close}=useDesk()
 return <Modal title="Connections" close={close} footer={<Btn onClick={close}>Done</Btn>}><SharedTools account={account} kind={kind}/></Modal>
}
export function RouteLine({account,kind,write=false}){
 const {s}=useDesk()
 const r=inspect(s,account,kind)
 if(!r.ready)return null
 return <div className="via-line"><I n="shield" s={16}/><div className="grow"><b>{r.tool.name} · {accounts[account].name}</b><small>{s.devices[r.host].name} · {write&&r.tool.actions.length>1?'Confirm once for this action':problem(s,r)}</small></div></div>
}
export function AgentChoice({account,kind,value,set}){
 const {s,show}=useDesk()
 const options=candidates(s,account,kind)
 const r=inspect(s,account,kind,value)
 return <div className="route-choice">
 {options.length>1?<select aria-label={roles[kind]+' agent'} value={value||''} onChange={e=>set(e.target.value)}>
 <option disabled value="">Choose an agent</option>
 {options.map(x=><option key={x.id} value={x.id}>{agentLabel(s,x)}{x.issue?' · '+problem(s,x):x.tool.actions.length===1?' · Read only':''}</option>)}</select>:
 <div className="row"><ToolMark name={r.name}/><b>{agentLabel(s,r)}</b></div>}
 {r.tool&&<small className={r.issue?'problem':''}>{r.tool.name} MCP · {problem(s,r)}</small>}
 {r.issue&&r.issue!=='unassigned'&&<FixAgent route={r}/>}
 {!options.length&&<Btn kind="text" onClick={()=>show('settings',{tab:'devices'})}>Check agents on your computers</Btn>}
 </div>
}
export function FixAgent({route:r}){
 const {s,show}=useDesk()
 if(r.issue==='denied')return <p className="warning">Review phone access on {s.devices[r.host].name}.</p>
 if(r.issue==='offline')return <Btn kind="soft" icon="monitor" onClick={()=>show('settings',{tab:'devices',host:r.host})}>Check {s.devices[r.host].name}</Btn>
 if(r.selected&&r.host==='pc'&&['missing','expired'].includes(r.issue))return <SourceNotice account={r.account} kind={r.kind}/>
 if(['missing','expired'].includes(r.issue))return <Btn kind="soft" icon="plug" onClick={()=>show('repairAgent',{account:r.account,kind:r.kind,id:r.id})}>{r.issue==='missing'?'Set up in ':'Reconnect in '}{r.name}</Btn>
 return <p className="warning">Check which account this agent can reach before continuing.</p>
}
export function RepairAgent({account,kind,id}){
 const {s,change,notify,close,device}=useDesk()
 const r=inspect(s,account,kind,id)
 const [opened,setOpened]=useState(null),[other,chooseOther]=useState(false),[error,fail]=useState('')
 const expected=connectionOwner(s,r)
 if(device==='phone')return <SharedToolsDialog {...{account,kind}}/>
 function verify(){
  const callback=other?{...opened,providerId:'other-account'}:opened
  if(!change(d=>repair(d,account,kind,id,device,callback))){
   fail(other?'Sign in with '+opened.address+'. No data was read.':'This connection changed or the check failed. Reopen setup to try again.')
   return
  }
  close();notify('Agent tools checked')
 }
 return <Modal title={r.tool?.name+' MCP'} close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 {!opened?<Btn kind="primary" disabled={!expected} onClick={()=>setOpened(expected)}>Open {r.name} setup</Btn>:<Btn kind="primary" disabled={!s.live[r.host]} onClick={verify}>Recheck agent tools</Btn>}</>}>
 <div className="rows">
 <div className="via-line"><ToolMark name={r.name} s={22}/><div><b>{agentLabel(s,r)}</b><small>{accounts[account].name} · {accounts[account].address}</small></div></div>
 {opened?<><h3>Agent setup preview</h3><p>Use {opened.address} in {r.name} on {s.devices[r.host].name}. Togle checks the account before reading {r.tool?.name}.</p>
 <details className="rmp-info"><summary>Preview a different account</summary>
 <label><input type="checkbox" checked={other} onChange={e=>{chooseOther(e.target.checked);fail('')}}/> Sign in with a different account</label></details>
 {error&&<p role="alert" className="warning">{error}</p>}
 <div className="note"><I n="shield"/>Simulated sign-in. No credentials are requested.</div></>:<>
 <h3>{problem(s,r)}</h3><p>Geni will keep your request here. The connection belongs to {r.name} on {s.devices[r.host].name}.</p><p className="note"><I n="shield"/>Your other agents and sessions keep running.</p></>}
 </div></Modal>
}
export function AgentRoute({account,kind}){
 const {s,change,close,notify,device}=useDesk()
 const r=inspect(s,account,kind)
 const [value,set]=useState(r.id||candidates(s,account,kind)[0]?.id||'')
 const [confirm,remove]=useState(false)
 if(device==='phone')return <SharedToolsDialog {...{account,kind}}/>
 const selected=inspect(s,account,kind,value)
 const last=s.agentRuns.find(a=>a.account===account&&a.kind===kind&&a.agent===value)
 const save=()=>{
  if(confirm)change(d=>{unbind(d,account,kind)})
  else if(!selected.issue)change(d=>{bind(d,account,{[kind]:value})})
  close();notify(confirm?'Agent unassigned':roles[kind]+' agent saved')
 }
 return <Modal title={accounts[account].name+' · '+roles[kind]+' agent'} close={close} footer={<>
 <Btn onClick={()=>confirm?remove(false):close()}>{confirm?'Back':'Cancel'}</Btn>
 <Btn kind={confirm?'danger':'primary'} disabled={r.issue==='denied'||!confirm&&!!selected.issue} onClick={save}>{confirm?'Unassign agent':r.id===value?'Done':'Use this agent'}</Btn>
 </>}>
 <div className="rows">
 <b>{accounts[account].address}</b>
 {confirm?<p>Remove this source from both previews{['cal','mail'].includes(kind)?' and pause its briefing':''}? The agent, its MCP connection and your tasks stay in place.</p>:<>
 <AgentChoice {...{account,kind,value,set}}/>
 {selected.profile&&<div className="source-info"><span>Profile</span><b>{selected.profile}</b><span>Service</span><b>{selected.tool?selected.tool.name+' MCP':'Unavailable'}</b><span>Available actions</span><b>{selected.issue?'Unavailable':selected.tool.actions.join(' · ')}</b></div>}
 {last&&<p className="note"><I n="checkCircle"/>Last approved action · {last.action==='send'?'Sent email':last.action==='update'?'Edited meeting':last.action==='post'?'Slack reply':last.action==='comment'?'Jira comment':'Added meeting'} via {last.tool} MCP</p>}
 <p className="note"><I n="shield"/>Geni asks this agent on its computer. You review each action.{['cal','mail'].includes(kind)&&' Changing this agent pauses scheduled briefings.'}</p>
 {r.id&&<Btn kind="quiet" onClick={()=>remove(true)}>Unassign agent</Btn>}
 </>}
 </div></Modal>
}

// A single profile can serve several tools. Each source still has its own identity and approval.
export function useAgentPlan(account){
 const {s}=useDesk()
 const options=accountAgents(s,account)
 const [selected,set]=useState({})
 const [disabled,toggle]=useState({})
 const current=options.find(a=>Object.values(s.bindings[account]).some(b=>b.id===a.id))
 const agent=options.find(a=>a.id===selected[account])||current||options.find(a=>s.live[a.host])||options[0]
 const routes=kindsFor(account).map(k=>inspect(s,account,k,agent?.id))
 const active=r=>!disabled[account+r.kind]
 const selection=Object.fromEntries(routes.filter(active).map(r=>[r.kind,r.id]))
 const blocked=!agent||!Object.keys(selection).length||routes.some(r=>active(r)&&r.issue)
 return {account,agent,options,routes,selection,blocked,choose:id=>set({...selected,[account]:id}),
  enable:(k,on)=>toggle({...disabled,[account+k]:!on})}
}

export function AgentPlan({plan,simple=false}){
 const {s}=useDesk()
 const {agent,account,options,routes,choose,enable,selection}=plan
 if(!agent)return <p>Choose agents for individual tools in Settings.</p>
 const changed=routes.some(r=>selection[r.kind]&&!r.selected&&s.bindings[account][r.kind]&&['cal','mail'].includes(r.kind))
 const picker=
 <label className="field"><span>One agent for these tools</span>
 <div className="chosen-agent row"><ToolMark name={agent.name} s={19}/>
 <select aria-label="Account agent" value={agent.id} onChange={e=>choose(e.target.value)}>
 {options.map(a=><option key={a.id} value={a.id}>{agentLabel(s,a)}{!s.live[a.host]?' · Offline':''}</option>)}
 </select></div></label>
 return <div className="agent-plan">
 {simple?<details className="tool-detail"><summary>Connection settings</summary>{picker}</details>:picker}
 <div className="service-list">
 {routes.map(r=>{
  const on=!!selection[r.kind],before=inspect(s,account,r.kind)
  return <div key={r.kind}><label className="row">
   <input type="checkbox" aria-label={roles[r.kind]} checked={on} onChange={e=>enable(r.kind,e.target.checked)}/>
   <I n={iconFor(r.kind)} s={16}/><b>{roles[r.kind]}</b>
   <small className={on&&r.issue?'problem':''}>{on?problem(s,r):before.id?'Keep '+(simple?before.tool?.name||roles[r.kind]:agentLabel(s,before)):'Skip'}</small>
  </label>
  {on&&r.issue&&<FixAgent route={r}/>}</div>
 })}
 </div>
 {changed&&s.routines.some(r=>!r.host&&r.active&&r.account===account)&&<p className="warning">Changing the email or calendar connection will pause your briefing until you review it.</p>}
 </div>
}

export function AccountAgent({account}){
 const {change,close,notify,show,device}=useDesk()
 const plan=useAgentPlan(account)
 if(device==='phone')return <SharedToolsDialog account={account}/>
 function save(){
  if(plan.blocked)return
  change(d=>bind(d,account,plan.selection))
  close();notify(accounts[account].name+' tools updated on both devices')
 }
 return <Modal title={accounts[account].name+' connections'} close={close} footer={<><Btn onClick={()=>show('settings',{tab:'accounts'})}>Back</Btn><Btn kind="primary" disabled={plan.blocked} onClick={save}>Use {plan.agent?.name}</Btn></>}>
 <div className="rows"><b>{accounts[account].address}</b>
 <AgentPlan plan={plan}/>
 <p>The selected tools use this agent’s MCP connections on both devices. Unchecked tools keep their current settings.</p>
 <p className="note"><I n="shield"/>You review each outgoing message and calendar change.</p>
 </div></Modal>
}
function RouteGroup({account,kind}){
 const {s,show}=useDesk()
 const rows=kindsFor(account).filter(k=>!kind||k===kind).map(k=>inspect(s,account,k)).filter(r=>r.id)
 const ids=[...new Set(rows.map(r=>r.id))]
 return ids.map(id=>{
  const entries=rows.filter(r=>r.id===id)
  const r=entries[0]
  return <button className="service-group" key={id} onClick={()=>show(entries.length>1?'accountAgent':'agentRoute',{account,kind:r.kind})}>
  <ToolMark name={r.name} s={18}/><span className="grow"><b>{agentLabel(s,r)}</b><small>{entries.map(e=>roles[e.kind]).join(' · ')}</small></span><I n="right" s={14}/></button>
 })
}
export function AgentSettings(){
 const {s,show,ask,device}=useDesk()
 if(device==='phone')return <SharedTools/>
 return <div className="settings-rows">
 <p>One agent can handle every tool in an account. Open individual tools to make an exception.</p>
 {Object.values(accounts).map(a=>{
 const rows=kindsFor(a.id).map(k=>inspect(s,a.id,k))
 const issue=rows.some(r=>r.id&&r.issue)
 return <div className="block" key={a.id}>
 <div className="row identity"><div className="grow"><b>{a.name}</b><small>{a.address}</small></div>
 <Btn kind="soft" label={'Choose one agent for '+a.name} onClick={()=>show('accountAgent',{account:a.id})}>{rows.some(r=>r.id)?'Change agent':'Choose agent'}</Btn></div>
 <RouteGroup account={a.id}/>
 <details className="tool-settings" open={issue||undefined}><summary>{issue?'Check connections':'Individual tools'}</summary>
 {rows.map(r=><button className="route-row" key={r.kind} onClick={()=>show('agentRoute',{account:a.id,kind:r.kind})} aria-label={a.name+' '+roles[r.kind]+' agent'}>
   <I n={iconFor(r.kind)}/><div className="grow"><b>{roles[r.kind]}</b>
   <small className={r.id&&r.issue?'problem':''}>{r.id?agentLabel(s,r)+' · '+problem(s,r):'Choose an agent'}</small></div>
   <I n="right" s={15}/></button>)}
 </details></div>
 })}
 <Btn kind="soft" icon="geniSpark" onClick={()=>ask('Use one agent for my tools',{intent:'connect',feature:'both'})}>Find an agent with Geni</Btn>
 <p className="note"><I n="lock"/>The agent keeps your credentials on its computer. Your phone can request actions.</p>
 </div>
}
export function AgentSummary({account,kind}){
 const {s,show,device}=useDesk()
 if(device==='phone')return <SharedTools {...{account,kind}}/>
 return <div className="geni-routes">{Object.keys(accounts).filter(k=>!account||k===account).map(id=>{
  const rows=kindsFor(id).filter(k=>!kind||k===kind).map(k=>inspect(s,id,k)).filter(r=>r.id)
  if(!rows.length)return null
  return <div className="g-route" key={id}><b>{accounts[id].name}</b>
   <RouteGroup account={id} kind={kind}/>
   {rows.filter(r=>r.issue).map(r=><button key={r.kind} className="problem" onClick={()=>show('agentRoute',{account:id,kind:r.kind})}>
   <I n={iconFor(r.kind)} s={14}/>{roles[r.kind]} · {problem(s,r)}<I n="right" s={13}/></button>)}
  </div>
 })}</div>
}
