import React,{useState} from 'react'
import {checkPlan,currentSource,mailProof,changeIssue,runCheck,signature} from './work-evidence.js'
import {Btn,Field,Modal,ToolMark,useDesk} from './ui'
import {agentPane,profilesFor} from './model.js'

export function Observation({proof,inspect=false}){
 const {go,s}=useDesk()
 if(!proof)return null
 const old=proof.revision!==signature(s,'pc','storefront')
 return <div className="rmp-card check-finding">
  <small>{old?'Earlier check · ':''}{proof.environment} · {proof.revision} · {proof.time}</small>
  <b>{proof.summary}</b>
  {old&&<p role="alert">The checkout changed. This result covers only the earlier revision.</p>}
  {proof.request&&<details className="rmp-info"><summary>Original request</summary><blockquote>{proof.request}</blockquote></details>}
  {inspect&&<Btn kind="text" icon="terminal" onClick={()=>go('agents',proof.session)}>View check</Btn>}
 </div>
}
export function CheckReview({source,profile}){
 const {s,device,close,change,notify}=useDesk()
 const [chosen,pick]=useState(profile),plan=checkPlan(s,device,source,chosen)
 const [initial]=useState(()=>plan&&{key:plan.key,options:plan.profiles.map(p=>[p.id,checkPlan(s,device,source,p.id)?.token])})
 if(!plan||!initial||plan.key!==initial.key||plan.token!==initial.options.find(([id])=>id===chosen)?.[1])
  return <Modal close={close} title="Check unavailable"><p>The message, checkout or profile changed. Review the current source before starting.</p></Modal>
 return <Modal title="Review check" close={close} className="rmp-modal" footer={<>
  <Btn onClick={close}>Cancel</Btn><Btn kind="primary" onClick={()=>{
   if(change(d=>runCheck(d,device,source,chosen,plan.token)))close()
   else notify('No matching check is available. No work started.')
  }}>Run check</Btn></>}>
  <div className="rows"><b>{plan.m?.channel||plan.title} · Work</b>
   <blockquote>{plan.text}</blockquote>
   <small>storefront · {plan.revision} · {s.devices.pc.name}</small>
   <Field title="Reviewer"><span className="row"><ToolMark name={plan.p.tool}/><select aria-label="Check profile" value={chosen} onChange={e=>pick(e.target.value)}>
    {plan.profiles.map(p=><option key={p.id} value={p.id}>{p.tool} · {p.label||p.id}</option>)}
   </select></span></Field>
   <p>Check the {plan.m?'Download button on a 320 px Android emulator':'order total in a 360 px browser'}. Only the excerpt above and this project are in scope. Read only. No external reply.</p>
   <small>Sample run · Uses the selected profile’s allowance in the proposed product.</small>
  </div>
 </Modal>
}
export function CheckAction({m,x}){
 const {s,device,show,change}=useDesk()
 const proof=m?mailProof(s,m,device):x?.proof
 if(proof)return <><Observation proof={proof} inspect/>
  {device==='desk'&&m?.id==='bug-218'&&<details className="rmp-info"><summary>Preview a follow-up</summary>
   <Btn kind="text" onClick={()=>change(d=>changeIssue(d,device,proof))}>Leo changes the request</Btn>
  </details>}</>
 if(m?.id==='bug-218'){
  const prior=s.tasks.find(t=>t.link===m.id&&t.account===m.account)?.proof
  if(prior&&device==='desk')return <><p role="alert" className="warning">The earlier check answers a different request or version. No new check ran.</p>
   <details className="rmp-info"><summary>Earlier result</summary><Observation proof={prior}/></details></>
 }
 if(device!=='desk'||m&&m.id!=='bug-218'||x&&x.id!=='prior-checkout')return m?<p>{m.summary}</p>:null
 const source=m?{mailId:m.id}:{session:x.id}
 const data=currentSource(s,source)
 const p=data&&profilesFor('pc','work',s).find(p=>p.tool===(x?'Claude Code':'Codex')&&p.id!==agentPane(x)?.profile)
 if(!p||!checkPlan(s,device,source,p.id))return null
 return <Btn kind="soft" icon="checkCircle" onClick={()=>show('workCheck',{source,profile:p.id})}>{x?'Have '+p.tool+' check this':'Ask an agent to check'}</Btn>
}
