import {hasPro,serviceReady,stopManagedWork,syncReports} from './plans.js'

// One optional sample phone can receive separate permissions for each computer.
// These transitions contain no enrollment secrets or real network operations.

export const membership=()=>({paired:true,version:1,pending:false})
export const phoneMember=s=>!!s.membership?.paired&&serviceReady(s)
// The desktop owns pc. Viewing another computer from this desktop or phone
// uses the managed relay. The original host can still run its own work.
export const reachesHost=(s,device,host)=>device==='desk'?host==='pc'||serviceReady(s):device==='phone'&&phoneMember(s)
export function grantProof(s,device,host,kind='project'){
 if(device!=='phone'||!host||host==='phone')return null
 return [s.membership.version,host,kind,s.grants[host]?.[kind+'Version']||0].join('/')
}
export function changeMembership(s,device,action,version){
 const member=s.membership
 if(device!=='desk'||!member||!s.prefs.shared.signedIn||!s.live.pc||member.version!==version)return false
 if((action==='invite'||action==='approve')&&!serviceReady(s))return false
 if(action==='invite'&&!member.paired&&!member.pending)member.pending=true
 else if(action==='cancel'&&member.pending)member.pending=false
 else if(action==='approve'&&member.pending&&!member.paired&&s.live.phone){
  member.pending=false
  member.paired=true
 }else if(action==='remove'&&member.paired){
  member.paired=false
  for(const [host,grants] of Object.entries(s.grants)){
   for(const key of Object.keys(grants))if(typeof grants[key]==='boolean')grants[key]=false
   grants.checksVersion=(grants.checksVersion||0)+1
   grants.scheduleVersion=(grants.scheduleVersion||0)+1
   grants.setupVersion=(grants.setupVersion||0)+1
   s.assistants[host].phoneAccess=false
  }
  s.sharedBriefs={}
  endPhoneApprovals(s)
 }else return false
 member.version++
 return true
}
function endPhoneApprovals(s){
 for(const a of Object.values(s.assistants))delete a.transient
 if(s.release.watch?.device==='phone')s.release.watch=null
 for(const goal of s.goals)if(goal.device==='phone'&&['implement','review'].includes(goal.phase))goal.paused=true
 for(const settings of Object.values(s.taskChecks||{})){
  if(settings.queue?.device==='phone'){
   settings.queue=null
   if(settings.automatic)settings.automatic.stopped=true
   settings.version++
  }
 }
}
export function signIn(s,device,value){
 if(device!=='desk'||typeof value!=='boolean'||s.prefs.shared.signedIn===value)return false
 s.prefs.shared.signedIn=value
 s.membership.pending=false
 s.membership.version++
 if(!value){
  endPhoneApprovals(s)
  stopManagedWork(s)
 }
 return true
}

// Renewal and availability changes are simulated, never a checkout.
export function planAction(s,device,action){
 if(device!=='desk'||!s.prefs.shared.signedIn)return false
 const plan=s.plan
 if(action==='preview'&&!hasPro(s)&&plan.online){
  plan.tier='pro'
  plan.ending=false
  plan.waitlisted=false
  return true
 }
 if(!hasPro(s))return false
 if(action==='restore'&&!plan.online){
  plan.online=true
  syncReports(s)
  return true
 }
 if(action==='cancel'&&plan.online&&!plan.ending)plan.ending=true
 else if(action==='resume'&&plan.online&&plan.ending)plan.ending=false
 else if(action==='expire'&&plan.ending){
  plan.tier='expired'
  plan.ending=false
  plan.online=true
  stopManagedWork(s)
 }else if(action==='outage'&&plan.online){
  plan.online=false
  if(plan.monitor)s.release.version++
 }else return false
 if(!serviceReady(s)){
  s.membership.pending=false
  s.membership.version++
  endPhoneApprovals(s)
 }
 return true
}

export function connectStudio(s,device,on){
 if(device!=='desk'||typeof on!=='boolean'||on&&(!hasPro(s)||!s.live.pc||!s.studioReady))return false
 s.prefs.shared.studio=on
 if(!on&&s.prefs.desk.microphone==='Togle Microphone')s.prefs.desk.microphone='System default'
 return true
}
export function microphoneChoices(s,device){
 const choices=['System default','Built-in microphone','Headset']
 if(device==='desk'&&hasPro(s)&&s.studioReady&&s.prefs.shared.studio)choices.push('Togle Microphone')
 return choices
}
