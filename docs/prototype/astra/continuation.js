import {sampleTime} from './work-evidence.js'
import {canWrite,profilesFor,newSession,agentPane,taskGroup} from './model.js'
import {rememberRules,ruleKey,rulesAt,expectedRoute,requiresReview} from './project-rules.js'

// One interrupted checkout. All actions compare the host's current owner and
// snapshot. In production this transition would need a durable host receipt.
const find=s=>s.tasks.find(t=>t.id==='checkout')
export function interrupt(s,unknown=false){
 const t=find(s)
 const x=newSession('layout','Checkout layout','pc','Claude Code','work','storefront',t.id,'local-claude',s)
 x.frozen=true
 rememberRules(s,x)
 t.prompt='Fix the clipped checkout label at 320 px. Keep the copy unchanged. Do not publish.'
 t.agent=x.id
 t.status='waiting'
 agentPane(x).log.push({cmd:t.prompt,lines:['I updated src/checkout.css. The desktop check passed.','Usage limit reached before the narrow screen check.']})
 s.sessions.unshift(x)
 s.drafts['desk:layout:root']='Also check the long German label.'
 t.handoff={original:x.id,rev:1,files:'41de92c',originalFiles:'41de92c',commands:[],reset:unknown?null:s.clockOrigin+345*60000,base:'3bf18a2',branch:'build',file:'src/checkout.css',patch:'- white-space: nowrap;\n+ overflow-wrap: anywhere;',snapshot:ruleKey(s,x,'local-claude'),targets:{pc:'clean',vps:'clean'}}
}
function origin(s,x){
 const p=s.projectOrigins.find(p=>p.account===x.account&&p.host===x.host&&p.folder===x.project)
 return p?.verified&&p.origin===p.verified?p.origin:null
}
export function alternatives(s,t){
 const x=taskGroup(s,t),h=t?.handoff
 if(!x||!h||h.finished)return []
 return Object.keys(h.targets).flatMap(host=>{
  const target={...x,host}
  if(!s.devices[host]||!origin(s,x)||origin(s,x)!==origin(s,target))return []
  return profilesFor(host,x.account,s).filter(p=>p.id!==agentPane(x).profile).map(p=>{
   const files=rulesAt(s,target)
   const issue=!canWrite(s,host,'desk')?'Reconnect this computer':p.tool==='Claude Code'?'Same allowance in this example':p.needsLogin?'Sign in privately':p.tool!=='Codex'?'Handoff support unverified':h.targets[host]!=='clean'?'Local edits would conflict':files.base!==h.base||requiresReview(s,target)?'Check the target revision or path':''
   return {id:p.id,tool:p.tool,label:p.label||p.id,host,issue,route:expectedRoute(files,p),
    token:JSON.stringify([h.rev,h.base,h.files,h.commands,h.patch,t.prompt,p.needsLogin,ruleKey(s,target,p.id),origin(s,x),h.targets[host]])}
  })
 })
}
export const originalDraft=s=>s.drafts['desk:layout:root']||''
export function workPacket(t,extra=''){
 const h=t.handoff
 return [t.prompt,h.branch+' · '+h.base+' · '+h.file,h.patch,'Desktop passed. Next check the label at 320 px.',extra].filter(Boolean).join('\n\n')
}
export function stillOwner(s,t){
 const x=taskGroup(s,t),h=t?.handoff
 return !!(x&&h&&x.id===h.original&&x.frozen&&!x.archived&&t.status==='waiting'&&
  canWrite(s,x.host,'desk')&&origin(s,x)&&ruleKey(s,x,agentPane(x)?.profile)===h.snapshot&&
  h.files===h.originalFiles&&!h.commands.length&&!t.job&&t.commandReview?.state!=='pending'&&!h.finished)
}
export function advanceWork(s,device,rev,action,token,now=Date.now(),extra=''){
 const t=find(s),h=t?.handoff
 if(device!=='desk'||!h||h.finished||h.rev!==rev)return false
 const original=taskGroup(s,t)
 const step=values=>{Object.assign(h,values,{rev:h.rev+1});return true}
 if(action==='cancel'&&h.schedule&&!h.receipt)return step({schedule:false})
 if(action==='reclaim'&&h.receipt&&original?.id===h.original&&canWrite(s,original.host,device)){
  // Invalidate the outstanding offer even when the target is unreachable.
  original.frozen=false
  original.returned='Handoff withdrawn. Review any outside edits.'
  t.status='todo'
  return step({finished:true,reclaimed:true,revoked:h.receipt,receipt:null,schedule:false,extra:'',owner:original.id})
 }
 if(!stillOwner(s,t))return false
 if(h.receipt){
  if(action!=='receipt')return false
  token=h.receipt
  extra=h.extra||''
  if(!alternatives(s,t).some(p=>!p.issue&&p.token===token))return false
 }else if(action==='schedule'&&h.reset&&!h.schedule&&!h.missed)return step({schedule:true})
 else if(action==='check'&&!h.reset)return step({reset:now+345*60000})
 else if(action==='conflict'||action==='clean')return step({targets:{...h.targets,vps:action}})
 else if(action==='resume'){
  if(!h.schedule||!h.reset||now<h.reset)return false
  if(now>h.reset+60000)return step({schedule:false,missed:true})
 }else if(action==='manual'){
  if(!h.missed)return false
  action='resume'
 }else if(!['handoff','uncertain'].includes(action))return false
 let owner=original
 if(action!=='resume'){
  const p=alternatives(s,t).find(v=>v.token===token&&!v.issue)
  if(!p||extra&&extra!==originalDraft(s))return false
  // Pending acceptance keeps the lease reserved. Looking up the same receipt
  // cannot dispatch a second request. Rev changes only on resolution.
  if(action==='uncertain'){h.receipt=token;h.extra=extra;h.schedule=false;return true}
  const id=original.id+'-continued'
  if(s.sessions.some(x=>x.id===id))return false
  owner=newSession(id,'Checkout review',p.host,p.tool,t.account,original.project,t.id,p.id,s)
  if(!owner)return false
  rememberRules(s,owner)
  original.previousTask=t.id
  original.returned=owner.title+' finished the narrow screen check.'
  delete original.taskId
  s.sessions.unshift(owner)
  t.agent=id
  t.host=owner.host
 }
 original.frozen=false
 t.status='ready'
 t.answer='The full label fits at 320 px in the browser preview. The desktop check still passes. Nothing was published.'
 if(extra)t.answer+=extra==='Also check the long German label.'?' The German label wraps without clipping.':' The additional request still needs a separate check.'
 if(extra&&extra!=='Also check the long German label.')t.status='waiting'
 agentPane(owner).log.push({cmd:owner===original?'Resume after allowance reset':workPacket(t,extra),lines:[t.answer]})
 return step({finished:true,schedule:false,receipt:null,extra:'',owner:owner.id,checkedFiles:h.files,checkedAt:now>=h.reset&&action==='resume'?'3:00 PM':sampleTime(s)})
}

export function latePatch(s,device,token){
 const h=find(s)?.handoff
 if(device!=='desk'||!token||!h?.reclaimed||h.revoked!==token||h.separate)return false
 h.separate={file:h.file,patch:'- padding: 16px;\n+ padding: 12px;',base:h.base}
 return true
}
export function verifiedLayout(t){
 const h=t?.handoff
 return !!h?.finished&&!h.reclaimed&&h.checkedFiles===h.files&&h.owner===t.agent&&h.base==='3bf18a2'
}
