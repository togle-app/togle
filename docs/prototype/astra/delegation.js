// Astra only. The host attaches a task to an assignment. An agent cannot
// confer permission by writing a role, instruction or mode into a message.
import {agentPane,profilesFor,taskGroup,visible} from './model.js'

// Team ID comes from the active turn, never a name in the message.
export const teamById=(s,id)=>s.rooms?.find(t=>t.id===id)
export function selectedTeam(s,x){
 const t=teamById(s,s.teamScope?.[x.id])
 return t?.members.includes(x.id)?t:null
}
export function agentLevel(team,x){
 const n=team?.levels?.[x?.id]
 return team?.members.includes(x?.id)&&Number.isSafeInteger(n)&&n>=0?n:null
}
export function canAssign(team,from,to){
 const a=agentLevel(team,from),b=agentLevel(team,to)
 return a!==null&&b!==null&&a<b
}
export function levelReason(team,from,to){
 if(!team||!team.members.includes(to.id))return 'Choose a shared team to assign work.'
 if(agentLevel(team,from)===null||agentLevel(team,to)===null)return 'Update Togle on the other computer to assign work.'
 if(canAssign(team,from,to))return ''
 return from.title+' and '+to.title+' can discuss only. '+(agentLevel(team,from)===agentLevel(team,to)?
  'Both are Level '+agentLevel(team,from)+'.':to.title+' is Level '+agentLevel(team,to)+' and '+from.title+' is Level '+agentLevel(team,from)+'.')
}
export const edgeKey=(a,b)=>JSON.stringify([a,b])
export function setTeam(s,device,id,team){
 const x=find(s,id),t=teamById(s,team)
 if(device!=='desk'||s.viewer==='phone'||!x||x.archived||!visible(s,device,x.host)||team&&!t?.members.includes(id))return false
 ;(s.teamScope??={})[id]=team
 return true
}
function subject(s,x){
 const p=agentPane(x)
 const account=profilesFor(x.host,x.account,s).find(a=>a.id===p?.profile&&a.tool===p.type)
 if(!account||x.archived||x.frozen)return null
 return JSON.stringify([x.id,x.host,s.devices[x.host]?.pairRevision,x.project,x.account,p.id,p.profile,p.type,account.generation??0])
}
const find=(s,id)=>s.sessions.find(x=>x.id===id)
const linked=(s,x)=>s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)

// Child work copies the original task, even when an intermediate agent
// has an unrelated task active in its own session. No private log is copied.
export function delegate(s,from,to,id,request,parent=null,teamId=parent?.team){
 const team=teamById(s,teamId)
 const root=parent?find(s,parent.root):from
 if(!root||!from||!to||team?.paused||!canAssign(team,from,to)||!subject(s,from)||!subject(s,to))return null
 if(parent&&(parent.team!==teamId||parent.to!==from.id||!assignmentValid(s,parent)))return null
 const task=linked(s,root)
 return {id,team:teamId,audience:team.audience,teamName:team.name,role:team.roles[to.id],to:to.id,from:from.id,root:root.id,owner:root.title,
  task:parent?.task??task?.id??null,title:parent?.title??task?.title??request,
  goal:parent?.goal??request,job:parent?.job??id,
  parent:parent?.id??null,automatic:parent?.automatic??!!root.yolo?.enabled,
  version:parent?.version??root.yolo?.version??0,
  peers:[...(parent?.peers||[[root.id,subject(s,root)]]),[to.id,subject(s,to),team.fences?.[edgeKey(from.id,to.id)]||0]]}
}
export function levelsCurrent(s,work){
 const team=teamById(s,work?.team)
 return !!team&&team.audience===work.audience&&!!work.peers?.length&&work.peers.every(([id,,version],i,chain)=>{
  if(!i)return team.members.includes(id)
  const prev=chain[i-1][0]
  return canAssign(team,find(s,prev),find(s,id))&&(team.fences?.[edgeKey(prev,id)]||0)===version
 })
}
export function assignmentValid(s,work,receipt=false){
 const root=work&&find(s,work.root)
 return !!root&&(receipt||levelsCurrent(s,work))&&work.task===(linked(s,root)?.id??null)&&work.peers.every(([id,key])=>{
  const x=find(s,id)
  return !!x&&!!key&&subject(s,x)===key
 })
}
// Only the current task can use its inherited mode. A grant made later
// never upgrades a pending request and a revoked grant never comes back.
export function assignmentMode(s,work){
 if(!assignmentValid(s,work))return 'unavailable'
 const x=find(s,work.root)
 if(!work.automatic)return 'manual'
 if(!x.yolo?.enabled||x.yolo.version!==work.version||x.closed||s.talkHold?.[x.id])return 'manual'
 return 'automatic'
}
export function workLabel(work,mode){
 const task=work.task?' · '+work.title:''
 return '#'+work.teamName+' · Assigned by '+work.owner+task+' · '+(mode==='automatic'?'YOLO on for this task':mode==='manual'?'YOLO off for this task':'Check task access')
}
// This simulates the execution host checking one eligible operation.
// Never change the recipient's session-wide preferences or approve a
// different pending command on its behalf.
export function commandForWork(s,session,id,kind='command'){
 const direct=s.talkLog?.find(q=>q.id===id&&q.to===session&&q.state==='running'&&!q.user&&!q.script)
 const room=s.rooms?.find(r=>!r.paused&&(r.pending?.stage==='running'&&r.pending.id===id||
  r.pending?.jobs?.some(j=>j.id===id&&j.state==='running')))
 const work=direct?.assignment||room?.posts.find(p=>p.id===id&&p.to===session)?.assignment
 if(!work||work.id!==id||!assignmentValid(s,work)||work.peers.some(([key])=>{
  const x=find(s,key)
  return !s.live[x.host]||x.closed||s.talkHold?.[key]
 }))return 'unavailable'
 if(!['command','edit'].includes(kind))return 'provider'
 return assignmentMode(s,work)
}
