import {accounts,agentPane,appointments,canControlTask,people,states,updateTask,visible} from './model.js'
import {connectionIssues,inboxItems,inspect,roles,serviceAllowed} from './mcp.js'
import {geniAccess,geniHost,hostAccess} from './host-geni.js'
import {sessionVisible} from './session-state.js'
import {goalRunning,releaseSource,stepAvailable,validWatch} from './goal-access.js'
import {jobVisible} from './scheduled-job.js'
import {serviceReady} from './plans.js'

// One reviewed deployment feed for the exact revision behind Maya's request.
// An event can arrive without a running CLI. It never completes a local task.
function deploymentSource(s){
 if(s.viewer==='phone'||s.release.failed||s.release.stopped||s.replies.ship?.length)return null
 const {session}=releaseSource(s,'desk')||{}
 const mail=s.bindings.work.mail
 if(!session||!mail)return null
 return JSON.stringify([mail.source,mail.version,session.id,session.host,session.project,agentPane(session)?.profile,s.release.revision])
}
export function monitorScope(s){
 if(!serviceReady(s)||s.plan.monitor||!s.live[s.release.host]||!inspect(s,'work','mail').ready||geniAccess(s,'desk')!=='online')return null
 return deploymentSource(s)
}
export function startHostedWatch(s,scope){
 if(!scope||scope!==monitorScope(s))return false
 s.plan.monitor={scope,status:'watching'}
 return true
}
const deployments={
 watching:'Watching for a deployment',
 staging:'Staging only',
 production:'Live in production',
 unknown:'Deployment unknown'
}
export function hostedRelease(s){
 const monitor=s.plan?.monitor
 if(!monitor?.scope||!serviceReady(s)||monitor.scope!==deploymentSource(s))return null
 const {status}=monitor
 const {revision}=s.release
 const summary={
  watching:'Waiting for a deployment update for '+revision+'.',
  staging:'The export fix ('+revision+') reached staging only. I’ll hold off on confirming Friday until it reaches production.',
  production:'The deployment log confirms the export fix ('+revision+') is live in production.',
  unknown:'I couldn’t verify the production deployment for '+revision+'. I’ll check again before confirming Friday.'
 }[status]
 return {revision,status,summary,title:deployments[status]}
}
function changedEvidence(s){
 // Recheck draft reviews without cancelling a separate, already valid local watch.
 const watch=s.release.watch
 if(watch?.sourceVersion===s.release.version)watch.sourceVersion++
 s.release.version++
}
export function previewDeployment(s,status){
 const last=hostedRelease(s)
 if(!last||!['staging','production','unknown'].includes(status)||last.status===status)return false
 s.plan.monitor.status=status
 changedEvidence(s)
 return true
}
export function stopHostedWatch(s){
 if(s.viewer==='phone'||!s.plan?.monitor)return false
 if(s.plan.monitor.status!=='watching')changedEvidence(s)
 s.plan.monitor=null
 return true
}

// Each view projects the same requests. Reading mail and opening a terminal never resolve one.
export function releaseState(s,device){
 const {task,session}=releaseSource(s,device)||{}
 if(!session)return null
 const {passed,total,failed,version,checkedAt,revision}=s.release
 const complete=passed===total
 const online=s.live[session.host]&&(device!=='phone'||s.live.phone)
 const plan=s.goals.find(g=>g.release&&goalRunning(g))
 const fixing=!!plan
 const stopped=!!s.release.stopped
 const ready=complete||!failed&&!fixing&&!stopped&&task.status==='working'&&!task.job
 const route=inspect(s,task.account,'mail')
 const available=geniAccess(s,device)==='online'&&route.ready&&serviceAllowed(s,device,route.host,'inboxChat')
 const following=validWatch(s,task,session,route)&&ready&&!complete
 const watching=following&&online
 const summary=passed+' of '+total+' checks passed'
 const deployment=device==='desk'?hostedRelease(s):null
 const text=deployment&&deployment.status!=='watching'?deployment.summary:
  complete?'All '+total+' release checks passed, including the CSV export. This verifies staging. Production still needs confirmation.':
  failed?'The New York CSV export failed its staging check. Please hold off on confirming Friday until the fix is verified.':
  summary+'. I’ll confirm Friday after the last export check.'
 const coordinating=fixing&&online&&stepAvailable(s,plan)
 return {task,session,complete,online,ready,available,watching,following,failed,fixing,stopped,coordinating,version,checkedAt,revision,summary,deployment,reply:'Hi Maya,\n\n'+text+'\n\nAlex'}
}
export function watchRelease(s,device){
 const check=releaseState(s,device)
 const r=inspect(s,'work','mail')
 if(!check?.online||!check.available||!check.ready||check.complete||check.watching||!r.ready||s.replies.ship?.length)return false
 const owner=geniHost(s,device)
 s.release.watch={session:check.session.id,task:check.task.id,sourceVersion:check.version,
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
 s.release.checkedAt='9:15 AM'
 s.release.watch=null
 const answer='All '+s.release.total+' release checks passed, including the CSV export. The release is ready for your review.'
 updateTask(s,check.task.id,{status:'ready',progress:null,answer})
 return true
}
export function mailGroup(s,m,device){
 if(s.handled[m.id])return 'Handled'
 if(s.snoozed[m.id])return 'Later'
 if(s.replies[m.id]?.length||m.id==='launch'&&appointments(s).some(e=>e.source===m.id&&e.invited))return 'Waiting on others'
 if(m.id==='ship'){
  const check=releaseState(s,device)
  if(check?.watching||check?.coordinating||check?.deployment?.status==='watching')return 'Geni is watching'
 }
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
  const state=check?.deployment?' · '+check.deployment.title:check&&!check.online?' · Offline':check?.complete?' · Checks passed':check?.failed?' · Check failed':m.id==='ship'?' · By 3 PM':''
  entries.push({key:'mail-'+m.id,mail:m,title:m.subject,detail:people[m.who].name+' · '+(m.channel?m.channel+' · ':'')+accounts[m.account].name+state})
 }
 for(const t of tasks){
  // The release check is evidence for Maya’s decision. Keep the full result in Tasks.
  if(t.status!=='ready'||t.id==='api'&&s.release.passed===s.release.total&&inbox.some(m=>m.taskId===t.id))continue
  entries.push(taskRow(t))
 }
 return entries
}

export function dependencies(s,host,device){
 const sessions=s.sessions.filter(x=>x.host===host&&sessionVisible(s,device,x))
 const active=sessions.filter(x=>s.tasks.some(t=>t.agent===x.id&&['working','waiting'].includes(t.status)))
 const feeds=[]
 for(const [account,bindings] of Object.entries(s.bindings)){
  for(const [kind,r] of Object.entries(bindings)){
   if(r.host===host&&serviceAllowed(s,device,host,kind==='cal'?'calendar':'inbox'))feeds.push({account,kind,label:accounts[account].name+' '+roles[kind]})
  }
 }
 const routines=s.routines.filter(r=>r.active&&(r.host===host&&jobVisible(s,device,r)||!r.host&&feeds.some(f=>f.account===r.account&&['mail','cal'].includes(f.kind))))
 return {sessions,active,feeds,routines}
}
