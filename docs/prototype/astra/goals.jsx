import {StagingRequest} from './staging-request.jsx'
import {repairProof} from './goal-access.js'
import {answered,followDue} from './follow-up.js'
import React,{useState} from 'react'
import {computers,accounts,canWrite,agentPane,profilesFor,uid,visible,taskGroup} from './model.js'
import {geniHost} from './host-geni.js'
import {grantProof} from './access.js'
import {canStopWatch,releaseState,stopWatch,watchRelease} from './attention.js'
import {setReplyDraft} from './release-drafts.js'
import {canControlGoal,canLinkRecap,controlGoal,goalInstruction,goalProblem,goalProfiles,goalRunning,goalTask,goalVisible,linkRecap,releaseGoal,releasePrompt,startGoal,stepAvailable} from './goals.js'
import {Btn,Field,GeniPage,Host,I,Modal,Orb,Status,ToolMark,useDesk} from './ui'

const roleName=(s,g,role)=>s.profiles.find(p=>p.id===g[role==='implement'?'writer':'reviewer'])?.tool||'Agent'
const roleTitle=role=>role==='implement'?'Implementation':'Review'

function Role({title,value,options,choose}){
 const current=options.find(p=>p.id===value)
 return <Field title={title}><span className="profile-field">
  {current&&<ToolMark name={current.tool}/>}
  <select aria-label={title} value={current?value:''} title={current?.id} onChange={e=>choose(e.target.value)}>
   {!current&&<option value="">Choose a profile</option>}
   {options.map(p=><option key={p.id} value={p.id}>{p.tool}{options.some(x=>x!==p&&x.tool===p.tool)&&' · '+p.id}</option>)}
  </select>
 </span></Field>
}

export function GoalPlanner({text='',release=false,account:initialAccount='work',draftKey}){
 const {s,device,change,close,go,setGeni,setPlan,notify,locations}=useDesk()
 const allowed=computers(s).filter(h=>visible(s,device,h))
 const check=releaseState(s,device)
 const [linked,setLinked]=useState(release)
 const [title,setTitle]=useState(text||(release?releasePrompt:''))
 // Pick a capable computer only before review or when the user switches accounts.
 // Never silently move an approved project when a computer goes offline.
 function chooseHost(account,preferred){
  const writable=allowed.filter(h=>canWrite(s,h,device))
  const ready=writable.filter(h=>profilesFor(h,account,s).length>=2)
  return ready.includes(preferred)?preferred:ready[0]||writable[0]||allowed[0]||'pc'
 }
 const [host,setHost]=useState(()=>release?'pc':chooseHost(initialAccount,geniHost(s,device)))
 const [account,setAccount]=useState(release?'work':initialAccount)
 const [folder,setFolder]=useState(release?'storefront':null)
 const [roles,setRoles]=useState({})
 const [expanded,expand]=useState(false)
 const [instructions,setInstructions]=useState({})
 const [grants]=useState(()=>Object.fromEntries(computers(s).map(h=>[h,{
  project:grantProof(s,device,h),geni:grantProof(s,device,h,'geni'),inbox:grantProof(s,device,h,'inbox')
 }])))
 const [context]=useState(()=>({id:uid(),owner:geniHost(s,device),ownerProfile:s.assistants[geniHost(s,device)].profile,
  stagingProfile:agentPane(check?.session)?.profile,stagingProject:check?.session.project,mailHost:s.access.work.mail?.host,
  version:check?.version,session:check?.session.id,route:s.access.work.mail?.version}))
 const profiles=profilesFor(host,account,s)
 const defaults=goalProfiles(profiles,title)
 const writer=roles.writer??defaults.writer
 const reviewer=roles.reviewer??defaults.reviewer
 const project=folder??locations.find(p=>p.host===host&&p.account===account)?.folder??s.sessions.find(x=>x.host===host&&x.account===account)?.project??'workspace'
 const g={...context,host,account,title,project,writer,reviewer,release:linked,instructions}
 const authorized=state=>grants[host]?.project===grantProof(state,device,host)&&
  grants[g.owner]?.geni===grantProof(state,device,g.owner,'geni')&&
  (!linked||grants[state.release.host]?.project===grantProof(state,device,state.release.host)&&grants[g.mailHost]?.inbox===grantProof(state,device,g.mailHost,'inbox'))
 if(!authorized(s)||linked&&device==='phone'&&!s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)){
  return <Modal title="Review unavailable" close={close}><p role="alert">The computer or its permissions changed. Reopen the goal to review it with current access.</p></Modal>
 }
 const problem=goalProblem(s,g,device)
 const example=check&&s.access.work.mail&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)&&!answered(s)&&!check.complete&&!releaseGoal(s)&&!check.watching
 function start(){
  if(problem)return
  const accepted=change(d=>{
   if(!authorized(d)||!startGoal(d,g,device))return false
   if(draftKey)delete d.drafts[draftKey]
   return true
  })
  if(!accepted){notify('The plan changed. Reopen it to review again.');return}
  go('today')
  setPlan(false)
  setGeni(false)
  notify('Plan started in preview')
 }
 return <Modal className="goal-dialog" title="Review goal" close={close} footer={<>
  <Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!!problem} onClick={start}>Start plan <I n="arrowRight" s={15}/></Btn>
 </>}>
  <div className="rows goal-form">
   <Field title={linked?'Release goal':'What should Geni do?'}><textarea data-start readOnly={linked} rows={2} maxLength={440} value={title} onChange={e=>setTitle(e.target.value)} placeholder="For example, fix the checkout layout and review the changes."/></Field>
   {linked?<div className="row source-pill"><I n="mail"/><span className="grow">Maya’s Friday release · Work</span><Btn kind="quiet" onClick={()=>setLinked(false)}>Unlink</Btn></div>:
    !title&&example?<Btn className="goal-example" kind="soft" icon="geniSpark" onClick={()=>{setTitle(releasePrompt);setLinked(true);setRoles({});setInstructions({});setAccount('work');setHost('pc');setFolder('storefront')}}>Try the Friday release</Btn>:null}
   <div className="goal-scope">
    <div><I n="folder"/><span><b>{project.trim()||'Choose a project'}</b> · {accounts[account].name} · {s.devices[host].name}</span></div>
    {[['Implement',writer],['Review',reviewer]].map(([name,id])=>{
     const p=profiles.find(p=>p.id===id)
     return <div key={name}><ToolMark name={p?.tool}/><span>{name} · <b>{p?.tool||'Choose a profile'}</b> {p&&(p.label||id)}</span></div>
    })}
    {linked&&<div><I n="branch"/><span>Staging · {context.stagingProject} · {s.devices[s.release.host].name}</span></div>}
   </div>
   <div className="goal-agreement"><I n="shield" s={18}/><div><b>Geni will coordinate the work and review</b>
    <p>{linked?'After review, Geni will recheck staging and draft a reply to Maya. Only you can send it.':'You’ll see the change and an independent review before you mark the goal done.'}</p>
    <small>These profiles use their own allowances. Nothing is published in this preview.</small></div></div>
   <details className="goal-customize"><summary>Customize plan{Object.keys(instructions).length?' · Instructions edited':''}</summary>
   <div className="rows">
   {!linked&&<>
    <div className="goal-pair">
     <Field title="Computer"><select value={host} onChange={e=>{setHost(e.target.value);setFolder(null);setRoles({})}}>{allowed.map(h=><option value={h} key={h}>{s.devices[h].name}</option>)}</select></Field>
     <Field title="Account"><select value={account} onChange={e=>{setAccount(e.target.value);setHost(chooseHost(e.target.value,host));setFolder(null);setRoles({})}}>{Object.keys(accounts).map(id=><option value={id} key={id}>{accounts[id].name}</option>)}</select></Field>
    </div>
    <Field title="Project folder"><input value={project} onChange={e=>setFolder(e.target.value)} maxLength={180}/></Field>
   </>}
   <div className="goal-pair">
    <Role title="1 · Implement" options={profiles} value={writer||''} choose={id=>setRoles({writer:id,reviewer:id===reviewer?writer:reviewer})}/>
    <Role title="2 · Review" options={profiles} value={reviewer||''} choose={id=>setRoles({writer:id===writer?reviewer:writer,reviewer:id})}/>
   </div>
   <div className="goal-instructions">
    <button aria-expanded={expanded} onClick={()=>expand(!expanded)}><I n={expanded?'chevron':'right'} s={14}/>Agent instructions{Object.keys(instructions).length?' · Edited':''}</button>
    {expanded&&<div className="rows">
     {['implement','review'].map(role=><Field key={role} title={roleTitle(role)+' · '+roleName(s,g,role)}>
      <textarea aria-label={roleTitle(role)+' instructions'} value={instructions[role]??goalInstruction(g,role)} maxLength={800} rows={3}
       onChange={e=>setInstructions({...instructions,[role]:e.target.value})}/>
     </Field>)}
     <Btn kind="text" onClick={()=>setInstructions({})} disabled={!Object.keys(instructions).length}>Restore suggested text</Btn>
    </div>}
   </div>
   </div>
   </details>
   {title.trim()&&problem&&<p className="warning" role="status">{problem}</p>}
  </div>
 </Modal>
}

// One set of actions serves Today and the detailed progress view.
function GoalActions({g,check,detail=false,onDone}){
 const {s,device,change,show,close:closeDialog,go,notify}=useDesk()
 const close=onDone||closeDialog
 const control=action=>change(d=>controlGoal(d,g.id,device,action))
 const canControl=action=>canControlGoal(s,g,device,action)
 const openTask=()=>go('tasks',check.task.id)
 const release=!!check
 const watch=()=>{change(d=>watchRelease(d,device));if(detail)close()}
 const stop=()=>change(d=>stopWatch(d,device))
 function review(){
  const text=s.drafts.ship||check.reply
  if(!s.drafts.ship)change(d=>setReplyDraft(d,'ship',text,check.version))
  show('send',{account:'work',mailId:'ship',text})
 }
 const details=()=>show('goalDetails',{id:g?.id,release})
 const email=s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)
 const detailsButton=!detail&&<Btn kind="text" onClick={details}>View plan<I n="arrowRight" s={14}/></Btn>
 if(g?.phase==='stopped')return <Btn onClick={close}>Close</Btn>
 if(goalRunning(g))return <>
  {detail&&<Btn kind="quiet" disabled={!canControl('stop')} onClick={()=>{control('stop');close()}}>Stop plan</Btn>}
  {!s.live[g.owner]||!s.live[g.host]||check&&!check.online?<Btn kind="soft" icon="offline" onClick={()=>show('settings',{tab:'devices',host:!s.live[g.owner]?g.owner:!s.live[g.host]?g.host:check.session.host})}>Reconnect</Btn>:
   <Btn kind="outline" disabled={!canControl(g.paused?'resume':'pause')} onClick={()=>control(g.paused?'resume':'pause')}>{g.paused?'Resume':'Pause'}</Btn>}
  {detailsButton}
 </>
 if(release){
  if(followDue(s)&&email&&!check.complete)return <>
   <Btn kind="primary" icon="mail" onClick={()=>go('inbox','ship',{mailbox:'all',detail:true})}>Update Maya</Btn>{detailsButton}
  </>
  if(!check.online)return <>
   <Btn kind="soft" icon="offline" onClick={()=>show('settings',{tab:'devices',host:check.session.host})}>Reconnect</Btn>
   {check.following&&<Btn kind="quiet" disabled={!canStopWatch(s,device)} onClick={stop}>Stop watching</Btn>}{detailsButton}
  </>
  if(check.complete)return <>
   {check.available&&email&&!answered(s)?<Btn kind="primary" icon="mail" onClick={review}>Review reply</Btn>:<Btn kind="soft" onClick={openTask}>Open task</Btn>}
   {detailsButton}
  </>
  if(check.fixing||!check.available)return <Btn kind="outline" onClick={openTask}>Open task</Btn>
  if(check.failed)return <>
   <Btn kind="primary" icon="branch" onClick={()=>show('planGoal',{release:true})}>Plan a fix</Btn>{detailsButton}
  </>
  if(!check.ready||!email||answered(s))return <><Btn kind="outline" onClick={openTask}>Open task</Btn>{detailsButton}</>
  return <>
   {check.watching?<Btn kind="outline" disabled={!canStopWatch(s,device)} onClick={stop}>Stop watching</Btn>:<Btn kind="primary" icon="bell" onClick={watch}>Watch checks</Btn>}
   {detailsButton}
  </>
 }
 if(g.phase==='ready')return detail?
  <Btn kind="primary" disabled={!canControl('finish')} onClick={()=>{control('finish');close();notify('Goal completed')}}>Mark goal done</Btn>:
  <Btn kind="primary" onClick={details}>Review result</Btn>
 return detail?<Btn onClick={close}>Close</Btn>:detailsButton
}

function describe(s,g,check,device){
 if(goalRunning(g)){
  if(check&&!check.online)return {state:'waiting',label:'Plan paused',body:s.devices[check.task.host].name+' is offline. Reconnect to continue the release plan.'}
  const active=stepAvailable(s,g)
  return {state:active?'working':'waiting',label:active?'Geni is coordinating':'Plan paused',
   body:active?g.phase==='implement'?'Preparing the change. An independent review comes next.':'Reviewing the proposed change before returning it to you.':
    g.paused?'You paused this plan. Resume when you’re ready.':goalProblem(s,g,g.device)||'The linked session changed. Check the task before continuing.'}
 }
 if(g?.phase==='stopped')return {state:'waiting',label:'Stopped',body:'The plan stopped. No further steps will run.'}
 if(!check)return {state:'ready',label:g.phase==='ready'?'Ready for review':'Completed',body:goalTask(s,g,'review')?.answer}
 if(followDue(s)&&!check.complete)return {state:'waiting',label:'Follow up now · 2:45 PM',body:'Maya’s customer call is at 3 PM. '+(check.online?check.summary+'. Production is unverified.':'Last result at '+check.checkedAt+' · '+check.summary+'. The staging computer is offline.')}
 if(!check.online)return {state:'waiting',label:s.devices[check.task.host].name+' offline',body:'Last result at '+check.checkedAt+' · '+check.summary+'. '+(check.following?'Watching will resume on reconnect.':'Reconnect to verify the release.')}
 if(!check.available&&!answered(s))return {state:'waiting',label:'Check access',body:check.summary+'. Reconnect Geni and Work email to prepare the reply.'}
 if(check.complete){
  const proof=g&&repairProof(s,device)
  const review=proof?proof.patch.tool+' fixed the export. '+proof.review.tool+' reviewed '+proof.review.revision+'. ':''
  const decision=check.deployment?.status==='production'?'Production is verified.':check.deployment?.status==='older'?'Production still shows an earlier build.':'Production is unconfirmed.'
  return {state:'ready',label:answered(s)?'Update sent':'Ready for review',body:answered(s)?'All 48 staging checks passed. The preview reply is in Sent.':review+'All 48 staging checks passed. '+decision+' Review the update for Maya before her 3 PM call.'}
 }
 if(check.fixing)return {state:'waiting',label:'Repair in progress',body:'Open the plan on the computer that started the repair.'}
 if(check.failed)return {state:'waiting',label:'Check failed',body:'The New York export failed on staging. I can have it fixed, reviewed and retested before Maya’s 3 PM call.'}
 if(check.earlier)return {state:'waiting',label:'Earlier build',body:'Staging tested '+check.observed+'. We need results for '+check.revision+' before confirming Friday.'}
 if(!check.ready)return {state:'waiting',label:'Checks paused',body:'The release task stopped. Review the task before confirming Friday.'}
 if(s.release.followUp)return {state:check.watching?'working':'waiting',label:check.watching?'Watching staging':'Follow up at 2:45 PM',body:'You promised Maya an update before her 3 PM call. '+(check.watching?'I’ll flag the result here or remind you at 2:45 PM.':'The reminder is set. No automatic checks are running.')}
 if(check.watching)return {state:'working',label:'Geni is following',body:'I’ll draft Maya’s reply when the last check passes. You decide when to send it.'}
 return {state:'suggest',label:'Suggested by Geni',body:'I can watch the last export check and draft a reply before Maya’s 3 PM call.'}
}

export function GoalCard({g,check}){
 const {s,show,go,device}=useDesk()
 const {state,label,body}=describe(s,g,check,device)
 const title=check?'Can we ship on Friday?':g.title
 const open=()=>show('goalDetails',{id:g?.id,release:!!check})
 const working=goalRunning(g)
 return <article className={'follow-card '+state+(check?.watching?' following':'')} aria-label={title}>
  <div className="row follow-label">{state==='suggest'?<I n="geniSpark" s={16}/>:<Status iconOnly value={state}/>}<b>{label}</b><span className="grow"/>
   {check&&s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)?<button className="entry-link" aria-label="Open email" onClick={()=>go('inbox','ship',{mailbox:s.snoozed.ship?'later':'all',detail:true})}><I n="mail" s={14}/>Maya Chen<I n="arrowNE" s={13}/></button>:<small><Host id={g?.host||check.session.host}/></small>}
  </div>
  <button className="follow-title" onClick={open}>{title}</button>
  <p aria-live="polite">{body}</p>
  <div className="row follow-bottom">
   <div className="row wrap goal-actions"><GoalActions g={g} check={check}/></div>
   {!working&&check&&<button className="check-proof" onClick={()=>go('agents',check.session.id,{terminalOnly:true})} title="Open staging checks" aria-label={check.summary+' · View staging terminal'}>
    <span className="proof-meter"><span style={{width:(100*s.release.passed/s.release.total)+'%'}}/></span>{s.release.passed}/{s.release.total} checks<I n="arrowNE" s={13}/></button>}
  </div>
 </article>
}

function Step({icon,title,detail,state,onClick}){
 return <li className={'plan-step '+state}><span className="step-mark">{state==='done'?<I n="check"/>:state==='working'?<Status value="working" iconOnly/>:<I n={icon}/>}</span>
 <button disabled={!onClick} onClick={onClick}><span className="grow"><b>{title}</b><small>{detail}</small></span>{onClick&&<I n="arrowNE" s={15}/>}</button></li>
}

export function GoalDetails({id,release,back}){
 const {s,device,go,show,close:closeDialog,setGeni}=useDesk()
 const showEvidence=source=>show('evidence',{source})
 const Frame=back?GeniPage:Modal
 const close=back||closeDialog
 const goal=id?s.goals.find(x=>x.id===id):releaseGoal(s)
 const g=goalVisible(s,goal,device)?goal:null
 const check=(release||g?.release)&&releaseState(s,device)
 if(!g&&!check||id&&!g||g?.release&&!check&&!goalRunning(g))return <Frame title="Plan unavailable" close={close}><p>Check your project access and open the plan again.</p></Frame>
 const {label,body}=describe(s,g,check,device)
 const local=s.tasks.find(t=>t.id==='export'&&visible(s,device,t.host))
 const email=s.inbox.find(m=>m.id==='ship'&&!m.summaryOnly)
 const stagingState=!check||!check.online?'waiting':check.complete?'done':goalRunning(g)?'queued':check.failed||!check.ready?'waiting':'working'
 return <Frame title={check?'Friday release':'Goal progress'} close={close} className="goal-dialog"
  footer={<GoalActions g={g} check={check} detail onDone={back?()=>setGeni(false):close}/>}>
  <div className="row plan-overline"><Orb/>{label}</div>
  <h3 className="plan-heading">{g?.title||'Confirm the Storefront release before Maya’s call'}</h3>
  <p className="plan-summary" aria-live="polite">{body}</p>
  <ol className="plan-steps">
   {check&&local&&!repairProof(s,device)&&<Step icon="tasks" state="done" title={s.release.revision==='3bf18a2'&&!g?'Local export tests':'Earlier local tests'} detail={'18 passed · '+s.devices[local.host].name+' · 3bf18a2'} onClick={()=>go('tasks',local.id)}/>}
   {g&&['implement','review'].map(role=>{
    const t=goalTask(s,g,role),session=taskGroup(s,t)
    const state=!t?'queued':t.status==='working'&&!stepAvailable(s,g)?'waiting':t.status==='ready'?'done':t.status
    return <Step key={role} icon="terminal" state={state} title={roleTitle(role)+' · '+roleName(s,g,role)}
     detail={(t?.answer||t?.progress||(g.phase==='stopped'?'Stopped':'Waiting for implementation'))+' · '+s.devices[g.host].name}
     onClick={session?()=>go('tasks',t.id):undefined}/>
   })}
   {check&&<Step icon={check.online?'bolt':'offline'} state={stagingState} title={'Staging checks · '+s.devices[check.task.host].name}
    detail={check.summary+' · '+check.observed+' · '+(check.online?'View terminal':'Offline · '+check.checkedAt)} onClick={()=>go('agents',check.session.id,{terminalOnly:true})}/>}
   {check&&s.release.meetings.map(id=>s.recaps[id]&&s.events.some(e=>e.id===id)&&<Step key={id} icon="calendar2" state={s.recaps[id].done?'done':'queued'}
    title={s.recaps[id].action} detail={s.recaps[id].event.title+' · '+(s.recaps[id].done?'Confirmed':'Open follow-up')} onClick={()=>go('tasks',check.task.id)}/>)}
   {check&&email&&<Step icon="mail" state={answered(s)?'done':check.complete?'ready':'queued'} title="Update Maya" detail={answered(s)?'Sent in preview':check.complete?'Awaiting your approval · Work email':'Draft only after staging passes · Work email'} onClick={()=>go('inbox','ship',{mailbox:s.snoozed.ship?'later':'all',detail:true})}/>}
  </ol>
  {check&&<div className="row wrap plan-sources">
   <Btn kind="soft" icon="tasks" onClick={()=>go('tasks',check.task.id)}>Release task</Btn>
   {email&&<Btn kind="text" icon="branch" onClick={()=>showEvidence(check.session.id)}>Review evidence</Btn>}
   {email&&<Btn kind="text" icon="mail" onClick={()=>go('inbox','ship',{mailbox:s.snoozed.ship?'later':'all',detail:true})}>Open email</Btn>}
   {s.release.meetings.map(e=>s.recaps[e]&&s.events.some(x=>x.id===e)&&<Btn key={e} kind="text" icon="calendar2" onClick={()=>go('meetings',e)}>{s.recaps[e].event.title}</Btn>)}
  </div>}
 </Frame>
}

export function RecapActions({recap}){
 const {s,device,go,change,show}=useDesk()
 const e=recap.event
 const id='recap-'+e.id
 const task=s.tasks.find(t=>(t.meeting===e.id||t.id===s.applied[id])&&visible(s,device,t.host))
 if(task)return <div className="row wrap">{task.id==='api'&&<StagingRequest id={e.id}/>}<Btn kind="soft" icon="tasks" onClick={()=>go('tasks',task.id)}>{task.id==='api'?'Open release task':'Open task'}</Btn></div>
 if(s.applied[id]&&s.applied[id]!=='dismissed')return <small>Linked task unavailable on this device.</small>
 return <div className="row wrap">
  <StagingRequest id={e.id}/>
  {canLinkRecap(s,device,e.id)&&<Btn kind="soft" icon="link" onClick={()=>{change(d=>linkRecap(d,device,e.id));go('tasks','api')}}>Link to Friday release</Btn>}
  <Btn kind="text" icon="addTask" onClick={()=>show('newTask',{suggestion:{id,title:recap.action,account:e.account,meeting:e.id}})}>Add to Tasks</Btn>
 </div>
}
