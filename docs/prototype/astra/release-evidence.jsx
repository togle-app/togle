import React,{useState} from 'react'
import {useDesk,I,Btn,Modal,Seg} from './ui'
import {repairProof} from './goal-access.js'
import {localExport,stagingReport} from './release-report.js'
import {releaseState,evidenceScope,checkDeployment} from './attention'
import {answered,dismissReminder,followDue} from './follow-up.js'
import {setReplyDraft} from './release-drafts'
import {visible,agentPane,taskGroup} from './model'

// A compact read-only comparison. The sample local and staging reports have
// different origins. A green local report never proves that staging is current.
export function Evidence({source}){
 const {s,device,close,change,go,notify}=useDesk()
 const [scope]=useState(()=>evidenceScope(s))
 const [stale,showStale]=useState(false)
 const check=releaseState(s,device)
 if(!check||check.session.id!==source||!s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly))return <Modal title="Evidence unavailable" close={close}>
  <p>Review the project and Inbox permissions on the owning computer.</p>
 </Modal>
 const {session,task,complete,revision,online,summary,deployment,checkedAt}=check
 const local=s.tasks.find(t=>t.id==='export'&&visible(s,device,t.host))
 const localSession=taskGroup(s,local)
 const proof=repairProof(s,device)
 const localMatch=revision===localExport.revision
 const production=deployment?.status==='production'
 const available=scope&&scope===evidenceScope(s)&&device==='desk'
 const mismatch=deployment?.status==='older'
 const verify=status=>{
  if(!change(d=>checkDeployment(d,scope,status)))showStale(true)
 }
 const conclusion=!online?'The staging computer is offline.':check.earlier?'Staging checked an earlier build.':check.failed?'The export failed on staging.':
   mismatch?'Production shows an earlier build.':production?'Production verified for '+revision+'.':
   complete?'Staging passed. Production is unconfirmed.':'One staging check is still open.'
 const explain=!online?'Last result at '+checkedAt+'. Reconnect to verify the current build.':
   deployment?deployment.summary:check.failed?'Review the failed check before promising a date.':
   'Wait for evidence that this build reached production before confirming Friday.'
 const draft=()=>{
  if(!s.drafts.ship)change(d=>{if(!d.drafts.ship&&d.release.version===check.version)setReplyDraft(d,'ship',check.reply,check.version)})
  close()
  go('inbox','ship',{detail:true,mailQuery:'',mailbox:'all'})
  notify(s.drafts.ship?'Your existing draft is unchanged.':'Draft ready for review.')
 }
 return <Modal title="Release evidence" close={close} className="evidence-dialog" footer={<>
  <Btn onClick={close}>Done</Btn>
  {online&&check.available&&check.ready&&!answered(s)&&<Btn kind="primary" icon="mail" onClick={draft}>{s.drafts.ship?'Open draft':'Prepare reply'}</Btn>}
 </>}>
  <div className="evidence-summary" aria-live="polite">
   <small><I n="branch" s={15}/> {s.release.branch} · {revision}</small>
   <h3>{conclusion}</h3><p>{explain}</p>
  </div>
  <ol className="evidence-steps">
   {proof&&<>
    <li><I n="checkCircle"/>
     <div><b>Local export · {proof.patch.tests} tests passed</b>
      <small>{proof.patch.tool} · {proof.patch.project} · {s.devices[proof.patch.host].name} · {proof.patch.revision} · {proof.patch.checkedAt}</small>
     </div>
     <Btn icon="arrowNE" label="Open repair task" onClick={()=>go('tasks',proof.patch.task)}/>
    </li>
    <li><I n="checkCircle"/>
     <div><b>Independent review · No blockers</b>
      <small>{proof.review.tool} · {proof.review.project} · {s.devices[proof.review.host].name} · {proof.review.revision} · {proof.review.checkedAt}</small>
     </div>
     <Btn icon="arrowNE" label="Open independent review" onClick={()=>go('tasks',proof.review.task)}/>
    </li>
   </>}
   {!proof&&localSession&&<li>
    <I n={localMatch?'checkCircle':'info'}/>
    <div><b>Local export · {localMatch?'18 tests passed':'Earlier result'}</b>
     <small>{localSession.project} · {s.devices[local.host].name} · {localExport.revision} · {localExport.checkedAt}</small>
     {!localMatch&&<p>These tests cover another build.</p>}
    </div>
    <Btn icon="arrowNE" label="Open local export task" onClick={()=>go('tasks',local.id)}/>
   </li>}
   <li><I n={!online?'offline':complete?'checkCircle':check.failed?'info':'clock'}/>
    <div><b>{online?'Staging':'Last known staging'} · {summary}</b>
     <small>{session.project} · {s.devices[task.host].name} · {check.observed} · {checkedAt}</small>
    </div>
    <Btn icon="terminal" label="Open staging terminal" onClick={()=>go('agents',session.id,{terminalOnly:true})}/>
   </li>
   <li><I n={production?'checkCircle':mismatch?'info':'branch'}/>
    <div><b>Production · {deployment?.title||'Unverified'}</b>
     {deployment?<small>{session.title} · {deployment.reported||'No report'} · {deployment.checkedAt}</small>:
      <small>{device==='phone'?'Review the deployment on the owning computer.':!available?'The linked agent cannot check this build right now.':
        'Ask '+session.title+' to read the deployment for '+revision+' using its existing access.'}</small>}
     {available&&!deployment&&<Btn kind="soft" onClick={()=>verify('staging')}>Check deployment</Btn>}
    </div>
   </li>
  </ol>
  {proof&&localSession&&<details className="sample-evidence"><summary>Earlier tests · {localExport.revision}</summary>
   <p>Storefront passed 18 local tests before the staging failure.</p>
   <Btn kind="text" icon="arrowNE" onClick={()=>go('tasks',local.id)}>Open earlier task</Btn>
  </details>}
  {stale&&<p className="warning" role="alert">The source changed. Reopen the evidence before checking again.</p>}
  <div className="evidence-foot"><I n="shield" s={16}/><span>{agentPane(session)?.type} · {session.title} · Read only. No new connection, deployment or message.</span></div>
  {available&&deployment&&<details className="sample-evidence">
   <summary>Preview another result</summary>
   <div className="row wrap">{[['staging','Staging only'],['older','Earlier build'],['unknown','Unavailable'],['production','Production']].map(([key,title])=>
    <Btn key={key} kind="outline" disabled={deployment.status===key} onClick={()=>verify(key)}>{title}</Btn>)}</div>
  </details>}
 </Modal>
}

export function FollowChoice({on,set}){
 const {s}=useDesk()
 const active=!!s.release.watch
 const due=followDue(s)
 return <section className="follow-choice">
  <div className="row wrap">
   <b className="grow">After sending</b>
   <Seg label="After sending" value={on?'progress':'final'} options={[['progress','Follow up'],['final','Finished']]} set={key=>set(key==='progress')}/>
  </div>
  <small>{on?(due?'Keep this in Today for Maya’s 3 PM call.':'Remind me at 2:45 PM before Maya’s 3 PM call.')+
    (active?' Watching continues.':' No new checks will start.'):
    active?'Finish the follow-up and stop watching. The underlying task continues.':'Close this follow-up without another reminder.'}</small>
 </section>
}
export function Reminder(){
 const {s,change,notify}=useDesk()
 if(!s.release.followUp)return null
 const due=followDue(s)
 return <div className={'commitment row wrap'+(due?' due':'')}>
  <I n="bell" s={15}/><span className="grow">{due?'Update Maya before her 3 PM call':'Follow up by 3 PM · Reminder at 2:45 PM'}</span>
  <Btn kind="text" onClick={()=>{
   if(change(d=>dismissReminder(d)))notify(s.release.watch?'Reminder removed. Watching continues.':'Reminder removed.')
  }}>Dismiss reminder</Btn>
 </div>
}
export function AwayRequest(){
 const {s,device,close,go}=useDesk()
 const check=releaseState(s,device)
 const eligible=check?.available&&check.ready&&!check.complete&&!answered(s)&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)
 return <Modal title="Checks need an awake computer" close={close} footer={<>
   <Btn onClick={close}>Keep editing</Btn>
   {eligible&&<Btn kind="primary" onClick={()=>go('inbox','ship',{monitorRequest:true,mailQuery:'',detail:true})}>Review local check</Btn>}
  </>}>
  <div className="rows">
   <p>Local checks are free. If the computer running your agent sleeps, the check pauses. Geni can continue when it reconnects.</p>
   {eligible?<div className="reviewbox"><b>{check.task.title}</b><small>{s.devices[check.task.host].name} · {check.session.title} · {check.revision}</small></div>:
    <p>Open the relevant task to see which agent can check it.</p>}
   <p className="note"><I n="shield"/>You can run a schedule on your own always-on server. Nothing moves or starts automatically.</p>
  </div>
 </Modal>
}

// Inspect the saved result alongside its task. This view has no edit or publish
// controls and is available only to viewers of the original project session.
export function ChangeReview({session}){
 const {s,device,go,show}=useDesk()
 const [expanded,expand]=useState(false)
 const item=localExport
 if(session?.id!=='store'||session.project!==item.project||session.host!=='pc'||session.taskId!=='export')return null
 const linked=releaseState(s,device)
 const same=linked&&linked.revision===item.revision
 const report=linked&&stagingReport(s)
 const canOpen=linked&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)
 const line=linked&&!linked.online?'Last staging report · '+report.detail:
  linked&&!same?'Local tests cover an earlier build.':linked&&report.earlier?'Staging checked a different build.':
   linked&&linked.failed?'Staging failed.':linked&&report.complete?'Staging passed. Check production separately.':
   linked?'Staging · '+report.summary:'Only this local change is visible here.'
 return <section className="change-review" aria-label="Local export change">
  <button className="change-toggle row" aria-label={expanded?'Hide changes':'Review changes'} aria-expanded={expanded} onClick={()=>expand(!expanded)}>
   <I n="branch" s={17}/><strong className="grow">{expanded?'Hide changes':'Review changes'}</strong>
   <small>1 file · 18 tests passed</small><I n={expanded?'up':'chevron'} s={15}/>
  </button>
  {expanded&&<div className="change-body">
   {device==='desk'&&<Btn kind="soft" icon="branch" onClick={()=>show('builds')}>Compare repositories</Btn>}
   <div className="row wrap change-source"><b>{session.title}</b> · {s.devices[session.host].name} · {item.checkedAt}</div>
   <div className="change-source">{item.project} / {item.branch} · {item.revision} · Local change</div>
   <div className="sample-diff">
    <div>{item.file}</div>
    <code className="before">− {item.before}</code>
    <code className="after">+ {item.after}</code>
   </div>
   <p>Use the date in the report’s time zone. A late-night export in New York now keeps the local day.</p>
   <details>
    <summary>Test results · 18 passed locally</summary>
    {['Tokyo · 00:15 JST','Berlin · 01:30 CEST','New York · 23:45 EDT'].map(sample=>
      <div key={sample} className="row"><I n="checkCircle" s={15}/>{sample}</div>)}
    <small>Three date checks and 15 other export tests passed.</small>
   </details>
   <div className="change-status"><I n="info" s={15}/><span>{line}</span></div>
   <div className="row wrap">
    {canOpen&&<Btn kind="soft" icon="branch" onClick={()=>show('evidence',{source:linked.session.id})}>Review evidence</Btn>}
    <Btn kind="text" icon="terminal" onClick={()=>go('agents',session.id,{terminalOnly:true})}>View test output</Btn>
   </div>
  </div>}
 </section>
}
