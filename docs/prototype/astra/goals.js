// Local, scripted handoffs for Astra. The only "work" is updating the same
// sample tasks and terminal logs that the two workspace previews can inspect.
import {roomById,saveRoom} from './team-chat.js'
import {agentPane,canControlTask,canWrite,linkTask,newSession,profilesFor,taskGroup,updateTask} from './model.js'
import {goalInstruction,goalProblem,goalRunning,goalTask,goalVisible,releaseGoal,releaseSource,stepAvailable} from './goal-access.js'
export {goalInstruction,goalProblem,goalRunning,goalTask,goalVisible,releaseGoal,stepAvailable} from './goal-access.js'
import {releaseState,watchRelease} from './attention.js'
import {inspect,serviceAllowed} from './mcp.js'
import {jobAccess} from './scheduled-job.js'

export const releasePrompt='Fix the CSV export, check the change on staging, then draft an update for Maya.'
export const isReleaseRequest=text=>/\b(friday(?:’s|'s)? release|storefront release|ship (?:on |by )?friday)\b/i.test(text)||
 /\b(csv export|staging|release)\b/i.test(text)&&/\b(maya|friday)\b/i.test(text)

export function goalProfiles(profiles,title){
 // Honor named agents first. The two selectors always have the final say.
 const names=title.toLowerCase().match(/\b(?:claude(?: code)?|codex|antigravity)\b/g)||[]
 const named=[...new Set(names.map(n=>profiles.find(p=>p.tool.toLowerCase().startsWith(n))).filter(Boolean))]
 const reviewerOnly=named.length===1&&/\b(?:review(?:ed)? (?:it )?(?:with|by) (?:claude|codex|antigravity)|(?:claude(?: code)?|codex|antigravity) (?:to )?review)\b/i.test(title)
 const first=reviewerOnly?null:named[0]
 const second=named[reviewerOnly?0:1]
 const writer=first||profiles.find(p=>p.tool==='Claude Code'&&p!==second)||profiles.find(p=>p!==second)
 const reviewer=second||profiles.find(p=>p.tool==='Codex'&&p!==writer)||profiles.find(p=>p!==writer)
 return {writer:writer?.id,reviewer:reviewer?.id}
}

// The checked-fix template is an ordinary two-member team with a separate
// evidence record. An agent's chat reply cannot advance a verified step.
export const checkRoles={implement:'Implementer',review:'Reviewer'}
export function verifiedSpec(plan){
 return {members:['implement','review'],roles:checkRoles,names:checkRoles,levels:{implement:0,review:0},
  preset:plan.preset??'auto',models:plan.models??{},prompts:plan.instructions||{}}
}
export function startVerifiedTeam(s,plan,device){
 const scratch=structuredClone(s)
 const {id,title,host,account,project,writer,reviewer}=plan
 if(!id||goalProblem(s,plan,device)||!plan.name?.trim()||s.goals.some(g=>g.id===id||
    g.host===host&&g.account===account&&g.project===project&&g.title===title.trim()&&!['done','stopped'].includes(g.phase)))return false
 const spec=verifiedSpec(plan)
 const ids=key=>id+'-'+key+'-session'
 const map=f=>Object.fromEntries(spec.members.map(k=>[ids(k),f(k)]))
 const profiles=profilesFor(host,account,s)
 for(const k of spec.members){
  const p=profiles.find(x=>x.id===(k==='implement'?writer:reviewer))
  if(!p||p.needsLogin||p.mail!=='connected'||s.sessions.some(x=>x.id===ids(k)))return false
  const session=newSession(ids(k),checkRoles[k]+' · '+plan.name,host,p.tool,account,project.trim(),undefined,p.id,scratch)
  if(!session)return false
  scratch.sessions.unshift(session)
 }
 const teamId='verified-'+id
 const form={name:plan.name,topic:title,members:spec.members.map(ids),roles:map(k=>checkRoles[k]),levels:map(()=>0),
  reply:ids('implement'),prompts:map(k=>goalInstruction(plan,k)),preset:spec.preset,models:map(k=>spec.models[k])}
 // Only the managing computer creates teams. Existing mobile actions can
 // start a paired check within their grant, without adding a team.
 if(device!=='desk'||!saveRoom(scratch,device,form,teamId))return false
 const team=roomById(scratch,teamId)
 const settings=Object.fromEntries(spec.members.map(k=>[k,team.settings[ids(k)]]))
 if(!startGoal(scratch,{...plan,settings,teamId},device))return false
 team.goalId=id
 Object.assign(s,scratch)
 return true
}

function beginStep(s,g,role){
 const profile=profilesFor(g.host,g.account,s).find(p=>p.id===g[role==='implement'?'writer':'reviewer'])
 if(!profile)return false
 const review=role==='review'
 const title=(review?'Review · ':'Implement · ')+(g.release?'CSV export':g.title)
 const prompt=goalInstruction(g,role)
 const id=g.id+'-'+role
 const groupId=id+'-session'
 if(g.teamId){
  const x=s.sessions.find(a=>a.id===groupId)
  if(!x||x.project!==g.project||x.host!==g.host||x.account!==g.account||agentPane(x)?.profile!==profile.id||x.taskId)return false
 }
 const createGroup=g.teamId?undefined:newSession(groupId,title,g.host,profile.tool,g.account,g.project,undefined,profile.id,s)
 const createTask={id,title,prompt,host:g.host,account:g.account,status:'todo',time:'now',goalId:g.id,role}
 if(!g.teamId&&!createGroup||!linkTask(s,g.device,{taskId:id,groupId,createTask,createGroup,profile:profile.id}))return false
 const task=goalTask(s,g,role)
 const session=taskGroup(s,task)
 agentPane(session).log.push({cmd:prompt,goalId:g.id,...(g.settings?{setting:g.settings[role],team:g.teamId}:{}),lines:[review?'Inspecting the proposed change…':'Working on the local change…']})
 updateTask(s,id,{status:'working',progress:review?'Reviewing the proposed change…':'Preparing a local change…'})
 g.phase=role
 return true
}

export function startGoal(s,plan,device){
 if(!plan.id||s.goals.some(g=>g.id===plan.id)||goalProblem(s,plan,device))return false
 const g={...plan,title:plan.title.trim(),project:plan.project.trim(),device,paused:false,
  ownerProfile:s.assistants[plan.owner].profile,
  instructions:{implement:goalInstruction(plan,'implement'),review:goalInstruction(plan,'review')}}
 if(g.release){
  const {session}=releaseSource(s,device)
  g.mailHost=inspect(s,'work','mail').host
  g.stagingProfile=agentPane(session).profile
  g.stagingProject=session.project
 }
 if(!beginStep(s,g,'implement'))return false
 if(g.release){
  delete s.snoozed.ship
  delete s.handled.ship
 }
 s.goals.unshift(g)
 return true
}

export function advanceGoal(s,id,phase){
 const g=s.goals.find(item=>item.id===id)
 if(g?.phase!==phase||!stepAvailable(s,g))return false
 const task=goalTask(s,g)
 const log=agentPane(taskGroup(s,task)).log.find(row=>row.goalId===g.id)
 const review=phase==='review'
 if(!review&&!beginStep(s,g,'review'))return false
 const answer=g.release?
  (review?'Reviewed b61c0de across all three time zones. No blocking issues found.':'Fixed the New York date boundary in b61c0de. All 18 local export tests passed.'):
  (review?'Reviewed the sample change. It is ready for your decision. Nothing was published.':'Prepared the sample change for independent review. Nothing was published.')
 if(log)log.lines=g.release?[
  ...(review?['git diff 3bf18a2..b61c0de','✓ Tokyo  ✓ Berlin  ✓ New York']:['src/reports/export.ts · report time zone','pnpm test export · 18 passed, 0 failed']),answer
 ]:[answer]
 updateTask(s,task.id,{status:review&&!g.release?'ready':'done',progress:null,answer})
 if(g.release){
  const x=taskGroup(s,task),p=agentPane(x)
  task.report={session:x.id,profile:p.profile,tool:p.type,host:x.host,project:x.project,
   branch:s.release.branch,revision:'b61c0de',checkedAt:'9:15 AM',...(review?{reviewed:true}:{tests:18})}
 }
 if(review){
  g.phase=g.release?'checks':'ready'
  if(g.release){
   s.release.failed=false
   s.release.version++
   s.release.revision=task.report.revision
   delete s.release.reportRevision
   s.release.checkedAt='9:15 AM'
   updateTask(s,'api',{status:'working',answer:null,progress:'47 of 48 checks passed. Rechecking the CSV export on staging…'})
   watchRelease(s,g.device)
  }
 }
 return true
}

export function canControlGoal(s,g,device,action){
 if(!goalVisible(s,g,device)||!canWrite(s,g.host,device))return false
 if(action==='finish'){
  const result=goalTask(s,g,'review')
  const group=taskGroup(s,result)
  return g.phase==='ready'&&result?.status==='ready'&&canControlTask(s,device,result)&&
   group?.id===g.id+'-review-session'&&group.project===g.project&&agentPane(group).profile===g.reviewer
 }
 if(!goalRunning(g))return false
 const task=goalTask(s,g)
 if(task?.status==='working'&&!canControlTask(s,device,task))return false
 if(action==='stop')return true
 if(action==='pause')return !g.paused
 if(action==='resume')return !!g.paused&&stepAvailable(s,{...g,paused:false})&&
  (!g.release||canControlTask(s,device,releaseSource(s,device)?.task))
 return false
}
export function controlGoal(s,id,device,action){
 const g=s.goals.find(item=>item.id===id)
 if(!canControlGoal(s,g,device,action))return false
 if(action==='finish'){
  const result=goalTask(s,g,'review')
  updateTask(s,result.id,{status:'done',before:'ready'})
  g.phase='done'
  return true
 }
 if(action==='stop'){
  const task=goalTask(s,g)
  if(task?.status==='working'&&!task.job){
   const answer='The plan stopped here. No further steps will start.'
   const log=agentPane(taskGroup(s,task))?.log.find(row=>row.goalId===g.id)
   if(log)log.lines=[answer]
   updateTask(s,task.id,{status:'todo',progress:null,answer})
  }
  g.phase='stopped'
  return true
 }
 g.paused=action==='pause'
 return true
}

// A completed handoff is evidence for the next step. Reopening it while the
// plan is running would invalidate that step. Use Stop plan to take over.
export function taskControl(s,device,t,action){
 const current=s.tasks.find(x=>x.id===t?.id)
 if(current?.commandReview?.state==='pending')return false
 if(!canControlTask(s,device,current)||current.host!==t.host||current.account!==t.account||
  current.agent!==t.agent||current.status!==t.status||current.job!==t.job||current.goalId!==t.goalId)return false
 const g=t.goalId?s.goals.find(g=>g.id===t.goalId):t.id==='api'&&releaseGoal(s)
 if(goalRunning(g))return action==='stop'&&goalTask(s,g)===current&&canControlGoal(s,g,device,'stop')
 if(action==='stop')return current.status==='working'
 if(t.id==='api'&&s.release.stopped)return false
 if(current.status==='working')return false
 if(action==='mark'&&t.role==='review'&&g?.phase==='ready')return canControlGoal(s,g,device,'finish')
 return action==='mark'||action==='reply'&&current.host!=='phone'
}
export function changeTask(s,device,t,action){
 if(!taskControl(s,device,t,action))return false
 const g=t.goalId&&s.goals.find(g=>g.id===t.goalId)
 if(action==='stop'){
  if(goalRunning(g))return controlGoal(s,g.id,device,'stop')
  if(t.id==='api'&&!t.job&&!s.release.failed&&s.release.passed<s.release.total){
   const session=releaseSource(s,device)?.session
   if(!session)return false
   s.release.stopped={version:++s.release.version,session:session.id,project:session.project,profile:agentPane(session).profile}
  }
  updateTask(s,t.id,{job:null,progress:null,status:'waiting'})
  const state=s.taskChecks?.[t.host]
  if(state?.automatic?.last===t.id&&state.queue?.previous?.id===t.id){
   state.queue=null
   state.version++
   state.automatic.stopped=true
  }
  if(t.id==='api')s.release.watch=null
  return true
 }
 if(action!=='mark')return false
 if(g?.phase==='ready'&&t.role==='review')return controlGoal(s,g.id,device,'finish')
 const done=t.status==='done'
 if(done&&g?.phase==='done'&&t.role==='review')g.phase='ready'
 updateTask(s,t.id,{status:done?t.before||'todo':'done',before:done?null:t.status})
 return true
}

// A personal phone list is not a computer session. Copy only the reviewed
// title and instructions. The reference stays with the private original.
export function addChecklistTask(s,device,item,source){
 if(!item?.id||!item.title?.trim()||!['work','personal'].includes(item.account)||item.agent||
  item.status!=='todo'||s.tasks.some(t=>t.id===item.id)||!canControlTask(s,device,item))return false
 const {id,title,prompt,account,host}=item
 if(host==='phone'&&(source||account!=='personal'||item.link||item.meeting))return false
 if(source){
  const local=s.tasks.find(t=>t.id===source.id)
  if(device!=='phone'||!canControlTask(s,device,local)||local.host!=='phone'||local.account!=='personal'||
   local.agent||local.copyId||local.title!==source.title||local.prompt!==source.prompt||local.status!==source.status||
   item.link||item.meeting)return false
  local.copyId=id
 }
 const task={id,title:title.trim(),prompt:prompt?.trim()||'',host,account,status:'todo',time:'now'}
 if(item.link)task.link=item.link
 if(item.requestKey)task.requestKey=item.requestKey
 if(item.meeting)task.meeting=item.meeting
 s.tasks.unshift(task)
 return true
}

export function changeRoutine(s,device,reference){
 const r=s.routines.find(r=>r.id===reference?.id)
 if(!r||r.host!==reference.host||r.account!==reference.account||r.active!==reference.active||
  r.when!==reference.when||r.at!==reference.at)return false
 if(r.host){
  if(r.kind==='job'||jobAccess(s,device,r.host))return false
 }else{
  for(const kind of ['mail','cal']){
   const route=inspect(s,r.account,kind)
   if(!route.ready||route.version!==reference.versions?.[kind]||route.version!==r.versions?.[kind]||
    !serviceAllowed(s,device,route.host,kind==='mail'?'inboxChat':'calendar'))return false
  }
 }
 r.active=!r.active
 return true
}

// A meeting follow-up can retain its own checkbox on the existing release
// task, without starting another CLI or copying the private meeting notes.
export function canLinkRecap(s,device,eventId){
 const event=s.recaps[eventId]?.event
 const check=releaseState(s,device)
 return !!(event?.account==='work'&&!event.adhoc&&(event.id==='standup'||event.id==='design'||event.source==='launch')&&
  check&&canControlTask(s,device,check.task)&&canReadRecap(s,device,eventId)&&
  !s.applied['recap-'+eventId]&&!s.tasks.some(t=>t.meeting===eventId)&&!s.release.meetings.includes(eventId))
}
export function canReadRecap(s,device,eventId){
 const recap=s.recaps[eventId]
 if(!recap?.event)return false
 if(recap.event.adhoc)return device==='desk'&&recap.device===device&&recap.event.id===eventId&&
  s.meetingHistory.some(item=>item.id===eventId&&item.device===device)
 const route=inspect(s,recap.event.account,'cal')
 return route.ready&&serviceAllowed(s,device,route.host,'calendar')
}
export function setRecapDone(s,device,eventId,previous,done){
 const recap=s.recaps[eventId]
 if(!canReadRecap(s,device,eventId)||!s.release.meetings.includes(eventId)||!!recap.done!==previous||
  !canControlTask(s,device,releaseSource(s,device)?.task))return false
 recap.done=done
 return true
}
export function linkRecap(s,device,eventId){
 if(!canLinkRecap(s,device,eventId))return false
 s.release.meetings.push(eventId)
 s.applied['recap-'+eventId]='api'
 return true
}
