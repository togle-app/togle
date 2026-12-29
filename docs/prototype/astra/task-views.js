import {threadAnswered,accounts,canWrite,niceDate,time,uid,visible} from './model.js'
import {grantProof} from './access.js'
import {agentView,briefReady,kindOf} from './mcp.js'
import {addChecklistTask,canReadRecap} from './goals.js'
import {scheduledSources} from './check-status.js'
import {firstDay,jobAccess,jobReference,jobVisible,jobZone,sampleNow,scheduleSummary} from './scheduled-job.js'

export const taskTabs={
 all:{label:'All',field:'taskId',item:'task',hint:'Your open and completed tasks.',empty:'No tasks yet'},
 suggested:{label:'Suggested',field:'suggestionId',item:'suggestion',hint:'Geni’s ideas. You choose what to add.',empty:'No suggestions to review'},
 scheduled:{label:'Scheduled',field:'routineId',item:'schedule',hint:'What Geni runs and when.',empty:'Nothing scheduled yet'}
}

// Resolve a proposal against the current viewer's source. A task made in
// Inbox or Calendar consumes the same idea, even when created on another device.
function proposals(s,device){
 const rows=[]
 for(const idea of s.suggestions){
  const {id,source,meeting,account,prep}=idea
  if(s.applied[id]||s.tasks.some(t=>t.account===account&&(source&&t.link===source||meeting&&t.meeting===meeting))||
   meeting&&s.release.meetings.includes(meeting))continue
  const mail=source&&s.inbox.find(m=>m.id===source&&m.account===account&&!m.summaryOnly)
  const recap=meeting&&!prep&&canReadRecap(s,device,meeting)&&s.recaps[meeting]
  const event=meeting&&(s.events.find(e=>e.id===meeting&&e.account===account)||recap?.event?.adhoc&&recap.event)
  if(source&&(!mail||!prep&&threadAnswered(s,source)))continue
  if(meeting&&(!event||event.account!==account||(!prep&&(!recap||recap.action!==idea.title))))continue
  const route=s.access[account]?.[meeting?'cal':kindOf(mail)]
  const host=event?.adhoc?'pc':route?.host
  if(!host||!visible(s,device,host))continue
  const label=prep?'Calendar':mail?'Inbox':'Meeting recap'
  const origin=event?event.title:mail.subject
  const reason=mail?mail.summary||mail.preview:prep?event.note:recap.summary
  const when=prep?niceDate(event.day)+' · '+time(event.at):''
  const proof=JSON.stringify([id,idea.title,source,meeting,account,host,route?.version,mail?.routeVersion,origin,reason,when,
   grantProof(s,device,host),meeting&&grantProof(s,device,host,'calendar'),
   mail&&grantProof(s,device,s.access[account][kindOf(mail)].host,'inbox')])
  rows.push({...idea,host,label,origin,reason,when,proof,subject:mail?.subject})
 }
 return rows
}

export function decideSuggestion(state,device,reference,action){
 const s=agentView(state,device)
 const card=proposals(s,device).find(x=>x.id===reference?.id&&x.proof===reference.proof)
 if(!card||!canWrite(s,card.host,device))return false
 if(action==='dismiss'){
  state.applied[card.id]='dismissed'
  return true
 }
 if(action!=='add')return false
 const {title,host,account,meeting,source}=card
 const id=uid()
 if(!addChecklistTask(state,device,{id,title,host,account,meeting,link:source,status:'todo'}))return false
 state.applied[card.id]=id
 return id
}
export function restoreSuggestion(state,device,reference){
 if(state.applied[reference.id]!=='dismissed')return false
 const s=agentView(state,device)
 const applied={...s.applied}
 delete applied[reference.id]
 const current=proposals({...s,applied},device).find(x=>x.proof===reference.proof)
 if(!current||!canWrite(s,current.host,device))return false
 delete state.applied[reference.id]
 return true
}

export function scheduleState(s,row){
 if(row.kind==='job'&&!row.next)return 'Completed'
 if(!row.active)return 'Paused'
 if(row.host?!s.live[row.host]:!briefReady(s,row.account,row.versions))return 'Needs attention'
 return 'Active'
}
export function scheduleTiming(row,compact=false){
 if(row.kind==='source')return row.when+' · '+row.at
 if(row.kind==='job'){
  if(!row.next)return 'Completed'
  if(!row.active||compact&&row.cadence!=='once'){
   const when=row.cadence==='weekly'?'Every '+new Date(row.next).toLocaleDateString('en-US',{weekday:'long',timeZone:'UTC'}):row.when
   return when+' · '+row.at+' '+row.zone
  }
  return scheduleSummary(row)
 }
 return row.when+' · '+row.at+' '+jobZone(row.host||'pc')
}

// Compare delays on each owner's clock. A 09:00 Berlin run comes before
// 08:00 UTC on the same sample day. Paused and finished rows have no slot.
function nextDelay(s,row,now){
 const host=row.host||'pc'
 const local=sampleNow(s,host,now)
 if(row.kind==='source'&&row.service==='cal')return 30-Number(local.slice(-2))%30
 const at=row.kind==='source'?'09:00':row.at
 const day=row.kind==='job'?row.next:firstDay(host,'weekdays',at,null,local)
 const stamp=value=>Date.parse(value.replace(' ','T')+':00Z')
 return (stamp(day+' '+at)-stamp(local))/60000
}

// A report stays in history until explicitly promoted. Repeated clicks, an
// old run on a changed schedule, and missed slots cannot create extra work.
export function addReportTask(s,device,reference,runId){
 const job=s.routines.find(r=>r.id===reference?.id&&r.kind==='job'&&r.version===reference.version&&
  r.host===reference.host&&r.account===reference.account)
 if(!job||jobAccess(s,device,job.host)||jobReference(s,device,job).controlGrant!==reference.controlGrant||
  !runId||!job.history.some(r=>r.id===runId&&r.state==='Ready')||
  s.tasks.some(t=>t.scheduleId===job.id&&t.runId===runId))return false
 const id=uid()
 if(!addChecklistTask(s,device,{id,title:'Review report · '+job.title,host:job.host,account:job.account,status:'todo'}))return false
 const task=s.tasks.find(t=>t.id===id)
 Object.assign(task,{scheduleId:job.id,runId})
 return id
}

function subject(s,device,t){
 if(t.status==='done')return 'Done'
 if(!s.prefs[device].bySubject)return 'Open'
 if(t.meeting)return 'Meeting follow-ups'
 if(t.account==='personal')return 'Personal'
 return /release|csv|checkout|storefront/i.test(t.title)?'Storefront':/welcome|design|copy/i.test(t.title)?'Design':'Other tasks'
}

// The list, previous/next controls and Geni use one ordering and selection.
export function taskView(state,device,v){
 const s=state.viewer===device?state:agentView(state,device)
 const tab=v.taskTab||'all',meta=taskTabs[tab]
 const query=(v.taskQuery||'').trim().toLowerCase()
 const buckets=new Map(tab==='scheduled'?['Active','Needs attention','Paused','Completed'].map(k=>[k,[]]):[])
 const items=tab==='all'?s.tasks.filter(t=>visible(s,device,t.host)):tab==='suggested'?proposals(s,device):
  [...s.routines,...scheduledSources(s,device)].filter(r=>jobVisible(s,device,r))
 for(const row of items){
  if(v.host&&v.host!=='all'&&row.host&&v.host!==row.host)continue
  const group=tab==='all'?subject(s,device,row):tab==='suggested'?row.label:scheduleState(s,row)
  if(query&&![row.title,row.origin,row.subject,row.detail,accounts[row.account]?.name,group,tab==='scheduled'&&scheduleTiming(row)]
   .some(x=>x&&x.toLowerCase().includes(query)))continue
  if(!buckets.has(group))buckets.set(group,[])
  buckets.get(group).push(row)
 }
 if(tab==='scheduled'){
  const now=Date.now()
  buckets.get('Active').sort((a,b)=>nextDelay(s,a,now)-nextDelay(s,b,now))
 }
 const groups=[...buckets].filter(([,rows])=>rows.length)
 if(tab==='all')groups.sort(([a],[b])=>Number(a==='Done')-Number(b==='Done'))
 const rows=groups.flatMap(([,items])=>items)
 return {...meta,tab,groups,rows,current:rows.find(t=>t.id===v[meta.field])||rows[0]}
}
