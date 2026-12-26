import {phoneMember,reachesHost} from './access.js'
import {currentArea} from './account-scope.js'

// Each computer has a default CLI for normal chat. Changing it keeps the
// previous profile's history separate from the one now answering.
export function assistants(){
 const instance=profile=>({name:'Geni',profile,history:{},enabled:true,phoneAccess:true,suggestions:true,memory:true,
  memories:['Prefer a 30-minute meeting when the length is open.'],
  skills:[{name:'morning',text:'What needs my attention?'}],turns:[]})
 return {pc:instance('work-codex'),vps:instance('work-claude')}
}
export const geniHost=(s,device)=>device==='desk'?'pc':s.prefs.phone.geniHost
export function hostAccess(s,device,host){
 const geni=s.assistants[host]
 if(!geni||!reachesHost(s,device,host)||device==='phone'&&!geni.phoneAccess)return 'denied'
 if(!geni.enabled)return 'disabled'
 if(!s.live[host]||device==='phone'&&!s.live.phone)return 'offline'
 return 'online'
}
const profileKey=p=>p&&JSON.stringify([p.host,p.id,p.account,p.tool])
export function assistantProfile(s,host){
 const a=s.assistants[host]
 const profile=s.profiles.find(p=>p.id===a?.profile&&p.host===host&&!p.hidden)
 return !a?.scope||a.scope===profileKey(profile)?profile:undefined
}
export function selectAssistant(s,host,profile){
 const a=s.assistants[host]
 const chosen=s.profiles.find(p=>p.id===profile&&p.host===host&&!p.hidden)
 if(s.viewer==='phone'||!a||!chosen)return false
 const prior=a.scope||profileKey(assistantProfile(s,host))
 if(prior)a.history[prior]=a.turns
 if(prior!==profileKey(chosen))delete a.transient
 a.profile=profile
 a.scope=profileKey(chosen)
 a.turns=a.history[a.scope]||[]
 return true
}
export function geniAccess(s,device){
 const host=geniHost(s,device)
 const access=hostAccess(s,device,host)
 return access==='online'&&!assistantProfile(s,host)?'missing':access
}
// The native paired-Geni worker retains at most six complete exchanges for
// twenty minutes from the last answer when saved history is not shared.
const temporaryMs=20*60*1000
export const historyShared=(s,device,host=geniHost(s,device))=>device==='desk'||device==='phone'&&
 phoneMember(s)&&s.assistants[host]?.phoneAccess&&s.grants[host]?.history===true
// Task tabs use the same CLI and privacy policy, with distinct chat histories.
export const taskScope=tab=>['all','suggested','scheduled'].includes(tab)?{key:'tasks:'+tab}:null
const turnScope=t=>t.area||taskScope(t.taskTab)
export function conversationKey(s,device,host=geniHost(s,device),area=null){
 const a=s.assistants[host]
 const scope=a?.scope||profileKey(s.profiles.find(p=>p.id===a?.profile&&p.host===host))
 return JSON.stringify([device,host,scope,device==='phone'?s.membership.version:null,historyShared(s,device,host),area?.key])
}
function recent(s,host,now){
 const row=s.assistants[host]?.transient
 if(!row||now>=row.expires||hostAccess(s,'phone',host)!=='online'||!assistantProfile(s,host)||
  historyShared(s,'phone',host)||row.scope!==conversationKey(s,'phone',host))return null
 return row
}
export function clearTransient(s,now=Date.now()){
 for(const [host,a] of Object.entries(s.assistants)){
  if(a.transient&&!recent(s,host,now))delete a.transient
 }
}
function visibleTurns(s,device,now){
 if(geniAccess(s,device)!=='online')return []
 const host=geniHost(s,device)
 const turns=historyShared(s,device,host)?s.assistants[host].turns:recent(s,host,now)?.turns||[]
 return turns.filter(t=>turnVisible(s,device,t))
}
export function conversation(s,device,now=Date.now(),area=null){
 return visibleTurns(s,device,now).filter(t=>turnScope(t)?.key===area?.key)
}
export function phoneAssistants(s,now=Date.now()){
 const chosen=geniHost(s,'phone')
 return Object.fromEntries(Object.entries(s.assistants).map(([host,a])=>{
  const shared=historyShared(s,'phone',host)
  const visible=host===chosen?visibleTurns(s,'phone',now):[]
  const temporary=host===chosen&&!shared&&recent(s,host,now)
  return [host,{...a,memories:[],history:{},turns:shared?visible:[],
   transient:temporary?{...temporary,turns:visible}:undefined,
   skills:hostAccess(s,'phone',host)==='online'?a.skills:[]}]
 }))
}
function turnVisible(s,device,t){
 if(t.taskTab&&(!taskScope(t.taskTab)||t.area||t.taskId||t.agentId||t.mailId||t.eventId))return false
 if(t.receipt&&t.receipt.from!==device)return false
 if(t.area&&(!currentArea(s,device,t.area)||t.mailId||t.eventId||t.taskId||t.agentId))return false
 if(device==='desk')return true
 if(t.receipt?.membership&&t.receipt.membership!==s.membership.version)return false
 if(t.receipt?.jobId&&(!s.grants[t.receipt.host]?.schedule||!s.grants[t.receipt.host]?.tasks))return false
 const group=t.agentId&&s.sessions.find(x=>x.id===t.agentId)
 const task=t.taskId&&s.tasks.find(x=>x.id===t.taskId)
 if(t.agentId&&(!s.grants[group?.host]?.tasks||group?.geni&&hostAccess(s,device,group.host)==='denied'))return false
 if(t.taskId&&!s.grants[task?.host]?.tasks)return false
 if(t.mailId&&!s.inbox?.some(m=>m.id===t.mailId&&!m.summaryOnly))return false
 if(t.eventId&&!s.events?.some(e=>e.id===t.eventId))return false
 return true
}
export function postToGeni(s,device,host,turn,now=Date.now(),expected=conversationKey(s,device,host,turn&&turnScope(turn))){
 if(!turn?.id||typeof turn.text!=='string'||!turn.text.trim()||host!==geniHost(s,device)||geniAccess(s,device)!=='online'||!turnVisible(s,device,turn))return false
 if(!Number.isFinite(now)||expected!==conversationKey(s,device,host,turnScope(turn)))return false
 const a=s.assistants[host]
 const saved=historyShared(s,device,host)
 const turns=saved?a.turns:recent(s,host,now)?.turns||[]
 if(turns.some(t=>t.id===turn.id))return false
 if(saved){
  a.scope=profileKey(assistantProfile(s,host))
  a.turns.push({...turn})
 }else a.transient={scope:conversationKey(s,device,host),expires:now+temporaryMs,turns:[...turns.slice(-5),{...turn}]}
 return true
}
// Clearing a phone view cannot remove hidden turns attached to another
// project. A changed host, access mode or new turn invalidates its review.
export function conversationReview(s,device,now=Date.now(),area=null){
 const turns=conversation(s,device,now,area)
 return turns.length?JSON.stringify([conversationKey(s,device,geniHost(s,device),area),turns.map(t=>t.id)]):null
}
export function clearConversation(s,device,host,review,now=Date.now(),area=null){
 if(!review||host!==geniHost(s,device)||review!==conversationReview(s,device,now,area))return false
 const a=s.assistants[host]
 const saved=historyShared(s,device,host)
 const turns=saved?a.turns:a.transient.turns
 const keep=turns.filter(t=>turnScope(t)?.key!==area?.key||!turnVisible(s,device,t))
 turns.splice(0,turns.length,...keep)
 if(!saved&&!keep.length)delete a.transient
 return true
}
