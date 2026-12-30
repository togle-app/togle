import React,{useState} from 'react'
import {activeCheck,checkCommand,checkPlan,currentSource,mailProof,changeIssue,startCheck,signature,updateDemo} from './work-evidence.js'
import {Btn,Field,Modal,ToolMark,useDesk} from './ui'
import {agentPane,profilesFor} from './model.js'

export function Observation({proof,inspect=false}){
 const {go,s}=useDesk()
 if(!proof)return null
 const old=proof.revision!==signature(s,'pc',proof.project||'storefront')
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
 const [outcome,simulate]=useState('complete')
 const [initial]=useState(()=>plan&&{key:plan.key,options:plan.profiles.map(p=>[p.id,checkPlan(s,device,source,p.id)?.token])})
 if(!plan||!initial||plan.key!==initial.key||plan.token!==initial.options.find(([id])=>id===chosen)?.[1])
  return <Modal close={close} title="Check unavailable"><p>The message, checkout or profile changed. Review the current source before starting.</p></Modal>
 return <Modal title="Review check" close={close} className="rmp-modal" footer={<>
  <Btn onClick={close}>Cancel</Btn><Btn kind="primary" onClick={()=>{
   if(change(d=>startCheck(d,device,source,chosen,plan.token,outcome)))close()
   else notify('No matching check is available. No work started.')
  }}>Run check</Btn></>}>
  <div className="rows"><b>{plan.m?.channel||plan.title} · Work</b>
   <blockquote>{plan.text}</blockquote>
   <small>{plan.project} · {plan.revision} · {s.devices.pc.name}</small>
   <Field title="Reviewer"><span className="row"><ToolMark name={plan.p.tool}/><select aria-label="Check profile" value={chosen} onChange={e=>pick(e.target.value)}>
    {plan.profiles.map(p=><option key={p.id} value={p.id}>{p.tool} · {p.label||p.id}</option>)}
   </select></span></Field>
   <small>{plan.prior?'Continue in '+plan.prior.title:plan.reuse?'Use '+plan.reuse.title+' and link it to this request':'Start a new '+plan.p.tool+' session'}</small>
   <p>Check the {plan.spec?.claim||'order total in a 360 px browser'}. Only the excerpt above and this project are in scope. Read only. No external reply.</p>
   <details className="rmp-info"><summary>Preview check outcome</summary>
    <Field title="Sample run"><select aria-label="Sample check outcome" value={outcome} onChange={e=>simulate(e.target.value)}>
     <option value="complete">Finish the check</option><option value="question">Ask for input</option><option value="fail">Fail before a result</option>
    </select></Field>
    <small>A real check would use this profile’s allowance.</small>
   </details>
  </div>
 </Modal>
}
export function CheckProgress({run}){
 const {device,change,notify}=useDesk()
 const act=action=>{
  if(!change(d=>checkCommand(d,device,run,action)))notify('The check changed. Review its latest status.')
 }
 const {phase}=run
 const title={running:'Checking…',question:'Your input needed',failed:'Check failed',interrupted:'Check stopped',changed:'Review this request again'}[phase]
 return <div className="rmp-card check-finding">
  <small>{run.name} · {run.revision}</small>
  <b role="status">{title}</b>
  {phase==='running'&&<p>Checking the {run.claim}.</p>}
  {phase==='question'&&<p>Use the {run.claim} for this check?</p>}
  {phase==='failed'&&<p>The test environment didn’t start. There is no result yet.</p>}
  {phase==='interrupted'&&<p>{run.stoppedBy==='restart'?'The restart interrupted this check. ':''}No result was saved. Your draft is still here.</p>}
  {phase==='changed'&&<p>The request, session or build changed. No result was applied.</p>}
  <div className="row">
   {phase==='question'&&<Btn kind="soft" onClick={()=>act('continue')}>Continue check</Btn>}
   {['failed','interrupted'].includes(phase)&&<Btn kind="soft" onClick={()=>act('retry')}>Retry check</Btn>}
   {['running','question'].includes(phase)?<Btn kind="text" onClick={()=>act('stop')}>Stop check</Btn>:
    <Btn kind="text" onClick={()=>act('dismiss')}>{phase==='changed'?'Show current request':'Dismiss'}</Btn>}
  </div>
 </div>
}
export function CheckAction({m,x}){
 const {s,device,show,change}=useDesk()
 const proof=m?mailProof(s,m,device):x?.proof
 const history=m&&s.tasks.find(t=>t.link===m.id&&t.account===m.account)
 const prior=history?.proof
 const source=m?{mailId:m.id}:{session:x.id}
 const run=activeCheck(s,source)
 if(device==='desk'&&run)return <CheckProgress run={run}/>
 if(device==='phone'&&m&&s.checkAttention?.[m.id])return <p role="status">{{
  running:'Check in progress.',question:'The check needs your input.',failed:'Check failed.',
  changed:'The request or build changed.',interrupted:'Check stopped.',restart:'The restart interrupted this check.'
 }[s.checkAttention[m.id]]} Open the check on your computer.</p>
 if(proof)return <><Observation proof={proof} inspect/>
  {device==='desk'&&history?.earlierProofs?.length>0&&<details className="rmp-info"><summary>Earlier result</summary><Observation proof={history.earlierProofs.at(-1)}/></details>}
  {device==='desk'&&m?.id==='chat-launch'&&proof.revision==='3bf18a2'&&<details className="rmp-info"><summary>Preview a new build</summary>
   <Btn kind="text" onClick={()=>change(d=>updateDemo(d,device,proof))}>Change the demo build</Btn>
  </details>}
  {device==='desk'&&m?.id==='bug-218'&&<details className="rmp-info"><summary>Preview a follow-up</summary>
   <Btn kind="text" onClick={()=>change(d=>changeIssue(d,device,proof))}>Leo changes the request</Btn>
  </details>}</>
 if(device!=='desk'||m&&m.id==='csv'||x&&x.id!=='prior-checkout')return m?<p>{m.summary}</p>:null
 const data=currentSource(s,source)
 const profiles=data?profilesFor('pc','work',s).filter(p=>checkPlan(s,device,source,p.id)):[]
 const p=profiles.find(p=>p.tool===(x?'Claude Code':'Codex'))||profiles[0]
 return <>{prior?<><p role="alert" className="warning">The earlier check answers a different request or version. No new check ran.</p>
   <details className="rmp-info"><summary>Earlier result</summary><Observation proof={prior}/></details></>:m&&<p>{m.summary}</p>}
   {p&&<Btn kind="soft" icon="checkCircle" onClick={()=>show('workCheck',{source,profile:p.id})}>{x?'Have '+p.tool+' check this':prior?'Check again':'Ask an agent to check'}</Btn>}</>
}
