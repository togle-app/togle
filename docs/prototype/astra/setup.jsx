import React,{useState} from 'react'
import {accounts,uid} from './model'
import {useDesk,I,Btn,Modal,Field,Toggle,Badge,Dot} from './ui'

export function Provider({id,size=21}){
 return id==='work'?<span aria-hidden="true" className="ms-logo" style={{width:size,height:size}}><i/><i/><i/><i/></span>:<span aria-hidden="true" className="google-logo" style={{fontSize:size*1.15}}>G</span>
}
function SelectAccount({label,select}){
 const {s}=useDesk()
 return <><h3>{label}</h3><p>Choose a sample account for this request.</p>
 {Object.keys(accounts).map(k=><button key={k} className="g-result account-option" onClick={()=>select(k)}><Provider id={k}/><span className="grow"><b>{accounts[k].name} · {accounts[k].provider}</b><small>{accounts[k].address}</small></span><I n="right" s={14}/></button>)}</>
}
const defaults={mail:['Read email','Find messages and suggest replies.'],cal:['Read calendar','Check availability and prepare meetings.']}
export function Connection({entry,append}){
 const {s,show,go,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||'')
 const [declined,setDeclined]=useState(false)
 const [later,setLater]=useState(false)
 const [choice,setChoice]=useState({mail:entry.feature!=='cal',cal:entry.feature!=='mail'})
 const names=Object.keys(accounts)
 if(later)return <><h3>Setup paused</h3><p>You can keep working in Tasks and Agents. Your request is still here.</p><Btn kind="soft" onClick={()=>setLater(false)}>Resume setup</Btn><Btn kind="text" onClick={()=>{setGeni(false);go('tasks')}}>Open Tasks</Btn></>
 if(!id)return <><SelectAccount label="Which account should I use?" select={id=>{setId(id);setDeclined(false)}}/><p className="note"><I n="shield"/>A coding agent sign-in doesn’t give Geni access to your email or calendar.</p><Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn></>
 const a=accounts[id],access=s.access[id]
 const needed=Object.keys(defaults).filter(key=>entry.feature==='both'||key===entry.feature)
 const missing=needed.filter(k=>!access[k])
 const requested=missing.filter(k=>choice[k])
 function next(){
  const intent=entry.resume||'summary'
  const label=({summary:'What needs my attention?',agenda:'Show my agenda',routine:'Set up my morning briefing',schedule:'Find a meeting time',brief:'Prepare me for this meeting',move:'Reschedule this meeting',reply:'Draft a reply'})[intent]||'Continue my request'
  append(entry.intent==='connect'?label:entry.text,{intent,connected:true,account:id,mailId:entry.mailId,eventId:entry.eventId,hint:entry.hint,at:entry.at})
 }
 return <div className="setup">
  <div className="row"><Provider id={id}/><b>{a.provider}</b><span className="grow"/>{!entry.account&&<Btn kind="text" onClick={()=>setId('')}>Switch</Btn>}</div>
  <small>{a.address}</small>
  {!missing.length?<><p>Already connected on your paired devices. You can continue without signing in again.</p><Btn kind="primary" onClick={next}>Continue<I n="arrowRight"/></Btn></>:<>
  <h3>{s.expired&&id==='work'&&missing.includes('cal')?'Restore calendar access':'What should I connect?'}</h3>
  {needed.map(k=><label className="permission" key={k}><input type="checkbox" disabled={access[k]} checked={access[k]||choice[k]} onChange={()=>setChoice({...choice,[k]:!choice[k]})}/><div><b>{defaults[k][0]}</b><small>{access[k]?'Already connected':defaults[k][1]}</small></div></label>)}
  <p className="note"><I n="shield"/>Read access only. You review every email and invitation before sending.</p>
  {declined&&<p className="warning">Access wasn’t granted. You can try again or continue without it.</p>}
  <Btn kind="primary wide-btn" disabled={!requested.length} onClick={()=>show('consent',{account:id,requested,after:next,onDeny:()=>setDeclined(true)})}>Continue with {id==='work'?'Microsoft':'Google'}<I n="arrowRight" s={14}/></Btn>
  <Btn kind="text" onClick={()=>setLater(true)}>Maybe later</Btn></>}
 </div>
}
export function Consent({account,requested,after,onDeny}){
 const {change,close,notify}=useDesk()
 const a=accounts[account]
 function allow(){
  change(d=>{requested.forEach(k=>{d.access[account][k]=true});if(requested.includes('cal')&&account==='work')d.expired=false})
  close()
  if(after)after()
  else notify('Connected '+a.name+' on both previews')
 }
 function decline(){close();onDeny?.();if(!onDeny)notify('No access granted')}
 return <Modal title="Preview sign-in" close={decline} footer={<><Btn onClick={decline}>Cancel</Btn><Btn kind="primary" onClick={allow}>Allow read access</Btn></>}>
 <div className="rows"><div className="row identity"><Provider id={account} size={27}/><div className="grow"><b>{a.provider} · {a.name}</b><small>{a.address}</small></div></div>
 <h3>Let Togle read the following?</h3>
 {requested.map(k=><div key={k} className="row"><I n={k==='mail'?'mail':'calendar2'}/><span>{k==='mail'?'Email in this mailbox':'Events on this calendar'}</span></div>)}
 <p className="note"><I n="lock"/>Only this sample account. No password is needed. You can remove access in Connections.</p>
 </div></Modal>
}
export function RoutinePlan({entry,append}){
 const {s,change,go,notify,navigate,setGeni}=useDesk()
 const [id,setId]=useState(entry.account||Object.keys(accounts).find(k=>s.access[k].mail&&s.access[k].cal)||Object.keys(accounts).find(k=>s.access[k].mail||s.access[k].cal)||'work')
 const existing=s.routines.find(r=>r.id==='brief-'+id)
 const [at,setAt]=useState(entry.at||existing?.at||'08:30')
 const [done,setDone]=useState(false)
 const ready=s.access[id].mail&&s.access[id].cal
 function save(){
  if(!at||!ready)return
  const item={id:'brief-'+id,account:id,title:accounts[id].name+' morning brief',at,when:'Weekdays',active:true}
  change(d=>{d.routines=[item,...d.routines.filter(r=>r.id!==item.id)]})
  setDone(true)
 }
 if(done)return <><h3>Weekdays at {at}</h3><p>Your {accounts[id].name} brief is on the schedule. Both devices see the same routine.</p><Btn kind="soft" onClick={()=>{setGeni(false);go('tasks',null,{taskTab:'scheduled',host:'all',detail:true})}}>View schedule</Btn></>
 return <div className="rows plan">
 <h3>Morning briefing</h3><p>Priority email and the day’s agenda in one private summary. No automatic replies or invites.</p>
 <Field title="Account"><select value={id} onChange={e=>{const k=e.target.value;setId(k);setAt(s.routines.find(r=>r.id==='brief-'+k)?.at||'08:30')}}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name} · {accounts[k].address}</option>)}</select></Field>
 <Field title="Weekdays · Berlin time"><input type="time" value={at} onChange={e=>setAt(e.target.value)}/></Field>
 {!ready?<><p>Connect {accounts[id].name} email and calendar to continue.</p><Btn kind="soft" onClick={()=>append('Connect '+accounts[id].name,{intent:'connect',account:id,feature:'both',resume:'routine',at})}>Review access</Btn></>:<Btn kind="primary" disabled={!at} onClick={save}>{existing?'Update briefing':'Schedule briefing'}</Btn>}
 </div>
}
