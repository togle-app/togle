import {profileHint} from './profile-labels.js'
import {delegate,assignmentMode,assignmentValid,agentLevel,canAssign,levelReason,selectedTeam,teamById,levelsCurrent} from './delegation.js'
// Ordinary workspace agents can exchange requests. Search identifies an address.
// A message shares neither private history nor access to the other terminal.
import {accounts,agentPane,canWrite,checkTurn,computers,humanTurn,roomInFlight,profilesFor,uid,mailboxAddress} from './model.js'
import {folderKey,fullPath,labelOf,openProject,sessionProjects,sessionTitle} from './projects.js'
import {agentReady,sessionById,sessionStatus,sessionVisible} from './session-state.js'
import {checkMeter,checkReserve} from './task-checks.js'
export {reopenRecipient} from './session-recovery.js'

const keyOf=x=>folderKey({host:x.host,folder:x.project})
const who=x=>[x.id,x.host,x.account,keyOf(x),agentPane(x)?.id,agentPane(x)?.profile]
// A profile can be signed in again under the same display name and ID.
function login(s,x){
 const profile=profilesFor(x.host,x.account,s).find(p=>p.id===agentPane(x)?.profile)
 return JSON.stringify([...who(x),agentPane(x)?.type,profile?.generation??0])
}
const pair=(a,b)=>JSON.stringify([who(a),who(b)].sort((x,y)=>x[0].localeCompare(y[0])))
const visibleTarget=(s,device,host)=>sessionVisible(s,device,{host})&&
 (device==='desk'||!!(s.live.phone&&s.grants[host]?.terminal))
const available=(s,device,x)=>!!x&&!x.archived&&visibleTarget(s,device,x.host)&&agentReady(s,x)
const eligible=(s,device,x)=>available(s,device,x)&&!x.closed&&canWrite(s,x.host,device)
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
function messageRoute(s,device,a,b){
 return !!(a&&b&&a.id!==b.id&&available(s,device,a)&&canWrite(s,a.host,device)&&available(s,device,b)&&
  channelMode(a)!=='unavailable'&&channelMode(b)!=='unavailable')
}
export function canMessage(s,device,a,b){
 return !a?.closed&&messageRoute(s,device,a,b)
}
export function choicesFor(s,device,x,showUnavailable=false){
 if(!eligible(s,device,x))return []
 const {sessions,folders}=sessionProjects(s,device),team=selectedTeam(s,x)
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
  if(x.id===y.id||!available(s,device,y))continue
  const blocked=mailProblem(s,x)||mailProblem(s,y)
  if(blocked&&!showUnavailable)continue
  const tool=agentPane(y).type
  add('agent',y.id,y.title,y.host,y.account,labelOf(y.project),{signature:[who(y),x.mail?.run,y.mail?.run,team?.id,team?.audience],tool,blocked,
   relation:agentLevel(team,y)===null?'Discuss only':'Level '+agentLevel(team,y)+' · '+(canAssign(team,x,y)?'Can assign':'Discuss only'),
   hint:blocked||(!y.closed&&channelMode(y)==='pull'?'Reads messages while working':''),
   busy:busy(s,y),reason:y.closed?'Saved session':sameProject(s,x,y)?'Same project':''})
 }
 for(const p of folders){
  if(visibleTarget(s,device,p.host))add('folder',p.key,labelOf(p.folder),p.host,p.account,fullPath(p.host,p.folder),{folder:p.folder})
 }
 for(const host of computers(s)){
  if(!visibleTarget(s,device,host))continue
  for(const p of profilesFor(host,null,s))add('profile',p.id,p.label||p.id,host,p.account,p.tool,{
   tool:p.tool,signature:[p.generation,p.mail],hint:p.hint||profileHint(s,device,p),
   blocked:mailProblem(s,x)||(p.mail!=='connected'?'Open a connected session first.':'')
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
 const choices=choicesFor(s,device,x,true),targets=[]
 for(const ref of refs){
  const item=choices.find(r=>r.identity===ref.identity&&r.token===ref.token)
  if(item?.blocked)return {error:item.blocked+' Your draft is saved.'}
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
 // The first recorded outgoing request establishes a conversation too.
 // Preserve the original binding on the next update.
 if(x.conversation==='first')x.conversation='saved'
 p.log=[...p.log.slice(-99),{cmd,lines,...extra}]
}
const busy=(s,x)=>['working','waiting','paused'].includes(sessionStatus(s,'desk',x))||
 roomInFlight(s,x.id)
// User input and agent messages have distinct transports. They share
// scheduling and recovery because the same CLI can only own one turn.
// 'pull' waits for a tool call. 'checking' models the receiving CLI
// performing that call itself. Neither route writes terminal input.
export function channelMode(x){
 if(!agentPane(x)||x.noRoomTool)return 'unavailable'
 if(!x.mail||x.mail.status!=='connected'||x.mail.address!==mailboxAddress(x))return 'unavailable'
 if(x.channelMode==='checking'&&x.quietBridge===false)return 'pull'
 if(['checking','pull','unavailable'].includes(x.channelMode))return x.channelMode
 return 'pull'
}
export function mailProblem(s,x){
 if(channelMode(x)!=='unavailable')return ''
 if(x?.mail?.status==='legacy')return 'Update Togle on '+s.devices[x.host].name+'.'
 if(x?.mail?.status==='connecting')return 'Connecting to '+x.title+'…'
 if(x?.mail?.status==='failed')return 'Restart '+x.title+' to connect messages.'
 return (x?.title||'This session')+' can’t receive messages.'
}
// A "ready" session can have an unrecognized screen. Only the receiving
// host can say if its adapter can safely wake it. Never infer this from
// presence or a recent reply. A real tool pickup needs no keyboard input.
const needsEditor=(q,x)=>!q.user&&!q.checked&&!!x?.checkEditor
const decisionPending=(s,x)=>['approval','password','sign-in'].includes(x.promptState)||
 s.tasks.some(t=>t.agent===x.id&&t.commandReview?.state==='pending')
const editorBlocked=(s,x)=>x.promptState!=='empty'||decisionPending(s,x)
const awaitsRead=(s,q,x)=>q.script?!!q.simulateBusy:!q.user&&(decisionPending(s,x)||
 !q.checked&&(!!q.offer||channelMode(x)==='pull'||needsEditor(q,x)&&editorBlocked(s,x)))
const dueAt=(q,x)=>needsEditor(q,x)?Math.max(q.ready,x.clearAfter||0):q.ready
export function waitReason(s,q){
 if(!q||q.user)return ''
 if(q.cancelAsked&&['queued','offline'].includes(q.state))return 'cancelling'
 if(q.state!=='queued')return ''
 const x=sessionById(s,q.to)
 if(!x||!s.live[x.host])return 'offline'
 if(x.closed)return 'closed'
 if(s.talkHold?.[x.id])return 'paused'
 if(q.offer)return 'confirming'
 if(decisionPending(s,x))return 'editor'
 if(q.checked)return 'busy'
 if(q.simulateBusy||reservingTalk(s,x)||taskBusy(s,x))return 'busy'
 if(!q.script&&channelMode(x)==='pull')return q.notified?'notified':'unread'
 if(!q.keepDraft&&talkDraft(s,x))return 'draft'
 if(q.script)return ''
 if(needsEditor(q,x)&&editorBlocked(s,x))return 'editor'
 return ''
}
export function previewEditor(s,id,state,now=Date.now()){
 const x=sessionById(s,id)
 if(s.deliveryExample!=='stalled'||!x?.checkEditor||!['unknown','empty','approval','password'].includes(state))return false
 x.promptState=state
 x.clearAfter=now+1500
 return true
}
// Simulate a single out-of-band signal to the verified owning thread.
// The signal is not a read. A second arrival joins the outstanding batch.
// Never infer a bridge from the provider name or an empty terminal.
export function previewNotice(s,id){
 const x=sessionById(s,id)
 if(!x?.quietBridge||!eligible(s,'desk',x)||channelMode(x)!=='pull'||
  taskBusy(s,x)||s.talkHold?.[id]||reservingTalk(s,x)||talkDraft(s,x)||
  editorBlocked(s,x)||s.talkLog?.some(q=>q.to===id&&q.state==='queued'&&(q.checked||q.offer)))return false
 const unread=s.talkLog?.filter(q=>q.to===id&&!q.user&&!q.script&&q.state==='queued'&&!q.checked&&
  sameAddress(s,q,sessionById(s,q.from),x)&&messageRoute(s,'desk',sessionById(s,q.from),x)&&
  (q.device!=='phone'||phoneScope(s,sessionById(s,q.from),x)===q.scope&&s.grants[x.host]?.terminal&&s.grants[sessionById(s,q.from).host]?.terminal))
 if(!unread?.length||unread.some(q=>q.notified))return false
 for(const q of unread)q.notified=true
 return true
}
// A tool call hands the client an offer. Its response can still be lost.
// The attempt distinguishes late callbacks for the same stable message ID.
export function offerMail(s,id){
 const x=sessionById(s,id)
 // A tool can be called within the person's active turn. A second turn
 // cannot start until that turn ends, and a waiting human request wins.
 if(!eligible(s,'desk',x)||channelMode(x)!=='pull'||s.talkHold?.[id]||
  decisionPending(s,x)||
  s.talkLog?.some(m=>m.to===id&&(m.state==='check'||m.state==='running'&&!m.user||m.state==='queued'&&m.user)))return false
 const next=s.talkLog?.find(q=>q.to===id&&!q.user&&!q.script&&q.state==='queued'&&!q.checked)
 if(!next||next.assignment&&!assignmentValid(s,next.assignment)||!sameAddress(s,next,sessionById(s,next.from),x)||!messageRoute(s,'desk',sessionById(s,next.from),x)||
  next.device==='phone'&&(phoneScope(s,sessionById(s,next.from),x)!==next.scope||!s.grants[x.host].terminal||!s.grants[sessionById(s,next.from).host].terminal)||
  s.talkLog.some(q=>q.to===id&&(q.checked||q.offer)&&['queued','offline'].includes(q.state)))return false
 next.offer=next.serial=(next.serial||0)+1
 return {id:next.id,to:id,offer:next.offer}
}
// Only the original recipient can supply a durable observation. A timeout,
// an advancing history cursor or a missing record is never a negative receipt.
export function reconcileMail(s,proof,outcome){
 const q=s.talkLog?.find(m=>m.id===proof?.id)
 if(!q?.offer||q.offer!==proof.offer||q.to!==proof.to||!['queued','offline'].includes(q.state)||
    !['accepted','never-started','unknown'].includes(outcome))return false
 const x=sessionById(s,q.from),y=sessionById(s,q.to)
 if(!sameAddress(s,q,x,y)||!messageRoute(s,'desk',x,y)||!canWrite(s,y.host,'desk')||
    q.device==='phone'&&(phoneScope(s,x,y)!==q.scope||!s.grants[x.host]?.terminal||!s.grants[y.host]?.terminal))return false
 delete q.offer
 const cancel=q.cancelAsked
 delete q.cancelAsked
 if(outcome==='never-started'){
  // The original host retired the offer atomically, fencing off late pickup.
  delete q.notified
  phase(s,q,cancel?'cancelled':'queued')
 }else if(outcome==='unknown'){
  phase(s,q,'check')
 }else{
  // A confirmed pickup is a reservation. Execute once when the agent is free.
  // It needs no keystrokes, even while the person has an unsent draft.
  q.checked=true
  q.keepDraft=true
  phase(s,q,'queued')
 }
 return true
}
export function sampleAgentCheck(s,id){
 const offer=offerMail(s,id)
 return !!offer&&reconcileMail(s,offer,'accepted')
}
// The journal models the original host's durable outbox and each destination's
// receipts. Both are sample data in memory, separate from scrollback and drafts.
const phoneScope=(s,x,y)=>[s.membership.version,s.grants[x.host]?.projectVersion,s.grants[y.host]?.projectVersion].join('/')
export const hasPromptDraft=(s,x,view)=>canWrite(s,x.host,view)&&
 !!s.drafts[[view,x.id,agentPane(x)?.id].join(':')]?.length
// A paired viewer gets only the session identity of a remote hold.
export const talkDraft=(s,x)=>!!s.draftHolds?.includes(x.id)||['desk','phone'].some(view=>hasPromptDraft(s,x,view))
export const reservingTalk=(s,x)=>s.talkLog?.some(m=>m.to===x.id&&
 (m.state==='running'||m.state==='check'||m.user&&m.state==='queued'))
const taskBusy=(s,y)=>busy(s,y)||!!s.release.stopped&&s.release.stopped.session===y.id
const stateText={awaitingReply:'Waiting for reply',acknowledged:'Received · Confirmed by you',stopped:'Stopped by you',queued:'Saved · Waiting',offline:'Waiting for connection',running:'Received',done:'Answered',
 check:'Delivery unconfirmed',held:'Not delivered · Access changed',withdrawn:'Not delivered',cancelled:'Stopped · Not delivered'}
export const deliveryText=q=>q.state==='held'&&q.holdReason?'Held · Levels changed':q.cancelAsked&&['queued','offline'].includes(q.state)?'Cancel requested':
 q.state==='held'&&q.offer?'Access changed · Delivery unconfirmed':
 q.state==='done'&&q.duplicate?'Already answered':stateText[q.state]
// One warning per conversation. Reconnecting and waiting for the next tool
// check are ordinary events, so neither creates a decision for the person.
export function deliveryAlerts(s,device){
 const rows=new Map()
 for(const m of s.talkLog||[]){
  if(m.user||m.script||m.state!=='check')continue
  const x=sessionById(s,m.from),y=sessionById(s,m.to)
  if(!x||!y||!sessionVisible(s,device,x)||!sessionVisible(s,device,y)||
    !canWrite(s,x.host,device)||!canWrite(s,y.host,device)||
    device==='desk'&&!sameAddress(s,m,x,y))continue
  const key=JSON.stringify([x.id,y.id].sort())
  if(!rows.has(key))rows.set(key,{key,id:y.id,title:y.title,from:x.title,computer:s.devices[y.host].name})
 }
 return [...rows.values()]
}
export function originalLogins(s,m){
 if(!m.logins)return true
 return [m.from,m.to].every((id,i)=>{
  const x=sessionById(s,id)
  return !!x&&login(s,x)===m.logins[i]&&(!m.hosts||(s.devices[x.host]?.pairRevision??null)===(m.hosts[i]??null))
 })
}
export function sessionMessages(s,x){
 return (s.talkLog||[]).filter(m=>m.from===x.id?(!m.logins||login(s,x)===m.logins[0]):
  m.to===x.id&&m.state!=='withdrawn'&&originalLogins(s,m))
}
// Only a definitive unread receipt from the original mailbox can retire a
// request. Losing a connection, closing a view or being idle is insufficient.
export function withdrawUnread(s,id,recipient){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.to!==recipient||q.user||q.script||q.checked||q.offer||s.talkReceipts?.[id]||
  !['queued','offline'].includes(q.state))return false
 s.talkReceipts??={}
 s.talkReceipts[q.id]='withdrawn'
 phase(s,q,'withdrawn')
 return true
}
export function recordTalk(s,{id=uid(),device='desk',from,to,request,reply,line,user=false,script=false,action='discuss'},now=Date.now()){
 if(!['discuss','assign'].includes(action)||action==='assign'&&(user||script))return null
 const prior=s.talkLog?.find(q=>q.id===id)
 if(prior){
  if((prior.action||'discuss')!==action)return null
  if(prior.from!==from||prior.to!==to||prior.request!==request||prior.device!==device||prior.user!==user||!!prior.script!==script)return null
  if(prior.state==='done')prior.duplicate=true
  return prior
 }
 const a=sessionById(s,from),b=sessionById(s,to)
 if(!request?.trim()||!eligible(s,device,a)||!available(s,device,b)||
  (script?user||device!=='desk'||from!==to||!scriptTarget(s,a):user?from!==to:!canMessage(s,device,a,b)))return null
 const q={id,device,from,to,hosts:[s.devices[a.host].pairRevision,s.devices[b.host].pairRevision],sender:script?'Local script':user?'You':a.title,target:b.title,request,reply,
  line,user,script,channel:script?'script':user?'terminal':'agent',state:s.live[b.host]?'queued':'offline',scope:phoneScope(s,a,b),pair:pair(a,b),sentAt:now,ready:now+(user?0:320)}
 if(!user&&!script){
  // The executing turn determines the parent. Nothing in the message
  // body or in an agent-selected request ID can set the approval mode.
  q.action=action
  if(action==='assign'){
   const turn=s.talkLog?.find(m=>m.to===from&&m.state==='running')
   const part=r=>r.pending?.jobs?.find(j=>j.to===from&&j.state==='running')
   const room=s.rooms?.find(r=>part(r)||r.pending?.stage==='running'&&r.posts.some(p=>p.id===r.pending.id&&p.to===from))
   const active=turn||room?.posts.find(p=>p.id===(part(room)?.id??room.pending.id))
   if(active&&!active.user&&active.kind!=='user'&&!active.assignment)return null
   const team=active?.assignment?teamById(s,active.assignment.team):room||selectedTeam(s,a)
   if(!team)return null
   q.assignment=delegate(s,a,b,id,request,active?.assignment,team.id)
   if(!q.assignment)return null
   q.runSettings=turn?.runSettings||room?.runSettings||team.settings
  }
  q.logins=[login(s,a),login(s,b)]
 }
 s.talkLog??=[]
 if(user)humanTurn(s,to)
 s.talkLog.push(q)
 return q
}
// Local scripts supply a text request over stdin. A script cannot perform
// a human turn, bypass the reserve, restart paused work or answer a prompt.
export function scriptTarget(s,x){
 if(!x||x.host!=='pc'||s.viewer==='phone'||!eligible(s,'desk',x)||x.yolo?.enabled||
  channelMode(x)==='unavailable'||s.talkHold?.[x.id]||['waiting','paused'].includes(sessionStatus(s,'desk',x))||
  s.tasks.some(t=>t.agent===x.id&&t.commandReview?.state==='pending'))return null
 const p=profilesFor(x.host,x.account,s).find(p=>p.id===agentPane(x).profile)
 const usage=checkMeter(s,p)
 if(usage&&(usage.signedIn===false||usage.subscribed===false||usage.fresh&&usage.remaining<=checkReserve(s)))return null
 return !p||p.needsLogin?null:JSON.stringify([who(x),p.generation,s.devices.pc.pairRevision])
}
export const scriptExample='Report the last verified check. Read only.'
export function scriptProblem(text){
 if(!text?.trim())return 'Write a message first.'
 // An identifier in a code question is ordinary text. Match likely literals,
 // never claim this client-side warning detects every credential.
 const assignment=/(?:^|[\n;&]|\s)(?:(?:export|set|env)\s+|\$env:)?(?:[\w-]+[_-])?(?:password|api[-_]?key|token|secret)=[^\s;&]+|(?:^|[\n;&])\s*(?:export\s+)?(?:[\w-]+[_-])?(?:password|api[-_ ]?key|token|secret)\s*[:=]\s*[^\s;&]+/im
 const secret=/(?:\b(?:password|api[-_ ]?key|token|secret)\s*[:=]\s*['"][^'"\s]{4,}['"]|\bbearer\s+[a-z0-9_.~+/-]{12,}|-----BEGIN .{0,24}PRIVATE KEY-----|\b(?:sk-|ghp_|github_pat_)[\w-]{8})/i
 if(assignment.test(text)||secret.test(text))return 'Remove credentials before sending.'
 if(text.length>3000)return 'Shorten the message to 3,000 characters.'
 return ''
}
export function submitScript(s,{to,id,request,target,scenario}){
 const x=sessionById(s,to)
 if(!id||!target||scriptTarget(s,x)!==target||scriptProblem(request))return {error:'Check the message, session and profile before sending.'}
 const prior=s.talkLog?.find(q=>q.id===id)
 if(!prior&&scenario==='failed')return {retry:true,error:'The host did not accept this message. Your text is saved here.'}
 const q=recordTalk(s,{id,from:to,to,request,script:true,reply:request===scriptExample?'Sample status returned. No command was approved.':'The session received your message. No command ran in this preview.'})
 if(!q)return {error:'This request ID belongs to a different message.'}
 if(!prior&&scenario==='busy')q.simulateBusy=true
 if(!prior)q.profileKey=target
 return {id:q.id}
}
function phase(s,q,state){
 q.state=state
}
export function stopMessage(s,device,id){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.checked||q.cancelAsked||!['queued','offline'].includes(q.state)||!available(s,device,sessionById(s,q.from))||
  !originalLogins(s,q))return false
 // A remote client may already have the response. Keep the request until
 // its host confirms the cancellation or supplies the original result.
 if(q.offer){q.cancelAsked=true;return true}
 phase(s,q,'cancelled')
 return true
}
function startMessage(s,q,y,now){
 // An event carries no message text. The activity record here represents
 // the sample agent actually taking one authorized message from its tool.
 s.talkReceipts??={}
 s.talkReceipts[q.id]='received'
 if(y.conversation==='first')y.conversation='saved'
 phase(s,q,'running')
 if(q.assignment){
  q.mode=assignmentMode(s,q.assignment)
  const team=teamById(s,q.assignment.team)
  q.context={team:team.id,setting:q.runSettings?.[q.to],level:team.levels[q.to],instructions:team.prompts[q.to]}
 }
 q.due=now+780
 if(q.user){
  writeLog(y,q.request,[],{delivery:q.id,authority:'user'})
 }else{
  delete q.checked
  // Keep the actual delivery trace out of both sessions' terminal logs.
  // A user-approved retry has a new attempt and the same message ID.
  const reads=s.channelReads??=[]
  reads.push({id:q.id,to:q.to,attempt:q.attempt||1,authority:q.script?'script':'talk'})
 }
}
function finishMessage(s,q,y){
 if(q.assignment&&levelsCurrent(s,q.assignment))q.mode=assignmentMode(s,q.assignment)
 if(q.user){
  const entry=agentPane(y)?.log.find(t=>t.delivery===q.id)
  if(entry)entry.lines.push(q.reply)
 }
 delete q.context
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
 (!q.logins||[x,y].every((a,i)=>login(s,a)===q.logins[i]))&&
 s.devices[x.host]&&s.devices[y.host]&&(!q.hosts||[x,y].every((a,i)=>(s.devices[a.host].pairRevision??null)===(q.hosts[i]??null))))
// Model the point at which a read request leaves recent history. The
// original session and device identities still identify a late answer.
export function keepReplyAddress(s,id){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.user||q.state!=='running'||s.talkReceipts?.[id]!=='received')return false
 const index=s.talkLog.indexOf(q)
 const {device,from,to,hosts,pair,scope,sender,target,logins,sentAt}=q
 s.talkLog[index]={id,device,from,to,hosts,pair,scope,sender,target,logins,sentAt,channel:'agent',earlier:true,state:'awaitingReply'}
 return true
}
// Only the original recipient can return a late reply or confirm an uncertain delivery.
export function answerUnconfirmed(s,id,author,answer){
 const q=s.talkLog?.find(m=>m.id===id)
 if(!q||q.user||s.talkReceipts?.[id]==='done'||q.to!==author||
    !(['check','acknowledged','awaitingReply'].includes(q.state)||q.offer&&['queued','offline'].includes(q.state))||!answer?.trim())return false
 const x=sessionById(s,q.from),y=sessionById(s,q.to)
 if(!sameAddress(s,q,x,y)||!canMessage(s,'desk',y,x))return false
 if(q.device==='phone'&&(phoneScope(s,x,y)!==q.scope||!s.grants[x.host]?.terminal||!s.grants[y.host]?.terminal))return false
 delete q.offer
 delete q.cancelAsked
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
  if(q.assignment&&!assignmentValid(s,q.assignment)||taskBusy(s,y)||!q.user&&!canMessage(s,device,x,y)||
   q.device==='phone'&&phoneScope(s,x,y)!==q.scope)return false
  q.attempt=(q.attempt||1)+1
  delete q.checked
  delete q.keepDraft
  delete q.notified
  if(s.talkReceipts)delete s.talkReceipts[id]
  phase(s,q,'queued')
 }
 return true
}
export function copyMessage(s,device,id,source){
 const q=s.talkLog?.find(m=>m.id===id)
 const x=sessionById(s,source)
 if(!q||q.earlier||!eligible(s,device,x)||!sessionMessages(s,x).includes(q)||
  !['held','cancelled','stopped','withdrawn'].includes(q.state))return false
 const key=[device,x.id,agentPane(x).id].join(':')
 const original=s.drafts[key]||''
 if(original!==q.request&&!original.endsWith('\n'+q.request)){
  writePrompt(s,key,original+(original?'\n':'')+q.request,s.promptRefs?.[key]||[])
 }
 if(q.state==='withdrawn')q.recovered=true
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
  if(['done','held','cancelled','stopped','withdrawn'].includes(q.state))continue
  const x=sessionById(s,q.from),y=sessionById(s,q.to)
  // An old assignment can return an existing result. It can never start
  // a new turn or issue a fresh assignment after a level change.
  if(q.assignment&&!levelsCurrent(s,q.assignment)&&['queued','offline'].includes(q.state)){
   q.holdReason='Agent levels changed. Ask the leader to assign this work again.'
   phase(s,q,'held')
   continue
  }
  const compatible=sameAddress(s,q,x,y)&&(!q.assignment||assignmentValid(s,q.assignment,true))&&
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
  if(!compatible){phase(s,q,q.checked||q.state==='running'||q.state==='check'?'check':'held');continue}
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
  // A saved request belongs to the host even if its sender has closed.
  // Only its recipient needs to reopen. Access is checked independently.
  const route=!q.user&&!q.script&&messageRoute(s,'desk',x,y)
  if(y.closed&&(route||x===y&&available(s,'desk',y))){
   phase(s,q,'queued')
   continue
  }
  if(!eligible(s,'desk',y)||(q.script?!q.profileKey||q.profileKey!==scriptTarget(s,y):!q.user&&!route)){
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
 reportTeam(s)
}
// An interactive example of a leader using the ordinary mailbox, with one
// visible response. The acceptance check is scoped to these sample results.
export const leadExample='Check the CSV dates with the team. Can we ship this build?'
function beginTeam(s,device,x,text){
 const tickets=[
  ['tests','Check Tokyo, Berlin and New York in the local CSV on 3bf18a2.','All three match. 18 local tests passed on 3bf18a2.'],
  ['reviewer','Verify staging for 3bf18a2.','Staging checked 76ccf01. There is no result yet for 3bf18a2.']
 ]
 if(s.leaderWork&&!s.leaderWork.finished)return {error:'This check is already running. Your draft is saved.'}
 if(reservingTalk(s,x)||roomInFlight(s,x.id))return {error:'Finish the current turn first. Your draft is saved.'}
 if(tickets.some(([id])=>!canMessage(s,device,x,sessionById(s,id))))return {error:'A teammate is unavailable. Your draft is saved.'}
 const team=selectedTeam(s,x),blocked=[]
 const id=uid(),contacts=[]
 humanTurn(s,x.id)
 for(const [to,request,reply] of tickets){
  const reason=levelReason(team,x,sessionById(s,to))
  if(reason){blocked.push(reason);continue}
  const row=recordTalk(s,{from:x.id,to,request,reply,device,line:id,action:'assign'})
  if(!row)return {error:'An earlier turn is still active. Your draft is saved.'}
  row.assignment.job=id
  row.assignment.goal=text
  contacts.push(to)
 }
 s.leaderWork={id,leader:x.id,contacts,blocked,finished:!contacts.length,login:login(s,x)}
 writeLog(x,text,blocked.length?blocked:['Checking local and staging results with two agents…'],{id})
 agentPane(x).history=[...agentPane(x).history.slice(-99),text]
 writePrompt(s,[device,x.id,agentPane(x).id].join(':'),'')
 return {contacts}
}
function reportTeam(s){
 const job=s.leaderWork
 if(!job||job.finished)return
 const x=sessionById(s,job.leader)
 if(!x||x.archived||x.closed||login(s,x)!==job.login||!s.live[x.host])return
 const log=agentPane(x).log.find(e=>e.id===job.id)
 const parts=s.talkLog.filter(q=>q.line===job.id&&q.from===job.leader)
 if(!log||parts.length!==job.contacts.length)return
 const review=parts.find(q=>q.to==='reviewer')
 if(review?.state==='running'&&!review.clarification){
  review.clarification={question:'Can I count a green run from another build?',answer:'Only use the result for 3bf18a2.'}
 }
 if(parts.some(q=>['queued','offline','running','check','awaitingReply'].includes(q.state)))return
 const ready=parts.every(q=>q.state==='done'&&originalLogins(s,q))
 const local=parts.find(q=>q.to==='tests')
 if(job.blocked?.length){
  log.lines=[...parts.filter(p=>p.state==='done').map(p=>p.reply),...job.blocked,'Hold the release until both checks are verified.']
  job.finished=true
  return
 }
 log.lines=[ready&&local?.reply.includes('3bf18a2')&&review?.reply.includes('76ccf01')?
  'Hold the release. All 18 local tests passed on 3bf18a2, but staging checked 76ccf01. We need a staging result for this build.':
  'I couldn’t verify both results for this build. Keep the release on hold.']
 job.finished=true
}
export function nextTalk(s){
 let due=Infinity
 const pending=new Set()
 for(const q of s.talkLog||[]){
  if(q.state==='running')due=Math.min(due,q.due)
  else if(q.state==='queued'){
   // Like settleTalk, consider only the first waiting message for each
   // recipient. A person's next turn may always move ahead of agent work.
   if(!q.user&&pending.has(q.to))continue
   pending.add(q.to)
   const x=sessionById(s,q.to)
   if(x&&!x.closed&&!awaitsRead(s,q,x)&&!taskBusy(s,x)&&(q.user||!s.talkHold?.[q.to]&&!reservingTalk(s,x)&&(q.keepDraft||!talkDraft(s,x)))&&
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
 // An authenticated read survives a restart. It must not cause a second pickup.
 for(const q of s.talkLog)if(q.checked&&['queued','offline'].includes(q.state))phase(s,q,'check')
 for(const q of s.talkLog)if(q.state==='running'){phase(s,q,'check');delete q.due}
 settleTalk(s)
}
export function userFirst(s,device,source,text,recalling=false){
 const x=sessionById(s,source)
 if(x?.promptState&&x.promptState!=='empty'||s.tasks.some(t=>t.agent===source&&t.commandReview?.state==='pending'))return false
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
 if(checkTurn(s,source))return {error:'Finish or stop the check first. Your draft is saved.'}
 if(!eligible(s,device,x))return {error:'This terminal is unavailable.'}
 const key=[device,x.id,agentPane(x).id].join(':')
 if((recalling?!agentPane(x).history.includes(text):s.drafts[key]!==text)||!text.trim())return {error:'Check the current draft.'}
 const refs=recalling?[]:s.promptRefs?.[key]||[]
 const {agents,folder,profile,error}=planPrompt(s,device,x,text,refs)
 if(error)return {error}
 if(s.deliveryExample==='leader'&&x.id==='store'&&!refs.length&&text.trim()===leadExample)return beginTeam(s,device,x,text)
 const selected=agents.map(r=>sessionById(s,r.id))
 // A unique name is enough. The picker resolves ambiguity, including across devices.
 let directBody=''
 if(!refs.length){
  const match=text.match(/^\s*(?:please\s+)?(?:ask|work with|talk to|message)\s+([^#%\n].*)/i)
  if(!match)return null
  const name=normal(match[1])
  const candidates=choicesFor(s,device,x,true).filter(c=>c.kind==='agent'&&
    (name===normal(c.name)||name.startsWith(normal(c.name)+' ')))
  if(!candidates.length)return null
  if(candidates.length!==1)return {error:'More than one agent matches. Choose one with %.'}
  if(candidates[0].blocked)return {error:candidates[0].blocked+' Your draft is saved.'}
  directBody=match[1].slice(candidates[0].name.length).trim().replace(/^to\s+/i,'')
  selected.push(sessionById(s,candidates[0].id))
 }
 if((selected.length||profile)&&(channelMode(x)==='unavailable'||selected.some(y=>channelMode(y)==='unavailable')||profile?.blocked))return {error:'This session can’t receive messages. Your draft is saved.'}
 if(busy(s,x)||reservingTalk(s,x))return {error:'Wait for the current turn. Your draft is saved.'}
 if(selected.some(y=>!canMessage(s,device,x,y)))return {error:'The session changed. Your draft is saved.'}
 // The example CLI chooses a typed tool. Never parse permission from prose.
 const team=selectedTeam(s,x)
 const action=team&&s.sampleAction==='assign'&&!profile?'assign':'discuss'
 if(action==='assign')for(const y of selected){
  const reason=levelReason(team,x,y)
  if(reason){
   writeLog(x,text,[reason+' No work assigned. '+(device==='desk'?'Check team settings.':'Change team levels on your computer.')])
   agentPane(x).history=[...agentPane(x).history.slice(-99),text]
   if(!recalling)writePrompt(s,key,'')
   return {contacts:[]}
  }
 }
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
  const request=directBody||text.trim()
  const reply=y===selected.at(-1)&&profile?'I’m ready in '+folder.name+' with '+profile.name+'. No files changed.':
   s.deliveryExample==='levels'&&y.id==='reviewer'?'Staging checked 76ccf01. There is no result yet for 3bf18a2.':
   'I’ll check the plan. Please include a test for the edge case.'
  if(!recordTalk(s,{from:x.id,to:y.id,device,request,reply,line,action}))return {error:'The session changed. Your draft is saved.'}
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
