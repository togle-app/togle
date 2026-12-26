// Sample state only. Signing into Togle, connecting a CLI and opting in
// to a launch email are independent choices. None buys a subscription.
export function newPlan(tier='free'){
 return {tier,waitlisted:false,online:true,ending:false,sync:false,backup:[],monitor:null}
}
export function planStatus(s){
 if(!s.prefs.shared.signedIn)return 'free'
 if(s.plan?.tier==='pro')return 'pro'
 if(s.plan?.waitlisted)return 'waitlist'
 return s.plan?.tier==='expired'?'expired':'free'
}
export const hasPro=s=>planStatus(s)==='pro'
export const serviceReady=s=>hasPro(s)&&s.plan.online

export function waitlist(s,device,join){
 if(device!=='desk'||!s.prefs.shared.signedIn||hasPro(s)||typeof join!=='boolean'||!s.plan.online)return false
 s.plan.waitlisted=join
 return true
}
export function stopManagedWork(s){
 if(s.plan.monitor)s.release.version++
 s.plan.monitor=null
 s.plan.sync=false
 s.prefs.shared.studio=false
 s.prefs.desk.studioMeetings=false
 if(s.prefs.desk.microphone==='Togle Microphone')s.prefs.desk.microphone='System default'
}

// Demonstrate opt-in history sync with one narrow scope. Copy finished
// reports only, never prompts, private notes, account tokens or CLI output.
export function syncReports(s){
 if(!s.plan?.sync||!serviceReady(s)||!s.live.pc)return
 const records=s.plan.backup
 for(const job of s.routines){
  if(job.host!=='pc'||job.kind!=='job')continue
  for(const {id,when,state,summary,scheduled} of job.history){
   if(!records.some(row=>row.job===job.id&&row.id===id))
    records.push({job:job.id,title:job.title,id,when,state,summary,scheduled})
  }
 }
}
export function setSync(s,device,on){
 if(device!=='desk'||typeof on!=='boolean'||on&&(!serviceReady(s)||!s.live.pc))return false
 s.plan.sync=on
 if(on)syncReports(s)
 return true
}
export function missingReports(s){
 if(!serviceReady(s)||!s.live.pc)return []
 return s.plan.backup.filter(row=>s.routines.some(job=>job.kind==='job'&&job.host==='pc'&&job.id===row.job&&!job.history.some(r=>r.id===row.id)))
}
export function restoreReports(s,device){
 if(device!=='desk')return false
 const missing=missingReports(s)
 for(const row of missing){
  const {id,when,state,summary,scheduled}=row
  s.routines.find(j=>j.id===row.job).history.push({id,when,state,summary,scheduled})
 }
 return missing.length>0
}
