// A switch belongs to the originating session. Its assignments carry
// the same mode for that task only, including when delegated again.
// Paired windows can only operate the switch they acquired. The execution
// host can always turn off its own session. No command is run by this module.
import {agentPane,canWrite,taskGroup,uid} from './model.js'
import {agentReady,commandOffer,decideCommand,sessionById,sessionVisible} from './session-state.js'
import {grantProof} from './access.js'

export function supportsSessionPermission(x){
 const agent=agentPane(x)
 return !!agent&&agent===x.tabs[0]&&['Codex','Claude Code','Hermes'].includes(agent.type)
}
export const pairedTerminal=(device,host)=>device==='phone'||host!=='pc'
const permissionVersion=x=>x?.yolo?.version||0
function profileName(s,x){
 const id=agentPane(x).profile
 return s.profiles.find(p=>p.id===id)?.label||id
}
function scope(s,device,x){
 const agent=agentPane(x)
 const grants=kind=>grantProof(s,device,x.host,kind)
 return JSON.stringify([x.id,x.host,x.account,x.project,x.taskId,agent.id,agent.profile,agent.type,agent.cwd,
  grants('project'),grants('yolo')])
}
function accessProblem(s,device,x){
 if(!supportsSessionPermission(x)||!agentReady(s,x))return 'This agent handles permissions in its own terminal.'
 if(!sessionVisible(s,device,x))return 'This session is no longer shared with this device.'
 if(!s.live[x.host]||device==='phone'&&!s.live.phone)return 'Reconnect to the computer to change YOLO.'
 if(s.release.stopped?.session===x.id)return 'Resume staging from the original task before changing YOLO.'
 if(agentPane(x).cwd!==x.project)return 'Open the original project in the agent terminal.'
 if(device==='phone'&&(!s.grants[x.host]?.yolo||!canWrite(s,x.host,device)))
  return 'On the managing computer, open Settings and connections → Devices & access → '+s.devices[x.host].name+'. Allow phone terminal input and Allow YOLO on phone are separate permissions.'
 if(!canWrite(s,x.host,device))return 'Terminal input is unavailable on this device.'
 return ''
}
export function sessionPermissionProblem(s,device,x,windowId){
 const denied=accessProblem(s,device,x)
 if(denied)return denied
 const active=x.yolo
 if(active?.enabled&&pairedTerminal(device,x.host)&&(active.device!==device||active.windowId!==windowId))
  return 'Another window controls YOLO for this session. Turn it off there or on the computer running the agent.'
 return ''
}
function pending(s,device,x){
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 if(task?.commandReview?.state!=='pending')return null
 const offer=commandOffer(s,device,task.id)
 return JSON.stringify([task.commandReview.id,offer?.token])
}
export function sessionPermissionReview(s,device,id,windowId){
 const x=sessionById(s,id)
 if(!windowId||sessionPermissionProblem(s,device,x,windowId)||x.yolo?.enabled)return null
 return {id,device,windowId,token:uid(),source:scope(s,device,x),version:permissionVersion(x),
  label:x.title,profile:profileName(s,x),pending:pending(s,device,x)}
}
function matches(s,device,x,review){
 return !!(x&&review?.token&&review.windowId&&device===review.device&&review.id===x.id&&
  !sessionPermissionProblem(s,device,x,review.windowId)&&!x.yolo?.enabled&&
  review.version===permissionVersion(x)&&review.source===scope(s,device,x)&&review.label===x.title&&
  review.profile===profileName(s,x)&&review.pending===pending(s,device,x))
}
export function beginSessionPermission(s,device,review){
 const x=sessionById(s,review?.id)
 if(!matches(s,device,x,review))return false
 x.yoloReviews={...x.yoloReviews,[device]:{...review}}
 return true
}
export function currentSessionPermission(s,device,review){
 const x=sessionById(s,review?.id)
 const held=x?.yoloReviews?.[device]
 return held&&held.token===review?.token&&held.windowId===review.windowId&&matches(s,device,x,held)&&matches(s,device,x,review)?x:null
}
export function cancelSessionPermission(s,device,review){
 const x=sessionById(s,review?.id)
 if(!review?.token||x?.yoloReviews?.[device]?.token!==review.token)return false
 delete x.yoloReviews[device]
 return true
}
function turnOff(x){
 x.yolo={enabled:false,version:permissionVersion(x)+1}
 delete x.yoloReviews
}
export function enableSessionPermission(s,device,review){
 const x=currentSessionPermission(s,device,review)
 if(!x)return false
 x.yolo={enabled:true,version:permissionVersion(x)+1,device,windowId:review.windowId,source:scope(s,device,x)}
 delete x.yoloReviews
 approveEligibleExample(s,x)
 return true
}
export function disableSessionPermission(s,device,id,windowId,version){
 const x=sessionById(s,id)
 if(!x?.yolo?.enabled||version!==permissionVersion(x)||sessionPermissionProblem(s,device,x,windowId))return false
 turnOff(x)
 return true
}
export function leavePermissionWindow(s,device,id,windowId){
 const x=sessionById(s,id)
 if(!windowId||!x)return false
 if(x.yoloReviews?.[device]?.windowId===windowId)delete x.yoloReviews[device]
 if(x.yolo?.enabled&&x.yolo.device===device&&x.yolo.windowId===windowId&&pairedTerminal(device,x.host))turnOff(x)
 return true
}

function approveEligibleExample(s,x){
 // This verifier only handles this session’s own pending command.
 // A delegated turn has its own scoped verifier in delegation.js.
 // Reuse the exact live command verifier. A transcript, question or request
 // which cannot be shown completely never becomes an approval here.
 const device=x.yolo.device
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 if(task?.commandReview?.state!=='pending'||task.choices?.length)return
 const offer=commandOffer(s,device,task.id)
 if(!offer||!decideCommand(s,device,offer,'approve'))return
 task.commandReview.automatic=true
 task.answer='Approved by YOLO in this session. Enabled from '+s.devices[device==='phone'?'phone':'pc'].name+'. No command ran in this preview.'
 agentPane(x).log.at(-1).lines=[task.answer]
}

// Called after command offers have settled in the shared sample. Reconnecting
// or restoring a grant cannot restore an old switch or an old confirmation.
export function settleSessionPermissions(s){
 for(const x of s.sessions){
  for(const [device,review] of Object.entries(x.yoloReviews||{})){
   if(!matches(s,device,x,review))delete x.yoloReviews[device]
  }
  const active=x.yolo
  if(!active?.enabled)continue
  if(accessProblem(s,active.device,x)||active.source!==scope(s,active.device,x))turnOff(x)
  else approveEligibleExample(s,x)
 }
}
