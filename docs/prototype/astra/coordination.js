// A Geni session is a role on a real preview group. Its agent, tabs, history,
// linked task and device stay where they were. Only approved members are read.
import {agentPane,canWrite,isAI,newSession,profilesFor,taskGroup,uid,visible} from './model.js'
import {hostAccess} from './host-geni.js'
import {goalVisible,releaseGoal,taskStatus} from './goal-access.js'

export const sessionById=(s,id)=>s.sessions.find(x=>x.id===id)
export const sessionVisible=(s,device,x)=>!!x&&visible(s,device,x.host)&&(!x.geni||hostAccess(s,device,x.host)!=='denied')
export const leaders=(s,device)=>s.sessions.filter(x=>x.geni&&sessionVisible(s,device,x))
export const agentReady=(s,x)=>!!x&&!!agentPane(x)&&profilesFor(x.host,x.account,s).some(p=>p.id===agentPane(x).profile&&p.tool===agentPane(x).type)
// native/host/src/server/geni_work/review.rs uses a single-use, 15-minute review.
export const reviewLifetime=15*60*1000
export function teamAccess(s,device,x){
 if(!sessionVisible(s,device,x))return 'denied'
 const access=hostAccess(s,device,x.host)
 if(access!=='online')return access
 return agentReady(s,x)?'online':'missing'
}

export function sessionStatus(s,device,x){
 if(!s.live[x.host]||device==='phone'&&!s.live.phone)return 'offline'
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 if(!x.geni)return taskStatus(s,task)
 if(x.geni.paused||teamAccess(s,device,x)!=='online')return 'paused'
 const state=taskStatus(s,task)
 if(state!=='idle')return state
 return linkedAgents(s,device,x).some(member=>sessionStatus(s,device,member)==='working')?'working':'idle'
}

export function eligible(s,device,lead){
 return s.sessions.filter(x=>x.id!==lead.id&&x.account===lead.account&&!x.geni&&agentPane(x)&&sessionVisible(s,device,x))
}
export const linkedAgents=(s,device,lead)=>lead?.geni?eligible(s,device,lead).filter(x=>lead.geni.members.includes(x.id)):[]
export const coordinatorTitle=x=>x.geni?.name||x.title

// Each workspace has its own view of each coordinator, independent of the
// underlying page, ordinary terminal selection and the other device.
export function sessionView(workspace,id){
 return workspace.sessionViews?.[id]||{page:'agents',agentId:id,detail:true,paneId:workspace.lastPane?.[id]}
}
export function updateSessionView(workspace,id,change){
 const view=sessionView(workspace,id)
 const patch=typeof change==='function'?change(view):change
 return {sessionViews:{...workspace.sessionViews,[id]:{...view,...patch}}}
}

// The task's terminal can be a coordinator itself or a worker in one or more sessions.
// A goal started from Today can also own a task without a named session.
export function taskTarget(s,device,task){
 const session=taskGroup(s,task)
 const goal=s.goals.find(g=>g.id===task?.goalId&&goalVisible(s,g,device))
 const target={session,goal,teams:[],action:session?'agent':'add'}
 if(session){
  if(!sessionVisible(s,device,session))return {...target,action:'hidden'}
  const teams=session.geni?[session]:leaders(s,device).filter(x=>linkedAgents(s,device,x).includes(session))
  if(teams.length)return {...target,teams,action:'geni'}
 }
 if(goal&&goal.phase!=='stopped')return {...target,action:'plan'}
 if(task?.id==='api'&&session){
  const release=releaseGoal(s),watch=s.release.watch
  const planned=release?.session===session.id&&goalVisible(s,release,device)
  const watched=watch?.session===session.id&&hostAccess(s,device,watch.owner)!=='denied'
  if(planned||watched)return {...target,action:'plan'}
 }
 return target
}

export const canMessage=(s,device,lead,x)=>!!(x&&lead?.geni&&!lead.geni.paused&&teamAccess(s,device,lead)==='online'&&
 canWrite(s,lead.host,device)&&s.prefs.shared.worker!=='Read only'&&linkedAgents(s,device,lead).includes(x)&&
 !lead.geni.readOnly?.includes(x.id)&&agentReady(s,x)&&canWrite(s,x.host,device))
export function memberView(s,x){
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const latest=agentPane(x)?.log.filter(row=>!row.coordinator).at(-1)
 const last=task?.log?.at(-1)
 const stopped=task?.id==='api'&&s.release.stopped
 const summary=stopped?'Staging checks stopped. Resume checks from the task.':
  task?.progress||(last?.by==='agent'&&last.text)||task?.result?.join(' ')||task?.answer||latest?.lines?.at(-1)||'No output yet. Ready for instructions.'
 const status=taskStatus(s,task)
 return {status:!s.live[x.host]?'offline':status,summary:status==='paused'?'The current plan is paused.':summary,
  title:x.title,tool:agentPane(x)?.type,host:x.host,id:x.id,taskId:task?.id}
}
export const parentsOf=(s,id)=>s.sessions.filter(x=>x.geni?.members.includes(id))
// A phone can change only visible links. Keep other children and their access
// without exposing their identities in the picker.
function hiddenChildren(s,device,lead){
 return (lead?.geni?.members||[]).filter(id=>{
  const child=sessionById(s,id)
  return child&&!child.geni&&child.account===lead.account&&agentPane(child)&&!sessionVisible(s,device,child)
 })
}

export const childRequired='Choose at least one existing session or create a child.'
function newChildProblem(s,device,account,child){
 if(!child?.id||child.account!==account||!child.project?.trim())return 'Choose a child project in the same account.'
 if(!child.title?.trim())return 'Name each new child session.'
 if(!canWrite(s,child.host,device))return 'Choose a connected computer with terminal access for each new child.'
 if(!profilesFor(child.host,account,s).some(p=>p.id===child.profile&&isAI(p.tool)))return 'Choose an available CLI for each new child.'
 return ''
}

export function setupProblem(s,device,plan){
 const {id,title,account,host,project,profile,existing,members,revision,readOnly=[],newChildren=[]}=plan
 if(!id||!Array.isArray(members)||!Array.isArray(newChildren)||!Array.isArray(readOnly))return 'Check the child sessions and their access.'
 const childIds=[...members,...newChildren.map(c=>c?.id)]
 if(readOnly.some(k=>!childIds.includes(k)))return 'Check the child sessions and their access.'
 const x=sessionById(s,id)
 if(!title?.trim()||!project?.trim())return 'Enter a session name and a project folder.'
 if(!existing&&x||existing&&(!x||x.host!==host||x.account!==account||x.project!==project||agentPane(x)?.profile!==profile||
  (x.geni?.revision||0)!==revision))return 'The session changed. Open its settings again.'
 if(!profilesFor(host,account,s).some(p=>p.id===profile)||existing&&!agentReady(s,x))return 'Choose an available agent profile.'
 if(hostAccess(s,device,host)!=='online'||!canWrite(s,host,device))return 'Check the host connection and terminal access.'
 if(x&&s.tasks.some(t=>taskGroup(s,t)===x&&t.commandReview?.state==='pending'))return 'Review the command in this terminal before changing the session role.'
 if(existing&&!x.geni){
  const parents=parentsOf(s,id)
  if(parents.some(y=>!sessionVisible(s,device,y)||!canWrite(s,y.host,device)))return 'A linked Geni session is unavailable. Check access on its computer.'
  const last=parents.find(y=>!y.geni.members.some(k=>k!==id))
  if(last)return 'This is the only child of '+coordinatorTitle(last)+'. Add another child there or return that session to a regular agent first.'
 }
 if(!childIds.length&&!hiddenChildren(s,device,x).length)return childRequired
 if(childIds.includes(id)||new Set(childIds).size!==childIds.length)return 'Choose distinct child sessions.'
 for(const child of newChildren){
  const issue=newChildProblem(s,device,account,child)
  if(issue)return issue
  if(sessionById(s,child.id))return 'A new child already exists. Reopen the editor.'
  if(s.prefs.shared.worker==='Read only'&&!readOnly.includes(child.id))return 'Choose read-only access for restricted sessions.'
 }
 const choices=eligible(s,device,plan)
 if(members.some(id=>!choices.some(x=>x.id===id)))return 'A selected session is no longer available.'
 if(members.some(key=>{
  const member=sessionById(s,key)
  const existingWriter=x?.geni?.members.includes(key)&&!x.geni.readOnly?.includes(key)
  return !readOnly.includes(key)&&!existingWriter&&(!agentReady(s,member)||!canWrite(s,member.host,device)||s.prefs.shared.worker==='Read only')
 }))return 'Choose read-only access for restricted sessions.'
 return ''
}
export function saveTeam(s,device,plan){
 if(setupProblem(s,device,plan))return false
 // Build every proposed CLI before changing the project list or any parent.
 const create=spec=>{
  const p=profilesFor(spec.host,spec.account,s).find(row=>row.id===spec.profile)
  return newSession(spec.id,spec.title.trim(),spec.host,p.tool,spec.account,spec.project.trim(),undefined,p.id,s)
 }
 const lead=plan.existing?sessionById(s,plan.id):create(plan)
 const children=(plan.newChildren||[]).map(create)
 if(!lead||children.some(x=>!x))return false
 const hidden=hiddenChildren(s,device,lead)
 if(!plan.existing)s.sessions.push(lead)
 s.sessions.push(...children)
 const old=lead.geni||lead.pastGeni
 for(const parent of parentsOf(s,lead.id)){
  parent.geni.members=parent.geni.members.filter(id=>id!==lead.id)
  parent.geni.readOnly=parent.geni.readOnly?.filter(id=>id!==lead.id)||[]
  parent.geni.revision++
 }
 lead.geni={converted:old?.converted??!!plan.existing,purpose:plan.purpose?.trim()||'',name:plan.title.trim(),members:[...plan.members,...children.map(x=>x.id),...hidden],
  readOnly:[...new Set([...(plan.readOnly||[]),...hidden.filter(k=>old?.readOnly?.includes(k))])],
  turns:old?.turns||[],revision:(old?.revision||0)+1,paused:lead.geni?.paused||false}
 delete lead.pastGeni
 return true
}
export function manageTeam(s,device,id,action,expectedRevision){
 const lead=sessionById(s,id)
 if(!lead?.geni||!sessionVisible(s,device,lead)||!canWrite(s,lead.host,device))return false
 if(expectedRevision!=null&&lead.geni.revision!==expectedRevision)return false
 if(action==='convert'){
  lead.pastGeni=lead.geni
  delete lead.geni
 }else if(['pause','resume'].includes(action)){
  if(lead.geni.paused===(action==='pause')||action==='resume'&&teamAccess(s,device,lead)!=='online')return false
  lead.geni.paused=action==='pause'
  lead.geni.revision++
 }else return false
 return true
}

export function readTeam(s,device,id,question,only){
 const lead=sessionById(s,id)
 if(!lead?.geni||lead.geni.paused||!question.trim()||teamAccess(s,device,lead)!=='online')return false
 const targets=linkedAgents(s,device,lead).filter(x=>!only||x.id===only)
 if(!targets.length)return false
 const items=targets.map(x=>memberView(s,x))
 lead.geni.turns.push({id:uid(),kind:'read',text:question.trim(),items})
 return true
}
export function visibleTurns(s,device,lead){
 if(!lead?.geni||!sessionVisible(s,device,lead))return []
 // Hide whole turns if a linked account or device is later removed.
 const ids=new Set(linkedAgents(s,device,lead).map(x=>x.id))
 return lead.geni.turns.filter(t=>(!t.from||ids.has(t.from))&&t.items.every(i=>ids.has(i.id)))
}

function identity(x){
 const pane=agentPane(x)
 return [x.id,x.host,x.account,x.project,x.title,pane?.id,pane?.type,pane?.profile,x.taskId]
}
function evidence(s,x){
 const {status,summary}=memberView(s,x)
 return [identity(x),status,summary,agentPane(x)?.log.at(-1)]
}
export function sameResult(before,current,id){
 const a=sessionById(before,id),b=sessionById(current,id)
 return !!a&&!!b&&JSON.stringify(evidence(before,a))===JSON.stringify(evidence(current,b))
}
function reviewVersion(s,lead,targets,source){
 return JSON.stringify([identity(lead),lead.geni.revision,source&&evidence(s,source),targets.map(x=>evidence(s,x))])
}
export function previewMessages(s,device,id,ids,request='',ticket=uid(),from,openedAt=Date.now()){
 const lead=sessionById(s,id)
 if(!lead?.geni||!sessionVisible(s,device,lead)||!Array.isArray(ids))return null
 const available=linkedAgents(s,device,lead)
 const source=from&&available.find(x=>x.id===from)
 if(from&&(!source||ids.includes(from)))return null
 const targets=ids.map(key=>available.find(x=>x.id===key))
 if(!ids.length||new Set(ids).size!==ids.length||targets.some(x=>!x))return null
 const version=reviewVersion(s,lead,targets,source)
 const items=targets.map(x=>{
  const task=s.tasks.find(t=>t.id===x.taskId)
  const detail=x.id==='api'?'Check staging and report any failing export cases.':x.id==='store'?'Verify the CSV date fix and report the local test results.':
   'Report progress and any blockers on '+(task?.title||x.title)+'.'
  if(source){
   const update=memberView(s,source).summary
   return {id:x.id,text:source.title+' on '+s.devices[source.host].name+' reported “'+update+'”\n\n'+(request.trim()||detail)}
  }
  return {id:x.id,text:request.trim()?(targets.length>1?request.trim()+'\n'+detail:request.trim()):detail}
 })
 return {id:ticket,lead:id,device,version,items,from,openedAt}
}
export function deliveryProblem(s,device,plan,now=Date.now()){
 if(!plan?.id||plan.device!==device||!Array.isArray(plan.items)||!plan.items.length||plan.items.some(i=>!i?.id)||
  new Set(plan.items.map(i=>i.id)).size!==plan.items.length)return 'Open the message review again.'
 if(!Number.isFinite(plan.openedAt)||plan.openedAt>now||now-plan.openedAt>=reviewLifetime)return 'The review expired. Check the latest messages before sending.'
 const lead=sessionById(s,plan.lead)
 if(!lead?.geni||teamAccess(s,device,lead)!=='online'||!canWrite(s,lead.host,device))return 'The Geni session is unavailable.'
 if(lead.geni.paused)return 'Resume this Geni session before sending.'
 if(s.prefs.shared.worker==='Read only')return 'Worker access is read only. You can still check progress.'
 if(lead.geni.turns.some(t=>t.id===plan.id))return 'These messages were already delivered.'
 const source=plan.from&&linkedAgents(s,device,lead).find(x=>x.id===plan.from)
 if(plan.from&&(!source||!agentReady(s,source)||!s.live[source.host]||plan.items.some(i=>i.id===source.id)))return 'The source session is unavailable. Reopen the handoff.'
 const targets=[]
 for(const item of plan.items){
  const x=sessionById(s,item.id)
  if(!x||!sessionVisible(s,device,x)||!agentReady(s,x))return 'An agent is no longer available.'
  if(!canWrite(s,x.host,device))return s.devices[x.host].name+' is offline or read only. Nothing will be sent.'
  if(lead.geni.readOnly?.includes(x.id))return x.title+' is linked for reading only.'
  if(!lead.geni.members.includes(x.id)||x.geni||x.account!==lead.account)return 'A session changed. Check the linked sessions and review again.'
  if(typeof item.text!=='string'||!item.text.trim())return 'Write a message for each selected agent.'
  if(item.text.length>1000)return 'Shorten each message to 1,000 characters or fewer.'
  targets.push(x)
 }
 if(reviewVersion(s,lead,targets,source)!==plan.version)return source?'A result changed. Reopen the handoff with the latest result.':'A session changed. Check the latest output and review again.'
 return ''
}
const awaitingTurn=status=>['working','paused','waiting'].includes(status)
export function deliverMessages(s,device,plan){
 if(deliveryProblem(s,device,plan))return false
 const lead=sessionById(s,plan.lead)
 const items=plan.items.map(item=>{
  const x=sessionById(s,item.id)
  const status=memberView(s,x)
  const text=item.text.trim()
  const queued=awaitingTurn(status.status)
  const receipt=queued?'queued':'received'
  // The terminal shows the queue entry separately from a CLI receipt. Neither
  // the preview nor an acknowledgement replaces the agent's current job.
  agentPane(x).log.push({cmd:'Geni · '+coordinatorTitle(lead)+' › '+text,lines:[],coordinator:lead.id,ticket:plan.id,receipt})
  return {...status,text,receipt,...(queued?{pending:pendingIdentity(s,lead,x,plan.from)}:{})}
 })
 lead.geni.turns.push({id:plan.id,kind:'sent',items,from:plan.from,device})
 return true
}

function pendingIdentity(s,lead,x,from){
 const source=from&&sessionById(s,from)
 return JSON.stringify([identity(lead),lead.geni?.revision,identity(x),source&&evidence(s,source)])
}

// Advance a preview receipt only after the current turn ends. A lost grant,
// missing record or replaced agent terminates the wait, even across reconnects.
export function settleMessages(s){
 settleCommandOffers(s)
 for(const lead of s.sessions){
  const team=lead.geni||lead.pastGeni
  if(!team)continue
  for(const turn of team.turns){
   if(turn.kind!=='sent')continue
   for(const item of turn.items){
    if(item.receipt!=='queued')continue
    const x=sessionById(s,item.id)
    const row=agentPane(x)?.log.find(r=>r.coordinator===lead.id&&r.ticket===turn.id)
    const source=turn.from&&linkedAgents(s,turn.device,lead).find(m=>m.id===turn.from)
    const allowed=row&&canMessage(s,turn.device,lead,x)&&
     (!turn.from||source&&agentReady(s,source)&&s.live[source.host])&&
     item.pending===pendingIdentity(s,lead,x,turn.from)
    if(allowed&&awaitingTurn(sessionStatus(s,turn.device,x)))continue
    item.receipt=allowed?'received':'unconfirmed'
    delete item.pending
    if(row)row.receipt=item.receipt
   }
  }
 }
}

export function dismissReceipt(s,device,leadId,turnId,memberId){
 const lead=sessionById(s,leadId)
 const turn=visibleTurns(s,device,lead).find(t=>t.id===turnId)
 const item=turn?.items.find(member=>member.id===memberId)
 if(item?.receipt!=='unconfirmed'||item.dismissed?.[device])return false
 item.dismissed={...item.dismissed,[device]:true}
 return true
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
function settleCommandOffers(s){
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
