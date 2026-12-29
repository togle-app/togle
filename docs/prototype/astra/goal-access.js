// The timer, the decision queue and the plan check the same sessions.
// A newer session with the same name cannot take over.
import {answered} from './follow-up.js'
import {agentPane,canControlTask,canWrite,profilesFor,taskGroup,visible} from './model.js'
import {geniAccess,geniHost,hostAccess} from './host-geni.js'
import {inspect,serviceAllowed} from './mcp.js'

export function releaseSource(s,device){
 const task=s.tasks.find(t=>t.id==='api'&&t.link==='ship'&&t.account==='work'&&t.host===s.release.host&&visible(s,device,t.host))
 const session=taskGroup(s,task)
 return session&&{task,session}
}

export function validWatch(s,task,session,route){
 const {watch}=s.release
 return !!(watch&&releaseSource(s,watch.device)?.session===session&&geniAccess(s,watch.device)==='online'&&
  watch.owner===geniHost(s,watch.device)&&watch.ownerProfile===s.assistants[watch.owner]?.profile&&
  watch.version===route.version&&route.ready&&serviceAllowed(s,watch.device,route.host,'inboxChat')&&
  watch.revision===s.release.revision&&watch.sourceVersion===s.release.version&&watch.session===session.id&&watch.task===task.id&&
  watch.profile===agentPane(session)?.profile&&watch.project===session.project&&!answered(s))
}

export const goalRunning=g=>g?.phase==='implement'||g?.phase==='review'
export const releaseGoal=s=>s.goals.find(g=>g.release&&g.phase!=='stopped')
export const goalTask=(s,g,phase=g.phase)=>s.tasks.find(t=>t.goalId===g.id&&t.role===phase)
export const goalVisible=(s,g,device)=>!!g&&visible(s,device,g.host)&&(!g.release||visible(s,device,s.release.host)&&
 serviceAllowed(s,device,g.mailHost||s.bindings.work.mail?.host,'inboxChat'))&&
 (device!=='phone'||s.prefs.shared.signedIn&&s.assistants[g.owner]?.phoneAccess)


// These two reports describe a particular patch. Reopening a task, moving its
// agent, changing the branch or replacing the staging source invalidates the
// comparison. A transcript, display name or count is never used as evidence.
export function repairProof(s,device){
 const g=releaseGoal(s)
 if(!g||g.phase!=='checks'||!goalVisible(s,g,device))return null
 const staging=releaseSource(s,device)?.session
 if(!staging||g.session!==staging.id||g.stagingProject!==staging.project||
    g.stagingProfile!==agentPane(staging)?.profile||g.writer===g.reviewer)return null
 const find=role=>{
  const task=goalTask(s,g,role),x=taskGroup(s,task)
  const report=task?.report
  if(!x||!report||task.status!=='done'||task.job||x.id!==g.id+'-'+role+'-session'||
     x.host!==g.host||x.account!==g.account||x.project!==g.project||
     agentPane(x)?.profile!==g[role==='implement'?'writer':'reviewer']||
     report.session!==x.id||report.profile!==agentPane(x).profile||report.tool!==agentPane(x).type||
     report.project!==g.project||report.host!==x.host||report.branch!==s.release.branch||
     report.revision!==s.release.revision)return null
  return {...report,task:task.id}
 }
 const patch=find('implement'),review=find('review')
 if(!patch?.tests||!review?.reviewed)return null
 return {patch,review}
}

export function goalInstruction(g,role){
 if(g.instructions?.[role]!=null)return g.instructions[role].trim()
 if(g.release)return role==='implement'?
  'Check the New York date boundary in the CSV export. Prepare a local patch and rerun the export tests. Leave the patch for review.':
  'Review the local CSV change for Tokyo, Berlin and New York. Report any issues before the staging recheck.'
 return role==='implement'?'Prepare a local change for “'+g.title.trim()+'”. Leave it for independent review.':
  'Review the proposed changes for “'+g.title.trim()+'”. Check the same revision and report any issues.'
}

export function goalProblem(s,g,device){
 if(!g.title?.trim()||!g.project?.trim())return 'Enter a goal and project folder.'
 if(!goalInstruction(g,'implement')||!goalInstruction(g,'review'))return 'Provide instructions for both agents or restore the suggested text.'
 if(geniAccess(s,device)!=='online'||geniHost(s,device)!==g.owner)return 'Reconnect to the original Geni computer.'
 if(g.ownerProfile&&g.ownerProfile!==s.assistants[g.owner].profile)return 'The Geni profile changed. Switch back or review a new plan.'
 if(s.prefs.shared.worker==='Read only')return 'Geni is set to read only. Review worker access in Settings.'
 if(!goalVisible(s,g,device)||!canWrite(s,g.host,device))return 'Check the project connection and terminal access.'
 const profiles=profilesFor(g.host,g.account,s)
 if(profiles.length<2)return 'This account needs two agent profiles. Choose another computer or account.'
 if(!g.writer||g.writer===g.reviewer||![g.writer,g.reviewer].every(id=>profiles.some(p=>p.id===id)))return 'Choose two different available agent profiles.'
 if(g.release){
  const {task,session}=releaseSource(s,device)||{}
  const {version,passed,total,failed}=s.release
  if(!session||g.host!=='pc'||g.account!=='work'||g.project!=='storefront'||!canControlTask(s,device,task))return 'Check access to the project and staging session.'
  if(g.stagingProfile&&g.stagingProfile!==agentPane(session).profile||g.stagingProject&&g.stagingProject!==session.project)return 'The staging session changed. Review the release again.'
  const mail=inspect(s,'work','mail')
  if(g.version!==version||g.session!==session.id||passed===total||validWatch(s,task,session,mail)||
   s.release.stopped||task.job||(failed?!['waiting','ready'].includes(task.status):task.status!=='working'))return 'The release changed. Check the current result.'
  if(!mail.ready||mail.version!==g.route||!serviceAllowed(s,device,mail.host,'inboxChat')||answered(s)&&!goalRunning(g))return 'The email or its agent changed. Reopen Maya’s request.'
  if(releaseGoal(s)&&releaseGoal(s).id!==g.id)return 'Someone has already started a plan for this release.'
 }
 return ''
}

export function stepAvailable(s,g){
 if(!goalRunning(g)||g.paused||goalProblem(s,g,g.device))return false
 const roles=g.phase==='review'?['implement','review']:['implement']
 return roles.every(role=>{
  const task=goalTask(s,g,role)
  const session=taskGroup(s,task)
  return task?.status===(role===g.phase?'working':'done')&&!task.job&&canControlTask(s,g.device,task)&&
   session?.id===g.id+'-'+role+'-session'&&session.host===g.host&&session.account===g.account&&
   session.project===g.project&&agentPane(session).profile===g[role==='implement'?'writer':'reviewer']&&
   s.profiles.some(p=>p.id===agentPane(session).profile&&p.tool===agentPane(session).type)
 })
}

// Preserve the underlying task state for reconnection while reporting whether
// a previously started step is actually running on the selected computer.
export function taskStatus(s,task){
 if(!task)return 'idle'
 if(!s.live[task.host]&&['working','waiting'].includes(task.status))return 'offline'
 if(task.goalId&&task.status==='working'){
  const g=s.goals.find(item=>item.id===task.goalId)
  if(goalRunning(g)&&!stepAvailable(s,g))return 'paused'
 }
 return task.status
}
