import React,{useState} from 'react'
import {useDesk,Btn,Field} from './ui'
import {agentPane,canWrite,uid,setPhoneGrant} from './model.js'
import {agentReady,sessionStatus} from './session-state.js'
import {recordTalk,deliveryText} from './terminal-talk.js'
import {changeMembership} from './access.js'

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
 const {s,change}=useDesk()
 const value=s.updateStep||'staged'
 return <div className="rmp-card">
  <b>{value==='staged'?'Update ready':value==='viewer'?'Waiting for terminals to close':'Up to date'}</b>
  <p>Desktop {value==='staged'?'1.4':'1.5'} · Session host {value==='applied'?'1.5':'1.4'}</p>
  {value==='staged'&&<><small>Reopen Togle to update the desktop to 1.5. Your terminals keep running.</small><Btn kind="soft" onClick={()=>change(d=>{d.updateStep='viewer'})}>Simulate reopening</Btn></>}
  {value==='viewer'&&<><p>Agents still use the previous tools. Save your work and close each terminal when ready. Keep Togle open to finish the update.</p><Btn kind="outline" onClick={()=>change(d=>{d.updateStep='applied'})}>Simulate idle host</Btn></>}
  {value==='applied'&&<p className="green">New sessions now use the updated tools.</p>}
 </div>
}
export function Scripts(){
 const {s,device,change}=useDesk(),[session,pick]=useState(''),[receipt,track]=useState(null)
 const list=s.sessions.filter(x=>x.host==='pc'&&!x.archived&&agentReady(s,x)&&canWrite(s,x.host,device))
 const x=list.find(x=>x.id===session)||list[0]
 if(device!=='desk'||!x)return null
 const status=sessionStatus(s,device,x),t=s.tasks.find(t=>t.id===x.taskId)
 const pending=['waiting','working'].includes(t?.status)||t?.commandReview?.state==='pending'||x.yolo?.enabled
 const msg=s.talkLog?.find(q=>q.id===receipt&&q.to===x.id)
 const input='Report the last verified check. Read only.'
 function send(){
  const id=uid()
  if(change(d=>{
   const live=d.sessions.find(y=>y.id===x.id)
   if(!live||live.host!=='pc'||live.yolo?.enabled||d.tasks.some(t=>t.agent===x.id&&t.commandReview?.state==='pending')||agentPane(live)?.profile!==agentPane(x).profile||
      sessionStatus(d,device,live)!==status||pending)return false
   return recordTalk(d,{device,id,from:x.id,to:x.id,request:input,user:true,reply:'Sample status returned. No command was approved.'})
  }))track(id)
 }
 return <div className="rmp-card">
  <b>Script a local session</b>
  <Field title="Sample target"><select aria-label="Script target" value={x.id} onChange={e=>{pick(e.target.value);track(null)}}>{list.map(item=><option key={item.id} value={item.id}>{item.title} · {item.tool}</option>)}</select></Field>
  <pre>togle session status {x.id} --json{'\n'}{JSON.stringify({id:x.id,status})}{'\n\n'}togle session message {x.id} --stdin</pre>
  <small>Proposed commands · Preview only. A script cannot approve a prompt.</small><p>{input}</p>
  {msg?<p role="status">Receipt · {deliveryText(msg)} · {msg.id}</p>:pending?<small>Check the active turn, approval or session mode before sending.</small>:<Btn kind="soft" onClick={send}>Simulate message</Btn>}
 </div>
}
