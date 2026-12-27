// Sessions are ordinary CLI or shell workspaces. Rooms refer to them by id.
import {agentPane,canWrite,profilesFor,taskGroup,uid,visible} from './model.js'
import {hostAccess} from './host-geni.js'
import {goalVisible,releaseGoal,taskStatus} from './goal-access.js'

export const sessionById=(s,id)=>s.sessions.find(x=>x.id===id)
export const sessionVisible=(s,device,x)=>!!x&&visible(s,device,x.host)
export const agentReady=(s,x)=>!!x&&!!agentPane(x)&&profilesFor(x.host,x.account,s).some(p=>p.id===agentPane(x).profile&&p.tool===agentPane(x).type)
// native/host/src/server/geni_work/review.rs uses a single-use, 15-minute review.
export const reviewLifetime=15*60*1000

export function sessionStatus(s,device,x){
 if(!s.live[x.host]||device==='phone'&&!s.live.phone)return 'offline'
 return taskStatus(s,s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x))
}

export function taskTarget(s,device,task){
 const session=taskGroup(s,task)
 const goal=s.goals.find(g=>g.id===task?.goalId&&goalVisible(s,g,device))
 const target={session,goal,action:session?'agent':'add'}
 if(session&&!sessionVisible(s,device,session))return {...target,action:'hidden'}
 if(goal&&goal.phase!=='stopped')return {...target,action:'plan'}
 if(task?.id==='api'&&session){
  const release=releaseGoal(s),watch=s.release.watch
  const planned=release?.session===session.id&&goalVisible(s,release,device)
  const watched=watch?.session===session.id&&hostAccess(s,device,watch.owner)!=='denied'
  if(planned||watched)return {...target,action:'plan'}
 }
 return target
}

function identity(x){
 const pane=agentPane(x)
 return [x.id,x.host,x.account,x.project,x.title,pane?.id,pane?.type,pane?.profile,x.taskId]
}

// The offline prototype understands one complete sample action. No text from a
// terminal, conversation or arbitrary tool payload can create a live decision.
const noteDiff='git diff -- docs/release-notes.md'
const commandSource=x=>JSON.stringify([identity(x),agentPane(x)?.cwd])
export function sampleCommand(s,localOnly=false){
 const t=s.tasks.find(t=>t.id==='notes'),x=taskGroup(s,t)
 if(!x||t.commandReview||t.job)return false
 t.commandReview={id:uid(),state:'pending',command:localOnly?null:noteDiff,source:commandSource(x),offers:{}}
 t.status='waiting'
 t.progress='Review the command in the original session.'
 settleCommandOffers(s)
 return true
}

function commandAvailable(s,device,t,x){
 const request=t?.commandReview
 return !!(x&&request?.id&&request.state==='pending'&&request.command===noteDiff&&t.status==='waiting'&&!t.job&&
  t.id==='notes'&&x.id==='release'&&x.host==='vps'&&x.account==='work'&&x.project==='storefront'&&
  agentPane(x)?.cwd===x.project&&request.source===commandSource(x)&&agentReady(s,x)&&
  sessionVisible(s,device,x)&&canWrite(s,x.host,device))
}
// A live permission follows the request's lifetime. Only Geni work reviews
// use the 15-minute timer above. Lost access retires this device's token.
// Reconnection allows a fresh review if the request is still pending.
export function settleCommandOffers(s){
 for(const t of s.tasks){
  const request=t.commandReview
  if(request?.state!=='pending'||!request.offers)continue
  const x=taskGroup(s,t)
  for(const device of ['desk','phone']){
   if(!commandAvailable(s,device,t,x))delete request.offers[device]
   else request.offers[device]??=uid()
  }
 }
}

export function commandOffer(s,device,taskId){
 const t=s.tasks.find(t=>t.id===taskId),x=taskGroup(s,t)
 if(!commandAvailable(s,device,t,x))return null
 const r=t.commandReview,token=r.offers?.[device]
 if(!token)return null
 return {taskId,device,request:r.id,token,source:r.source,command:r.command}
}
export function currentCommand(s,device,offer){
 if(!offer||offer.device!==device)return null
 const live=commandOffer(s,device,offer.taskId)
 if(!live||live.request!==offer.request||live.token!==offer.token||live.source!==offer.source||live.command!==offer.command)return null
 return taskGroup(s,s.tasks.find(t=>t.id===offer.taskId))
}
export function decideCommand(s,device,offer,action){
 const x=currentCommand(s,device,offer)
 if(!x||!['approve','deny'].includes(action))return false
 const t=s.tasks.find(t=>t.id===offer.taskId)
 const approved=action==='approve'
 // Record the simulated host response only. Never call a runner, enqueue the
 // command or store it in editable shell history.
 const decision=approved?'Approved once':'Denied'
 const line=decision+' on '+s.devices[device==='phone'?'phone':'pc'].name+'. No command ran in this preview.'
 t.commandReview={id:offer.request,state:approved?'approved':'denied',device}
 t.status='ready'
 t.progress=null
 t.answer=line
 agentPane(x).log.push({cmd:'Command review',lines:[line]})
 return true
}
