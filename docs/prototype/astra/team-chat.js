// Teams belong to the workspace. A membership never changes a session,
// its task or the permissions it has in another team.
import {talkDraft,hasPromptDraft,reservingTalk,channelMode} from './terminal-talk.js'
import {modelPlan,sameSetting} from './team-models.js'
import {rolePrompt,readLevel,sampleBrief} from './team-policy.js'
import {delegate,assignmentMode,edgeKey,levelReason} from './delegation.js'
import {roomResult,localExport} from './release-report.js'
import {agentPane,canWrite,roomInFlight,profilesFor,taskGroup,uid} from './model.js'
import {agentReady,reviewLifetime,sessionById,sessionVisible,sessionStatus} from './session-state.js'
import {openProject,sessionProjects} from './projects.js'
import {reopenRecipient} from './session-recovery.js'

export const roomMembers=6,roomText=3000
const valid=(text,max=roomText)=>typeof text==='string'&&!!text.trim()&&[...text].length<=max&&
 !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u200b\u202a-\u202e\u2066-\u2069\ufeff]/.test(text)
const field=(text,max)=>valid(text,max)&&!/\r|\n/.test(text)
const supported=x=>!!x&&channelMode(x)!=='unavailable'
function privateTurnMark(s,x){
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const log=agentPane(x)?.log
 return JSON.stringify([log?.length,log?.at(-1)?.id,task?.log?.length,task?.log?.at(-1)?.id,task?.job?.id,task?.status])
}
function sampleReply(s,x,question){
 if(/^(hello|hey|hi)[!. ]*$/i.test(question))return 'Hi! What would you like me to check?'
 if(x.id==='store'&&/csv|export|date|check|result|report|test/i.test(question))
  return 'The CSV dates match for Tokyo, Berlin and New York in the local sample ('+localExport.revision+'). Staging still needs a separate check.'
 if(x.id==='api'&&/build|csv|export|release|staging|check|result|test/i.test(question))
  return roomResult(s)
 return 'I received your question in '+x.title+'. This preview has no matching result to report.'
}
const privateVersion=(s,x)=>JSON.stringify([privateTurnMark(s,x),s.roomTurns?.[x.id]])
const busy=(s,x,keepDraft=false)=>!keepDraft&&talkDraft(s,x)||s.talkHold?.[x.id]||reservingTalk(s,x)||roomInFlight(s,x.id)||['working','waiting','paused'].includes(sessionStatus(s,'desk',x))
const stamp=x=>JSON.stringify([x.id,x.host,x.account,x.project,agentPane(x)?.id,agentPane(x)?.type,agentPane(x)?.profile])
export const roomById=(s,id)=>s.rooms?.find(r=>r.id===id)
export const roomName=x=>x.title
export const roomChoices=(s,device)=>s.sessions.filter(x=>!x.frozen&&agentPane(x)&&sessionVisible(s,device,x)&&!x.archived)
export const roomWriter=(s,device,room)=>canWrite(s,'pc',device)&&
 (!room||roomAudience(s,room).every(x=>canWrite(s,x.host,device)||
  device==='desk'&&room.pending?.jobs&&!s.live[x.host]&&sessionVisible(s,device,x)))
export const roomAudience=(s,r)=>r.members.map(id=>sessionById(s,id)).filter(Boolean)
const unchanged=(s,r)=>r.members.every(id=>{
 const x=sessionById(s,id)
 return x&&r.stamps[id]===stamp(x)&&!x.archived
})
export function roomVisible(s,device,r){
 if(!r)return false
 if(device==='desk')return true
 return !!s.grants.pc?.tasks&&s.live.pc&&s.live.phone&&unchanged(s,r)&&
  roomAudience(s,r).every(x=>sessionVisible(s,device,x))
}
export function roomProblem(s,device,r){
 if(!roomVisible(s,device,r))return 'Open this team on the managing computer.'
 const offline=roomAudience(s,r).find(x=>!s.live[x.host])
 if(offline&&!r.pending?.jobs)return (s.devices[offline.host]?.name||'A member’s computer')+' is offline. '+(r.pending?'The message is saved. Delivery continues when it reconnects.':'Reconnect before asking again.')
 if(!roomWriter(s,device,r))return 'This team is read only. Check the connection and terminal access.'
 if(!unchanged(s,r))return 'An agent changed. Check team members before continuing.'
 if(r.paused)return r.pending?'Paused. Your question is saved. Resume to continue.':'Agent replies are paused.'
 return ''
}
export const checkActive=(s,team)=>!!team?.goalId&&s.goals.some(g=>g.id===team.goalId&&['implement','review'].includes(g.phase))
// Saving is atomic. New agents exist only after the user saves the team.
export function saveRoom(s,device,form,id=uid()){
 const {name,topic='',members,roles={},reply='',revision=0,fresh=[]}=form
 const current=roomById(s,id)
 if(device!=='desk'||!roomWriter(s,device)||(current?.revision||0)!==revision||
   !current&&(s.rooms?.length||0)>=50||!field(name,60)||name.trim().startsWith('#')||topic&&!valid(topic,500)||
   !Array.isArray(members)||members.length>roomMembers||new Set(members).size!==members.length||
   reply&&!members.includes(reply)||!Array.isArray(fresh)||fresh.some(a=>!members.includes(a.id)))return false
 if((s.rooms||[]).some(r=>r.id!==id&&r.name.toLowerCase()===name.trim().toLowerCase()))return false
 if((checkActive(s,current)||current?.pending?.jobs)&&(current.members.length!==members.length||current.members.some(k=>!members.includes(k))))return false
 // The person's Continue choice belongs to this review only. Revalidate
 // the original binding at Save and leave every session alone on failure.
 const continuing=Object.entries(form.continueOnSave||{})
 const scratch={...s,sessions:[...s.sessions]}
 if(continuing.length){
  scratch.talkHold={...s.talkHold}
  for(const [key,source] of continuing){
   const i=scratch.sessions.findIndex(x=>x.id===key)
   if(i<0||!members.includes(key)||!source)return false
   scratch.sessions[i]=structuredClone(scratch.sessions[i])
   if(!reopenRecipient(scratch,device,key,source))return false
  }
 }
 const folders=sessionProjects(s,device).folders.filter(p=>canWrite(s,p.host,device))
 for(const a of fresh){
  const p=folders.find(f=>f.key===a.project)
  if(!p||!field(a.title,80)||!profilesFor(p.host,p.account,s).some(x=>x.id===a.profile)||
     !openProject(scratch,p,a,device,a.id))return false
 }
 const choices=roomChoices(scratch,device)
 const people=members.map(key=>choices.find(x=>x.id===key))
 if(people.some(x=>x?.closed&&!current?.members.includes(x.id)))return false
 if(people.some(x=>!x||!canWrite(s,x.host,device)||!agentReady(scratch,x)||!supported(x)&&!current?.members.includes(x.id)||roles[x.id]?.trim()&&!field(roles[x.id],40)))return false
 const values=f=>Object.fromEntries(people.map(x=>[x.id,f(x)]))
 const stamps=values(stamp),labels=values(x=>roles[x.id]?.trim()||'Member')
 const levels=values(x=>readLevel(form.levels?.[x.id]===undefined?(current?.levels?.[x.id]??1):form.levels[x.id]))
 if(people.some(x=>levels[x.id]===null))return false
 const spec={name:name.trim(),topic:topic.trim(),members,names:values(roomName),levels,roles:labels,reply}
 const preset=form.preset??current?.preset??'auto'
 const models=values(x=>({...((form.models??current?.models)?.[x.id]||{mode:'inherit'})}))
 const settings=modelPlan({...spec,models,preset},k=>people.find(x=>x.id===k))
 if(!settings)return false
 const prompts=values(x=>{
  const previous=current?.prompts?.[x.id]
  const currentText=form.prompts?form.prompts[x.id]:previous
  const suggested=previous&&previous===rolePrompt(current,x.id)
  return currentText===undefined||suggested&&currentText===previous?rolePrompt(spec,x.id):currentText
 })
 if(people.some(x=>!valid(prompts[x.id],8000)))return false
 const same=current&&members.length===current.members.length&&members.every(k=>current.stamps[k]===stamps[k])
 const reset=!same||current.topic!==topic.trim()||current.reply!==reply||members.some(k=>current.roles[k]!==labels[k]||current.prompts?.[k]!==prompts[k]||current.levels?.[k]!==levels[k]||!sameSetting(current.settings?.[k],settings[k]))
 const r=current||{id,posts:[],prior:[],seen:{},paused:false}
 if(!current&&Array.isArray(form.omitted))r.omitted=form.omitted.filter(x=>field(x,80))
 if(reset){
  const prev=r.version
  r.version=uid()
  if(!same){
   r.audience=r.version
   // An invitation never forwards old work to the new group. Only an
   // already-started turn can finish, privately, with its original ID.
   if(r.posts.length){
    const earlier={id:uid(),goal:r.name,names:r.names,posts:r.posts,roles:r.roles,request:r.request}
    if(r.pending?.stage==='running'){
     earlier.pending=r.pending
     earlier.stamps=r.stamps
    }else if(r.pending){
     const row=r.posts.find(p=>p.id===r.pending.id)
     if(row)row.receipt='held'
     if(r.pending.stage==='review')earlier.review=r.pending.data
    }
    if(r.pending)earlier.saved=true
    r.prior.push(earlier)
   }
   delete r.pending
   r.posts=[];r.seen={};r.notice=''
  }else{
   // A topic or role change keeps the current draft in place. It cannot
   // silently turn into a request to a different default responder.
   for(const viewer of ['desk','phone']){
    const prefix=viewer+':room:'+r.id+':'
    for(const kind of ['message','review']){
     const key=prefix+prev+':'+kind
     if(!s.drafts[key])continue
     s.drafts[prefix+r.version+':review']=s.drafts[key]
     delete s.drafts[key]
    }
   }
   if(r.pending&&r.pending.stage!=='review'&&(current.topic!==topic.trim()||current.reply!==reply||members.some(k=>current.roles[k]!==labels[k]))){
    r.pending.original??={topic:r.topic,role:r.roles[r.posts.find(p=>p.id===r.pending.id)?.to],roles:{...r.roles}}
   }
  }
 }
 const fences=same?{...current.fences}:{}
 if(same)for(const a of members)for(const b of members){
  if(current.levels?.[a]<current.levels?.[b]&&levels[a]>=levels[b]){
   const key=edgeKey(a,b)
   fences[key]=(fences[key]||0)+1
  }
 }
 Object.assign(r,{name:name.trim(),topic:topic.trim(),members:[...members],roles:labels,levels,prompts,fences,reply,preset,models,settings,
  stamps,names:values(roomName),revision:revision+1})
 s.sessions=scratch.sessions
 if(continuing.length)s.talkHold=scratch.talkHold
 if(!current)(s.rooms??=[]).unshift(r)
 return r.id
}
// Use the full display name. Duplicate names get a visible number in this
// room so that the sent text alone identifies the requested agent.
export function mentionName(x,people){
 const title=roomName(x)
 const group=people.filter(y=>roomName(y).toLowerCase()===title.toLowerCase())
 return group.length>1?title+' ('+(group.findIndex(y=>y.id===x.id)+1)+')':title
}
export function roomMention(text,people){
 const starts=[...text.matchAll(/(^|[\s([{])@/g)].map(m=>m.index+m[1].length)
 if(!starts.length)return null
 if(starts.length>1)return {error:'Mention one agent at a time.'}
 const start=starts[0],after=text.slice(start+1)
 const hits=people.map(x=>({id:x.id,title:mentionName(x,people)}))
  .filter(x=>after.slice(0,x.title.length).toLowerCase()===x.title.toLowerCase()&&/^(?:$|[\s.,:;!?)\]}])/.test(after.slice(x.title.length)))
  .sort((a,b)=>b.title.length-a.title.length)
 if(!hits.length||hits[0].title.length===hits[1]?.title.length)return {error:'Choose a member after @.'}
 const {id,title}=hits[0]
 return {id,start,end:start+1+title.length}
}
const body=(text,tag)=>tag?(text.slice(0,tag.start)+text.slice(tag.end).replace(tag.start?/^\s?/:/^[\s,:]+/,'')).trim():text.trim()
export function roomTarget(text,people,fallback=''){
 const mention=roomMention(text,people)
 if(mention?.error)return mention
 if(mention)return {id:mention.id,text:body(text,mention)}
 return !fallback||people.some(x=>x.id===fallback)?{id:fallback,text:text.trim()}:{error:'Choose a member of this team.'}
}
function snapshot(r,row){
 const missed=r.posts.slice(r.seen[row.to]||0,-1)
  .filter(p=>p.receipt!=='withdrawn'&&p.from!==row.to)
  .map(p=>(p.from?r.names[p.from]:'You')+' · '+p.text)
 r.seen[row.to]=r.posts.length
 return {room:r.id,team:r.id,request:row.request,omitted:row.omitted||[],setting:row.setting,level:r.levels[row.to],instructions:r.prompts[row.to],name:r.name,topic:r.pending?.original?.topic??r.topic,role:r.pending?.original?.role??r.roles[row.to],
  participants:r.members.map(id=>({id,name:r.names[id],role:r.pending?.original?.roles[id]||r.roles[id]})),
  posts:[...missed.join('\n')].slice(-roomText).join('')}
}
const current=(r,id)=>r.posts.find(p=>p.id===id&&p.request===r.request)
function queueTurn(s,r,data,now){
 const row={id:uid(),request:r.request,receipt:'queued',setting:r.runSettings?.[data.to]??r.settings?.[data.to],...data}
 if(data.from)row.authority='talk'
 // Track overlapping requests by serial number. Content stays in the
 // original conversation, including while this one waits for the agent.
 if(row.from)row.role=r.roles[row.from]
 r.posts.push(row)
 r.pending={id:row.id,request:r.request,stage:'queued',due:now}
 deliver(s,r,row,now)
}
// A saved team goal and an agent collecting it are separate events. Only
// a receiving session can collect a manual request. This models that
// event in the standalone preview without typing into a real terminal.
export function roomNeedsPickup(s,r){
 const p=r?.pending
 if(p?.stage!=='queued'||roomProblem(s,'desk',r))return false
 const x=sessionById(s,current(r,p.id)?.to)
 return !!x&&agentReady(s,x)&&channelMode(x)==='pull'&&!busy(s,x,p.keepDraft)
}
export function sampleRoomPickup(s,id,ticket,recipient,now=Date.now()){
 const r=roomById(s,id)
 if(!ticket||r?.pending?.id!==ticket||!roomNeedsPickup(s,r))return false
 const row=current(r,ticket)
 if(row?.to!==recipient||row.request!==r.request||row.receipt!=='queued')return false
 deliver(s,r,row,now,true)
 return r.pending?.stage==='running'
}
export function continueTeamRecipient(s,device,id,ticket,recipient,source){
 const r=roomById(s,id)
 if(!source||device!=='desk'||r?.pending?.stage!=='queued'||r.pending.id!==ticket||
   current(r,ticket)?.to!==recipient||roomProblem(s,device,r))return false
 return reopenRecipient(s,device,recipient,source)
}
function deliver(s,r,row,now,checked=false){
 const target=sessionById(s,row.to)
 if(!target||!agentReady(s,target)){withdraw(r,'Agent unavailable. Check the session and ask again.');return}
 if(busy(s,target,r.pending.keepDraft)||!checked&&channelMode(target)==='pull'){r.pending.due=null;return}
 if(row.assignment){
  if(row.assignment.team!==r.id){withdraw(r,'The team changed. Your request is saved.');return}
  row.mode=assignmentMode(s,row.assignment)
  if(row.mode==='unavailable'){
   row.receipt='held'
   delete r.pending
   r.notice='Assignment held. Team access or levels changed. Your original message is saved.'
   return
  }
 }
 s.talkReceipts??={}
 s.talkReceipts[row.id]='received'
 row.receipt='received'
 // Only work actually taken by this agent can mix a private turn.
 const turns=s.roomTurns??={}
 turns[row.to]=(turns[row.to]||0)+1
 r.pending={...r.pending,stage:'running',due:now+(s.teamExample?460:900),mark:privateVersion(s,target),context:snapshot(r,row)}
}
function withdraw(r,reason){
 if(!r.pending)return
 if(r.pending.jobs){
  const state={done:'Finished',queued:'Never started',running:'May still finish',held:'Held'}
  reason+=' '+r.pending.jobs.map(job=>{
   const part=current(r,job.id)
   if(job.state==='queued'&&part)part.receipt='withdrawn'
   return r.names[job.to]+' · '+state[job.state]
  }).join('. ')+'.'
 }
 const row=current(r,r.pending.id)
 if(row?.receipt==='queued')row.receipt='withdrawn'
 delete r.pending
 r.notice=reason
}
export function deleteRoom(s,device,id,revision){
 const r=roomById(s,id)
 if(checkActive(s,r)||r?.pending?.jobs)return false
 if(device!=='desk'||!roomWriter(s,device)||!r||r.revision!==revision)return false
 s.rooms=s.rooms.filter(x=>x.id!==id)
 for(const k of Object.keys(s.drafts))if(['desk','phone'].some(d=>k.startsWith(d+':room:'+id+':')))delete s.drafts[k]
 return true
}
export function pauseRoom(s,device,id,revision,paused){
 const r=roomById(s,id)
 if(!roomVisible(s,device,r)||!roomWriter(s,device,r)||r.revision!==revision||r.paused===paused)return false
 r.paused=paused;r.revision++
 if(paused&&r.pending?.stage==='review')r.pending.remaining=Math.max(0,r.pending.due-Date.now())
 if(!paused&&r.pending?.stage==='review')r.pending.due=Date.now()+(r.pending.remaining||0)
 return true
}
export function cancelRoom(s,device,id,expected){
 const r=roomById(s,id)
 if(!expected||r?.pending?.id!==expected||!roomVisible(s,device,r)||!roomWriter(s,device,r))return false
 withdraw(r,'No more handoffs for this question. A running command may still finish.')
 return true
}
export function roomAsk(s,device,id,version,to,text,now=Date.now(),request=uid()){
 const r=roomById(s,id)
 if(!r||r.version!==version||roomProblem(s,device,r)||r.pending||!valid(text)||
    !request||r.posts.some(p=>p.request===request))return false
 if(to&&(!r.members.includes(to)||!agentReady(s,sessionById(s,to))))return false
 const raw=text.trim(),tag=roomMention(raw,roomAudience(s,r))
 if(tag&&(tag.error||tag.id!==to||!body(raw,tag)))return false
 r.request=request;r.notice='';r.runSettings=r.settings
 if(to){
  const omitted=!r.posts.some(x=>x.kind==='user')&&r.omitted?.length?r.omitted:[]
  queueTurn(s,r,{kind:'user',from:null,to,text:raw,...(omitted.length?{omitted}:{}),...(tag?{tag}:{})},now)
 }
 else r.posts.push({id:uid(),kind:'note',request,from:null,to:null,text:text.trim()})
 return true
}
// Each answer returns to the agent that asked. A reply never opens a new question.
export function roomReply(s,device,id,ticket,author,text,now=Date.now()){
 const r=roomById(s,id)
 if(device!=='desk'||!r||!valid(text))return false
 const job=r.pending?.jobs?.find(j=>j.id===ticket)
 if(job)return collectPart(s,r,job,author,text)
 if(r.late?.some(j=>j.id===ticket))return acceptLate(s,r,ticket,author,text)
 // Match by the original ticket and member identity, never by name or by
 // the new membership. A late answer stays in the owner's earlier history.
 const previous=r.prior?.find(chat=>chat.pending?.id===ticket)
 if(previous){
  const row=current(previous,ticket),target=sessionById(s,author)
  if(!target||row?.to!==author||previous.stamps[author]!==stamp(target))return false
  s.talkReceipts[ticket]='done'
  finish(previous,{kind:'answer',from:author,to:null,text:text.trim(),replyTo:ticket})
  return true
 }
 if(r.pending?.stage!=='running'||r.pending.id!==ticket)return false
 const row=current(r,ticket),x=sessionById(s,author)
 if(!row||row.to!==author||!x||r.stamps[author]!==stamp(x))return false
 if(r.paused||disconnected(s,r)){
  if(r.pending.returned)return r.pending.returned===text
  r.pending.returned=text
  return true
 }
 if(roomProblem(s,device,r))return false
 const mixed=r.pending.mark!==privateVersion(s,x)
 const request=row.kind==='answer'?current(r,current(r,row.replyTo)?.replyTo):row
 if(!request||request.to!==author||request.kind==='answer')return false
 if(s.talkReceipts)s.talkReceipts[ticket]='done'
 const data={kind:'answer',from:author,to:request.from,replyTo:request.id,text:text.trim(),role:r.pending.context.role}
 if(mixed||!supported(x)){
  r.pending={id:uid(),stage:'review',request:r.request,data,reason:mixed?'mixed':'tool',due:now+reviewLifetime}
 }else if(data.to)propose(s,r,data,now)
 else finish(r,data)
 return true
}
function finish(r,data){
 r.posts.push({id:uid(),request:r.request,role:r.roles[data.from],...data})
 delete r.pending
}
function propose(s,r,data,now){
 // Only the named team members see the request. Its mode belongs to the task.
 queueTurn(s,r,data,now)
}
export function askPeer(s,device,id,ticket,from,to,text,now=Date.now(),action='discuss'){
 if(!['assign','discuss'].includes(action))return false
 const r=roomById(s,id)
 if(device!=='desk'||roomProblem(s,device,r)||r.pending?.stage!=='running'||
   r.pending.id!==ticket||!valid(text)||from===to||!r.members.includes(to))return false
 const incoming=current(r,ticket),agent=sessionById(s,from)
 const question=incoming?.kind==='answer'?current(r,current(r,incoming.replyTo)?.replyTo):incoming
 if(incoming?.to!==from||!question||question.to!==from||!supported(agent)||!['user','assign','peer'].includes(question.kind)||
   r.pending.mark!==privateVersion(s,agent))return false
 const nextId=uid()
 if(action==='assign'&&question.kind!=='user'&&!question.assignment)return false
 const assignment=action==='assign'?delegate(s,agent,sessionById(s,to),nextId,question.text,question.assignment,r.id):null
 if(action==='assign'&&!assignment)return false
 if(s.talkReceipts)s.talkReceipts[ticket]='done'
 propose(s,r,{id:nextId,from,to,action,assignment,text:text.trim(),kind:question.kind==='user'?'assign':'peer',replyTo:question.id},now)
 return true
}
export function reviewRoomPost(s,device,id,reviewId,choice,now=Date.now()){
 const r=roomById(s,id),pending=r?.pending
 if(!r||roomProblem(s,device,r)||pending?.stage!=='review'||pending.id!==reviewId||
   pending.request!==r.request||pending.due<=now||!['dismiss','once'].includes(choice))return false
 if(choice==='dismiss'){withdraw(r,'Dismissed. The draft stayed out of the conversation.');return true}
 const data=pending.data
 if(data.to)propose(s,r,data,now)
 else finish(r,data)
 return true
}
// A single goal can have several outstanding requests. A result belongs
// to its assignment ID, even if a later turn uses the same session.
export function memberProgress(s,r,job,device='desk'){
 const x=sessionById(s,job.to)
 if(job.state==='done')return 'Done'
 if(job.state==='held')return job.reason
 if(!x||x.closed)return 'Stopped'
 if(!s.live[x.host])return 'Offline'
 if(s.talkHold?.[job.to])return 'Paused'
 if(sessionStatus(s,'desk',x)==='waiting')return 'Needs you'
 if(job.state==='running')return 'Working'
 if(hasPromptDraft(s,x,device))return 'Waiting for your draft'
 if(talkDraft(s,x))return device==='desk'?'Draft on phone':'Draft on computer'
 if(channelMode(x)==='pull')return 'Needs a turn'
 return 'Busy with other work'
}
const finishedParts=p=>!!p?.jobs&&p.jobs.every(j=>j.state==='done'||j.state==='held')
export function reportWait(s,r,device='desk',includeDraft=true){
 if(!finishedParts(r.pending))return ''
 const lead=sessionById(s,current(r,r.pending.id)?.to)
 if(!lead)return 'Lead unavailable'
 if(!s.live[lead.host])return lead.title+' is offline'
 if(lead.closed)return lead.title+' stopped'
 if(s.talkHold?.[lead.id])return 'Messages paused in '+lead.title
 if(sessionStatus(s,'desk',lead)==='waiting')return lead.title+' needs your attention'
 if(busy(s,lead,true))return lead.title+' is finishing another task'
 if(includeDraft&&!r.pending.keepDraft&&talkDraft(s,lead)){
  const where=hasPromptDraft(s,lead,device)?'':device==='desk'?' on your phone':' on your computer'
  return (r.pending.afterAdvice?'Assignments':'Report')+' waiting for your draft in '+lead.title+where
 }
 return ''
}
export function reportWithout(s,device,id,ticket,now=Date.now()){
 const r=roomById(s,id)
 if(!r||r.pending?.stage!=='team'||roomProblem(s,device,r))return false
 const job=r.pending.jobs.find(j=>j.id===ticket)
 if(!job||!['queued','running'].includes(job.state))return false
 if(job.state==='running'&&!job.advice&&r.pending.workflow==='inbox'&&current(r,job.id)?.assignment){
  ;(r.late??=[]).push({...job,request:r.request,revision:r.revision,goal:r.pending.id})
 }
 closePart(s,r,job,job.state==='running'?'No result. Work may still finish':'Did not start')
 advanceParts(s,r,now)
 return true
}
// A partial report can be corrected by a result from an already running
// attempt. It cannot launch anything or satisfy another goal.
function acceptLate(s,r,ticket,author,text){
 const prior=r.late?.find(j=>j.id===ticket)
 if(!prior||prior.to!==author||prior.revision!==r.revision||r.paused)return false
 const x=sessionById(s,author)
 const row=r.posts.find(p=>p.id===ticket&&p.request===prior.request&&p.to===author)
 const report=r.posts.find(p=>p.request===prior.request&&p.replyTo===prior.goal&&p.kind==='answer'&&!p.to)
 if(!x||!s.live[x.host]||!row?.assignment||!report||!unchanged(s,r)||!roomWriter(s,'desk',r)||
    !supported(x)||privateVersion(s,x)!==prior.mark||assignmentMode(s,row.assignment)==='unavailable'||
    s.talkHold?.[author]||sessionStatus(s,'desk',x)==='waiting'||!valid(text))return false
 row.receipt='received'
 s.talkReceipts[ticket]='done'
 const answer={id:uid(),request:prior.request,from:author,to:row.from,kind:'answer',receipt:'received',replyTo:ticket,
  text:text.trim(),role:prior.context.role}
 r.posts.splice(r.posts.indexOf(report),0,answer)
 report.partial??=report.text
 const results=r.posts.filter(p=>p.request===prior.request&&p.kind==='answer'&&p.to===row.from)
 const items=r.posts.filter(p=>p.request===prior.request&&p.action==='assign')
 report.text='Updated after '+r.names[author]+' replied. '+items.map(part=>{
  const entry=results.find(a=>a.replyTo===part.id&&a.from===part.to)
  return r.names[part.to]+' · '+(entry?entry.text.length>300?'Open the full result in agent messages.':entry.text:'Still unconfirmed.')
 }).join(' ')+' The two changes have not been tested together.'
 r.late=r.late.filter(j=>j.id!==ticket)
 return true
}
export function continueMember(s,device,id,ticket,now=Date.now()){
 const r=roomById(s,id),job=r?.pending?.jobs?.find(j=>j.id===ticket)
 if(!job||device!=='desk'||roomProblem(s,device,r)||memberProgress(s,r,job)!=='Needs a turn')return false
 const x=sessionById(s,job.to)
 if(busy(s,x)||!agentReady(s,x))return false
 job.continued=true
 advanceParts(s,r,now)
 return true
}
function closePart(s,r,job,reason){
 const row=current(r,job.id)
 if(row)row.receipt='held'
 job.state='held';job.reason=reason
 if(s.talkReceipts)s.talkReceipts[job.id]='held'
}
function collectPart(s,r,job,author,text){
 const x=sessionById(s,author),row=current(r,job.id)
 if(job.state!=='running'||job.to!==author||!x||!row||row.to!==author||row.request!==r.pending.request||
  r.stamps[author]!==stamp(x)||!valid(text))return false
 if(job.returned&&job.returned!==text)return false
 if(r.paused||!s.live[x.host]){job.returned=text;return true}
 const mixed=job.mark!==privateVersion(s,x)
 // A private turn may overlap an already isolated fixture result. Never
 // substitute its text for a team result or publish a mixed transcript.
 if(!roomWriter(s,'desk',r)||!unchanged(s,r)||!supported(x)||mixed&&text!==job.example||
  row.assignment&&assignmentMode(s,row.assignment)==='unavailable'){
  closePart(s,r,job,'Check access')
  return false
 }
 job.state='done'
 if(mixed)job.privateTurn=true
 s.talkReceipts[job.id]='done'
 r.posts.push({id:uid(),request:r.request,from:author,to:row.from,kind:'answer',receipt:'received',
  replyTo:job.id,text:text.trim(),role:job.context.role})
 return true
}
function startParts(s,r,lead,goal,steps,now,workflow='editor',prior=[]){
 const jobs=[...prior]
 if(workflow==='inbox'&&!prior.length&&steps[0]?.[1]==='discuss'){
  r.pending.afterAdvice=steps.slice(1)
  steps=steps.slice(0,1)
 }
 for(const [to,action,text,example,check] of steps){
  const target=sessionById(s,to),id=uid()
  const assignment=action==='assign'&&delegate(s,lead,target,id,goal.text,null,r.id)
  if(action==='assign'&&!assignment){
   jobs.push({id,to,state:'held',reason:levelReason(r,lead,target)||'Check access'})
   continue
  }
  const row={id,request:r.request,from:lead.id,to,kind:'assign',action,text,role:r.roles[lead.id],
   replyTo:goal.id,receipt:'queued',setting:r.runSettings?.[to],authority:'talk'}
  if(assignment)row.assignment={...assignment,job:r.request}
  r.posts.push(row)
  jobs.push({id,to,example,check,state:'queued',advice:action==='discuss',limit:now+60000})
 }
 r.pending={...r.pending,stage:'team',jobs,workflow}
 advanceParts(s,r,now)
}
function advanceParts(s,r,now){
 const p=r.pending,goal=current(r,p.id),lead=sessionById(s,goal.to)
 let due=Infinity
 for(const job of p.jobs){
  if(['held','done'].includes(job.state))continue
  const x=sessionById(s,job.to),row=current(r,job.id)
  if(!x||!row||x.closed||!supported(x)||row.assignment&&assignmentMode(s,row.assignment)==='unavailable'){
   closePart(s,r,job,x?.closed?'Stopped':'Check access');continue
  }
  if(job.advice&&now>=job.limit&&!(job.state==='running'&&job.due<=job.limit&&s.live[x.host]&&!s.talkHold?.[job.to])){
   closePart(s,r,job,'No advice received');continue
  }
  if(job.advice&&now<job.limit)due=Math.min(due,job.limit)
  if(!s.live[x.host]||s.talkHold?.[job.to]||sessionStatus(s,'desk',x)==='waiting')continue
  if(job.state==='queued'){
   if(channelMode(x)!=='checking'&&!job.continued||busy(s,x))continue
   const part={...r,pending:{id:job.id,request:r.request,stage:'queued'}}
   deliver(s,part,row,now,job.continued)
   if(part.pending?.stage!=='running'){closePart(s,r,job,'Check access');continue}
   Object.assign(job,{state:'running',context:part.pending.context,mark:part.pending.mark,due:now+(job.advice?520:job.to==='open'?940:1480)})
  }
  const reply=s.teamLayoutIssue&&job.check==='layout'?'At 320 px, the Create team button is cut off.':job.example
  if(job.returned||now>=job.due)collectPart(s,r,job,x.id,job.returned||reply)
  else due=Math.min(due,job.due)
 }
 p.due=due
 if(!finishedParts(p)||reportWait(s,r))return
 if(p.afterAdvice){
  const following=p.afterAdvice
  delete p.afterAdvice
  const advice=p.jobs[0]
  const response=r.posts.find(x=>x.request===r.request&&x.replyTo===advice.id&&x.from===advice.to&&x.to===lead.id)
  if(advice.state==='done'&&response?.text===advice.example){
   startParts(s,r,lead,goal,following,now,'inbox',p.jobs)
   return
  }
  p.decision='I held both changes because the review did not confirm the proposed fix.'
 }
 const missing=p.jobs.filter(j=>j.state==='held').map(j=>{
  const host=sessionById(s,j.to)?.host
  return r.names[j.to]+(host&&host!==lead.host?' on '+s.devices[host]?.name:'')+' · '+j.reason
 })
 for(const name of goal.omitted||[])missing.push(name+' was left out')
 // Completion is a receipt. Only the specific sample results for this
 // request support the scripted success. Keep other answers in their own words.
 const verified=new Set(),changes=[]
 for(const job of p.jobs.filter(j=>j.state==='done')){
  const answer=r.posts.find(x=>x.request===r.request&&x.kind==='answer'&&x.replyTo===job.id&&x.from===job.to&&x.to===lead.id)
  if(!answer){missing.push(r.names[job.to]+' · Missing reply');continue}
  if(answer.text===job.example){
   if(job.check)verified.add(job.check)
  }else changes.push(r.names[job.to]+(answer.text.length>320?' sent a longer reply. Open the agent messages to review it.':' reported “'+answer.text+'”'))
 }
 const inbox=p.workflow==='inbox'
 if(inbox&&!p.jobs.some(j=>j.check==='inbox-review'))missing.push('Design review is still open')
 if(!p.jobs.some(j=>j.check===(inbox?'inbox-identity':'settings'))&&/backend|services|stu/i.test(goal.text))missing.push('Backend work is still open')
 if(!p.jobs.some(j=>j.check===(inbox?'inbox-ui':'layout'))&&/application|app |opensource/i.test(goal.text))missing.push('App work is still open')
 const result=inbox?
  (['inbox-review','inbox-ui','inbox-identity'].every(k=>verified.has(k))?
   'Retry now reuses the existing Inbox agent. The sample checks passed for reconnecting and switching accounts. No mail was sent.':
   'I’m missing a review or check for this Inbox request. Open the agent messages to see what came back.'):
  (verified.has('layout')&&verified.has('settings')?
   'The team editor is ready for review. The narrow layout and separate team settings both passed the sample checks.':
   'I don’t have both checks for the team editor. Open the agent messages to see what came back.')
 const completed=p.jobs.filter(j=>!j.advice&&verified.has(j.check)).map(j=>j.example)
 const incomplete=[missing.length?'Work incomplete. '+missing.join('. ')+'.':'',changes.length?'Review needed. '+changes.join(' '):'',p.decision].filter(Boolean)
 const remote=p.jobs.find(j=>!j.advice&&sessionById(s,j.to)?.host!==lead.host)
 const separate=remote&&verified.has(remote.check)
 const where=separate?r.names[remote.to]+' checked its part on '+s.devices[sessionById(s,remote.to).host].name+'. The two changes have not been tested together.':''
 const report=[incomplete.length?[...incomplete,...completed].join(' '):separate?completed.join(' '):result,where,
  p.jobs.some(j=>j.privateTurn)||p.mark!==privateVersion(s,lead)?'A private turn stayed separate.':''].filter(Boolean).join(' ')
 // This summary was just assembled from this goal's team posts. Only it
 // may use a fresh mark. Free-form agent replies still check for overlap.
 p.mark=privateVersion(s,lead)
 p.stage='running'
 if(!roomReply(s,'desk',r.id,goal.id,lead.id,report,now))p.stage='team'
}
// Scripted replies for the offline walkthrough. Never read another team or a private chat.
function play(s,r,row,now){
 const target=sessionById(s,row.to)
 const args=[s,'desk',r.id,row.id,target.id]
 const demo=r.members.includes('store')&&r.members.includes('api')
 const question=body(row.text,row.tag)
 // This sample simulates the named agents. Their IDs were fixed on save.
 const goal=current(r,r.posts.find(p=>p.request===r.request&&p.kind==='user')?.id)
 if(s.teamExample&&goal?.to==='lead'&&!r.pending.original){
  const goalText=goal.text.replace(/^create a team to /i,'').replace(/[.!?]+$/,'').trim().toLowerCase()
  const demoText=t=>t.toLowerCase().replace(/[.!?]+$/,'').trim()
  const inbox=['Improve the Inbox experience, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.','Make the Inbox better, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.'].some(x=>demoText(x)===goalText)
  const editor=[sampleBrief,'Build Togle with a design reviewer and two developers','Build Togle with a lead, a design reviewer and two implementers','Plan the team editor with everyone','Plan our team editor',
   'Improve Togle. Market & Design leads, Design Reviewer reviews, Togle Opensource - Continue implements the application, and Togle Stu - Delivery handles backend services',
   'Improve Togle. Market & Design leads, Design Reviewer reviews, Togle Opensource implements the application, and Stu handles backend services'].some(x=>demoText(x)===goalText)
  if(!inbox&&!editor){roomReply(...args,'This sample has no result for this goal. No work was assigned.',now);return}
  const steps=inbox?[
   ['review','discuss','How should Inbox recover when the connection drops?','Keep one Retry action and let the user inspect the existing account agent.','inbox-review'],
   ['open','assign','Keep one Retry action. Change it to reconnect the current Inbox agent and verify the terminal opens twice without a duplicate.','Retry now reuses the existing Inbox agent. Opening the terminal twice reused one session.','inbox-ui'],
   ['stu','assign','Keep one Retry action. Bind recovery to the selected account and test switching accounts.','Switching accounts restored the correct agent each time. No messages crossed accounts.','inbox-identity']
  ]:[
   ['review','discuss','What should we simplify in the team editor?','Let people describe the team first. Show the role prompts only when they ask.'],
   ['open','assign','Build the editable team preview and check the narrow layout.','The team editor fits the narrow screen. Role prompts can be edited.','layout'],
   [r.members.find(k=>r.roles[k]==='Backend engineer')||'stu','assign','Check that role prompts stay with the right team.','The sample checks keep instructions and levels separate for each team.','settings']
  ]
  if(target.id==='lead'){
   if(row.kind==='user'&&r.members.length>1){
    startParts(s,r,target,goal,steps.filter(([id])=>r.members.includes(id)),now,inbox?'inbox':'editor')
    return
   }
   const done=r.posts.filter(p=>p.request===r.request&&p.kind==='answer'&&p.to==='lead')
   const step=steps[done.length]
   if(!step){roomReply(...args,'Review the agent messages before confirming the result.',now);return}
   const [to,kind,request]=step
   if(r.members.includes(to)&&askPeer(...args,to,request,now,kind))return
   roomReply(...args,'Work incomplete. '+(r.members.includes(to)?levelReason(r,target,sessionById(s,to))||'Check team access.':'The team changed.'),now)
   return
  }
  const step=steps.find(([id])=>id===target.id)
  if(step&&row.from==='lead'){roomReply(...args,step[3],now);return}
 }
 const asking=/compare|both|team|confirm|coordinate|ask|release|review/i.test(question)
 const peers=r.members.filter(k=>k!==row.to&&k!==row.from)
 const next=peers.find(k=>k===(row.kind==='user'?'store':'api'))||peers[0]
 if(!r.pending.original&&next&&((asking&&row.kind==='user')||row.kind==='assign')){
  const message=demo&&next==='store'?'Can we confirm the CSV export? Check the local result against staging.':
   demo&&next==='api'?'The local CSV dates match. Verify the staging revision. Which build did staging check?':'Can you double-check this for the team?'
  const action=demo&&(row.kind==='user'&&target.id==='planner'||row.assignment&&target.id==='store')?'assign':'discuss'
  if(askPeer(...args,next,message,now,action))return
  if(action==='assign'){
   roomReply(...args,'Check incomplete. '+(levelReason(r,target,sessionById(s,next))||'Team access changed.'),now)
   return
  }
 }
 let text=sampleReply(s,target,question)
 if(row.kind==='answer'){
  const final=row.replyTo&&current(r,current(r,row.replyTo)?.replyTo)?.kind==='user'
  text=question.startsWith('Check incomplete.')?question:demo?roomResult(s,final):
   'I checked with the team. Review the outstanding details before marking this done.'
 }else if(!['store','api'].includes(target.id))text='I’m here as '+r.roles[target.id]+'. I can check this with the team.'
 roomReply(...args,text,now)
}
// Preserve the original message, target, turn and ID across a connection
// drop. Resume a queued turn or take its saved reply without a second send.
const disconnected=(s,r)=>!r.pending?.jobs&&unchanged(s,r)&&roomAudience(s,r).some(x=>!s.live[x.host])
export function releaseRoomDraft(s,device,id,ticket){
 const r=roomById(s,id)
 if(!r||roomProblem(s,device,r)||r.pending?.id!==ticket||r.pending.keepDraft)return false
 const target=sessionById(s,current(r,ticket)?.to)
 if(!target||!talkDraft(s,target))return false
 if(r.pending.stage!=='queued'&&!(r.pending.stage==='team'&&finishedParts(r.pending)&&!reportWait(s,r,device,false)))return false
 r.pending.keepDraft=true
 return true
}
// Preserve the outcome in the original history. Never start a new
// delivery, forward a result, or publish an earlier private review.
function earlierDue(s,chat){
 if(!chat.pending)return Infinity
 const row=current(chat,chat.pending.id),target=sessionById(s,row?.to)
 return target&&!s.live[target.host]?Infinity:chat.pending.due
}
function finishEarlier(s,chat,now){
 if(now<earlierDue(s,chat))return
 const row=current(chat,chat.pending.id),target=sessionById(s,row?.to)
 if(!target||stamp(target)!==chat.stamps[target.id]){
  if(row)row.receipt='unconfirmed'
  delete chat.pending
  return
 }
 s.talkReceipts[row.id]='done'
 const text=chat.pending.returned||sampleReply(s,target,body(row.text,row.tag))
 finish(chat,{kind:'answer',from:target.id,to:null,text,replyTo:row.id})
}
export function copyRoomDraft(s,device,id,version,ticket){
 const r=roomById(s,id)
 if(!r||r.version!==version||!roomVisible(s,device,r)||!roomWriter(s,device,r))return false
 const row=r.posts.find(p=>p.id===ticket&&p.receipt==='withdrawn')||
  (device==='desk'&&r.prior.flatMap(c=>c.posts).find(p=>p.id===ticket))
 if(!row||row.from)return false
 const prefix=device+':room:'+id+':'+version+':'
 const draft=s.drafts[prefix+'review']||s.drafts[prefix+'message']||''
 s.drafts[prefix+'review']=draft+(draft?'\n':'')+row.text
 delete s.drafts[prefix+'message']
 return true
}
export function settleRooms(s,now=Date.now()){
 for(const r of s.rooms||[]){
  for(const chat of r.prior||[])if(chat.pending)finishEarlier(s,chat,now)
  if(!r.paused)for(const late of r.late||[]){
   if(now>=late.due)acceptLate(s,r,late.id,late.to,late.returned||late.example)
  }
  if(r.paused||disconnected(s,r))continue
  if(roomProblem(s,'desk',r)){
   withdraw(r,'Handoffs stopped. A running command may still finish in its session.')
   continue
  }
  const p=r.pending
  if(!p)continue
  if(p.stage==='review'){
   if(now>=p.due)withdraw(r,'The review expired. Ask again to create a new request.')
   continue
  }
  const row=current(r,p.id)
  if(!row||p.request!==r.request){withdraw(r,'This request changed.');continue}
  if(p.stage==='team'){advanceParts(s,r,now);continue}
  if(p.stage==='queued')deliver(s,r,row,now)
  else if(p.returned)roomReply(s,'desk',r.id,p.id,row.to,p.returned,now)
  else if(now>=p.due)play(s,r,row,now)
 }
}
export function nextRoom(s){
 const earlier=(s.rooms||[]).flatMap(r=>(r.prior||[]).map(c=>earlierDue(s,c)))
 return Math.min(Infinity,...earlier,...(s.rooms||[]).map(r=>{
  if(r.paused||disconnected(s,r))return Infinity
  if(r.pending?.stage==='team'){
   const p=r.pending
   if(p.jobs.some(j=>j.state==='queued'&&memberProgress(s,r,j)==='Busy with other work'&&!busy(s,sessionById(s,j.to))))return 0
   if(p.jobs.some(j=>j.state==='running'&&memberProgress(s,r,j)==='Working'&&j.due<p.due))return Math.min(...p.jobs.filter(j=>j.state==='running'&&memberProgress(s,r,j)==='Working').map(j=>j.due))
   if(finishedParts(p)&&!reportWait(s,r))return 0
   return p.due??Infinity
  }
  if(r.pending?.stage==='queued'){
   const target=sessionById(s,current(r,r.pending.id)?.to)
   if(target&&channelMode(target)!=='pull'&&!busy(s,target,r.pending.keepDraft))return 0
   return Infinity
  }
  return r.pending?.due??Infinity
 }))
}
