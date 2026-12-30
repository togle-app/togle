import {hasPromptDraft,originalLogins} from './terminal-talk.js'
import {acknowledgeCheck,checkNotice,replyBasis,sourceId} from './work-evidence.js'
import {accounts} from './model.js'
import {stagingStamp} from './release-report.js'
import {checkable,withResult,proofStamp} from './work-evidence.js'
import {phoneCopy} from './result-copy.js'
import {profileSnapshot} from './profile-labels.js'
// Offline simulation. The profile owns its MCP tools and the source identity.
// A binding is a specific device, CLI profile and verified resource, never a display name.
import {recordReply,reminderKey,threadReminder,saveThreadReminder} from './follow-up.js'
import {historyShared,hostAccess,phoneAssistants} from './host-geni.js'
import {phoneMember} from './access.js'
import {roomVisible,roomWriter} from './team-chat.js'
import {serviceAllowed,inboxKinds} from './account-scope.js'
export {serviceAllowed,inboxKinds}
import {canEditJob,jobVisible} from './scheduled-job.js'
export const sources={
 work:{mail:'northstar/mail/a17',slack:'northstar/slack/a17',jira:'northstar/jira/a17',cal:'northstar/calendar/a17'},
 personal:{mail:'personal/mail/42',cal:'personal/calendar/42'}
}
export const roles={mail:'Email',slack:'Slack',jira:'Jira',cal:'Calendar'}
export const kindsFor=account=>Object.keys(sources[account])
export const kindOf=m=>m?.kind||'mail'
export const iconFor=kind=>kind==='cal'?'calendar2':kind
export const replyAction={mail:'send',slack:'post',jira:'comment'}
const permissionFor=kind=>kind==='cal'?'calendar':'inbox'
const team=[
 {id:'chat-launch',kind:'slack',channel:'#launch',who:'sofia',account:'work',time:'9:10 AM',subject:'Which screen goes in the demo?',preview:'Can you confirm the welcome screen for the Friday demo?',body:['I’m recording the Friday walkthrough at noon. Should I show the new welcome screen or the current one?'],priority:true,unread:true,draft:'I’ll check which welcome screen opens in the demo build and let you know.',summary:'Sofia needs a decision about the welcome screen before noon.'},
 {id:'bug-218',kind:'jira',channel:'WEB-218',who:'leo',account:'work',time:'8:55 AM',subject:'Check the mobile export layout',preview:'Can you verify the download button on the smallest screen?',body:['The Download button wraps below the preview on narrow screens. Can you verify the Android layout before we close this issue?'],priority:true,unread:true,draft:'I’ll check the download button on a narrow Android screen and add the result here.',summary:'Leo wants the Android download button checked before closing WEB-218.'}
]
export function sampleAgents(mode,mail,events){
 const tool=(account,kind,name,actions,issue=null)=>({source:sources[account][kind],name,actions:['read',...actions],issue})
 const workTools=issue=>({
  mail:tool('work','mail','Outlook Mail',['send']),
  slack:tool('work','slack','Slack',['post']),
  jira:tool('work','jira','Jira',['comment']),
  cal:tool('work','cal','Outlook Calendar',['create','update'],issue)
 })
 const agents=[
  {id:'office',profile:'work-codex',host:'pc',project:'storefront',name:'Codex',tools:workTools()},
  {id:'planner',profile:'work-claude',host:'vps',project:'storefront',name:'Claude Code',tools:workTools(['expired','missing'].includes(mode)?mode:null)},
  {id:'home',profile:'personal-claude',host:'pc',project:'experiments',name:'Claude Code',tools:{
   mail:tool('personal','mail','Gmail',['send']),
   cal:tool('personal','cal','Google Calendar',['create','update'])}},
  {id:'reader',profile:'work-codex-remote',host:'vps',project:'api-server',name:'Codex',tools:{
   mail:tool('work','mail','Outlook Mail',[])}}
 ]
 const bindings={work:{},personal:{}}
 const data={}
 for(const [account,keys] of Object.entries(sources)){
  for(const kind of inboxKinds)if(keys[kind]){
   data[keys[kind]]=[...mail,...team].filter(m=>m.account===account&&kindOf(m)===kind)
  }
  data[keys.cal]=events.filter(e=>e.account===account)
 }
 const state={agents,bindings,data,agentRuns:[],accountChats:{},revision:0}
 if(mode!=='setup'){
  for(const account of Object.keys(sources))for(const kind of kindsFor(account)){
   const split=kind==='cal'&&['offline','split','missing','expired'].includes(mode)
   const id=account==='personal'?'home':split?'planner':'office'
   const a=agents.find(x=>x.id===id)
   bindings[account][kind]=identity(a,kind,++state.revision)
  }
 }
 return state
}
function identity(a,kind,version){
 return {id:a.id,profile:a.profile,host:a.host,project:a.project,source:a.tools[kind].source,version}
}
export function inspect(s,account,kind,id=s.bindings[account]?.[kind]?.id){
 const a=s.agents.find(a=>a.id===id)
 const tool=a?.tools?.[kind]
 const saved=s.bindings[account]?.[kind]
 const selected=!!id&&saved?.id===id
 let issue=null
 if(id&&!serviceAllowed(s,s.viewer||'desk',selected?saved.host:a?.host,permissionFor(kind)))issue='denied'
 else if(!a||!tool)issue=id?'missing':'unassigned'
 else if(!s.live[a.host])issue='offline'
 else if(tool.link&&(tool.links||[]).filter(l=>l.id===tool.link&&l.source===tool.source).length!==1)issue='identity'
 else if(tool.issue)issue=tool.issue
 else if(tool.source!==sources[account]?.[kind]||selected&&(saved.profile!==a.profile||saved.host!==a.host||saved.project!==a.project||saved.source!==tool.source))issue='identity'
 else if(!s.profiles.some(p=>p.id===a.profile&&p.host===a.host&&p.account===account&&p.tool===a.name&&!p.hidden))issue='identity'
 else if(!tool.actions?.includes('read'))issue='missing'
 return {id,account,kind,name:a?.name,host:a?.host,profile:a?.profile,project:a?.project,tool,selected,issue,
  summaryOnly:!issue&&kind!=='cal'&&!serviceAllowed(s,s.viewer||'desk',a.host,'inboxChat'),
  ready:!issue&&selected,version:selected?saved.version:null}
}
export function candidates(s,account,kind){
 return s.agents.filter(a=>a.tools?.[kind]&&a.tools[kind].source===sources[account]?.[kind]).map(a=>inspect(s,account,kind,a.id))
}
export function accountAgents(s,account){
 return s.agents.filter(a=>kindsFor(account).every(k=>a.tools?.[k]?.source===sources[account][k]))
}
export function bind(s,account,selection,device=s.viewer||'desk'){
 if(device!=='desk'||s.viewer==='phone')return false
 const choices=Object.entries(selection)
 if(!sources[account]||!choices.length||choices.some(([kind,id])=>!sources[account][kind]||!id||inspect(s,account,kind,id).issue))return false
 for(const [kind,id] of choices){
  if(s.bindings[account][kind]?.id===id)continue
  const a=s.agents.find(a=>a.id===id)
  if(account==='work'&&kind==='mail'&&s.release)s.release.watch=null
  s.bindings[account][kind]=identity(a,kind,++s.revision)
  if(kind==='mail'||kind==='cal')pauseBrief(s,account)
 }
 return true
}
function pauseBrief(s,account){
 for(const r of s.routines)if(!r.host&&r.account===account)r.active=false
}
export function unbind(s,account,kind,device=s.viewer||'desk'){
 if(device!=='desk'||s.viewer==='phone')return false
 delete s.bindings[account][kind]
 if(kind==='mail'&&account==='work'&&s.release)s.release.watch=null
 if(kind==='mail'||kind==='cal')pauseBrief(s,account)
 // Removing the feed does not discard an in-progress desktop call.
}
// Sample provider callback. A display address cannot attest to a provider,
// resource, machine or CLI profile. Sign-in is scoped to this exact route.
export function connectionOwner(s,r){
 if(!r||s.viewer==='phone'||!s.live[r.host]||r.tool?.appOnly||!r.tool?.actions?.includes('read'))return null
 const {account,kind,tool,host,id,profile,project,version}=r
 const b=s.bindings[account]?.[kind]
 const p=s.profiles.find(p=>p.id===profile&&p.account===account&&p.host===host&&!p.hidden&&p.tool===r.name)
 if(!p||!project||tool.source!==sources[account]?.[kind]||r.selected&&
  (!b||b.source!==tool.source||b.host!==host||b.profile!==profile||b.project!==project||b.id!==id))return null
 const links=tool.link?tool.links?.filter(l=>l.id===tool.link&&l.source===tool.source):[]
 if(tool.link&&links?.length!==1)return null
 const linked=links[0]
 const providerId=linked?.providerId||(account==='personal'?'google-42':'microsoft-a17')
 if(linked&&!linked.providerId)return null
 return {providerId,address:linked?.address||accounts[account].address,provider:accounts[account].provider,
  route:JSON.stringify([id,host,project,account,kind,tool.source,tool.link,tool.name,profile,p.generation,version,providerId])}
}
export function identityMatches(s,r,callback){
 const owner=connectionOwner(s,r)
 return !!owner&&owner.route===callback?.route&&owner.providerId===callback.providerId
}
export function repair(s,account,kind,id,device=s.viewer||'desk',callback){
 if(device!=='desk'||s.viewer==='phone')return false
 const r=inspect(s,account,kind,id)
 if(!['expired','missing'].includes(r.issue)||!identityMatches(s,r,callback)||s.failedSourceCheck===account+':'+kind)return false
 r.tool.issue=null
 return !inspect(s,account,kind,id).issue
}
function summaryOnly({id,account,kind,who,channel,time,subject,summary,priority,unread}){
 return {id,account,kind,who,channel,time,subject,summary,preview:summary,priority,unread,summaryOnly:true}
}
export function readFeed(s,kind){
 const out=[]
 for(const account of Object.keys(s.bindings)){
  const r=inspect(s,account,kind)
  if(!r.ready)continue
  const limited=kind!=='cal'&&!serviceAllowed(s,s.viewer||'desk',r.host,'inboxChat')
  for(const row of s.data[r.tool.source]||[]){
   if(row.account===account)out.push({...(limited?summaryOnly(row):row),via:r.id,routeVersion:r.version})
  }
 }
 return out
}
// Report a single disconnected profile even when many tools depend on it.
export function connectionIssues(s,kinds=Object.keys(roles),scope='all'){
 const rows=[]
 for(const account of Object.keys(s.bindings)){
  if(scope!=='all'&&scope!==account)continue
  for(const kind of kinds){
   const route=inspect(s,account,kind)
   if(!route.id||!route.issue||route.issue==='denied')continue
   const same=route.issue==='offline'&&rows.find(r=>r.issue==='offline'&&r.account===account&&r.id===route.id)
   if(same)same.kinds.push(kind)
   else rows.push({...route,kinds:[kind]})
  }
 }
 return rows
}
function inboxTime(m){
 const match=m.time.match(/^(\d+):(\d+) (AM|PM)$/)
 return match?((+match[1]%12)+(match[3]==='PM'?12:0))*60+Number(match[2]):m.time==='Yesterday'?-1:-2
}
export function inboxItems(s){
 if(s.inbox)return s.inbox
 return inboxKinds.flatMap(k=>readFeed(s,k)).sort((a,b)=>inboxTime(b)-inboxTime(a))
}

// Retain prior questions locally when the same agent keeps some of its tools.
// A prior assignment can be read on its owner only. It cannot answer, provide
// context to a new turn, or be forwarded to the replacement agent or phone.
function earlierQuestions(s){
 const history={}
 for(const r of accountRecipients(s,'desk','inbox')){
  if(!r.ready||r.host!=='pc')continue
  const rows=Object.entries(s.accountChats||{}).flatMap(([key,chat])=>{
   if(key===r.chatKey||chat.expires||chat.owner!==r.owner||
    !r.inputs.some(i=>!i.issue&&chat.inputs?.some(old=>old.kind===i.kind&&old.version===i.version&&old.source===i.source)))return []
   return chat.turns.map(t=>({id:t.id,text:t.text}))
  })
  if(rows.length)history[r.key]=rows
 }
 return history
}

// This is an explicit direct address, distinct from filtering the coordinator
// to one account. Split tool assignments must never pick a host by accident.
export function accountRecipients(s,device,page){
 if(!['inbox','meetings'].includes(page)||s.viewer&&s.viewer!==device)return []
 const rows=[]
 const calendar=page==='meetings'
 for(const [account,tools] of Object.entries(s.bindings)){
  const groups=new Map()
  for(const kind of calendar?['cal']:inboxKinds){
   const b=tools[kind]
   if(!b||!serviceAllowed(s,device,b.host,calendar?'calendar':'inboxChat'))continue
   const access=hostAccess(s,device,b.host)
   if(access==='denied')continue
   const identity=JSON.stringify([page,account,b.id,b.host,b.profile,b.project])
   if(!groups.has(identity))groups.set(identity,{page,account,host:b.host,profile:b.profile,project:b.project,id:b.id,access,inputs:[]})
   const row=groups.get(identity)
   const r=inspect(s,account,kind)
   row.name=r.name
   row.inputs.push({kind,source:b.source,version:b.version,issue:r.issue})
  }
  for(const [identity,row] of groups){
   const key=JSON.stringify([identity,row.inputs.map(i=>[i.kind,i.source,i.version])])
   const temporary=!historyShared(s,device,row.host)
   const grants=s.grants[row.host]
   const grant=device==='phone'?[s.membership.version,grants.geniVersion||0,grants[calendar?'calendarVersion':'inboxVersion']||0,grants.historyVersion||0]:null
   const ticket=JSON.stringify([key,device,grant,temporary])
   const ready=row.access==='online'&&!row.inputs.some(i=>i.issue==='identity')&&row.inputs.some(i=>!i.issue)
   rows.push({...row,owner:identity,key,temporary,ticket,chatKey:temporary?ticket:key,split:groups.size>1,ready})
  }
 }
 return rows
}
export function accountRecipient(s,device,ref){
 return ref&&accountRecipients(s,device,ref.page).find(r=>r.ticket===ref.ticket&&r.key===ref.key&&r.account===ref.account&&r.host===ref.host)
}
function sharedAccountChats(s,device,now=Date.now()){
 const chats={}
 if(!Object.keys(s.accountChats||{}).length)return chats
 for(const page of ['inbox','meetings'])for(const r of accountRecipients(s,device,page)){
  const chat=s.accountChats[r.chatKey]
  if(r.ready&&chat&&(!chat.expires||now<chat.expires))chats[r.chatKey]=chat
 }
 return chats
}
export function clearTemporaryAccounts(s,now=Date.now()){
 for(const [id,chat] of Object.entries(s.accountChats||{})){
  if(!chat.expires)continue
  if(chat.expires<=now||!accountRecipients(s,'phone',chat.page).some(r=>r.ready&&r.chatKey===id))delete s.accountChats[id]
 }
}
export function postAccountQuestion(s,device,ref,id,text,now=Date.now()){
 const r=accountRecipient(s,device,ref)
 if(!r?.ready||!id||typeof text!=='string'||!text.trim()||text.length>2000||!Number.isFinite(now))return false
 const chat=s.accountChats[r.chatKey]
 const turns=chat&&(!chat.expires||now<chat.expires)?chat.turns:[]
 if(turns.some(t=>t.id===id))return false
 s.accountChats[r.chatKey]={page:r.page,owner:r.owner,inputs:r.inputs,turns:[...(r.temporary?turns.slice(-5):turns),{id,text:text.trim()}],
  expires:r.temporary?now+20*60*1000:null}
 return true
}
export function agentView(s,device='desk'){
 const other=device==='desk'?'phone':'desk'
 const draftHolds=s.sessions.filter(x=>hasPromptDraft(s,x,other)&&
  phoneMember(s)&&s.grants[x.host]?.terminal&&s.grants[x.host]?.tasks&&s.live.phone).map(x=>x.id)
 const view={...s,profiles:profileSnapshot(s,device),draftHolds,viewer:device,inbox:undefined,accountChats:sharedAccountChats(s,device)}
 if(device==='phone'){delete view.earlier;delete view.forkHistory;delete view.ruleFiles;delete view.privateNotes;delete view.releaseReviews;view.resultCopy=phoneCopy(s)}
 view.composeDrafts=Object.fromEntries(Object.keys(s.bindings).flatMap(id=>{
  const key=device+':compose:'+id
  return s.composeDrafts?.[key]&&s.composeDrafts[key].scope===writeReview(s,device,id,'mail')?[[key,s.composeDrafts[key]]]:[]
 }))
 view.promptRefs=Object.fromEntries(Object.entries(s.promptRefs||{}).filter(([key])=>key.startsWith(device+':')))
 if(device==='desk')view.earlierQuestions=earlierQuestions(s)
 else delete view.earlierQuestions
 // Sent excerpts are part of the task. A pending excerpt belongs only
 // to its author and requires continuing access to that conversation.
 view.taskQuotes=Object.fromEntries(Object.entries(s.taskQuotes||{}).filter(([key])=>{
  if(!key.startsWith(device+':task:'))return false
  const task=s.tasks.find(t=>key===device+':task:'+t.id)
  return task&&(device==='desk'||phoneMember(s)&&s.grants[task.host]?.tasks)
 }))
 if(device==='phone'){
  // Microphones, remembered voices and saved dictation text stay on the
  // computer. The phone receives just its own preferences and shared policy.
  view.prefs={phone:s.prefs.phone,shared:s.prefs.shared}
  view.bindings=Object.fromEntries(Object.entries(s.bindings).map(([account,tools])=>[account,
   Object.fromEntries(Object.entries(tools).filter(([kind,r])=>r&&serviceAllowed(s,device,r.host,permissionFor(kind))))
  ]))
  const shared=Object.values(view.bindings)
  view.agents=s.agents.filter(a=>shared.some(routes=>Object.values(routes).some(r=>r.id===a.id)))
   .map(a=>({...a,tools:Object.fromEntries(Object.entries(a.tools||{}).filter(([kind])=>shared.some(routes=>routes[kind]?.id===a.id))
    .map(([kind,tool])=>{
     // Mailbox selection is private to the owning desktop. Share only
     // the access result. A revoked link may never expose the feed.
     if(!tool)return [kind,tool]
     const {links,link,...sharedTool}=tool
     if(link&&(links||[]).filter(l=>l.id===link&&l.source===tool.source).length!==1)sharedTool.issue='identity'
     return [kind,sharedTool]
    }))}))
 }
 const access={}
 for(const account of Object.keys(s.bindings)){
  access[account]={}
  for(const kind of Object.keys(roles)){
   const route=inspect(view,account,kind)
   access[account][kind]=route.ready?route:null
  }
 }
 const inbox=inboxItems(view).map(m=>withResult(view,m,device)),events=readFeed(view,'cal')
 Object.assign(view,{access,inbox,mail:inbox.filter(m=>kindOf(m)==='mail'),events})
 if(device==='desk')return view
 delete view.appActions
 delete view.checkRuns
 delete view.scriptDraft
 delete view.devUpdate
 view.sessions=view.sessions.map(({savedBinding,...session})=>session)
 delete view.channelReads
 delete view.draftEvidence
 delete view.keptWording
 delete view.stagingRequest
 delete view.talkReceipts
 const sharedSessions=new Set(s.sessions.filter(x=>phoneMember(s)&&s.grants[x.host]?.tasks&&s.grants[x.host]?.terminal).map(x=>x.id))
 if(s.talkHold)view.talkHold=Object.fromEntries(Object.entries(s.talkHold).filter(([id])=>sharedSessions.has(id)))
 if(s.talkLog)view.talkLog=s.talkLog.filter(m=>!m.script&&sharedSessions.has(m.from)&&sharedSessions.has(m.to)&&originalLogins(s,m))
  .map(({id,from,to,sender,target,user,state,request,reply,channel,duplicate,checked,recovered,offer,cancelAsked})=>
   ({id,from,to,sender,target,user,state,request,channel,duplicate,checked,recovered,offer:!!offer,cancelAsked,reply:state==='done'?reply:undefined}))
 delete view.pendingSourceSetup
 delete view.accountTerminals
 // Membership and input access are independent. Exclude the owner's
 // earlier discussions, private replies and the agent's delivery context.
 delete view.teamScope
 view.rooms=(s.rooms||[]).filter(r=>roomVisible(s,device,r)).map(({prior,seen,pending,prompts,fences,...r})=>{
  r.posts=r.posts.map(({assignment,mode,...post})=>post)
  if(pending){
   const {mark,context,original,returned,...safe}=pending
   r.pending=roomWriter(s,device,r)?safe:{id:safe.id,stage:'restricted'}
  }
  return r
 })
 // The phone has no live transcript, private Q&A, preparation conversation or
 // source selection. Only a reviewed excerpt belongs in the shared agenda.
 const eventIds=new Set(events.map(e=>e.id))
 const inboxIds=new Set(inbox.filter(m=>!m.summaryOnly).map(m=>m.id))
 // Mobile can show a warning or a busy indicator without the private request,
 // project rules, comparison stamp or another device's terminal input.
 view.keptWording=Object.fromEntries([...inboxIds].filter(id=>s.keptWording?.[id]).map(id=>[id,true]))
 view.compareFirst=Object.fromEntries(inbox.filter(m=>inboxIds.has(m.id)&&s.draftEvidence?.[m.id]&&
  s.draftEvidence[m.id]!==replyBasis(s,m,'desk')).map(m=>[m.id,true]))
 view.sharedCheckTurns={}
 view.checkAttention={}
 for(const r of Object.values(s.checkRuns||{})){
  if(sharedSessions.has(r.session)&&['running','question'].includes(r.phase))view.sharedCheckTurns[r.session]={phase:r.phase}
  if(inboxIds.has(r.source.mailId))view.checkAttention[r.source.mailId]=checkNotice(r)
 }
 const reportIds=new Set(inbox.map(m=>m.id))
 const followUps={}
 for(const m of inbox){
  const row=threadReminder(s,m)
  if(row&&inboxIds.has(m.id)){
   const {account,kind,thread,at,version}=row
   const key=reminderKey(view,m)
   followUps[key]={key,account,kind,thread,at,version,changed:proofStamp(s,m,'desk')!==row.stamp}
  }
 }
 const canReadThread=r=>!!r&&serviceAllowed(s,device,r.host,'inboxChat')
 const routes=Object.values(access).flatMap(group=>Object.values(group).filter(Boolean))
 const data=Object.fromEntries(routes.map(r=>{
  const rows=(s.data[r.tool.source]||[]).filter(item=>item.account===r.account)
  return [r.tool.source,r.kind==='cal'||canReadThread(r)?rows:rows.map(summaryOnly)]
 }))
 const subset=(record,ids)=>Object.fromEntries(Object.entries(record||{}).filter(([key])=>ids.has(key)))
 const call=s.call&&eventIds.has(s.call.id)?{id:s.call.id,device:s.call.device}:null
 const roomDrafts=view.rooms.filter(r=>roomWriter(s,device,r)).map(r=>device+':room:'+r.id+':')
 const drafts=Object.fromEntries(Object.entries(s.drafts).filter(([key])=>key.startsWith(device+':room:')?
  roomDrafts.some(prefix=>key.startsWith(prefix)):(inboxIds.has(key)&&!(s.stagingRequest&&key==='csv'))||key.startsWith(device+':')))
 const assistants=phoneAssistants(view)
 const temporaryExpiry=Math.min(...Object.values(s.assistants).map(a=>a.transient?.expires??Infinity),...Object.values(view.accountChats).map(a=>a.expires??Infinity))
 const sharedIds=new Set(Object.keys(s.sharedBriefs||{}).filter(id=>eventIds.has(id)&&briefStatus(view,device,id).shared))
 const suggestions=s.suggestions.filter(t=>(!t.meeting||eventIds.has(t.meeting))&&(!t.source||inboxIds.has(t.source)))
 const routines=s.routines.filter(r=>r.host?jobVisible(s,device,r):
  canReadThread(access[r.account]?.mail)&&!!access[r.account]?.cal)
 const editable=new Set(routines.filter(r=>canEditJob(s,device,r)).map(r=>r.id))
 // The phone needs a status and a stop action, never the owner's pending
 // prompts, project instructions or snapshots of future tasks.
 const taskChecks=Object.fromEntries(Object.entries(s.taskChecks||{})
  .filter(([host])=>phoneMember(s)&&s.grants[host]?.tasks&&s.grants[host]?.checks)
  .map(([host,state])=>[host,{automatic:state.automatic,queue:!!state.queue}]))
 const sourceChecks=Object.fromEntries(Object.entries(s.sourceChecks||{}).filter(([key])=>{
  const [account,kind]=key.split(':')
  return !!view.bindings[account]?.[kind]
 }))
 const applied={...s.applied}
 for(const row of s.suggestions)if(!suggestions.includes(row))delete applied[row.id]
 const release={...s.release}
 if(!inboxIds.has('ship')){
  delete release.draftBase
  delete release.draftVersion
  delete release.followUp
  delete release.reminderDue
  release.watch=null
 }
 delete release.deployment
 const {tier,online,ending}=s.plan
 return {...view,plan:{tier,online,ending},assistants,temporaryExpiry,call,checksDeferred:!!s.call,localNotes:{},meetingHistory:[],lastMeeting:null,liveAI:null,sources:{},
  threads:s.threads.filter(ref=>validThread(view,device,ref)),
  data,drafts,followUps,replies:subset(s.replies,inboxIds),replyStart:subset(s.replyStart||{},inboxIds),routines,sourceChecks,taskChecks,jobInstructions:subset(s.jobInstructions,editable),
  seen:subset(s.seen,reportIds),snoozed:subset(s.snoozed,reportIds),handled:subset(s.handled,reportIds),slots:subset(s.slots,inboxIds),
  recaps:subset(s.recaps,eventIds),briefs:subset(s.briefs,eventIds),
  briefVersions:subset(s.briefVersions,eventIds),sharedBriefs:subset(s.sharedBriefs,sharedIds),
  sent:s.sent.filter(m=>canReadThread(access[m.account]?.mail)),
  agentRuns:s.agentRuns.filter(run=>run.kind==='cal'?access[run.account]?.cal:canReadThread(access[run.account]?.[run.kind])),
  suggestions,applied,release}
}
// Use the same availability rules for the time picker and final approval.
export function conflict(s,d,time,duration,except,guests=[]){
 if(d<0||d===0&&time<555)return 'In the past'
 const event=(s.events??readFeed(s,'cal')).find(e=>e.id!==except&&e.day===d&&time<e.at+e.duration&&time+duration>e.at)
 if(event)return event.account==='personal'?'Busy · Personal':'Busy · Work'
 if(d===1&&guests.includes('leo')&&time<840&&time+duration>780)return 'Leo is busy'
 if(d===1&&guests.includes('maya')&&time<900&&time+duration>870)return 'Maya is busy'
 return ''
}
export function canAct(s,account,kind,action,version){
 if(s.prefs?.shared.worker==='Read only'&&action!=='read')return false
 const r=inspect(s,account,kind)
 return !!(r.ready&&r.version===version&&r.tool.actions.includes(action)&&
  (kind==='cal'||action==='read'||serviceAllowed(s,s.viewer||'desk',r.host,'inboxChat')))
}
// A phone approval belongs to one pairing and uninterrupted grants on every
// source involved. A calendar invitation from a message depends on both.
export function writeReview(s,device,account,kind,mailId){
 if(s.viewer==='phone'&&device!=='phone')return null
 const route=inspect(s,account,kind)
 const allowed=r=>r.ready&&serviceAllowed(s,device,r.host,r.kind==='cal'?'calendar':'inboxChat')
 if(!allowed(route))return null
 const scope=r=>[r.id,r.host,r.profile,r.project,r.kind,r.version,r.tool.source,
  device==='phone'?s.grants[r.host][permissionFor(r.kind)+'Version']||0:null]
 const review=[device,device==='phone'?s.membership.version:null,account,scope(route)]
 if(mailId){
  const m=inboxItems(s).find(m=>m.id===mailId&&m.account===account)
  if(!m||m.summaryOnly||kind!=='cal'&&kindOf(m)!==kind)return null
  const source=inspect(s,account,kindOf(m))
  if(!allowed(source))return null
  review.push(scope(source),mailId,m.messageId,m.who,m.subject,m.channel,m.body)
  if(kind!=='cal')review.push(threadReminder(s,m)?.version)
  if(kind!=='cal'&&checkable(m)){
   const proof=proofStamp(s,m,device)
   if(s.compareFirst?.[mailId]||s.draftEvidence?.[mailId]&&s.draftEvidence[mailId]!==replyBasis(s,m,device))return null
   review.push(proof,!!s.keptWording?.[mailId])
   if(mailId==='csv'&&s.stagingRequest){
    const {id,stamp,destination,calendar}=s.stagingRequest
    const cal=inspect(s,'work','cal')
    if(device!=='desk'||!allowed(cal)||s.release.meetings.indexOf(id)<0||!stamp||
       stamp!==stagingStamp(s,id)||destination!==sourceId(m)||calendar!==cal.version)return null
    review.push(stamp,calendar)
   }
  }
  if(kind!=='cal')review.push(s.drafts[mailId],s.replies[mailId]?.length)
  if(mailId==='ship'&&kind==='mail')review.push(!!s.release.followUp)
 }
 return JSON.stringify(review)
}
// A time can be edited or reused while another screen has the old row.
// Resolve the request again on the host. Only the computer can dismiss a
// detached reminder, and only while the original source is still unavailable.
export function dismissThreadReminder(s,device,shown,route){
 if(!shown?.version)return false
 const {account,kind,thread,version}=shown
 const m=inboxItems(s).find(m=>m.account===account&&kindOf(m)===kind&&m.id===thread)
 const active=m&&threadReminder(s,m)
 let row
 if(route===undefined){
  if(device!=='desk'||s.viewer==='phone'||active?.key===shown.key)return false
  row=s.followUps?.[shown.key]
 }else{
  if(!route||route!==writeReview(s,device,account,kind))return false
  row=active
 }
 if(row?.version!==version||row.account!==account||row.kind!==kind||row.thread!==thread)return false
 delete s.followUps[row.key]
 return true
}
// Only the final review buttons dispatch writes. Re-resolve the saved binding at execution time.
export function execute(s,request){
 const {account,kind,action,version,item,mailId,device=s.viewer||'desk'}=request
 if(!item?.id||item.account!==account||!canAct(s,account,kind,action,version))return false
 const r=inspect(s,account,kind)
 const source=kind==='cal'?(action==='create'?item.source:null):mailId
 const review=writeReview(s,device,account,kind,source)
 if(!review||(device==='phone'||request.review!==undefined)&&request.review!==review)return false
 const rows=s.data[r.tool.source]
 const thread=kind!=='cal'&&mailId&&inboxItems(s).find(m=>m.id===mailId&&m.account===account&&kindOf(m)===kind)
 if(request.reminder!==undefined&&(!thread||!reminderKey(s,thread)||request.review!==review||
  request.reminder!==null&&(!Number.isInteger(request.reminder)||request.reminder<0||request.reminder>=1440)))return false
 const record={agent:r.id,host:r.host,profile:r.profile,account,kind,tool:r.tool.name,action,id:item.id}
 if(kind!=='cal'&&(typeof item.text!=='string'||!item.text.trim()||s.agentRuns.some(run=>run.account===account&&run.kind===kind&&run.id===item.id)))return false
 if(kind==='mail'&&action==='send'){
  if(mailId&&!rows.some(m=>m.id===mailId&&m.account===account&&kindOf(m)===kind))return false
  if(mailId==='ship'&&request.evidence!=null&&(request.evidence!==s.release.version||request.watchAtReview!==!!s.release.watch))return false
  if(!mailId&&s.composeDrafts){
   const key=device+':compose:'+account,draft=s.composeDrafts[key]
   if(draft&&draft.to===item.to&&draft.subject===item.subject&&draft.text===item.text)delete s.composeDrafts[key]
  }
  s.sent.unshift({...item,via:r.id})
  if(mailId){
   if(mailId==='ship'&&s.release){
    recordReply(s,request.follow!==false)
   }
   const sent=mailId==='csv'&&s.stagingRequest?{purpose:'question',text:item.text}:item.text
   s.replies[mailId]=[...(s.replies[mailId]||[]),sent]
   delete s.drafts[mailId]
   if(s.draftEvidence)delete s.draftEvidence[mailId]
   if(mailId==='csv'&&s.stagingRequest){
    s.recaps[s.stagingRequest.id].requested=true
    delete s.stagingRequest
   }
   s.seen[mailId]=true
  }
 }else if(['slack','jira'].includes(kind)&&action===replyAction[kind]){
  const source=rows.find(m=>m.id===mailId&&m.account===account&&m.kind===kind)
  if(!source||source.channel!==item.channel||!item.text?.trim())return false
  record.thread=mailId
  s.replies[mailId]=[...(s.replies[mailId]||[]),item.text]
  delete s.drafts[mailId]
   if(s.draftEvidence)delete s.draftEvidence[mailId]
  s.seen[mailId]=true
 }else if(kind==='cal'&&['create','update'].includes(action)){
  const i=rows.findIndex(e=>e.id===item.id)
  const current={...s,viewer:device,events:undefined,inbox:undefined}
  if(typeof item.title!=='string'||!item.title.trim()||!Number.isInteger(item.day)||!Number.isInteger(item.at)||
   ![15,30,45,60].includes(item.duration)||item.at<510||item.at+item.duration>1080||!Array.isArray(item.guests)||
   conflict(current,item.day,item.at,item.duration,item.id,item.guests))return false
  if((i===-1)!==(action==='create')||s.call?.id===item.id)return false
  if(i!==-1&&(rows[i].account!==account||request.original!==calendarVersion(rows[i])))return false
  if(item.source&&rows.some(e=>e.id!==item.id&&e.source===item.source&&e.invited))return false
  if(i===-1)rows.push({...item,via:r.id})
  else rows[i]={...item,via:r.id}
  delete s.briefs[item.id]
  delete s.sharedBriefs?.[item.id]
  if(action==='create'&&item.source)s.seen[item.source]=true
 }else return false
 if(thread&&request.reminder!==undefined)saveThreadReminder(s,thread,request.reminder,proofStamp(s,thread,device))
 if(thread){
  acknowledgeCheck(s,mailId)
  delete s.keptWording?.[mailId]
  const checked=s.tasks.find(t=>t.fromCheck&&t.link===mailId&&t.account===account&&t.proof?.source===sourceId(thread))
  if(checked?.status==='ready'&&!threadReminder(s,thread)){
   checked.status='done'
   const session=s.sessions.find(x=>x.id===checked.agent&&x.taskId===checked.id)
   if(session){delete session.taskId;delete checked.agent}
  }
 }
 const ref=mailId&&threadRef(s,'inbox',mailId)
 if(ref&&findThread(s,ref))logThread(s,ref,'sent',kind==='mail'?'Reply sent in preview':kind==='jira'?'Comment added in preview':'Reply posted in preview')
 s.agentRuns.unshift(record)
 return true
}
export const calendarVersion=event=>event&&JSON.stringify([event.id,event.account,event.day,event.at,event.duration,event.guests,event.title,event.note,event.source])
export function briefReady(s,account,versions){
 return ['mail','cal'].every(kind=>{
  const r=inspect(s,account,kind)
  return r.ready&&(!versions||r.version===versions[kind])&&(kind!=='mail'||serviceAllowed(s,s.viewer||'desk',r.host,'inboxChat'))
 })
}

// Reading a feed never opens a conversation. A reply or brief gets its
// own CLI context tied to one resource and the precise account assignment.
function sourceRef(s,page,id){
 if(!['inbox','meetings'].includes(page)||!id)return null
 const calendar=page==='meetings'
 const row=(calendar?readFeed(s,'cal'):inboxItems(s)).find(x=>x.id===id)
 if(!row||row.summaryOnly)return null
 const kind=calendar?'cal':kindOf(row)
 const r=inspect(s,row.account,kind)
 if(!r.ready)return null
 const key=JSON.stringify([row.account,kind,r.tool.source,id,r.host,r.profile,r.project,r.version])
 return {key,page,id,account:row.account,kind,host:r.host,profile:r.profile,project:r.project,title:calendar?row.title:row.subject}
}
export function threadRef(s,page,id){
 if(page==='meetings'&&s.viewer==='phone')return null
 return sourceRef(s,page,id)
}
export function validThread(s,device,ref){
 if(!ref||hostAccess(s,device,ref.host)!=='online')return false
 if(device==='phone'&&ref.kind==='cal'||!serviceAllowed(s,device,ref.host,ref.kind==='cal'?'calendar':'inboxChat'))return false
 const current=threadRef(s,ref.page,ref.id)
 return !!current&&['key','account','kind','host','profile','project'].every(k=>current[k]===ref[k])
}
export const findThread=(s,ref)=>s.threads.find(x=>x.key===ref?.key)
export function openThread(s,ref){
 const current=ref&&threadRef(s,ref.page,ref.id)
 if(!current||current.key!==ref.key)return null
 let thread=findThread(s,ref)
 if(!thread){
  thread={...current,turns:[],events:[],pinned:false}
  s.threads.unshift(thread)
 }
 return thread
}
export function logThread(s,ref,action,label){
 const thread=openThread(s,ref)
 if(!thread)return false
 if(thread.events.at(-1)?.action!==action)thread.events.push({action,label})
 return true
}
export function postThread(s,device,ref,turn){
 if(!validThread(s,device,ref)||!turn?.id||typeof turn.text!=='string'||!turn.text.trim()||turn.agentId||turn.taskId||turn.account!==ref.account||
  (ref.kind==='cal'?turn.eventId!==ref.id||turn.mailId:turn.mailId!==ref.id||turn.eventId))return false
 const thread=openThread(s,ref)
 if(!thread||thread.turns.some(t=>t.id===turn.id))return false
 if(ref.kind==='cal'&&turn.intent==='brief'&&!briefStatus(s,device,ref.id).ready)prepareBrief(s,device,ref.id)
 thread.turns.push({...turn})
 thread.title=threadRef(s,ref.page,ref.id).title
 s.threads.splice(s.threads.indexOf(thread),1)
 s.threads.unshift(thread)
 return true
}
export function briefStatus(s,device,id){
 const ref=sourceRef(s,'meetings',id)
 if(!ref||!serviceAllowed(s,device,ref.host,'calendar'))return {ready:false,allowed:false}
 const ready=s.briefs[id]===ref.key
 const version=s.briefVersions?.[id]
 const excerpt=s.sharedBriefs?.[id]
 const recipient=phoneMember(s)&&s.grants[ref.host]?.calendar?
  JSON.stringify([s.membership.version,ref.key,s.grants[ref.host].calendarVersion||0]):null
 const shared=recipient&&ready&&excerpt?.key===ref.key&&excerpt.version===version&&excerpt.recipient===recipient?excerpt.text:''
 const allowed=hostAccess(s,'desk',ref.host)==='online'&&serviceAllowed(s,device,ref.host,'brief')
 return {ready,allowed,shared,version,host:ref.host,recipient}
}
export function prepareBrief(s,device,id){
 const ref=sourceRef(s,'meetings',id)
 if(!ref||!briefStatus(s,device,id).allowed||s.viewer==='phone')return false
 if(!logThread(s,ref,'prepared',device==='phone'?'Brief requested from phone':'Brief prepared from the selected sources'))return false
 s.briefs[id]=ref.key
 s.briefVersions??={}
 s.briefVersions[id]=(s.briefVersions[id]||0)+1
 delete s.sharedBriefs?.[id]
 return true
}
// Share exactly the text the owner reviewed, never a reference that would
// silently reveal new task output or an edited private source on the phone.
export function shareBrief(s,device,id,version,excerpt,recipient){
 if(device!=='desk'||s.viewer==='phone')return false
 const status=briefStatus(s,device,id)
 if(!status.ready||status.version!==version)return false
 if(excerpt===null){
  delete s.sharedBriefs?.[id]
  return true
 }
 if(!status.allowed||typeof excerpt!=='string'||!excerpt.trim()||excerpt.length>2400||!recipient||recipient!==status.recipient)return false
 s.sharedBriefs??={}
 s.sharedBriefs[id]={key:s.briefs[id],version,text:excerpt.trim(),recipient}
 return true
}
