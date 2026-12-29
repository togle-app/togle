import {profileHint} from './profile-labels.js'
// Ordinary workspace agents can exchange requests. Search identifies an address.
// A message shares neither private history nor access to the other terminal.
import {accounts,agentPane,canWrite,computers,humanTurn,roomInFlight,profilesFor,uid} from './model.js'
import {folderKey,fullPath,labelOf,openProject,sessionProjects,sessionTitle} from './projects.js'
import {agentReady,sessionById,sessionStatus,sessionVisible} from './session-state.js'

const keyOf=x=>folderKey({host:x.host,folder:x.project})
const who=x=>[x.id,x.host,x.account,keyOf(x),agentPane(x)?.id,agentPane(x)?.profile]
const pair=(a,b)=>JSON.stringify([who(a),who(b)].sort((x,y)=>x[0].localeCompare(y[0])))
const visibleTarget=(s,device,host)=>sessionVisible(s,device,{host})&&
 (device==='desk'||!!(s.live.phone&&s.grants[host]?.terminal))
const available=(s,device,x)=>!!x&&!x.archived&&visibleTarget(s,device,x.host)&&agentReady(s,x)
const eligible=(s,device,x)=>available(s,device,x)&&canWrite(s,x.host,device)
const normal=t=>t.toLowerCase().trim()
const tag=t=>t.trim().replace(/[^\p{L}\p{M}\p{N}._-]+/gu,'-').replace(/^-+|-+$/g,'')||'item'
const address=(s,host,name)=>'#'+tag(s.devices[host].name)+'\\'+tag(name)
function projectIdentity(s,x){
 // The saved identity comes from the trusted project opened by the user.
 // A subsequent origin change suspends matching until it is verified again.
 const p=s.projectOrigins?.find(p=>p.account===x.account&&folderKey(p)===keyOf(x))
 return p&&p.origin===p.verified?p.verified:null
}
export function sameProject(s,x,y){
 if(!x?.project||!y?.project||x.account!==y.account)return false
 if(keyOf(x)===keyOf(y))return true
 // Verified repository identity in this sample, never a guess from a label.
 const origin=projectIdentity(s,x)
 return !!origin&&origin===projectIdentity(s,y)
}
export function canMessage(s,device,a,b){
 return !!(a&&b&&a.id!==b.id&&eligible(s,device,a)&&available(s,device,b)&&
  channelMode(a)!=='unavailable'&&channelMode(b)!=='unavailable')
}
export function choicesFor(s,device,x){
 if(!eligible(s,device,x))return []
 const {sessions,folders}=sessionProjects(s,device)
 const rows=[]
 const add=(kind,id,name,host,account,subtitle,fields={})=>{
  const computer=s.devices[host].name
  const token=kind==='profile'?'#'+tag(name):address(s,host,name)
  const label=accounts[account].name
  const identity=JSON.stringify([who(x),kind,id,name,host,account,token,fields.signature,fields.tool,s.devices[host].pairRevision,
   device==='phone'?[s.membership.version,s.grants[x.host]?.projectVersion,s.grants[host]?.projectVersion]:null])
  rows.push({kind,id,identity,name,host,computer,account,label,subtitle,token,offline:!s.live[host],...fields})
 }
 for(const y of sessions){
  if(x.id===y.id||!available(s,device,y)||channelMode(y)==='unavailable')continue
  const tool=agentPane(y).type
  add('agent',y.id,y.title,y.host,y.account,labelOf(y.project),{signature:who(y),tool,busy:busy(s,y),reason:sameProject(s,x,y)?'Same project':''})
 }
 for(const p of folders){
  if(visibleTarget(s,device,p.host))add('folder',p.key,labelOf(p.folder),p.host,p.account,fullPath(p.host,p.folder),{folder:p.folder})
 }
 for(const host of computers(s)){
  if(!visibleTarget(s,device,host))continue
  for(const p of profilesFor(host,null,s))add('profile',p.id,p.label||p.id,host,p.account,p.tool,{
   tool:p.tool,signature:p.generation,hint:p.hint||profileHint(s,device,p)
  })
 }
 // Keep colliding names distinct. Even an unambiguous label is never an ID.
 const reserved=new Set()
 for(const row of rows){
  // Give ambiguous nicknames a legible location. The visible text never
  // supplies authority and contains no account email or usage identifier.
  const duplicates=row.kind==='profile'&&rows.filter(r=>r.kind==='profile'&&normal(r.name)===normal(row.name))
  const scoped=duplicates?.length>1
  const withTool=scoped&&duplicates.some(r=>r!==row&&r.host===row.host)
  const base=scoped?address(s,row.host,(withTool?row.tool+'-':'')+row.name):row.token
  row.token=base
  let n=2
  while(reserved.has(normal(row.token)))row.token=base+'-'+n++
  reserved.add(normal(row.token))
 }
 return rows
}
export function filterChoices(rows,query,kind='all'){
 const words=normal(query).split(/\s+/)
 return rows.filter(r=>{
  const haystack=[r.token,r.name,r.kind,r.computer,r.label,r.tool,r.subtitle,r.reason].join(' ').toLowerCase()
  return (kind==='all'||kind===r.kind)&&words.every(w=>haystack.includes(w))
 }).sort((a,b)=>Number(normal(b.name).startsWith(normal(query)))-Number(normal(a.name).startsWith(normal(query))))
}

// Keep a chosen identity only while its original text survives normal editing.
// A pasted name, shell output, an agent response or history recall has no identity.
export function adjustRefs(before,after,refs=[],selection){
 if(!refs.length)return []
 let from=0,left=before.length,right=after.length
 if(selection&&before.slice(0,selection[0])===after.slice(0,selection[0])&&
    after.endsWith(before.slice(selection[1]))&&after.length>=selection[0]+before.length-selection[1]){
  from=selection[0];left=selection[1]
 }else{
  while(from<left&&from<right&&before[from]===after[from])from++
  while(left>from&&right>from&&before[left-1]===after[right-1]){left--;right--}
 }
 return refs.flatMap(r=>{
  const end=r.start+r.token.length
  if(r.start<left&&end>from)return []
  const start=r.start+(r.start>=left?after.length-before.length:0)
  const next=start+r.token.length
  if(after.slice(start,next)!==r.token||start>0&&!/[\s([“"']/.test(after[start-1])||
   next<after.length&&!/[\s,;:!?)}\]”"']/.test(after[next])&&!(after[next]==='.'&&(!after[next+1]||/\s/.test(after[next+1]))))return []
  return [{...r,start}]
 })
}
export function writePrompt(s,key,value,refs=[]){
 s.drafts[key]=value
 if(refs.length)(s.promptRefs??={})[key]=refs
 else if(s.promptRefs)delete s.promptRefs[key]
}
export function planPrompt(s,device,x,text,refs){
 const choices=choicesFor(s,device,x),targets=[]
 for(const ref of refs){
  const item=choices.find(r=>r.identity===ref.identity&&r.token===ref.token)
  if(!item||item.offline&&item.kind!=='agent'||text.slice(ref.start,ref.start+ref.token.length)!==ref.token)
   return {error:'A selection changed or is offline. Reconnect or choose it again with %.'}
  if(!targets.includes(item))targets.push(item)
 }
 const agents=targets.filter(r=>r.kind==='agent')
 const folders=targets.filter(r=>r.kind==='folder'),profiles=targets.filter(r=>r.kind==='profile')
 if(folders.length>1||profiles.length>1)return {error:'Choose one folder and one profile for each new agent.'}
 const [folder]=folders,[profile]=profiles
 if(profile&&!folder)return {error:'Choose a project with % for the new '+profile.name+' agent.'}
 if(profile&&(profile.host!==folder.host||profile.account!==folder.account))
  return {error:'Choose a profile for '+folder.label+' on '+folder.computer+'.'}
 return {agents,folder,profile}
}
function writeLog(x,cmd,lines,extra={}){
 const p=agentPane(x)
 p.log=[...p.log.slice(-99),{cmd,lines,...extra}]
}
const busy=(s,x)=>['working','waiting','paused'].includes(sessionStatus(s,'desk',x))||
 roomInFlight(s,x.id)
// User input and agent messages have distinct transports. They share
// scheduling and recovery because the same CLI can only own one turn.
// 'pull' simulates a client which checks a tool without an idle event.
export function channelMode(x){
 if(!agentPane(x)||x.noRoomTool)return 'unavailable'
 if(['checking','pull','unavailable'].includes(x.channelMode))return x.channelMode
 return ['Codex','Claude Code'].includes(agentPane(x).type)?'pull':'unavailable'
}
// A "ready" session can have an unrecognized screen. Only the receiving
// host can say if its adapter can safely wake it. Never infer this from
// presence or a recent reply. A real tool pickup needs no keyboard input.
const needsEditor=(q,x)=>!q.user&&!q.checked&&!!x?.checkEditor
const editorBlocked=(s,x)=>x.promptState!=='empty'||
 s.tasks.some(t=>t.agent===x.id&&t.commandReview?.state==='pending')
const awaitsRead=(s,q,x)=>!q.user&&!q.checked&&(channelMode(x)==='pull'||needsEditor(q,x)&&editorBlocked(s,x))
const dueAt=(q,x)=>needsEditor(q,x)?Math.max(q.ready,x.clearAfter||0):q.ready
export function waitReason(s,q){
 if(!q||q.user||q.state!=='queued')return ''
 const x=sessionById(s,q.to)
 if(!x||!s.live[x.host])return 'offline'
 if(s.talkHold?.[x.id])return 'paused'
 if(reservingTalk(s,x)||taskBusy(s,x))return 'busy'
 if(!q.keepDraft&&talkDraft(s,x))return 'draft'
 if(needsEditor(q,x)&&editorBlocked(s,x))return 'editor'
 if(channelMode(x)==='pull'&&!q.checked)return q.notified?'notified':'unread'
 return ''
}
export function previewEditor(s,id,state,now=Date.now()){
 const x=sessionById(s,id)
 if(s.deliveryExample!=='stalled'||!x?.checkEditor||!['unknown','empty','approval','password'].includes(state))return false
 x.promptState=state
 x.clearAfter=now+1500
 return true
}
// Only the demo control stands in for the CLI calling check_messages.
// Opening the channel, reading it as a person, or a timer cannot claim it.
// An alert is not a receipt. Model an adapter which can safely notify a
// verified empty prompt without forwarding the message or any mutable name.
export function previewNotice(s,id){
 const x=sessionById(s,id)
 if(s.deliveryExample!=='pull'||!eligible(s,'desk',x)||channelMode(x)!=='pull'||
  taskBusy(s,x)||s.talkHold?.[id]||reservingTalk(s,x)||talkDraft(s,x)||
  x.promptState!=='empty'||s.tasks.some(t=>t.agent===id&&t.commandReview?.state==='pending'))return false
 const unread=s.talkLog?.filter(q=>q.to===id&&!q.user&&q.state==='queued'&&!q.checked&&
  canMessage(s,'desk',sessionById(s,q.from),x))
 if(!unread?.length||unread.every(q=>q.notified))return false
 for(const q of unread)q.notified=true
 return true
}
export function sampleAgentCheck(s,id){
 const x=sessionById(s,id)
 if(!eligible(s,'desk',x)||channelMode(x)!=='pull'||taskBusy(s,x)||reservingTalk(s,x)||s.talkHold?.[id])return false
 const next=s.talkLog?.find(q=>q.to===id&&!q.user&&q.state==='queued'&&!q.checked)
 if(!next||!canMessage(s,'desk',sessionById(s,next.from),x)||
  s.talkLog.some(q=>q.to===id&&q.checked&&q.state==='queued'))return false
 // Tool pickup needs no keystrokes, even while the person has an unsent draft.
 next.checked=true
 next.keepDraft=true
 return true
}
// The journal models the original host's durable outbox and each destination's
// receipts. Both are sample data in memory, separate from scrollback and drafts.
const phoneScope=(s,x,y)=>[s.membership.version,s.grants[x.host]?.projectVersion,s.grants[y.host]?.projectVersion].join('/')
export const talkDraft=(s,x)=>['desk','phone'].some(view=>canWrite(s,x.host,view)&&
 !!s.drafts[[view,x.id,agentPane(x)?.id].join(':')]?.trim())
export const reservingTalk=(s,x)=>s.talkLog?.some(m=>m.to===x.id&&
 (m.state==='running'||m.state==='check'||m.user&&m.state==='queued'))
const taskBusy=(s,y)=>busy(s,y)||!!s.release.stopped&&s.release.stopped.session===y.id
const stateText={awaitingReply:'Waiting for reply',acknowledged:'Received · Confirmed by you',stopped:'Stopped by you',queued:'Saved · Waiting',offline:'Waiting for connection',running:'Received',done:'Answered',
 check:'Delivery unconfirmed',held:'Not delivered · Access changed',cancelled:'Stopped · Not delivered'}
export const deliveryText=q=>q.state==='done'&&q.duplicate?'Already answered':stateText[q.state]
export function sessionMessages(s,x){
 return (s.talkLog||[]).filter(m=>m.from===x.id||m.to===x.id)
}
export function recordTalk(s,{id=uid(),device='desk',from,to,request,reply,line,user=false},now=Date.now()){
 const prior=s.talkLog?.find(q=>q.id===id)
 if(prior){
  if(prior.from!==from||prior.to!==to||prior.request!==request||prior.device!==device||prior.user!==user)return null
  if(prior.state==='done')prior.duplicate=true
  return prior
 }
 const a=sessionById(s,from),b=sessionById(s,to)
 if(!request?.trim()||!eligible(s,device,a)||!available(s,device,b)||
  (user?from!==to:!canMessage(s,device,a,b)))return null
 const q={id,device,from,to,hosts:[s.devices[a.host].pairRevision,s.devices[b.host].pairRevision],sender:user?'You':a.title,target:b.title,request,reply,
  line,user,channel:user?'terminal':'agent',state:s.live[b.host]?'queued':'offline',scope:phoneScope(s,a,b),pair:pair(a,b),ready:now+(user?0:320)}
 s.talkLog??=[]
 if(user)humanTurn(s,to)
 s.talkLog.push(q)
 return q
}
function phase(s,q,state){
 q.state=state
}
export function stopMessage(s,device,id){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||!['queued','offline'].includes(q.state)||!available(s,device,sessionById(s,q.from)))return false
 phase(s,q,'cancelled')
 return true
}
function startMessage(s,q,y,now){
 // An event carries no message text. The activity record here represents
 // the sample agent actually taking one authorized message from its tool.
 s.talkReceipts??={}
 s.talkReceipts[q.id]='received'
 phase(s,q,'running')
 q.due=now+780
 if(q.user){
  writeLog(y,q.request,[],{delivery:q.id,authority:'user'})
 }else{
  delete q.checked
  // Keep the actual delivery trace out of both sessions' terminal logs.
  // A user-approved retry has a new attempt and the same message ID.
  const reads=s.channelReads??=[]
  reads.push({id:q.id,to:q.to,attempt:q.attempt||1,authority:'talk'})
 }
}
function finishMessage(s,q,y){
 if(q.user){
  const entry=agentPane(y)?.log.find(t=>t.delivery===q.id)
  if(entry)entry.lines.push(q.reply)
 }
 s.talkReceipts[q.id]='done'
 phase(s,q,'done')
 delete q.due
}
export function interruptMessages(s,device,id){
 const x=sessionById(s,id)
 if(!eligible(s,device,x))return false
 const active=s.talkLog?.find(m=>m.to===id&&m.state==='running')
 if(!active)return false
 s.talkHold??={}
 s.talkHold[id]='interrupted'
 // The sample host confirms the interruption. Without that confirmation
 // the same message would remain unconfirmed.
 s.talkReceipts[active.id]='stopped'
 delete active.due
 phase(s,active,'stopped')
 const log=agentPane(x).log.find(t=>t.delivery===active.id)
 if(log)log.lines.push('Stopped by you. Later messages are paused.')
 return true
}
export function continueMessages(s,device,id){
 if(!s.talkHold?.[id]||!eligible(s,device,sessionById(s,id)))return false
 humanTurn(s,id)
 return true
}
export function deliverNow(s,device,id){
 const x=sessionById(s,id)
 if(!eligible(s,device,x)||!talkDraft(s,x))return false
 const waiting=s.talkLog?.filter(m=>m.to===id&&m.state==='queued'&&!m.user)
 if(!waiting?.length)return false
 for(const m of waiting)m.keepDraft=true
 return true
}
const sameAddress=(s,q,x,y)=>!!(x&&y&&pair(x,y)===q.pair&&!x.archived&&!y.archived&&
 s.devices[x.host]&&s.devices[y.host]&&(!q.hosts||[x,y].every((a,i)=>(s.devices[a.host].pairRevision??null)===(q.hosts[i]??null))))
// Model the point at which a read request leaves recent history. The
// original session and device identities still identify a late answer.
export function keepReplyAddress(s,id){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.user||q.state!=='running'||s.talkReceipts?.[id]!=='received')return false
 const index=s.talkLog.indexOf(q)
 const {device,from,to,hosts,pair,scope,sender,target}=q
 s.talkLog[index]={id,device,from,to,hosts,pair,scope,sender,target,channel:'agent',earlier:true,state:'awaitingReply'}
 return true
}
// Only the original recipient can return a late reply or confirm an uncertain delivery.
export function answerUnconfirmed(s,id,author,answer){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.user||s.talkReceipts?.[id]==='done'||q.to!==author||!['check','acknowledged','awaitingReply'].includes(q.state)||!answer?.trim())return false
 const x=sessionById(s,q.from),y=sessionById(s,q.to)
 if(!sameAddress(s,q,x,y)||!canMessage(s,'desk',y,x))return false
 q.reply=answer
 finishMessage(s,q,y)
 if(!s.live[x.host])phase(s,q,'check')
 return true
}
export function resolveMessage(s,device,id,choice){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.state!=='check'||!['arrived','again'].includes(choice))return false
 const x=sessionById(s,q.from),y=sessionById(s,q.to)
 if(!eligible(s,device,x)||!eligible(s,device,y)||!sameAddress(s,q,x,y))return false
 if(s.talkReceipts?.[id]==='done'){phase(s,q,'done');return true}
 // Confirmation sends nothing. Keep the original receipt open for a late answer.
 if(choice==='arrived'){
  phase(s,q,'acknowledged')
 }else{
  if(taskBusy(s,y)||!q.user&&!canMessage(s,device,x,y)||
   q.device==='phone'&&phoneScope(s,x,y)!==q.scope)return false
  q.attempt=(q.attempt||1)+1
  if(s.talkReceipts)delete s.talkReceipts[id]
  phase(s,q,'queued')
 }
 return true
}
export function copyMessage(s,device,id,source){
 const q=s.talkLog?.find(m=>m.id===id)
 const x=sessionById(s,source)
 if(!q||q.earlier||![q.from,q.to].includes(source)||!eligible(s,device,x)||!['held','cancelled','stopped'].includes(q.state))return false
 const key=[device,x.id,agentPane(x).id].join(':')
 const original=s.drafts[key]||''
 writePrompt(s,key,original+(original?'\n':'')+q.request,s.promptRefs?.[key]||[])
 return true
}
export function settleTalk(s,now=Date.now()){
 // Once archived, a destination must be selected afresh in any old drafts.
 for(const x of s.sessions)if(x.archived&&!x.talkRetired){
  x.talkRetired=true
  for(const [key,refs] of Object.entries(s.promptRefs||{})){
   if(refs.some(r=>r.identity.includes(JSON.stringify(x.id))))delete s.promptRefs[key]
  }
 }else if(!x.archived)delete x.talkRetired
 if(!s.talkLog?.length)return
 const waiting=new Map(),occupied=new Set()
 for(const q of s.talkLog){
  if(['done','held','cancelled','stopped'].includes(q.state))continue
  const x=sessionById(s,q.from),y=sessionById(s,q.to)
  const compatible=sameAddress(s,q,x,y)&&
   (q.device!=='phone'||phoneScope(s,x,y)===q.scope&&s.grants[x.host]?.terminal&&s.grants[y.host]?.terminal)
  // Once accepted, delivery belongs to the hosts, even if the phone locks.
  const online=compatible&&canWrite(s,x.host,'desk')&&canWrite(s,y.host,'desk')
  if(q.state==='awaitingReply'){
   if(!compatible)phase(s,q,'held')
   continue
  }
  if(q.state==='acknowledged'){
   if(online&&s.talkReceipts?.[q.id]==='done')phase(s,q,'done')
   continue
  }
  if(!compatible){phase(s,q,q.state==='running'||q.state==='check'?'check':'held');continue}
  // A dropped transport doesn't stop the receiving host's current turn.
  if(q.state==='running'){
   if(q.due<=now){
    finishMessage(s,q,y)
    if(!online)phase(s,q,'check')
   }else occupied.add(q.to)
   continue
  }
  if(!online){
   phase(s,q,q.state==='check'?'check':'offline')
   if(q.state==='check')occupied.add(q.to)
   continue
  }
  // A receipt can arrive after reconnection, before the sender has a reply.
  const receipt=s.talkReceipts?.[q.id]
  if(receipt==='done'){phase(s,q,'done');continue}
  if(q.state==='check'||receipt==='received'){
   phase(s,q,'check')
   occupied.add(q.to)
   continue
  }
  if(!eligible(s,'desk',x)||!eligible(s,'desk',y)||!q.user&&!canMessage(s,'desk',x,y)){
   phase(s,q,'held');continue
  }
  if(q.state==='offline')phase(s,q,'queued')
  if(!q.user&&s.talkHold?.[q.to])continue
  const prior=waiting.get(q.to)
  if(!prior||q.user&&!prior.user)waiting.set(q.to,q)
 }
 // One active turn per destination. A human's current draft stays private
 // and intact, including across devices. No message is typed into a prompt.
 for(const [id,q] of waiting){
  const y=sessionById(s,id)
  if(occupied.has(id)||taskBusy(s,y)||awaitsRead(s,q,y)||!q.user&&!q.keepDraft&&talkDraft(s,y)||now<dueAt(q,y))continue
  startMessage(s,q,y,now)
 }
}
export function nextTalk(s){
 let due=Infinity
 for(const q of s.talkLog||[]){
  if(q.state==='running')due=Math.min(due,q.due)
  else if(q.state==='queued'){
   const x=sessionById(s,q.to)
   if(x&&!awaitsRead(s,q,x)&&!taskBusy(s,x)&&(q.user||!s.talkHold?.[q.to]&&!reservingTalk(s,x)&&(q.keepDraft||!talkDraft(s,x)))&&
    !s.talkLog.some(m=>m.to===q.to&&['running','check'].includes(m.state)))due=Math.min(due,dueAt(q,x))
  }
 }
 return due
}
// This case models a host restart from persisted messages and receipts.
// It intentionally omits timers and any live process state.
export function reloadTalk(s){
 const saved=JSON.parse(JSON.stringify({outbox:s.talkLog,receipts:s.talkReceipts,reads:s.channelReads,rooms:s.rooms}))
 s.rooms=saved.rooms||[]
 s.talkLog=saved.outbox||[]
 s.talkReceipts=saved.receipts||{}
 s.channelReads=saved.reads||[]
 for(const q of s.talkLog)delete q.checked
 for(const q of s.talkLog)if(q.state==='running'){phase(s,q,'check');delete q.due}
 settleTalk(s)
}
export function userFirst(s,device,source,text,recalling=false){
 const x=sessionById(s,source)
 if(!x||!eligible(s,device,x)||!text.trim()||/^(?:clear|cls|help|pwd|echo |(?:cargo|npm|pnpm|yarn) test\b)/i.test(text.trim())||!s.talkHold?.[source]&&!s.talkLog?.some(q=>q.to===source&&
  ['queued','running','offline','check'].includes(q.state)))return false
 const key=[device,x.id,agentPane(x).id].join(':')
 if(recalling?!agentPane(x).history.includes(text):s.drafts[key]!==text||s.promptRefs?.[key]?.length)return false
 const q=recordTalk(s,{device,from:x.id,to:x.id,user:true,request:text,
  reply:s.deliveryExample==='race'&&text==='Check the dates before replying to Maya.'?'The dates match locally. I’ll wait for the staging result before confirming with Maya.':'I’ve received your message.'})
 if(!q)return false
 if(!recalling)writePrompt(s,key,'')
 const pane=agentPane(x)
 pane.history=[...pane.history.slice(-99),text]
 return true
}
// Simulate one human turn. Re-resolve the entire request before changing any
// state. There is no transitive trust, shell execution or transcript forwarding.
export function submitPrompt(s,device,source,text,recalling=false){
 const x=sessionById(s,source)
 if(!eligible(s,device,x))return {error:'This terminal is unavailable.'}
 const key=[device,x.id,agentPane(x).id].join(':')
 if((recalling?!agentPane(x).history.includes(text):s.drafts[key]!==text)||!text.trim())return {error:'Check the current draft.'}
 const refs=recalling?[]:s.promptRefs?.[key]||[]
 const {agents,folder,profile,error}=planPrompt(s,device,x,text,refs)
 if(error)return {error}
 const selected=agents.map(r=>sessionById(s,r.id))
 // A unique name is enough. The picker resolves ambiguity, including across devices.
 let directBody=''
 if(!refs.length){
  const match=text.match(/^\s*(?:please\s+)?(?:ask|work with|talk to|message)\s+([^#%\n].*)/i)
  if(!match)return null
  const name=normal(match[1])
  const candidates=choicesFor(s,device,x).filter(c=>c.kind==='agent'&&
    (name===normal(c.name)||name.startsWith(normal(c.name)+' ')))
  if(!candidates.length)return null
  if(candidates.length!==1)return {error:'More than one agent matches. Choose one with %.'}
  directBody=match[1].slice(candidates[0].name.length).trim().replace(/^to\s+/i,'')
  selected.push(sessionById(s,candidates[0].id))
 }
 if((selected.length||profile)&&(channelMode(x)==='unavailable'||selected.some(y=>channelMode(y)==='unavailable')||profile&&!['Codex','Claude Code'].includes(profile.tool)))return {error:'This profile can’t read agent messages. Choose a profile with Togle tools. Your draft is saved.'}
 if(busy(s,x)||reservingTalk(s,x))return {error:'Wait for the current turn. Your draft is saved.'}
 if(selected.some(y=>!canMessage(s,device,x,y)))return {error:'The session changed. Your draft is saved.'}
 const lines=[],contacts=[],line=uid()
 if(profile){
  const p={host:folder.host,folder:folder.folder,account:folder.account}
  const title=sessionTitle(s,p.host,p.folder)
  const y=openProject(s,p,{title,profile:profile.id,tool:profile.tool},device,uid())
  if(!y)return {error:'Check the new agent’s project and profile.'}
  if(s.simulateChecking)y.channelMode='checking'
  selected.push(y)
  lines.push('Started '+y.title+' · '+profile.name+' · '+folder.computer+' · '+folder.subtitle)
 }else if(folder)lines.push('Project reference · '+folder.subtitle+' · '+folder.computer+'. No agent started.')
 humanTurn(s,source)
 for(const y of selected){
  const request=y===selected.at(-1)&&profile?'Please work on the requested change in '+folder.name+'.':directBody||'Please review the request and flag anything I missed.'
  const reply=y===selected.at(-1)&&profile?'I’m ready in '+folder.name+' with '+profile.name+'. No files changed.':
   'I’ll check the plan. Please include a test for the edge case.'
  if(!recordTalk(s,{from:x.id,to:y.id,device,request,reply,line}))return {error:'The session changed. Your draft is saved.'}
  contacts.push(y.id)
 }
 const online=selected.filter(y=>s.live[y.host]),offline=selected.filter(y=>!s.live[y.host])
 if(online.length)lines.push('I’ll check with '+online.map(y=>y.title).join(' and ')+'.')
 if(offline.length)lines.push('Saved for '+offline.map(y=>y.title).join(' and ')+'. I’ll deliver it when the computer reconnects.')
 writeLog(x,text,lines,{id:line})
 const pane=agentPane(x)
 pane.history=[...pane.history.slice(-99),text]
 if(!recalling)writePrompt(s,key,'')
 return {contacts}
}
