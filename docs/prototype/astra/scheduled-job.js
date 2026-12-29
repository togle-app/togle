// The sample clock advances while the preview is open. Due work produces a
// simulated report. An explicit case can also advance a single slot.
// The list holds job summaries. Instructions are read only by an authorized
// editor and are never copied into a shared row, report, task or terminal.
import {computers,canWrite,profilesFor,uid,visible} from './model.js'
import {phoneMember} from './access.js'
import {timeRequest} from './time-request.js'
import {geniHost} from './host-geni.js'
import {checkMeter,checkReserve} from './task-checks.js'
import {reviewLifetime} from './session-state.js'

export const scheduleCadences=[['once','Once'],['daily','Daily'],['weekdays','Weekdays'],['weekly','Weekly']]
export const jobZones={pc:'Europe/Berlin',vps:'UTC'}
export const jobHosts=s=>computers(s).sort((a,b)=>Number(b===s.preferredJobHost)-Number(a===s.preferredJobHost))
export const jobZone=host=>jobZones[host]||'UTC'
// All other Astra calendars use this same sample instant, 9:15 AM in Berlin.
const localNow=host=>host==='pc'?'2026-09-15 09:15':'2026-09-15 07:15'
const shifted=(datetime,minutes)=>new Date(Date.parse(datetime.replace(' ','T')+':00Z')+minutes*60000).toISOString().slice(0,16).replace('T',' ')
const nextDay=(day,distance=1)=>shifted(day+' 00:00',distance*1440).slice(0,10)
export const sampleNow=(s,host,now=Date.now())=>shifted(localNow(host),s.clockOrigin?Math.max(0,Math.floor((now-s.clockOrigin)/60000)):0)
const weekday=day=>![0,6].includes(new Date(day+'T00:00:00Z').getUTCDay())
const matchingDay=(day,cadence)=>{
 while(cadence==='weekdays'&&!weekday(day))day=nextDay(day)
 return day
}
export function firstDay(host,cadence,at,day,now=localNow(host)){
 const today=now.slice(0,10)
 const date=day==='tomorrow'?nextDay(today):day==='today'?today:day||((today+' '+at)<=now?nextDay(today):today)
 if(!/^\d{4}-\d{2}-\d{2}$/.test(date))return ''
 const candidate=new Date(date+'T00:00:00Z')
 if(!Number.isFinite(candidate.valueOf())||candidate.toISOString().slice(0,10)!==date)return ''
 return matchingDay(date,cadence)
}

export function scheduleIntent(s,device,text='',explicitHost){
 const parsed=timeRequest(text)
 const {cadence,weekday,minutes,phrase}=parsed
 let {work,named}=parsed
 if(!named&&phrase){
  // A timing phrase can precede the task. Match a real computer name
  // before treating words like “on staging” as a device.
  const names=computers(s).map(id=>s.devices[id].name).sort((a,b)=>b.length-a.length)
  named=names.find(name=>work.toLowerCase().endsWith(' on '+name.toLowerCase()))
  if(named)work=work.slice(0,-named.length-4).trim()
 }
 const request=named?.trim().toLowerCase()
 const host=request?(jobHosts(s).find(id=>s.devices[id].name.toLowerCase()===request)||
  (request==='this computer'?geniHost(s,device):'')):explicitHost||jobHosts(s).find(h=>!jobAccess(s,device,h)&&
   profilesFor(h,'work',s).some(p=>!workerIssue(s,p,true)))||''
 let {at,day}=parsed
 const now=sampleNow(s,host)
 if(minutes!==undefined){
  const future=minutes>0&&minutes<=525600?shifted(now,minutes):''
  day=future.slice(0,10)
  at=future.slice(11)
 }
 if(weekday>=0){
  const today=now.slice(0,10)
  const offset=(7+weekday-new Date(today+'T00:00:00Z').getUTCDay())%7
  day=nextDay(today,offset||((today+' '+at<=now||/next /i.test(phrase))?7:0))
 }
 return {host,at,day,cadence,named,phrase,title:work.length<=65&&!work.includes('\n')?work:'',instructions:work}
}

export function jobVisible(s,device,job){
 if(!job?.host)return true
 return visible(s,device,job.host)&&(device==='desk'||!!s.grants[job.host]?.schedule)
}
export function jobAccess(s,device,host){
 if(!jobHosts(s).includes(host))return 'Choose a shared computer to run this task.'
 if(!jobVisible(s,device,{host}))return 'Schedule access is off on '+s.devices[host].name+'. Check access on the managing computer.'
 if(!s.live[host]||device==='phone'&&!s.live.phone)return s.devices[host].name+' is offline. Missed runs are skipped.'
 if(!canWrite(s,host,device))return 'Review terminal input and schedule access on '+s.devices[host].name+'.'
 return ''
}
function grantKey(s,device,host){
 return device==='phone'?JSON.stringify([s.membership.version,s.grants[host]?.scheduleVersion||0]):'desktop'
}
export function canEditJob(s,device,job){
 return !!job&&job.kind==='job'&&!jobAccess(s,device,job.host)&&
  (device==='desk'&&job.host==='pc'||job.creator===device&&job.grant===grantKey(s,device,job.host))
}
const workerFor=(s,j)=>profilesFor(j.host,j.account,s).find(p=>p.id===j.profile&&j.tool===p.tool)
function workerIssue(s,p,automatic){
 if(!p)return 'Choose an available agent on this computer and account.'
 const meter=checkMeter(s,p)
 if(automatic&&(!meter?.fresh||meter.signedIn===false||meter.subscribed===false||!Number.isFinite(meter.remaining)||meter.remaining>100))
  return 'Automatic runs need a recent Codex subscription reading. Use a regular task for a manual start.'
 if(meter?.fresh&&meter.remaining<=checkReserve(s))return 'Wait for an allowance above the '+checkReserve(s)+'% reserve.'
 return ''
}
const bytes=value=>new TextEncoder().encode(value).length
const findJob=(s,id)=>s.routines.find(j=>j.kind==='job'&&j.id===id)
export function jobProblem(s,device,proposal){
 const {host,account,title,instructions,project,day,at,cadence,version,id}=proposal
 const access=jobAccess(s,device,host)
 if(access)return access
 if(!id||!version&&s.routines.some(j=>j.id===id))return 'The schedule changed. Open the current list.'
 if(s.prefs.shared.worker==='Read only')return 'Worker access is read only. Check Ask Geni settings.'
 if(version){
  const current=findJob(s,id)
  if(current?.version!==version||current.host!==host||!canEditJob(s,device,current))return 'The schedule or editing permission changed. Reopen the job.'
 }else if(s.routines.filter(j=>j.host===host).length>=24)return 'This computer already has 24 scheduled jobs.'
 if(!title?.trim()||!instructions?.trim()||!project?.trim())return 'Enter a title, instructions and project folder.'
 if(bytes(title)>180||bytes(instructions)>12000||bytes(project)>256||
  /[\u0000-\u001f\u007f]/.test(title+project)||/[\u0000-\u0008\u000b-\u001f\u007f]/.test(instructions))
  return 'Shorten the title, instructions or project path and remove control characters.'
 if(!scheduleCadences.some(([value])=>value===cadence)||!day||firstDay(host,cadence,at,day)!==day||
  !/^(?:[01]\d|2[0-3]):[0-5]\d$/.test(at)||(day+' '+at)<=sampleNow(s,host))
  return 'Choose a future date and time in '+jobZone(host)+(cadence==='weekdays'?' on a weekday.':'.')
 if(s.routines.some(j=>j.kind==='job'&&j.id!==id&&j.next&&j.host===host&&j.account===account&&j.project===project&&
  j.profile===proposal.profile&&j.at===at&&j.cadence===cadence&&(cadence!=='once'||j.next===day)&&s.jobInstructions?.[j.id]===instructions))
  return 'This task is already scheduled on '+s.devices[host].name+'. Open its current schedule.'
 return workerIssue(s,workerFor(s,proposal),true)
}

function signature(s,device,p){
 const profile=workerFor(s,p)
 return JSON.stringify([device,p,jobZone(p.host),grantKey(s,device,p.host),profile,checkMeter(s,profile),checkReserve(s)])
}
export function reviewJob(s,device,p,now=Date.now()){
 if(jobProblem(s,device,p))return null
 return {token:uid(),proposal:{...p},signature:signature(s,device,p),expires:now+reviewLifetime}
}
export function reviewProblem(s,device,review,now=Date.now()){
 if(!review||now>=review.expires||s.usedJobReviews?.[review.token])return 'This review expired or was used. Review the schedule again.'
 if(review.signature!==signature(s,device,review.proposal))return 'The computer, permission or agent changed. Review the schedule again.'
 return jobProblem(s,device,review.proposal)
}
export function saveJob(s,device,review,now=Date.now()){
 if(reviewProblem(s,device,review,now))return false
 const p=review.proposal
 if(!p.id||!p.version&&s.routines.some(j=>j.id===p.id))return false
 const current=findJob(s,p.id)
 const job={kind:'job',id:p.id,version:(current?.version||0)+1,host:p.host,zone:jobZone(p.host),
  creator:device,grant:grantKey(s,device,p.host),account:p.account,title:p.title,project:p.project,profile:p.profile,tool:p.tool,
  when:scheduleCadences.find(([id])=>id===p.cadence)[1],cadence:p.cadence,next:p.day,at:p.at,
  active:current?.next?current.active:true,history:current?.history||[]}
 s.jobInstructions={...s.jobInstructions,[job.id]:p.instructions}
 s.usedJobReviews={...s.usedJobReviews,[review.token]:true}
 s.routines=[job,...s.routines.filter(r=>r.id!==job.id)]
 return true
}
export function jobActionProblem(s,device,reference,action){
 const job=findJob(s,reference?.id)
 if(!job||job.host!==reference.host||job.version!==reference.version)return 'The schedule changed. Review its latest status.'
 if(reference.controlGrant&&reference.controlGrant!==grantKey(s,device,job.host))return 'Schedule access changed. Reopen the job.'
 const access=jobAccess(s,device,job.host)
 if(access)return access
 if(action==='remove')return canEditJob(s,device,job)?'':'Only the original creator or owning computer can remove this job.'
 if(!job.next)return 'This one-time run is complete.'
 if(action==='pause'&&job.active)return ''
 if(action==='preview'&&job.active)return ''
 if(action==='run'||action==='resume'&&!job.active){
  if(s.prefs.shared.worker==='Read only')return 'Worker access is read only.'
  return workerIssue(s,workerFor(s,job),action==='resume')
 }
 return 'Choose an available action.'
}
export function jobReference(s,device,job){
 return {id:job.id,host:job.host,version:job.version,controlGrant:grantKey(s,device,job.host)}
}
export function changeJob(s,device,reference,action){
 if(jobActionProblem(s,device,reference,action))return false
 const job=findJob(s,reference.id)
 if(action==='remove'){
  s.routines=s.routines.filter(r=>r!==job)
  delete s.jobInstructions[job.id]
  return true
 }
 job.version++
 if(action==='pause'||action==='resume'){
  job.active=action==='resume'
  return true
 }
 recordRun(s,job,action==='preview')
 return true
}
function recordRun(s,job,scheduled,blocked=''){
 const when=scheduled?job.next+' '+job.at:sampleNow(s,job.host)
 const issue=blocked||scheduled&&(s.prefs.shared.worker==='Read only'?'Worker access is read only.':workerIssue(s,workerFor(s,job),true))
 job.history=[{id:uid(),when,scheduled,state:issue?'Skipped':'Ready',summary:issue||'Sample report ready for review. Nothing was sent.'},...job.history].slice(0,12)
 if(scheduled){
  job.next=job.cadence==='once'?null:matchingDay(nextDay(job.next,job.cadence==='weekly'?7:1),job.cadence)
  if(!job.next)job.active=false
 }
}

// The owner runs due slots once, even when both desktop and phone are visible.
// A revoked grant, a missed slot or an offline owner never creates late work.
export function settleSchedules(s,now=Date.now()){
 for(const job of s.routines){
  if(job.kind!=='job'||!job.next||!job.active)continue
  const time=sampleNow(s,job.host,now)
  if(job.next+' '+job.at>time)continue
  // A saved job runs on its host. Only a phone request needs a phone grant.
  const revoked=job.creator==='phone'&&!phoneMember(s)||job.grant!==grantKey(s,job.creator,job.host)
  const blocked=job.next+' '+job.at<time?'This computer missed the scheduled time.':
   !s.live[job.host]?'The computer was offline.':
   revoked?'Access changed.':
   s.call?'A live meeting was in progress.':''
  recordRun(s,job,true,blocked)
  // Skip all elapsed slots in one pass if a laptop wakes up after a long gap.
  if(job.next&&job.next+' '+job.at<=time){
   const next=firstDay(job.host,job.cadence,job.at,undefined,time)
   const gap=job.cadence==='weekly'?(new Date(job.next).getUTCDay()-new Date(next).getUTCDay()+7)%7:0
   job.next=nextDay(next,gap)
  }
  job.version++
 }
}

export function scheduleText(s,job){
 const phrase=job.cadence==='weekdays'?'every weekday':job.cadence==='daily'?'daily':job.cadence==='weekly'?
  'every '+new Date(job.next).toLocaleDateString('en-US',{weekday:'long',timeZone:'UTC'}):job.next||'tomorrow'
 return (s.jobInstructions?.[job.id]||job.title)+' '+phrase+' at '+job.at
}
export function scheduleSummary(job){
 if(!job.next)return 'Completed'
 const next=new Date(job.next).toLocaleDateString('en-US',{weekday:'short',month:'short',day:'numeric',timeZone:'UTC'})
 const frequency=job.cadence==='once'?'':job.when+' · '
 return frequency+next+' at '+job.at+' '+job.zone
}
// A single intentional submission authorizes the resolved request. Never ask
// for separate CLI, folder, cadence and host fields or save an ambiguous time.
export function scheduleFromText(s,device,input,{locations=[],host,account='work',editing,details=''}={}){
 const raw=input.trim()
 if(editing&&!canEditJob(s,device,editing))return {error:'This schedule is no longer editable here.'}
 const parsed=scheduleIntent(s,device,raw,editing?.host||host)
 const {at,cadence,instructions,phrase,named}=parsed
 if(!instructions)return {error:'What should I do? Try “Review builds every weekday at 9 AM”.'}
 if(!phrase||/\b(every|daily|weekdays|tomorrow|today|at \d|instead of|except|until)\b/i.test(instructions))
  return {error:'When should I do that? Add a time like “tomorrow at 3 PM” or “every Monday at 9”.'}
 if(!parsed.host)return {error:named?'I can’t find that computer. Check its name in Devices.':'No connected computer can schedule this right now.'}
 const target=parsed.host
 if(editing&&editing.host!==target)return {error:'This task stays on its original computer. Create a separate task to run elsewhere.'}
 const access=jobAccess(s,device,target)
 if(access)return {error:access}
 if(!at)return {error:'That time is invalid. Try “at 3 PM”.'}
 const day=firstDay(target,cadence,at,parsed.day,sampleNow(s,target))
 const scope=editing?.account||account
 const worker=editing?workerFor(s,editing):profilesFor(target,scope,s).find(p=>p.tool==='Codex')
 const project=editing?.project||locations.find(p=>p.host===target&&p.account===scope)?.folder||
  s.sessions.find(x=>x.host===target&&x.account===scope)?.project||'workspace'
 const words=instructions.split(/[.!?\n]/)[0].trim().split(/\s+/)
 const label=words.slice(0,8).join(' ').slice(0,54).trim()||'Scheduled task'
 const title=label[0].toUpperCase()+label.slice(1)
 const p={id:editing?.id||uid(),version:editing?.version,host:target,account:scope,project,
  profile:worker?.id,tool:worker?.tool,title,instructions:[instructions,details.trim()].filter(Boolean).join('\n'),day,at,cadence}
 const error=jobProblem(s,device,p)
 if(error)return {error}
 const receipt=reviewJob(s,device,p)
 if(!receipt||!saveJob(s,device,receipt))return {error:'The task changed. Please send the request again.'}
 return {jobId:p.id,host:target}
}
