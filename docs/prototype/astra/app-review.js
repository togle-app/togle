// Offline review in the person's own window. These functions are not
// exposed through the caller interface. Reuse ordinary workspace actions.
import {agentPane,appointments,uid} from './model.js'
import {attention} from './attention.js'
import {inspect,inboxItems,kindOf,writeReview,kindsFor} from './mcp.js'
import {agentReady} from './session-state.js'
import {ruleKey} from './project-rules.js'
import {addChecklistTask} from './goals.js'
import {roomChoices,roomMembers,roomWriter,saveRoom} from './team-chat.js'
import {setReplyDraft} from './release-drafts.js'
import {applySetup,setupInput,setupReview,returnFromSignIn} from './app-setup.js'
import {stable} from './app-contract.js'
import {awaitSignIn,completeRequest,expireRequests,findRequest,pending,readyFor} from './app-requests.js'

const allowed=(s,r)=>pending(r)&&readyFor(s,r.client)&&r.owner===s.devices.pc.pairedRevision
const setup=(s,r)=>setupReview(s,setupInput(r),r.selection,r.context?.choose)
export function localCounts(s,account){
 const present=k=>{const route=inspect(s,account,k);return route.ready&&route.host==='pc'}
 const onPC=t=>t.account===account&&t.host==='pc'
 const needsAttention=attention(s,'desk').filter(({task,mail,route})=>
  task?onPC(task):mail?mail.account===account&&present(kindOf(mail)):onPC(route)).length
 const now=s.previewTime??555
 const upcoming=present('cal')?appointments(s).filter(e=>e.account===account&&!e.day&&e.at+e.duration>now).length:0
 return {needsAttention,running:s.tasks.filter(t=>onPC(t)&&t.status==='working').length,upcoming,
  unavailable:kindsFor(account).filter(k=>!present(k)).length}
}
export function ownerReview(s,r){
 if(!allowed(s,r))return null
 const {action,input}=r.call,{account}=input
 const choice=r.selection||{}
 const token=(...args)=>stable([r.key,r.call,r.client,r.owner,...args])
 if(action==='agents.setup')return setup(s,r)
 if(action==='today.summary'){
  const counts=localCounts(s,account)
  return {counts,token:token(counts,kindsFor(account).map(k=>s.bindings[account][k]?.version))}
 }
 if(action==='inbox.draft'){
  const source=inspect(s,account,'mail')
  const mail=source.host==='pc'&&source.ready?inboxItems(s).filter(m=>
   m.account===account&&kindOf(m)==='mail'&&!m.summaryOnly):[]
  const message=mail.find(m=>m.id===choice.mail)
  const scope=message&&writeReview(s,'desk',account,'mail',message.id)
  const note=!mail.length?'Connect this mailbox on this computer first.':!message?'Choose the original email.':
   s.drafts[message.id]?'This email already has a draft. Your text will be kept.':
   !scope?'Check your access to this email.':''
  return {mail,message,note,blocked:!!note,token:token(scope,message?.id)}
 }
 if(action==='teams.create'){
  const choices=roomChoices(s,'desk').filter(x=>x.host==='pc'&&x.account===account&&agentReady(s,x))
  const ids=choice.members||[]
  const members=ids.map(id=>choices.find(x=>x.id===id))
  const note=!roomWriter(s,'desk')?'Team changes are paused.':input.name.trim().startsWith('#')?'Use the name without #.':
   s.rooms?.some(r=>r.name.toLowerCase()===input.name.trim().toLowerCase())?'This team already exists.':
   members.length>roomMembers||members.includes(undefined)||new Set(ids).size!==ids.length?'Check the selected sessions.':''
  return {choices,ids,note,blocked:!!note,token:token(members.map(x=>x&&[x.id,x.title,x.taskId,ruleKey(s,x,agentPane(x).profile)]))}
 }
 return {token:token()}
}

export function selectForReview(s,device,key,options,previous,now=Date.now()){
 if(device!=='desk'||s.viewer==='phone')return false
 expireRequests(s,now)
 const r=findRequest(s,key)
 if(!previous||r?.status!=='needs_user'||ownerReview(s,r)?.token!==previous)return false
 r.selection=structuredClone(options)
 return true
}
function apply(s,r,plan){
 const {action,input}=r.call,{account}=input
 const id=uid()
 switch(action){
  case 'agents.setup':return applySetup(s,plan,plan.open,r)
  case 'tasks.create':
   if(!addChecklistTask(s,'desk',{id,account,host:'pc',title:input.title,status:'todo'}))return
   return {result:{created:true},local:{page:'tasks',id}}
  case 'teams.create':
   if(!saveRoom(s,'desk',{name:input.name,members:plan.ids},id))return
   return {result:{members:plan.ids.length},local:{page:'rooms',id}}
  case 'inbox.draft':
   setReplyDraft(s,plan.message.id,input.text)
   return {result:{drafted:true},local:{page:'inbox',id:plan.message.id}}
  case 'today.summary':return {result:plan.counts}
  case 'workspace.open':return {result:{opened:input.page},local:{page:input.page==='calendar'?'meetings':input.page}}
 }
}

// Each sign-in is a checkpoint. Closing the dialog stops only later steps.
// A real host also has to reconcile each launch after an interruption.
export function reviewAction(s,device,key,previous,{signIn,now=Date.now()}={}){
 if(device!=='desk'||s.viewer==='phone'||!previous)return false
 expireRequests(s,now)
 const copy=structuredClone(s),r=findRequest(copy,key)
 let plan=ownerReview(copy,r)
 if(!plan||plan.blocked||plan.token!==previous)return false
 if(signIn){
  if(!returnFromSignIn(copy,device,r,signIn,previous))return false
  plan=ownerReview(copy,r)
  if(!plan||plan.blocked)return false
  r.approved=plan.token
 }else if(r.status!=='needs_user')return false
 if(plan.active?.some(x=>x.login)){
  const started=apply(copy,r,plan)
  if(!started)return false
  r.local=started.local
  const next=ownerReview(copy,r)
  if(!next||next.blocked)return false
  if(!signIn)awaitSignIn(copy,r,next.token)
  else r.approved=next.token
 }else{
  const outcome=apply(copy,r,plan)
  if(!outcome||!completeRequest(copy,r,outcome.result,outcome.local))return false
 }
 Object.assign(s,copy)
 return r.status
}
