import React,{useState} from 'react'
import {useDesk,Btn,Field} from './ui'
import {canWrite,uid,setPhoneGrant} from './model.js'
import {agentReady,sessionStatus} from './session-state.js'
import {deliveryText,scriptProblem,scriptExample,scriptTarget,submitScript,stopMessage,waitReason} from './terminal-talk.js'
import {changeMembership} from './access.js'
import {beginDevUpdate,devState,updateImpact} from './dev-update.js'
import {ContinueSession} from './session-continue'
import {resumeOffer} from './session-recovery.js'

export const phrase=v=>['Pebble','Cedar','Cobalt','Maple'][v%4]+' '+String((v*113+349)%1000).padStart(3,'0')
export function PairPhone({pair,manager,ready}){
 const {s,change,device,notify}=useDesk()
 const {version}=s.membership
 const [level,select]=useState('')
 function approve(){
  if(change(d=>{
   if(!changeMembership(d,device,'approve',version))return false
   if(level)setPhoneGrant(d,device,'pc','tasks',true)
   if(level==='answer')setPhoneGrant(d,device,'pc','terminal',true)
   return true
  }))pair('paired')
  else notify('Reopen this invitation and check both screens.')
 }
 return <div className="reviewbox rows">
  <b>{s.devices.phone.name} · Phone</b>
  <p>Check both screens for <strong>{phrase(version)}</strong>. Reject any pairing you did not start.</p>
  <small>Sample code. In the proposed setup each device derives it from both device keys. The relay never chooses it.</small>
  <Field title={'Access on '+s.devices.pc.name}><select aria-label="Initial phone access" value={level} onChange={e=>select(e.target.value)}>
   <option value="">Nothing shared yet</option><option value="read">View tasks and sessions</option><option value="answer">Tasks and terminal input</option>
  </select></Field>
  <small>{level==='answer'?'The phone can send commands in your terminals. ':''}Inbox, Calendar and other computers stay private.</small>
  <div className="row wrap"><Btn kind="outline" disabled={!manager} onClick={()=>pair('cancel')}>Doesn’t match</Btn>
   <Btn kind="primary" disabled={!manager||!ready||!s.live.phone} onClick={approve}>Approve phone</Btn></div>
   {!s.live.phone&&<small>Reconnect the phone before approving.</small>}
 </div>
}
export function NetworkExample({id}){
 const {s,change}=useDesk()
 const direct=!!s.nearby?.[id]
 return <details className="rmp-info"><summary>Connection · {direct?'Direct on Wi-Fi':'Encrypted relay'}</summary>
  <p>{direct?'Same local network. If the direct connection drops, use the encrypted relay.':'Using the hosted Cloudflare relay. Pairing and device access remain the same on either path.'}</p>
  <Btn kind="outline" onClick={()=>change(d=>{(d.nearby??={})[id]=!direct})}>{direct?'Simulate leaving Wi-Fi':'Simulate same Wi-Fi'}</Btn>
  <small>Illustrative route only. Speed and failover still need device tests.</small>
 </details>
}
export function UpdateState(){
 const {s,device,change}=useDesk()
 const [scenario,choose]=useState('success')
 const {phase,desktop,host,goal,version,retries}=devState(s)
 const impact=updateImpact(s)
 const saved=s.sessions.filter(x=>x.host==='pc'&&x.restart&&x.closed&&!x.archived)
 const label={
  available:'Update ready',checking:retries?'Retrying the package move…':'Checking the update…',switching:'Restarting Togle Dev…',
  blocked:'Update paused',
  current:'Update complete',failed:'Package check failed',external:'Start from Windows',
  mixed:'Session host still on the earlier build',restored:'Previous version restored'
 }[phase]
 const hint={
  checking:'The current app stays open until the package passes verification.',
  switching:'The Windows updater is reopening the app and verifying both versions.',
  current:saved.length?'Both versions match. Continue the sessions you need. Waiting messages stay with each session.':'Both versions match.',
  failed:'The package could not be verified. Your terminals stayed open.',
  blocked:'Windows still denied access while moving the new files. Your current app and sessions stayed open. Close anything using the update folder and retry.',
  external:'This terminal would close its own updater. Open Update Togle Dev on the Windows desktop or Start menu.',
  mixed:'Only the window reopened. The session host still runs the previous agent tools.',
  restored:'The new app did not open. The previous version is running again. Resume saved sessions to continue.'
 }[phase]
 const action=phase==='external'?'Simulate desktop shortcut':['blocked','failed','restored'].includes(phase)?'Retry update':'Update and restart'
 const run=()=>{
  if(change(d=>beginDevUpdate(d,device,version,phase==='external'?'success':scenario)))choose('success')
 }
 return <div className="rmp-card dev-progress">
  <b role="status">{label}</b>
  <small>Desktop {desktop} · Session host {host}</small>
  {hint&&<p>{hint}</p>}
  {['current','restored'].includes(phase)&&!!saved.length&&<div className="dev-saved" aria-label="Sessions closed by the update" role="group">
   {saved.map(x=>{
    const offer=resumeOffer(s,device,x)
    return <div className="row" key={x.id}>
     <div className="grow"><b>{x.title}</b>
      <small>{offer?.problem||[x.tool,x.project,offer?.first?'No conversation yet':'',offer?.count?offer.count+' waiting':''].filter(Boolean).join(' · ')}</small>
     </div>
     <ContinueSession x={x} short/>
    </div>
   })}
  </div>}
  {!['current','checking','switching'].includes(phase)&&<>
   <p>Installing {goal} closes all local terminals and running jobs. Save your work first. Togle keeps your saved history.</p>
   {impact&&<div className="rows">
    <small>{impact.sessions} open here · {impact.running.length} working · {impact.drafts.length} unsent {impact.drafts.length===1?'draft':'drafts'}</small>
    {!!impact.running.length&&<small>Working · {impact.running.join(', ')}</small>}
    {!!impact.waiting.length&&<small>Waiting for input · {impact.waiting.join(', ')}</small>}
    {!!impact.drafts.length&&<small>Drafts · {impact.drafts.join(', ')}</small>}
   </div>}
   <Btn kind="primary" onClick={run}>{action}</Btn>
   {phase!=='external'&&<details className="rmp-info"><summary>Preview other outcomes</summary>
    <select aria-label="Sample update outcome" value={scenario} onChange={e=>choose(e.target.value)}>
     <option value="success">Successful update</option>
     <option value="invalid">Invalid package</option>
      <option value="transient">Windows releases the update folder on retry</option>
      <option value="locked">Windows keeps denying the move</option>
     <option value="mixed">Only the desktop reopened</option>
     <option value="rollback">New version fails to open</option>
     <option value="inside">Started inside a hosted terminal</option>
    </select>
   </details>}
  </>}
 </div>
}
export function Scripts(){
 const {s,device,change}=useDesk()
 const saved=s.scriptDraft
 const [session,pick]=useState(saved?.session||''),[receipt,track]=useState(saved?.receipt||null)
 const [input,edit]=useState(saved?.input??scriptExample),[scenario,simulate]=useState(saved?.scenario||'normal')
 const list=s.sessions.filter(x=>x.host==='pc'&&!x.archived&&agentReady(s,x)&&canWrite(s,x.host,device))
 const x=session?list.find(x=>x.id===session):list[0]
 if(device!=='desk')return null
 if(!x)return saved?<div className="rmp-card"><b>Script a local session</b><p>This session is unavailable. Your message is saved.</p><textarea aria-label="Saved message" readOnly value={input}/></div>:null
 const status=sessionStatus(s,device,x),target=scriptTarget(s,x),problem=scriptProblem(input)
 const msg=s.talkLog?.find(q=>q.script&&q.id===receipt?.id&&q.to===x.id)
 const waiting=msg?.state==='queued'
 function save(patch){
  const state={session:x.id,input,scenario,receipt,...patch}
  pick(state.session);edit(state.input);simulate(state.scenario);track(state.receipt)
  change(d=>{
   if(scriptProblem(state.input)==='Remove credentials before sending.')d.scriptDraft={session:state.session,input:'',redacted:true}
   else d.scriptDraft=state
  })
 }
 function send(retry=false){
  const id=retry?receipt.id:uid(),key=retry?receipt.target:target
  const result=change(d=>submitScript(d,{id,to:x.id,request:input,target:key,scenario:retry?'normal':scenario}))
  save({receipt:{id,target:key,...result}})
 }
 return <div className="rmp-card">
  <b>Script a local session</b>
  <Field title="Sample target"><select aria-label="Script target" disabled={waiting||!!receipt?.retry} value={x.id} onChange={e=>save({session:e.target.value,receipt:null})}>{list.map(item=><option key={item.id} value={item.id}>{item.title} · {item.tool}</option>)}</select></Field>
  <pre>togle session status {x.id} --json{'\n'}{JSON.stringify({id:x.id,status})}{'\n\n'}togle session message {x.id} --stdin</pre>
  <small>Preview only. Send text through standard input. Leave secrets out. A script cannot approve a prompt.</small>
  <textarea rows={2} aria-label="Message via stdin" value={input} readOnly={!!msg} onChange={e=>save({input:e.target.value,receipt:null})}/>
  {saved?.redacted&&!input&&<small role="alert">The previous text looked like a credential and wasn’t saved. Enter a message without it.</small>}
  {!msg&&<details className="rmp-info"><summary>Preview delivery</summary>
   <select aria-label="Delivery scenario" value={scenario} onChange={e=>save({scenario:e.target.value,receipt:null})}>
    <option value="normal">Current session</option><option value="busy">Agent busy</option><option value="failed">Connection fails before acceptance</option>
   </select>
  </details>}
  {msg?<><p role="status">Receipt · {deliveryText(msg)} · {msg.id}</p>
   {waiting&&<small>{waitReason(s,msg)==='draft'?'Your draft stays first.':'Waiting for the current turn to finish.'}</small>}
   <div className="row wrap">{waiting&&msg.simulateBusy&&<Btn kind="soft" onClick={()=>change(d=>{const q=d.talkLog.find(r=>r.id===msg.id&&r.script);if(q)delete q.simulateBusy})}>Finish sample turn</Btn>}
    {waiting&&<Btn kind="text" onClick={()=>change(d=>stopMessage(d,device,msg.id))}>Cancel delivery</Btn>}
    {!waiting&&msg.state!=='running'&&<Btn kind="text" onClick={()=>save({receipt:null,scenario:'normal'})}>New message</Btn>}
   </div></>:!target?<small>Check the active turn, approval or session mode before sending.</small>:<>
   {(problem||receipt?.error)&&!(saved?.redacted&&!input)&&<small role="alert">{problem||receipt.error}</small>}
   <Btn kind="soft" disabled={!!problem} onClick={()=>send(!!receipt?.retry)}>{receipt?.retry?'Retry message':'Simulate message'}</Btn>
  </>}
 </div>
}
