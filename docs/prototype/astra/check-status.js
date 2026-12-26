// A check reads one existing tool. Keep one report, the latest attempt and the
// schedule state per binding. The preview never launches a process or a timer.
import {accounts,agentPane,taskGroup,time} from './model.js'
import {inboxKinds,inspect,kindOf,roles,serviceAllowed} from './mcp.js'
import {checkMeter,checkReserve} from './task-checks.js'
import {jobAccess,jobVisible,jobZones} from './scheduled-job.js'
import {phoneMember} from './access.js'

// native/session/src/service_agents.rs uses a five-minute service setup offer.
export const sourceReviewLifetime=300_000
const sampleNow=555 // Tuesday 09:15 in Berlin, 07:15 UTC
const lastPublished=sampleNow-1
const permission=kind=>kind==='cal'?'calendar':'inbox'
const keyFor=(account,service)=>account+':'+service
const grant=(s,host)=>[s.membership.version,s.grants[host]?.setupVersion||0].join(':')
const projectOf=(s,b)=>s.agents.find(a=>a.id===b.id)?.project
const cadence=service=>service==='cal'?'Every 30 minutes':'Weekdays at 9:00 AM'
const nextLabel=(host,service)=>service==='cal'?'Today at 9:30 AM':host==='vps'?'Today at 11:00 AM':'Tomorrow at 9:00 AM'
const identity=(s,b)=>JSON.stringify([b.version,b.id,b.host,b.profile,b.source,projectOf(s,b),jobZones[b.host]])
const hasSetup=(s,device,host)=>device==='desk'||device==='phone'&&phoneMember(s)&&s.grants[host]?.setupChecks===true

function source(s,device,account,service){
 if(!['desk','phone'].includes(device)||s.viewer&&s.viewer!==device||!Object.hasOwn(accounts,account)||!Object.hasOwn(roles,service))return null
 const b=s.bindings[account]?.[service]
 if(!b||!jobZones[b.host]||!serviceAllowed(s,device,b.host,permission(service)))return null
 const route=inspect(s,account,service)
 if(route.issue==='denied')return null
 const key=keyFor(account,service),saved=s.sourceChecks?.[key]
 const record=saved?.binding===b.version?saved:null
 return {b,key,route,record,account,service}
}

const messages={
 offline:'Reconnect the original computer to check this source.',
 expired:'The connection expired. Restore it in Connected tools.',
 missing:'The assigned tool is unavailable. Review Connected tools.',
 identity:'The original account or profile changed. Review Connected tools.'
}
function report(s,src,at){
 const {b,account,service}=src
 const rows=s.data[b.source]
 if(!Array.isArray(rows)||rows.some(row=>!row?.id||row.account!==account||
  (service==='cal'?!Number.isFinite(row.day)||!row.title:kindOf(row)!==service||!row.subject)))return null
 if(new Set(rows.map(row=>row.id)).size!==rows.length)return null
 return {at,count:rows.length}
}
export function sourceStatus(s,device,account,service){
 const src=source(s,device,account,service)
 if(!src)return null
 const {b,key,route,record}=src
 const scheduled=record?.schedule||'off'
 const published=record?.report||(route.ready?report(s,src,lastPublished):null)
 const setup=hasSetup(s,device,b.host)
 const other=record?.owner&&record.owner!==device&&!(device==='desk'&&b.host==='pc')
 const reason=messages[route.issue]||(!route.ready?'Review the source connection.':
  !setup?'This phone can read reports. Allow background check setup on '+s.devices[b.host].name+' to manage checks.':
  other?'Manage this check on the device that set it up.':'')
 return {key,account,service,host:b.host,name:roles[service],schedule:scheduled,reason,
  summaryOnly:service!=='cal'&&!serviceAllowed(s,device,b.host,'inboxChat'),
  latest:record?.last||null,updated:published?time(published.at):'No report yet',count:published?.count,
  next:scheduled==='active'?nextLabel(b.host,service):scheduled==='off'?'Not scheduled':'Paused'}
}
export function sourceRows(s,device,kind,account='all'){
 const kinds=kind==='calendar'?['cal']:kind==='inbox'?inboxKinds:[]
 return Object.keys(accounts).filter(k=>account==='all'||k===account)
  .flatMap(k=>kinds.map(name=>sourceStatus(s,device,k,name))).filter(Boolean)
}

// Offline is temporary. Withdrawing setup or changing the original worker
// requires new verification, even if access is subsequently restored.
export function settleSourceChecks(s){
 for(const [key,r] of Object.entries(s.sourceChecks||{})){
  const [account,service]=key.split(':')
  const b=s.bindings[account]?.[service]
  if(!b||r.binding!==b.version){delete s.sourceChecks[key];continue}
  if(!['active','paused'].includes(r.schedule))continue
  const g=s.grants[b.host]
  const lost=r.owner==='phone'&&(!hasSetup(s,'phone',b.host)||!g?.[permission(service)]||r.grant!==grant(s,b.host))
  const route=inspect(s,account,service)
  if(lost||r.identity!==identity(s,b)||!route.ready&&route.issue!=='offline'){
   r.schedule='verify'
   r.version++
  }
 }
}

function worker(s,device,src){
 const {b,account}=src,project=projectOf(s,b)
 const profile=s.profiles.find(p=>p.host===b.host&&p.account===account&&p.id===b.profile&&!p.hidden)
 if(!profile||typeof project!=='string'||!project.trim())return null
 const busy=s.sessions.some(x=>x.host===b.host&&x.account===account&&agentPane(x)?.profile===profile.id&&
  s.tasks.some(t=>taskGroup(s,t)===x&&['working','waiting'].includes(t.status)))
 const codex=profile.tool==='Codex',meter=checkMeter(s,profile),reserve=checkReserve(s)
 const fresh=meter?.fresh&&meter.signedIn!==false&&meter.subscribed!==false&&Number.isFinite(meter.remaining)&&meter.remaining>=0&&meter.remaining<=100
 const local=device==='desk'&&b.host==='pc'&&['Claude Code','Hermes'].includes(profile.tool)
 const problem=!codex&&!local?'Use the original computer for a one-time check with this CLI.':
  busy?'The assigned agent is busy or waiting for input. Finish that turn first.':
  codex&&!fresh?'A current Codex subscription reading is required.':
  codex&&meter.remaining<=reserve?'Wait for the Codex allowance to rise above the '+reserve+'% reserve.':''
 return {project,profile:profile.id,tool:profile.tool,zone:jobZones[b.host],codex,problem,
  reading:fresh&&(device==='desk'||s.grants[b.host]?.usage)?meter.remaining+'% remaining · '+reserve+'% reserve':null}
}

export function reviewSourceCheck(s,device,account,service,issued=Date.now()){
 const row=sourceStatus(s,device,account,service)
 if(!row||row.reason)return null
 const src=source(s,device,account,service)
 const context=worker(s,device,src)
 if(!context)return null
 const {b,record}=src
 return {...context,account,service,device,host:b.host,cadence:cadence(service),issued,
  version:record?.version||0,binding:b.version,worker:b.id,grant:device==='phone'?grant(s,b.host):null,
  schedule:row.schedule,action:row.schedule==='active'?'pause':row.schedule==='paused'?'resume':'schedule'}
}
export function sourceReviewProblem(s,device,review,now=Date.now()){
 if(!review||review.device!==device)return 'Review this check on the device that opened it.'
 if(!Number.isFinite(now)||!Number.isFinite(review.issued)||review.issued>now||now-review.issued>=sourceReviewLifetime)return 'The five-minute review expired. Check the latest details.'
 const current=reviewSourceCheck(s,device,review.account,review.service,review.issued)
 if(!current||JSON.stringify(current)!==JSON.stringify(review))return 'The source, access or schedule changed. Review the latest details.'
 return ''
}
export function applySourceCheck(s,device,review,action,now=Date.now()){
 if(sourceReviewProblem(s,device,review,now))return false
 if(action!=='once'&&action!==review.action||action!=='pause'&&review.problem||action!=='once'&&!review.codex)return false
 const src=source(s,device,review.account,review.service)
 const {b,key,record}=src
 const result={...record,binding:b.version,version:(record?.version||0)+1,schedule:review.schedule}
 if(action==='pause'||action==='resume'){
  result.schedule=action==='pause'?'paused':'active'
 }else{
  // Reject an invalid sample result without replacing the last published data.
  const next=s.failedSourceCheck===key?null:report(s,src,sampleNow)
  if(s.failedSourceCheck===key)delete s.failedSourceCheck
  result.last={at:sampleNow,failed:!next}
  if(!next)result.report=record?.report||report(s,src,lastPublished)
  else{
   result.report=next
   if(action==='schedule'){
    result.schedule='active'
    result.owner=device
    result.grant=review.grant
    result.identity=identity(s,b)
   }
  }
 }
 s.sourceChecks={...s.sourceChecks,[key]:result}
 return true
}

// Scheduled shows the same source schedules as Check status. No task, CLI
// session, job instructions or second schedule is created for the task list.
export function scheduledSources(s,device){
 return ['inbox','calendar'].flatMap(kind=>sourceRows(s,device,kind))
  .filter(row=>row.schedule!=='off'&&jobVisible(s,device,row))
  .map(row=>({...row,kind:'source',id:'source:'+row.key,title:accounts[row.account].name+' '+row.name+' checks',
   active:row.schedule==='active',when:cadence(row.service),at:jobZones[row.host]}))
}

export function reviewSourceRemoval(s,device,account,service,issued=Date.now()){
 const plan=reviewSourceCheck(s,device,account,service,issued)
 if(!plan||plan.schedule==='off'||jobAccess(s,device,plan.host))return null
 const record=s.sourceChecks[keyFor(account,service)]
 const local=device==='desk'&&plan.host==='pc'
 if(!local&&(record.owner!==device||record.grant!==plan.grant))return null
 return {plan,owner:record.owner,action:'remove',
  scheduleGrant:device==='phone'?s.grants[plan.host].scheduleVersion||0:null}
}
export function removalProblem(s,device,review,now=Date.now()){
 const plan=review?.plan
 const issue=sourceReviewProblem(s,device,plan,now)
 if(issue)return issue
 const current=reviewSourceRemoval(s,device,plan.account,plan.service,plan.issued)
 return !current||JSON.stringify(current)!==JSON.stringify(review)?'Removal access changed. Review the current schedule.':''
}
export function removeSourceCheck(s,device,review,now=Date.now()){
 if(removalProblem(s,device,review,now))return false
 const key=keyFor(review.plan.account,review.plan.service)
 const {binding,version,report,last}=s.sourceChecks[key]
 s.sourceChecks[key]={binding,version:version+1,report,last,schedule:'off'}
 return true
}
