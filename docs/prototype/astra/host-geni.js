// Geni lives on the computer. Phone access is independent of terminal access.
// Only submitted normal turns belong here. Meeting data and unsent text stay out.
export function assistants(){
 const instance=()=>({name:'Geni',enabled:true,phoneAccess:true,suggestions:true,memory:true,
  memories:['Prefer a 30-minute meeting when the length is open.'],
  skills:[{name:'morning',text:'What needs my attention?'}],turns:[]})
 return {pc:instance(),vps:instance()}
}
export const geniHost=(s,device)=>device==='desk'?'pc':s.prefs.phone.geniHost
export function geniAccess(s,device){
 const host=geniHost(s,device),geni=s.assistants[host]
 if(!geni||!['desk','phone'].includes(device))return 'denied'
 if(device==='phone'&&(!s.prefs.shared.signedIn||!geni.phoneAccess))return 'denied'
 if(!geni.enabled)return 'disabled'
 if(!s.live[host]||device==='phone'&&!s.live.phone)return 'offline'
 return 'online'
}
export function conversation(s,device){
 if(geniAccess(s,device)!=='online')return []
 const turns=s.assistants[geniHost(s,device)].turns
 if(device==='desk')return turns
 return turns.filter(t=>{
  const group=t.agentId&&s.sessions.find(x=>x.id===t.agentId)
  const task=t.taskId&&s.tasks.find(x=>x.id===t.taskId)
  return (!t.agentId||s.grants[group?.host]?.tasks)&&(!t.taskId||s.grants[task?.host]?.tasks)
 })
}
export function postToGeni(s,device,host,turn){
 if(!turn.text?.trim()||host!==geniHost(s,device)||geniAccess(s,device)!=='online')return false
 const history=s.assistants[host].turns
 if(history.some(t=>t.id===turn.id))return false
 history.push({...turn})
 return true
}
