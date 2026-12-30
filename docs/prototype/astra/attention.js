import {threadAnswered,accounts,agentPane,appointments,canControlTask,people,states,updateTask,visible} from './model.js'
import {connectionIssues,inboxItems,inspect,roles,serviceAllowed} from './mcp.js'
import {geniAccess,geniHost,hostAccess} from './host-geni.js'
import {sessionVisible,sessionStatus} from './session-state.js'
import {proofStamp,checkable,checkNotice} from './work-evidence.js'
import {goalRunning,releaseSource,stepAvailable,validWatch} from './goal-access.js'
import {jobVisible} from './scheduled-job.js'
import {stagingReport} from './release-report.js'
import {answered,followDue,reminderDue,threadReminder,newerRequest} from './follow-up.js'

// Read a report through the linked agent on its own host. A different project,
// revision or profile cannot reuse the result. No hosted subscription is involved.
export function evidenceScope(s){
 if(s.viewer==='phone'||s.release.failed||s.release.stopped)return null
 const {task,session}=releaseSource(s,'desk')||{}
 const mail=s.bindings.work.mail
 if(!session||!mail||!canControlTask(s,'desk',task)||!s.live[session.host]||
   !inspect(s,'work','mail').ready||geniAccess(s,'desk')!=='online')return null
 return JSON.stringify([mail.source,mail.version,session.id,session.host,session.project,agentPane(session)?.profile,s.release.branch,s.release.revision])
}
export function deploymentResult(s){
 const result=s.release.deployment
 if(!result?.scope||result.scope!==evidenceScope(s))return null
 const {revision}=s.release
 const {status,reported,checkedAt}=result
 const title={staging:'Staging only',production:'Live in production',unknown:'Deployment unknown',older:'Different revision'}[status]
 const summary={
  staging:'The export fix ('+revision+') reached staging only. Please hold off on confirming Friday.',
  production:'The deployment log confirms the export fix ('+revision+') is live in production.',
  unknown:'I couldn’t verify production for '+revision+'. Please hold off on confirming Friday.',
  older:'The production report covers '+reported+', an earlier revision. We still need confirmation for '+revision+'.'
 }[status]
 return {revision,status,title,summary,reported,checkedAt}
}
// The result selector is an offline preview control. It exercises the same source
// and access checks as the read. Repeated results do not invalidate a review.
export function checkDeployment(s,scope,status='staging'){
 if(!scope||scope!==evidenceScope(s)||!['staging','production','unknown','older'].includes(status))return false
 if(deploymentResult(s)?.status===status)return false
 const reported=status==='older'?'76ccf01':status==='unknown'?null:s.release.revision
 s.release.deployment={scope,status,reported,checkedAt:followDue(s)?'2:45 PM':'9:15 AM'}
 const watch=s.release.watch
 if(watch?.sourceVersion===s.release.version)watch.sourceVersion++
 s.release.version++
 return true
}

// Each view projects the same requests. Reading mail and opening a terminal never resolve one.
export function releaseState(s,device){
 const {task,session}=releaseSource(s,device)||{}
 if(!session)return null
 const {passed,total,failed,version,checkedAt,revision}=s.release
 const {complete,observed,earlier,summary}=stagingReport(s)
 const online=s.live[session.host]&&(device!=='phone'||s.live.phone)
 const plan=s.goals.find(g=>g.release&&goalRunning(g))
 const fixing=!!plan
 const stopped=!!s.release.stopped
 const ready=complete||!earlier&&!failed&&!fixing&&!stopped&&task.status==='working'&&!task.job
 const route=inspect(s,task.account,'mail')
 const available=geniAccess(s,device)==='online'&&route.ready&&serviceAllowed(s,device,route.host,'inboxChat')
 const following=validWatch(s,task,session,route)&&ready&&!complete
 const watching=following&&online
 const deployment=device==='desk'?deploymentResult(s):null
 const text=deployment?deployment.summary:
  earlier?'Staging tested '+observed+'. The current build '+revision+' still needs verification.':
  complete?'All '+total+' release checks passed on staging, including the CSV export. Production is unconfirmed. Please hold off on confirming Friday.':
  failed?'The New York CSV export failed its staging check. Please hold off on confirming Friday until the fix is verified.':
  summary+' on staging. I’ll update you before your 3 PM call. Please hold off on confirming Friday.'
 const coordinating=fixing&&online&&stepAvailable(s,plan)
 return {task,session,complete,observed,earlier,online,ready,available,watching,following,failed,fixing,stopped,coordinating,version,checkedAt,revision,summary,deployment,reply:'Hi Maya,\n\n'+text+'\n\nAlex'}
}
// A brief follows only the release task already selected for this event.
// Use that task's evidence. A calendar match alone never opens a private email.
export function meetingCheck(s,device){
 if(device!=='desk'||s.viewer==='phone')return ''
 const check=releaseState(s,device)
 if(!check)return 'Release evidence is unavailable.'
 const at=check.observed+' at '+check.checkedAt
 if(!check.online)return 'Staging is offline. Last report for '+at+'. A fresh check is needed.'
 if(check.earlier)return 'Staging tested '+at+'. We still need results for '+check.revision+'.'
 if(check.fixing)return 'A fix is in progress. Wait for the staging recheck before confirming Friday.'
 if(check.failed)return 'The New York export failed on staging for '+at+'. Hold off on confirming Friday.'
 if(!check.complete)return check.summary+' on staging for '+at+'. '+(check.stopped?'The remaining check is paused.':'The last export check is pending.')
 return check.summary+' on staging for '+at+'. '+(check.deployment?.summary||'Production is unconfirmed. Hold off on confirming Friday.')
}

export function watchRelease(s,device){
 const check=releaseState(s,device)
 const r=inspect(s,'work','mail')
 if(!check?.online||!check.available||!check.ready||check.complete||check.watching||!r.ready||answered(s))return false
 const owner=geniHost(s,device)
 s.release.watch={session:check.session.id,task:check.task.id,revision:check.revision,sourceVersion:check.version,
  profile:agentPane(check.session).profile,project:check.session.project,version:r.version,device,owner,ownerProfile:s.assistants[owner].profile}
 return true
}
export function canStopWatch(s,device){
 const {watch}=s.release
 const source=releaseSource(s,device)
 return !!(watch&&source?.session.id===watch.session&&hostAccess(s,device,watch.owner)!=='denied'&&
  serviceAllowed(s,device,s.bindings.work.mail?.host,'inboxChat'))
}
export function stopWatch(s,device){
 if(!canStopWatch(s,device))return false
 s.release.watch=null
 return true
}
// Stopping the staging worker also cancels its watch. Resuming that exact
// session never approves a new watch, a draft or a successful result.
export function canResumeRelease(s,device,version){
 const stopped=s.release.stopped
 const {task,session}=releaseSource(s,device)||{}
 return !!(stopped&&version===s.release.version&&version===stopped.version&&
  !s.release.failed&&s.release.passed<s.release.total&&session?.id===stopped.session&&
  session.project===stopped.project&&agentPane(session)?.profile===stopped.profile&&
  !task.job&&['waiting','ready'].includes(task.status)&&canControlTask(s,device,task))
}
export function resumeRelease(s,device,version){
 if(!canResumeRelease(s,device,version))return false
 delete s.release.stopped
 s.release.version++
 updateTask(s,'api',{status:'working',progress:'Checking the final CSV export on staging…'})
 return true
}
export function finishRelease(s,manualDevice){
 const check=releaseState(s,manualDevice||'desk')
 if(!check?.ready||!check.online||check.complete)return false
 if(manualDevice?!canControlTask(s,manualDevice,check.task):!check.watching)return false
 s.release.passed=s.release.total
 s.release.version++
 s.release.checkedAt=followDue(s)?'2:45 PM':'9:15 AM'
 s.release.watch=null
 const answer='All '+s.release.total+' release checks passed, including the CSV export. The release is ready for your review.'
 updateTask(s,check.task.id,{status:'ready',progress:null,answer})
 return true
}
export function checkAttention(s,m){
 const phase=checkNotice(s.checkRuns?.['mail:'+m.id])||s.checkAttention?.[m.id]
 return {question:'Check needs your input',failed:'Check failed',changed:'Check changed',restart:'Check interrupted by restart'}[phase]
}
export function mailGroup(s,m,device){
 if(checkAttention(s,m))return 'Your turn'
 if(newerRequest(s,m)&&!s.handled[m.id]&&!s.snoozed[m.id])return 'Your turn'
 const reminder=threadReminder(s,m)
 if(reminder){
  const changed=reminder.changed??(proofStamp(s,m,device)!==reminder.stamp)
  return changed||reminderDue(s,reminder)?'Your turn':'Follow up'
 }
 if(s.handled[m.id])return 'Handled'
 if(s.snoozed[m.id])return 'Later'
 if(m.id==='ship'&&!m.summaryOnly&&!answered(s)){
  const check=releaseState(s,device)
  if(followDue(s))return 'Your turn'
  if(check?.watching||check?.coordinating)return 'Geni is watching'
  if(s.release.followUp)return !check||!check.online||!check.available||check.complete||check.failed||!check.ready?'Your turn':'Follow up'
 }
 if(threadAnswered(s,m.id)||m.id==='launch'&&appointments(s).some(e=>e.source===m.id&&e.invited))return 'Waiting on others'
 return m.priority?'Your turn':'Worth knowing'
}
export function attention(s,device){
 const entries=[]
 const tasks=s.tasks.filter(t=>visible(s,device,t.host))
 const inbox=inboxItems(s)
 const mail=inbox.filter(m=>mailGroup(s,m,device)==='Your turn')
 const taskRow=t=>({key:'task-'+t.id,task:t,title:t.title,detail:[s.devices[t.host].name,accounts[t.account].name,s.live[t.host]?states[t.status]:'Offline'].join(' · ')})
 const releaseInMail=inbox.some(m=>m.id==='ship'&&m.taskId==='api')
 for(const t of tasks)if(t.status==='waiting'&&!(t.id==='api'&&s.release.failed&&releaseInMail))entries.push(taskRow(t))
 for(const route of connectionIssues(s)){
  const {account,host,kinds,kind,name}=route
  const group=kinds.length>1
  entries.push({key:account+kind,route,title:accounts[account].name+' '+(group?'agent is offline':roles[kind]+' needs attention'),
   detail:[name,s.devices[host].name,...(group?kinds.map(k=>roles[k]):[])].join(' · ')})
 }
 for(const m of mail){
  const check=m.id==='ship'&&releaseState(s,device)
  const state=m.id==='ship'&&followDue(s)?' · Before Maya’s 3 PM call':check?.deployment?' · '+check.deployment.title:check&&!check.online?' · Offline':check?.complete?' · Checks passed':check?.failed?' · Check failed':m.id==='ship'?' · By 3 PM':''
  const reminder=threadReminder(s,m)
  const attention=checkAttention(s,m)
  const label=attention?' · '+attention:newerRequest(s,m)?' · New request':reminder?(reminderDue(s,reminder)?' · Follow up now':' · Check updated'):state
  entries.push({key:'mail-'+m.id,mail:m,title:m.subject,detail:people[m.who].name+' · '+(m.channel?m.channel+' · ':'')+accounts[m.account].name+label})
 }
 for(const t of tasks){
  // The release check is evidence for Maya’s decision. Keep the full result in Tasks.
  if(t.status!=='ready'||inbox.some(m=>!m.summaryOnly&&t.account===m.account&&t.link===m.id&&checkable(m)&&(mail.includes(m)||threadReminder(s,m)||threadAnswered(s,m.id)||s.handled[m.id]||s.snoozed[m.id]))||t.id==='api'&&s.release.passed===s.release.total&&inbox.some(m=>m.taskId===t.id))continue
  entries.push(taskRow(t))
 }
 return entries
}

export function dependencies(s,host,device){
 const sessions=s.sessions.filter(x=>x.host===host&&sessionVisible(s,device,x))
 const active=sessions.filter(x=>!x.closed&&sessionStatus(s,device,x)==='working')
 const feeds=[]
 for(const [account,bindings] of Object.entries(s.bindings)){
  for(const [kind,r] of Object.entries(bindings)){
   if(r.host===host&&serviceAllowed(s,device,host,kind==='cal'?'calendar':'inbox'))feeds.push({account,kind,label:accounts[account].name+' '+roles[kind]})
  }
 }
 const routines=s.routines.filter(r=>r.active&&(r.host===host&&jobVisible(s,device,r)||!r.host&&feeds.some(f=>f.account===r.account&&['mail','cal'].includes(f.kind))))
 return {sessions,active,feeds,routines}
}
