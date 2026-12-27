// Only include information the viewer can open right now. Read markers
// contain IDs, never a second copy of a message, question or instruction.
import {accounts,appointments,niceDate,taskGroup,time,visible} from './model.js'
import {attention} from './attention.js'
import {agentView,briefStatus,roles} from './mcp.js'
import {geniAccess,geniHost} from './host-geni.js'
import {jobVisible} from './scheduled-job.js'
import {scheduleTiming} from './task-views.js'
import {sourceRows} from './check-status.js'
import {checkReserve} from './task-checks.js'
import {sessionVisible} from './session-state.js'

const plain=value=>value?.trim().toLowerCase().replace(/\s+/g,' ')
const toTask=t=>({page:'tasks',id:t.id})
const what=(s,t)=>s.devices[t.host].name+' · '+accounts[t.account].name
export function workCounts(s,tasks){
 const counts={working:0,waiting:0,offline:0}
 for(const t of tasks){
  if(!['working','waiting'].includes(t.status)||t.host==='phone')continue
  counts[s.live[t.host]?t.status:'offline']++
 }
 return counts
}
const scope=(s,device)=>[device,device==='phone'?s.membership.version:0,geniHost(s,device),s.assistants[geniHost(s,device)]?.profile].join(':')
function overlap(s,t,open){
 const group=taskGroup(s,t)
 if(!group||!['working','waiting'].includes(t.status))return ''
 const other=open.find(row=>{
  if(row.id===t.id||row.account!==t.account||row.host!==t.host||!['working','waiting'].includes(row.status))return false
  const peer=taskGroup(s,row)
  return peer&&peer.project===group.project&&peer.id!==group.id&&
   (plain(row.title)===plain(t.title)||plain(t.prompt)&&plain(t.prompt)===plain(row.prompt)||/\b(?:cleanup|clean up|remove unused)\b/i.test(t.title+' '+row.title))
 })
 return other?'Check overlap with '+other.title:''
}

export function assistantOverview(state,device){
 const decisions=[],activity=[]
 if(state.viewer&&state.viewer!==device||geniAccess(state,device)!=='online')return {decisions,activity,unread:0}
 const s=state.viewer?state:agentView(state,device)
 const seen=new Set(s.readNotices?.[scope(s,device)]||[])
 const pending=(key,title,detail,action,target,icon)=>decisions.push({key,title,detail,action,target,icon,read:seen.has(key)})
 const recent=(key,title,detail,target,icon)=>activity.push({key,title,detail,action:'Open',target,icon})
 const tasks=s.tasks.filter(t=>t.host!=='phone'&&visible(s,device,t.host)&&(!t.agent||sessionVisible(s,device,taskGroup(s,t))))
 const entries=attention(s,device)
 for(const row of entries){
  const {task:t,mail,route}=row
  if(t){
   if(!tasks.includes(t))continue
   const request=t.commandReview
   const command=request?.state==='pending'
   const answer=t.status==='waiting'&&!command
   const same=answer&&t.answer&&tasks.some(peer=>peer!==t&&peer.account===t.account&&peer.status==='waiting'&&
    !peer.commandReview&&plain(peer.answer)===plain(t.answer))
   const target=command?{page:'agents',id:t.agent,extra:{terminalOnly:true}}:toTask(t)
   const key=[row.key,t.status,request?.id||'',t.log?.length||0].join(':')
   const context=[row.detail,command?'Command pending':same?'Another agent asks the same question':overlap(s,t,tasks)].filter(Boolean)
   pending(key,t.title,context.join(' · '),command?'Review command':answer?'Answer':'Review',target,command?'terminal':'tasks')
  }else if(mail){
   pending(row.key+(mail.id==='ship'?':'+s.release.version:''),row.title,row.detail,mail.summaryOnly?'Summary':'Open',{page:'inbox',id:mail.id},'inbox')
  }else if(route){
   const target=route.issue==='offline'?{page:'devices',id:route.host}:{dialog:'agentRoute',account:route.account,kind:route.kind}
   pending(row.key+':'+route.issue,row.title,row.detail,'Check',target,'plug')
  }
 }
 for(const t of tasks){
  const cmd=t.commandReview
  if(cmd&&cmd.state!=='pending')recent('command-'+cmd.id,t.title,'Command '+cmd.state+' · '+what(s,t),toTask(t),'terminal')
  if(t.status==='working'){
   const conflict=overlap(s,t,tasks)
   if(conflict)pending('overlap-'+t.id,t.title,what(s,t)+' · '+conflict,'Compare',toTask(t),'info')
   recent('working-'+t.id,t.title,what(s,t)+(s.live[t.host]?' · Working':' · Last known · Offline'),toTask(t),'tasks')
  }
 }
 for(const r of s.routines.filter(row=>jobVisible(s,device,row))){
  const target={page:'tasks',extra:{taskTab:'scheduled',host:'all',routineId:r.id,detail:true}}
  const title=r.title||'Morning briefing'
  const run=r.history?.[0]
  const next=[r.host&&s.devices[r.host]?.name,r.active||r.kind==='job'&&!r.next?scheduleTiming(r):'Paused'].filter(Boolean).join(' · ')
  // Ordinary reports are available in Activity and their schedule. A missed
  // run needs a decision only while the problem is still the latest result.
  recent('schedule-'+r.id,title,[next,run&&run.state+' · '+run.when].filter(Boolean).join(' · '),target,'clock')
  if(run?.state==='Skipped')pending(['run',r.id,run.id||run.when].join(':'),title,'Skipped · '+run.when,'History',target,'clock')
 }
 for(const group of ['inbox','calendar'])for(const source of sourceRows(s,device,group)){
  if(!source.latest&&source.schedule==='off')continue
  const {key,account,service,host,latest}=source
  const target={dialog:'checkStatus',kind:group,account,service}
  const detail=s.devices[host].name+' · '+(latest?.failed?'Check failed':source.next)
  const title=accounts[account].name+' '+source.name
  recent('source-'+key,title,detail,target,'clock')
  if(latest?.failed||source.schedule==='verify')pending('retry-'+key+':'+s.sourceChecks[key].version,title,detail,'Review',target,'clock')
 }
 for(const run of s.agentRuns.slice(0,8)){
  const source=s.access[run.account]?.[run.kind]
  if(!source||source.id!==run.agent||source.host!==run.host||source.profile!==run.profile)continue
  const calendar=run.kind==='cal'
  const label=calendar?run.action==='create'?'Meeting created':'Meeting updated':run.kind==='jira'?'Comment added':'Message sent'
  recent('write-'+run.id+':'+activity.length,label,accounts[run.account].name+' · '+roles[run.kind]+' · '+s.devices[run.host].name,
   calendar?{page:'meetings',id:run.id}:{page:'inbox',extra:{mailbox:'all',source:'all',scope:run.account,mailQuery:'',detail:false}},calendar?'calendar2':'inbox')
 }
 for(const [host,meter] of Object.entries(s.checkAllowance||{})){
  if(device==='phone'&&!s.grants[host]?.usage)continue
  if(meter.fresh&&Number.isFinite(meter.remaining)&&meter.remaining<=checkReserve(s))
   pending('low-'+host+':'+meter.profile,s.devices[host].name+' allowance is low',meter.remaining+'% remaining · '+checkReserve(s)+'% reserve','Usage',{dialog:'usage'},'usage')
 }
 for(const e of appointments(s)){
  const until=e.day*1440+e.at-555
  const status=briefStatus(s,device,e.id)
  if(until<0||until>=1440||status.ready||!status.allowed||s.recaps[e.id]||s.call?.id===e.id)continue
  recent('event-'+e.id,e.title,niceDate(e.day,true)+' · '+time(e.at)+' · Prepare a brief',{page:'meetings',id:e.id},'calendar2')
 }
 return {decisions,activity,unread:decisions.filter(row=>!row.read).length}
}

export function markNotices(s,device,keys){
 if(!keys?.length)return false
 const current=assistantOverview(s,device).decisions
 const shown=new Set(keys)
 const read=current.filter(row=>row.read||shown.has(row.key)).map(row=>row.key)
 if(!read.length)return false
 s.readNotices={...s.readNotices,[scope(s,device)]:read}
 return true
}
