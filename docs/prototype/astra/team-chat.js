// Rooms belong to the workspace. A membership never changes a session,
// its task or the permissions it has in another room.
import {agentPane,canWrite,profilesFor,taskGroup,uid} from './model.js'
import {agentReady,reviewLifetime,sessionById,sessionVisible,sessionStatus} from './session-state.js'
import {openProject,sessionProjects} from './projects.js'

export const roomLimit=8,roomMembers=6,roomText=3000
const valid=(text,max=roomText)=>typeof text==='string'&&!!text.trim()&&[...text].length<=max&&
 !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u200b\u202a-\u202e\u2066-\u2069\ufeff]/.test(text)
const field=(text,max)=>valid(text,max)&&!/\r|\n/.test(text)
const supported=x=>!!x&&!x.noRoomTool&&['Claude Code','Codex'].includes(agentPane(x)?.type)
function privateTurnMark(s,x){
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const log=agentPane(x)?.log
 return JSON.stringify([log?.length,log?.at(-1)?.id,task?.log?.length,task?.log?.at(-1)?.id,task?.job?.id,task?.status])
}
function sampleReply(x,question){
 if(/^(hello|hey|hi)[!. ]*$/i.test(question))return 'Hi! What would you like me to check?'
 if(x.id==='store'&&/csv|export|date|check|result|report|test/i.test(question))
  return 'The CSV dates match for Tokyo, Berlin and New York in the local sample. Staging still needs a separate check.'
 if(x.id==='api'&&/build|csv|export|release|staging|check|result|test/i.test(question))
  return 'The last staging report covers an earlier build. I can’t confirm the current export from that report.'
 return 'I received your question in '+x.title+'. This preview has no matching result to report.'
}
const roomInFlight=(s,id)=>(s.rooms||[]).some(room=>{
 return room?.pending?.stage==='running'&&room.posts.some(p=>p.id===room.pending.id&&p.to===id)
})
const privateVersion=(s,x)=>JSON.stringify([privateTurnMark(s,x),s.roomTurns?.[x.id]])
const busy=(s,x)=>roomInFlight(s,x.id)||['working','waiting','paused'].includes(sessionStatus(s,'desk',x))
const stamp=x=>JSON.stringify([x.id,x.host,x.account,x.project,agentPane(x)?.id,agentPane(x)?.type,agentPane(x)?.profile])
export const roomById=(s,id)=>s.rooms?.find(r=>r.id===id)
export const roomName=x=>x.title
export const roomChoices=(s,device)=>s.sessions.filter(x=>x.host==='pc'&&agentPane(x)&&sessionVisible(s,device,x)&&!x.archived)
export const roomWriter=(s,device)=>canWrite(s,'pc',device)&&s.prefs.shared.worker!=='Read only'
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
 if(!roomVisible(s,device,r))return 'Open this room on the managing computer.'
 if(!roomWriter(s,device))return 'This room is read only. Check the connection and terminal access.'
 if(!unchanged(s,r))return 'An agent changed. Check room members before continuing.'
 if(r.paused)return 'Agent replies are paused. Work already running can finish in its session.'
 return ''
}
// Saving is atomic. New agents exist only after the user saves the room.
export function saveRoom(s,device,form,pins=[],id=uid()){
 const {name,topic='',members,roles={},reply='',revision=0,fresh=[]}=form
 const current=roomById(s,id)
 if(device!=='desk'||!roomWriter(s,device)||(current?.revision||0)!==revision||
   !current&&(s.rooms?.length||0)>=50||!field(name,60)||name.trim().startsWith('#')||topic&&!field(topic,500)||
   !Array.isArray(members)||members.length>roomMembers||new Set(members).size!==members.length||
   reply&&!members.includes(reply)||!Array.isArray(fresh)||fresh.some(a=>!members.includes(a.id)))return false
 if((s.rooms||[]).some(r=>r.id!==id&&r.name.toLowerCase()===name.trim().toLowerCase()))return false
 const scratch={...s,sessions:[...s.sessions]}
 const folders=sessionProjects(s,device,pins).folders.filter(p=>p.host==='pc')
 for(const a of fresh){
  const p=folders.find(f=>f.key===a.project)
  if(!p||!field(a.title,80)||!profilesFor('pc',p.account,s).some(x=>x.id===a.profile)||
     !openProject(scratch,p,a,device,a.id))return false
 }
 const choices=roomChoices(scratch,device)
 const people=members.map(key=>choices.find(x=>x.id===key))
 if(people.some(x=>!x||!agentReady(scratch,x)||roles[x.id]?.trim()&&!field(roles[x.id],40)))return false
 const values=f=>Object.fromEntries(people.map(x=>[x.id,f(x)]))
 const stamps=values(stamp),labels=values(x=>roles[x.id]?.trim()||'Member')
 const same=current&&members.length===current.members.length&&members.every(k=>current.stamps[k]===stamps[k])
 const reset=!same||current.topic!==topic.trim()||current.reply!==reply||members.some(k=>current.roles[k]!==labels[k])
 const r=current||{id,posts:[],prior:[],seen:{},auto:[],count:0,paused:false}
 if(reset){
  withdraw(r,'Room settings changed. Ask again to continue.')
  r.auto=[]
  r.version=uid()
  if(!same){
   if(r.posts.length)r.prior.push({id:uid(),goal:r.name,names:r.names,posts:r.posts})
   r.posts=[];r.seen={};r.notice=''
  }
 }
 Object.assign(r,{name:name.trim(),topic:topic.trim(),members:[...members],roles:labels,reply,
  stamps,names:values(roomName),revision:revision+1})
 s.sessions=scratch.sessions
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
 return !fallback||people.some(x=>x.id===fallback)?{id:fallback,text:text.trim()}:{error:'Choose a member of this room.'}
}
function snapshot(r,row){
 const missed=r.posts.slice(r.seen[row.to]||0,-1)
  .filter(p=>p.receipt!=='withdrawn'&&p.from!==row.to)
  .map(p=>(p.from?r.names[p.from]:'You')+' · '+p.text)
 r.seen[row.to]=r.posts.length
 return {room:r.id,name:r.name,topic:r.topic,role:r.roles[row.to],
  participants:r.members.map(id=>({id,name:r.names[id],role:r.roles[id]})),
  posts:[...missed.join('\n')].slice(-roomText).join('')}
}
const current=(r,id)=>r.posts.find(p=>p.id===id&&p.request===r.request)
function queueTurn(s,r,data,now){
 const row={id:uid(),request:r.request,receipt:'queued',...data}
 // Track overlapping requests by serial number. Content stays in the
 // original conversation, including while this one waits for the agent.
 const turns=s.roomTurns??={}
 turns[row.to]=(turns[row.to]||0)+1
 if(row.from)row.role=r.roles[row.from]
 r.posts.push(row)
 r.pending={id:row.id,request:r.request,stage:'queued',due:now}
 deliver(s,r,row,now)
}
function deliver(s,r,row,now){
 const target=sessionById(s,row.to)
 if(!target||!agentReady(s,target)){withdraw(r,'Agent unavailable. Check the session and ask again.');return}
 if(busy(s,target)){r.pending.due=null;return}
 row.receipt='received'
 if(row.from)r.count++
 r.pending={...r.pending,stage:'running',due:now+900,mark:privateVersion(s,target),context:snapshot(r,row)}
}
function withdraw(r,reason){
 if(!r.pending)return
 const row=current(r,r.pending.id)
 if(row?.receipt==='queued')row.receipt='withdrawn'
 delete r.pending
 r.notice=reason
}
export function deleteRoom(s,device,id,revision){
 const r=roomById(s,id)
 if(device!=='desk'||!roomWriter(s,device)||!r||r.revision!==revision)return false
 s.rooms=s.rooms.filter(x=>x.id!==id)
 for(const k of Object.keys(s.drafts))if(['desk','phone'].some(d=>k.startsWith(d+':room:'+id+':')))delete s.drafts[k]
 return true
}
export function pauseRoom(s,device,id,revision,paused){
 const r=roomById(s,id)
 if(!roomVisible(s,device,r)||!roomWriter(s,device)||r.revision!==revision||r.paused===paused)return false
 r.paused=paused;r.revision++
 if(paused){withdraw(r,'Handoffs stopped.');r.auto=[]}
 return true
}
export function cancelRoom(s,device,id,expected){
 const r=roomById(s,id)
 if(!expected||r?.pending?.id!==expected||!roomVisible(s,device,r)||!roomWriter(s,device))return false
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
 r.request=request;r.count=0;r.notice=''
 if(to)queueTurn(s,r,{kind:'user',from:null,to,text:raw,...(tag?{tag}:{})},now)
 else r.posts.push({id:uid(),kind:'note',request,from:null,to:null,text:text.trim()})
 return true
}
export function canAutomate(s,device,r,id){
 const x=r&&r.members.includes(id)&&sessionById(s,id)
 return !!x&&!!r.topic&&supported(x)&&!x.yolo?.enabled&&!roomProblem(s,device,r)
}
export function forgetPermission(s,device,id,key){
 const r=roomById(s,id)
 if(!r?.auto.includes(key)||!roomVisible(s,device,r)||!roomWriter(s,device))return false
 r.auto=r.auto.filter(k=>k!==key)
 const row=current(r,r.pending?.id)
 if(row?.from&&row.to===key&&row.receipt==='queued')withdraw(r,'Permission changed before delivery.')
 return true
}
// Each answer returns to the agent that asked. A reply never opens a new question.
export function roomReply(s,device,id,ticket,author,text,now=Date.now()){
 const r=roomById(s,id)
 if(device!=='desk'||roomProblem(s,device,r)||r.pending?.stage!=='running'||r.pending.id!==ticket||!valid(text))return false
 const row=current(r,ticket),x=sessionById(s,author)
 if(!row||row.to!==author||!x)return false
 const mixed=r.pending.mark!==privateVersion(s,x)
 const request=row.kind==='answer'?current(r,current(r,row.replyTo)?.replyTo):row
 if(!request||request.to!==author||request.kind==='answer')return false
 const data={kind:'answer',from:author,to:request.from,replyTo:request.id,text:text.trim()}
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
 const limit=r.count>=roomLimit
 if(!limit&&r.auto.includes(data.to)&&canAutomate(s,'desk',r,data.to))queueTurn(s,r,data,now)
 else r.pending={id:uid(),stage:'review',request:r.request,data,reason:limit?'limit':data.kind==='answer'?'reply':'question',due:now+reviewLifetime}
}
export function askPeer(s,device,id,ticket,from,to,text,now=Date.now()){
 const r=roomById(s,id)
 if(device!=='desk'||roomProblem(s,device,r)||r.pending?.stage!=='running'||
   r.pending.id!==ticket||!valid(text)||from===to||!r.members.includes(to))return false
 const question=current(r,ticket),agent=sessionById(s,from)
 if(!question||question.to!==from||!supported(agent)||!['user','assign'].includes(question.kind)||
   question.from===to||r.pending.mark!==privateVersion(s,agent))return false
 propose(s,r,{from,to,text:text.trim(),kind:question.kind==='user'?'assign':'peer',replyTo:ticket},now)
 return true
}
export function reviewRoomPost(s,device,id,reviewId,choice,now=Date.now()){
 const r=roomById(s,id),pending=r?.pending
 if(!r||roomProblem(s,device,r)||pending?.stage!=='review'||pending.id!==reviewId||
   pending.request!==r.request||pending.due<=now||!['dismiss','once','goal'].includes(choice))return false
 if(choice==='dismiss'){withdraw(r,'Dismissed. The draft stayed out of the conversation.');return true}
 const data=pending.data
 if(choice==='goal'){
  if(!['question','reply'].includes(pending.reason)||!canAutomate(s,device,r,data.to))return false
  if(!r.auto.includes(data.to))r.auto.push(data.to)
 }
 if(data.to)queueTurn(s,r,data,now)
 else finish(r,data)
 return true
}
// Scripted replies for the offline walkthrough. Never read another room or a private chat.
function play(s,r,row,now){
 const target=sessionById(s,row.to)
 const args=[s,'desk',r.id,row.id,target.id]
 const demo=r.members.includes('store')&&r.members.includes('api')
 const question=body(row.text,row.tag)
 const asking=/compare|both|team|confirm|coordinate|ask|release|review/i.test(question)
 const peers=r.members.filter(k=>k!==row.to&&k!==row.from)
 const next=peers.find(k=>k===(row.kind==='user'?'store':'api'))||peers[0]
 if(next&&((asking&&row.kind==='user')||row.kind==='assign')){
  const message=demo&&next==='store'?'Can we confirm the CSV export? Check the local result against staging.':
   demo&&next==='api'?'The local CSV dates match. Which build did staging check?':'Can you double-check this for the team?'
  if(askPeer(...args,next,message,now))return
 }
 let text=sampleReply(target,question)
 if(row.kind==='answer'){
  const final=row.replyTo&&current(r,current(r,row.replyTo)?.replyTo)?.kind==='user'
  text=demo?(final?'Hold the release update. The local dates match, but staging hasn’t checked this build yet.':'The staging result belongs to an earlier build. I’d wait for the new check before confirming Friday.'):
   'I checked with the team. Review the outstanding details before marking this done.'
 }else if(!['store','api'].includes(target.id))text='I’m here as '+r.roles[target.id]+'. I can check this with the team.'
 roomReply(...args,text,now)
}
export function settleRooms(s,now=Date.now()){
 for(const r of s.rooms||[]){
  if(roomProblem(s,'desk',r)){
   r.auto=[]
   withdraw(r,'Handoffs stopped. A running command may still finish in its session.')
   continue
  }
  for(const key of r.auto)if(!canAutomate(s,'desk',r,key))forgetPermission(s,'desk',r.id,key)
  const p=r.pending
  if(!p)continue
  if(p.stage==='review'){
   if(now>=p.due)withdraw(r,'The review expired. Ask again to create a new request.')
   continue
  }
  const row=current(r,p.id)
  if(!row||p.request!==r.request){withdraw(r,'This request changed.');continue}
  if(p.stage==='queued')deliver(s,r,row,now)
  else if(now>=p.due)play(s,r,row,now)
 }
}
export function nextRoom(s){
 return Math.min(Infinity,...(s.rooms||[]).map(r=>{
  if(r.pending?.stage==='queued'){
   const target=sessionById(s,current(r,r.pending.id)?.to)
   if(target&&!busy(s,target))return 0
  }
  return r.pending?.due??Infinity
 }))
}
