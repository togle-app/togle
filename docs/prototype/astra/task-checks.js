// The owner verifies the original request and each reply before handing off work.
import {agentPane,canWrite,linkTask,newSession,profilesFor,taskGroup} from './model.js'
import {assistantProfile,geniHost,hostAccess} from './host-geni.js'

export const checkIntervals=[['hourly','Hourly'],['daily','Daily'],['off','Off'],['afterReply','After each reply']]
export const checkLimit=12
export const checkReserve=s=>Math.max(10,s.prefs.shared.reserve||0)
export const checkSettings=(s,host)=>s.taskChecks?.[host]||{version:0,cadence:'hourly',queue:null}

export function queuePosition(s,device,task){
 const queue=s.taskChecks?.[task.host]?.queue
 if(!queue||task.status!=='todo'||task.agent||device==='phone'&&checksAccess(s,device,task.host))return 0
 return 1+queue.items.findIndex(item=>item.id===task.id&&item.stamp===JSON.stringify(task))
}

export function checksAccess(s,device,host){
 if(!s.devices[host]?.shell)return 'This computer is unavailable.'
 if(device==='phone'&&geniHost(s,device)!==host)return 'Choose this computer in Ask Geni to work on its tasks.'
 const access=hostAccess(s,device,host)
 if(access==='offline')return 'Reconnect to '+s.devices[host].name+' to continue.'
 if(access!=='online')return 'Allow Geni on this computer to work on tasks.'
 if(!assistantProfile(s,host))return 'Choose an available Geni profile on this computer.'
 if(device==='phone'&&!s.grants[host]?.checks)return 'Turn on “Allow automatic tasks” for this phone on '+s.devices[host].name+'.'
 if(!canWrite(s,host,device))return 'Check project access and terminal input on '+s.devices[host].name+'.'
 return ''
}
const ownerKey=(s,device,host)=>JSON.stringify([s.assistants[host]?.profile,device,device==='phone'?s.grants[host]?.checksVersion||0:null])
export function checkContext(s,device,host){
 return {host,version:checkSettings(s,host).version,owner:ownerKey(s,device,host)}
}
const taskText=t=>[t.title,t.prompt?.trim()?t.prompt.replace(/\r\n?/g,'\n'):''].filter(Boolean).join('\n\n')
const taskKey=t=>JSON.stringify([t.id,t.host,t.account,t.title,t.prompt,t.link,t.meeting])
// A pending approval covers the current to-do. After dispatch, the group and
// reply are checked separately because a legitimate reply changes the task.
export const checkReference=t=>({id:t.id,key:taskKey(t),stamp:JSON.stringify(t)})

function eligible(t){
 const text=taskText(t)
 if(t.agent||t.status!=='todo'||t.goalId||!text.trim()||text.length>1000)return false
 if(/^\s*[\/!#$:]|[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/u.test(text))return false
 // Deliberately conservative preview of the native host's prompt filter.
 return !/\b(?:inbox|mailbox|(?:check|read|triage|process|my|company|work|urgent|unread)\s+(?:e-?mails?|mail)|password|access[ _-]token|api[ _-]key)\b/i.test(text)
}
export function checkCandidates(s,device,host,account){
 if(checksAccess(s,device,host))return []
 return s.tasks.filter(t=>t.host===host&&t.account===account&&eligible(t))
}
export function checkMeter(s,profile){
 if(!profile||profile.tool!=='Codex')return null
 const provided=s.checkAllowance?.[profile.host]
 if(provided?.profile===profile.id)return provided
 if(profile.account==='work')return {remaining:58,fresh:true}
 if(profile.account==='personal'&&profile.host==='pc')return {remaining:86,fresh:true}
 return null
}
// The host always enforces its reserve. The viewing device may be allowed
// to request work without permission to read that computer’s allowance.
export function checkReading(s,device,host,worker){
 if(device==='phone'&&!s.grants[host]?.usage)return 'Usage private'
 const meter=checkMeter(s,worker)
 const reading=meter?.fresh&&Number.isFinite(meter.remaining)?meter.remaining+'% remaining':'No recent reading'
 return reading+' · '+checkReserve(s)+'% reserve'
}
function matchingTask(s,ref){
 const t=ref&&s.tasks.find(item=>item.id===ref.id)
 return t&&taskKey(t)===ref.key?t:null
}
function workerProblem(s,plan,queued){
 const profile=profilesFor(plan.host,plan.account,s).find(p=>p.id===plan.profile)
 if(!profile||profile.tool!==plan.tool||!plan.project?.trim())return 'Check the computer, account, project and CLI profile.'
 if(s.prefs.shared.worker==='Read only')return 'Geni has read-only access. Review worker access in Settings.'
 if(s.call||s.checksDeferred)return 'Finish the live meeting first. The selected tasks will wait.'
 const meter=checkMeter(s,profile)
 if(queued&&(!meter?.fresh||meter.signedIn===false||meter.subscribed===false||!Number.isFinite(meter.remaining)||meter.remaining>100))return 'I need a recent Codex usage reading before starting multiple tasks.'
 if(meter?.fresh&&meter.remaining<=checkReserve(s))return 'Wait for an allowance above the '+checkReserve(s)+'% reserve.'
 const busy=s.sessions.some(x=>agentPane(x)?.profile===profile.id&&x.host===plan.host&&x.account===plan.account&&
  s.tasks.some(t=>taskGroup(s,t)===x&&['working','waiting'].includes(t.status)))
 return busy?'This agent is busy or waiting for input. Check its session before continuing.':''
}

function batchProblem(s,plan,items){
 if(!Array.isArray(items)||!items.length||items.length>checkLimit||items.some(i=>!i?.id)||new Set(items.map(i=>i.id)).size!==items.length)return 'Choose up to 12 different tasks.'
 if(items.some(i=>{
  const t=matchingTask(s,i)
  return !t||!eligible(t)||t.host!==plan.host||t.account!==plan.account||i.stamp!==JSON.stringify(t)
 }))return 'A selected task changed. Review the list again.'
 return ''
}

export function checksProblem(s,device,plan,action){
 const {host,owner,version,cadence,items=[]}=plan
 const access=checksAccess(s,device,host)
 if(access)return access
 const saved=checkSettings(s,host)
 if(owner!==ownerKey(s,device,host)||version!==saved.version)return 'Your tasks or permissions changed. Ask again to use the latest list.'
 if(!checkIntervals.some(([key])=>key===cadence))return 'That timing is unavailable.'
 if(action==='save')return saved.queue?'I’m still working on your previous request.':''
 if(action==='clear')return saved.queue?'':'There’s no remaining work to stop.'
 if(action==='start'){
  if(saved.queue)return 'I’m already working on your tasks.'
  if(!items.length)return 'Choose at least one task.'
  if(items.length>1&&cadence==='off')return 'Automatic starts are off.'
  return batchProblem(s,plan,items)||workerProblem(s,plan,items.length>1)
 }
 if(action!=='advance'||!saved.queue||saved.cadence==='off'||cadence!==saved.cadence)return 'Nothing else is ready to start.'
 const q=saved.queue
 if(q.owner!==ownerKey(s,q.device,host)||q.host!==host||checksAccess(s,q.device,host))return 'The original computer, profile or phone access changed. Ask again to continue.'
 const changed=batchProblem(s,q,q.items)
 if(changed)return changed
 const previous=matchingTask(s,q.previous)
 const group=taskGroup(s,previous)
 if(!group||group.id!==q.previous.groupId||group.project!==q.project||group.geni||agentPane(group)?.profile!==q.profile||
   agentPane(group)?.type!==q.tool)return 'The previous task or session changed. Ask again to continue.'
 const log=previous.log||[]
 if(previous.job||!['ready','done'].includes(previous.status)||log.length!==q.previous.logSize+2||
  log[q.previous.logSize]?.text!==taskText(previous)||log[q.previous.logSize]?.by!=='me'||log[q.previous.logSize+1]?.by!=='agent'||
  !log[q.previous.logSize+1]?.text?.trim())
  return 'The next task will wait for the agent’s reply to the current task.'
 return workerProblem(s,q,true)
}

export function nextDelivery(s,device,plan,action,groupId){
 if(!groupId||s.sessions.some(x=>x.id===groupId)||!['start','advance'].includes(action)||checksProblem(s,device,plan,action))return null
 const batch=action==='start'?plan:checkSettings(s,plan.host).queue
 const task=matchingTask(s,batch.items[0])
 return task?{taskId:task.id,groupId,text:taskText(task)}:null
}

// Commit once against the exact reviewed version. The caller uses run() with
// the returned session ID so a stale dialog cannot deliver to another agent.
export function applyChecks(s,device,plan,action,groupId){
 if(checksProblem(s,device,plan,action))return false
 const {host,version}=plan
 const old=checkSettings(s,host)
 const next={version:version+1,cadence:action==='advance'?old.cadence:plan.cadence,queue:null}
 if(action==='start'||action==='advance'){
  const delivery=nextDelivery(s,device,plan,action,groupId)
  if(!delivery)return false
  const batch=action==='start'?{...plan,device}:old.queue
  const {account,profile,project,tool,items}=batch
  const task=matchingTask(s,items[0])
  const createGroup=newSession(groupId,task.title,host,tool,account,project,undefined,profile,s)
  if(!createGroup||!linkTask(s,device,{taskId:task.id,groupId,createGroup,profile}))return false
  if(items.length>1)next.queue={
   host,account,profile,project,tool,device:batch.device,owner:batch.owner,
   previous:{id:task.id,key:taskKey(task),groupId,logSize:task.log?.length||0},items:items.slice(1).map(i=>({...i}))
  }
  next.started=task.id
 }
 s.taskChecks={...s.taskChecks,[host]:next}
 return true
}
