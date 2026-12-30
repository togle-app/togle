// Sessions are ordinary CLI or shell workspaces. Teams refer to them by id.
import {agentPane,canWrite,checkTurn,newSession,profilesFor,taskGroup,uid,visible} from './model.js'
import {hostAccess} from './host-geni.js'
import {goalVisible,releaseGoal,taskStatus} from './goal-access.js'
import {historyOwner} from './session-recovery.js'

export const sessionById=(s,id)=>s.sessions.find(x=>x.id===id)
// The native host also has to verify the provider lock at resume time.
export function savedSource(s,device,x){
 if(device!=='desk'||s.viewer==='phone'||!x||x.host!=='pc'||!canWrite(s,x.host,device)||
    x.location!=='saved'||!x.project||sessionById(s,x.id)||historyOwner(s,x.id))return null
 const p=profilesFor(x.host,x.account,s).find(p=>p.id===x.profile&&p.tool===x.tool)
 if(!p)return null
 return JSON.stringify([x.id,x.host,x.tool,x.profile,p.generation,x.project,x.account,x.version])
}
export function continueSaved(s,device,id,source){
 const x=s.earlier?.find(t=>t.id===id)
 if(!source||savedSource(s,device,x)!==source)return false
 const session=newSession(id,x.title,x.host,x.tool,x.account,x.project,undefined,x.profile,s)
 if(!session)return false
 session.tabs[0].log.push({cmd:x.request,lines:[x.answer]})
 s.sessions.unshift(session)
 s.earlier=s.earlier.filter(t=>t.id!==id)
 return true
}
// The host supplies the archive flag. An archive is a separate history, never
// a source of active rows, search results, attention counts or destinations.
export const sessionVisible=(s,device,x)=>!!x&&!x.archived&&visible(s,device,x.host)
// A discovered transcript has no terminal lease. Keep it out of team,
// task, continuation and message targets, even with an identical title.
export function sessionEntries(s,device){
 const live=s.sessions.filter(x=>sessionVisible(s,device,x))
 if(device!=='desk'||s.viewer==='phone'||!s.forkHistory)return live
 const history=s.forkHistory.filter(h=>h.host==='pc'&&h.readOnly&&h.thread&&h.parent&&h.thread!==h.parent&&
  profilesFor(h.host,h.account,s).some(p=>p.id===h.profile&&p.tool===h.tool)&&
  sessionVisible(s,device,h)&&!s.sessions.some(x=>x.id===h.id||x.host===h.host&&x.account===h.account&&
   agentPane(x)?.profile===h.profile&&x.providerThread===h.thread))
 return [...live,...history]
}
export function forkOriginal(s,device,history){
 if(!history?.readOnly||!sessionEntries(s,device).includes(history))return null
 const matches=s.sessions.filter(x=>sessionVisible(s,device,x)&&x.providerThread===history.parent&&
  x.host===history.host&&x.account===history.account&&x.tool===history.tool&&agentPane(x)?.profile===history.profile)
 return matches.length===1?matches[0]:null
}
export const historyEvents=history=>history.events.filter(event=>event.origin!=='togle-wake')
export function forkTitle(h){
 const first=historyEvents(h).find(e=>!e.inherited&&e.origin==='person')
 const subject=h.ownTitle?.trim()||first?.text?.trim()||h.tool
 return 'Fork · '+subject.split(/\r?\n/)[0].slice(0,75)
}
// A host-verified process lifetime links views, never input or task ownership.
// A thread ID, matching name or recycled PID by itself is insufficient.
export function forkTerminal(s,device,h){
 const original=forkOriginal(s,device,h)
 return original&&!original.closed&&h.writerLaunch&&original.launch===h.writerLaunch&&
  s.live[original.host]?original:null
}
export const archivedOn=(s,device,host)=>visible(s,device,host)
 ?s.sessions.filter(x=>x.host===host&&x.archived===true):[]
export const agentReady=(s,x)=>!!x&&!x.frozen&&!!agentPane(x)&&profilesFor(x.host,x.account,s).some(p=>p.id===agentPane(x).profile&&p.tool===agentPane(x).type)
// native/host/src/server/geni_work/review.rs uses a single-use, 15-minute review.
export const reviewLifetime=15*60*1000

export function sessionStatus(s,device,x){
 if(!s.live[x.host]||device==='phone'&&!s.live.phone)return 'offline'
 if(x.closed)return 'paused'
 const turn=checkTurn(s,x.id)
 if(turn)return turn.phase==='question'?'waiting':'working'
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
