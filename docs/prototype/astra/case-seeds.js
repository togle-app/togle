import {copyExample} from './result-copy.js'
import {interrupt} from './continuation.js'
import {seedRules} from './project-rules.js'
// All trials get a new copy of the same model used by Design. Fixtures only
// establish the starting condition. The normal UI still performs each action.
import {seed,agentPane,setPhoneGrant,newSession,openMailbox} from './model.js'
import {agentView,accountRecipients,postAccountQuestion,bind,unbind,threadRef,prepareBrief,postThread,shareBrief,briefStatus} from './mcp.js'
import {chooseMailbox,recoveryTarget,retrySource} from './source-recovery.js'
import {watchRelease,finishRelease} from './attention.js'
import {recordTalk,settleTalk,writePrompt,reloadTalk,keepReplyAddress,withdrawUnread,previewNotice,offerMail} from './terminal-talk.js'
import {checkPlan,startCheck,settleChecks} from './work-evidence.js'
import {markDue} from './follow-up.js'
import {setReplyDraft} from './release-drafts.js'
import {startMeeting,finishMeeting} from './live.js'
import {sampleCommand,sessionById} from './session-state.js'
import {saveRoom,roomAsk,roomById,settleRooms,reviewRoomPost} from './team-chat.js'
import {sessionPermissionReview,beginSessionPermission,enableSessionPermission} from './session-permission.js'
import {applySourceCheck,reviewSourceCheck} from './check-status.js'
import {changeMembership,planAction,signIn} from './access.js'
import {newPlan,setSync} from './plans.js'
import {jobZone} from './scheduled-job.js'
import {beginDevUpdate,advanceDevUpdate} from './dev-update.js'
import {closeForUpdate,reopenRecipient} from './session-recovery.js'
import {leadExample} from './terminal-talk.js'

function saveInboxTeam(s,withDraft=false){
 const id=saveRoom(s,'desk',{name:'Togle',topic:'Inbox and app improvements',members:['lead','review','open','stu'],
  roles:{lead:'Lead',review:'Design reviewer',open:'App engineer',stu:'Backend engineer'},
  levels:{lead:0,review:0,open:1,stu:1},reply:'lead'},'togle')
 if(!id)return false
 const r=s.rooms.find(t=>t.id===id)
 r.highlights=true
 if(withDraft)s.drafts['desk:room:'+id+':'+r.version+':message']='Improve the Inbox experience, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.'
 return true
}

function library(s){
 for(const [mailId,text] of [['launch','Summarize the launch review request'],['chat-launch','Which screen should Sofia use?']]){
  postThread(s,'desk',threadRef(s,'inbox',mailId),{id:'history-'+mailId,intent:'thread',account:'work',text,mailId})
 }
 prepareBrief(s,'desk','design')
 const event=agentView(s).events.find(e=>e.id==='standup')
 if(startMeeting(s,event,'desk',0)){
  s.call.questions.push({text:'Who can confirm the export?',reply:'Check the last staging result with Leo before the customer call.'})
  finishMeeting(s,'desk',94000)
 }
}
function extraTask(s){
 s.tasks.push({id:'checkout-copy',account:'work',host:'pc',status:'todo',title:'Proofread the checkout summary',prompt:'Check the revised labels.',time:'now'})
}
function demoCheck(s,outcome){
 fixtures.demoReviewer(s)
 const source={mailId:'chat-launch'},profile='work-codex'
 const plan=checkPlan(s,'desk',source,profile)
 if(!plan||!startCheck(s,'desk',source,profile,plan.token,outcome,0))return false
 settleChecks(s,1600)
 return true
}
export const fixtures={
 setupLogin:s=>{s.profiles.find(p=>p.id==='personal-codex').needsLogin=true},
 compareCopy:s=>{copyExample(s);s.handled.ship=true},
 independent:s=>{
  fixtures.freeGuest(s)
  for(const account of Object.keys(s.bindings))for(const kind of Object.keys(s.bindings[account]))unbind(s,account,kind)
 },
 interrupted:s=>interrupt(s),
 resetUnknown:s=>interrupt(s,true),
 needsLogin:s=>{
  interrupt(s)
  s.profiles.find(p=>p.id==='work-codex').needsLogin=true
 },
 ruleOverride:s=>{
  seedRules(s,{override:'Run the isolated export suite first.'})
  s.profiles.find(p=>p.id==='local-staging').earlierBytes=32758
 },
 rulesChange:s=>{
  seedRules(s,{previous:'Check the timezone tests.',body:'Check the timezone tests.\nReview labels at 320 px.'})
 },
 rulesProof:s=>{
  const x=s.sessions.find(x=>x.id==='web')
  seedRules(s,{body:'Check the first screen.',claude:'@AGENTS.md'},x)
  x.loadedRules={rev:1,base:'build',profile:'local-claude',event:'InstructionsLoaded'}
  x.ruleStart={rev:1,base:'build'}
 },
 sharedTerminal:s=>{
  // One host, four current CLI sessions and eight archived sessions.
  const make=(id,title,tool)=>newSession(id,title,'vps',tool,'work','storefront',undefined,undefined,s)
  const current=make('paired-agy','Layout review','Antigravity')
  Object.assign(s.profiles.find(p=>p.id==='remote-antigravity'),{label:'Default',command:'agy'})
  current.tabs[0].log.push({cmd:'Check the checkout layout',grid:true,lines:[
   'Page                Width     Locale          Browser          Build       Environment         Result',
   'Checkout           360 px     German          WebKit           3bf18a2     Local               Passed',
   'Checkout          1280 px     English         Chromium         3bf18a2     Local               Passed'
  ]})
  s.sessions.unshift(current,make('paired-codex','Product search','Codex'))
  for(const [i,title] of ['Earlier checkout','Product page','Release checklist','Accessibility','Sign-in screen','Cart labels','Delivery options','Search results'].entries()){
   const item=make('archived-'+i,title,i%2?'Claude Code':'Codex')
   item.archived=true
   item.tabs[0].log.push({cmd:'Check '+title.toLowerCase(),lines:['Review saved for the previous build.']})
   s.sessions.push(item)
  }
  s.prefs.desk.terminalSize=17
  s.prefs.phone.terminalSize=13
 },
 terminalRace:s=>{
  fixtures.terminalTeam(s)
  const reviewer=sessionById(s,'reviewer')
  reviewer.project=agentPane(reviewer).cwd='storefront'
  openMailbox(reviewer,'connected')
  writePrompt(s,'desk:store:root','Check the dates before replying to Maya.')
  recordTalk(s,{from:'reviewer',to:'store',id:'csv-review',request:'Which date should the export use?',reply:'Use the report’s local date.'},0)
  recordTalk(s,{from:'release',to:'store',id:'csv-test',request:'Can I confirm staging in the release notes?',reply:'Only the local tests passed. Wait for staging.'},0)
  s.deliveryExample='race'
 },
 demoReviewer:s=>{
  const x=newSession('demo-reviewer','Demo reviewer','pc','Codex','work','web',undefined,'work-codex',s)
  x.promptState='empty'
  s.sessions.push(x)
 },
 demoFailed:s=>demoCheck(s,'fail'),
 demoWaiting:s=>demoCheck(s,'question'),
 demoInterrupted:s=>{
  if(!demoCheck(s,'question'))return false
  const x=sessionById(s,'demo-reviewer')
  x.channelMode='checking'
  return !!recordTalk(s,{id:'screen-copy',from:'store',to:x.id,request:'Is this the live site?',reply:'The request is for the local demo only.'},0)
 },
 accountOverview:s=>{
  s.profiles.find(p=>p.id==='work-codex').signIn={email:'alex@northstar.example',workspace:'Northstar'}
  s.profiles.find(p=>p.id==='work-claude').signIn={email:'alex@agency.example',workspace:'Agency'}
  s.sessions.push(newSession('personal-note','Trip options','pc','Codex','personal','experiments',undefined,'personal-codex',s))
  setPhoneGrant(s,'desk','vps','usage',false)
 },
 terminalProfiles:s=>{
  fixtures.terminalTeam(s)
  const profile=(id,label,signIn)=>Object.assign(s.profiles.find(p=>p.id===id),{label,signIn,generation:1})
  const email='alex@northstar.example'
  profile('work-codex','Roman',{email,workspace:'Northstar',match:'sample-plan'})
  profile('work-codex-remote','Roman',{email,workspace:'Northstar',match:'sample-plan',share:true})
  profile('local-claude','Review',{email,workspace:'Design'})
  profile('local-antigravity','Google',{workspace:'API key'})
  profile('work-claude','Editor',{email,workspace:'Design'})
  s.profiles.push({id:'sample-grok',host:'vps',account:'work',label:'Grok Build',tool:'Custom CLI',signIn:{share:true}})
 },
 terminalIncoming:s=>{
  fixtures.terminalRace(s)
  sessionById(s,'store').channelMode='pull'
  sessionById(s,'store').promptState='empty'
  delete s.drafts['desk:store:root']
  s.deliveryExample='pull'
  settleTalk(s,500)
 },
 terminalQuiet:s=>{
  fixtures.terminalIncoming(s)
  const receiver=sessionById(s,'store')
  // This particular sample has an authenticated adapter and a responding
  // recipient. The pending-only case never assumes either from a CLI name.
  Object.assign(receiver,{quietBridge:true,checkEditor:true})
  if(!previewNotice(s,receiver.id))return
  s.deliveryExample='quiet'
  receiver.channelMode='checking'
  receiver.clearAfter=Date.now()+900
 },
 terminalFork:s=>{
  const parent=newSession('app','Togle Opensource','pc','Codex','work','togle',undefined,'work-codex',s)
  parent.providerThread='original-42'
  parent.launch='verified-launch'
  s.sessions=[parent]
  s.tasks=[]
  writePrompt(s,'desk:app:'+agentPane(parent).id,'Keep this draft in the original.')
  s.forkHistory=[{id:'history-53',thread:'fork-53',parent:'original-42',title:parent.title,
   writerLaunch:parent.launch,ownTitle:'Input review',
   host:'pc',account:'work',project:'togle',tool:'Codex',profile:'work-codex',tabs:[],readOnly:true,time:'22:24',
   events:[
    {id:'old',origin:'person',inherited:true,text:'Check how the Inbox team handles messages.'},
    {id:'q1',origin:'person',text:'What happens if a teammate sends work while I’m typing?'},
    {id:'a1',origin:'agent',text:'Your draft stays in the editor. The assignment waits until you send or clear the draft. Other teammates can keep working.'},
    {id:'system-1',origin:'togle-wake',text:'Togle: new agent messages. Read them with check_messages.'},
   ]}]
 },
 terminalContinue:s=>{
  // Three independent local sessions. Two were closed before Codex saved
  // any conversation. The lead has already continued its own session.
  const lead=newSession('lead','Market & Design','pc','Claude Code','work','togle',undefined,'local-claude',s)
  const app=newSession('app','Togle Opensource','pc','Codex','work','togle',undefined,'work-codex',s)
  s.profiles.find(p=>p.id==='work-codex').label='Desktop'
  s.profiles.push({id:'studio-codex',host:'pc',account:'work',tool:'Codex',label:'Studio',mail:'connected'})
  const studio=newSession('studio','Togle Stu','pc','Codex','work','togle',undefined,'studio-codex',s)
  s.sessions=[app,studio,lead]
  s.tasks=[]
  for(const x of [app,studio])Object.assign(x,{conversation:'first',channelMode:'checking',checkEditor:true,promptState:'empty'})
  recordTalk(s,{id:'app-review',from:lead.id,to:app.id,request:'Which desktop build did you test?',reply:'I checked the desktop on build 1.5.'},0)
  recordTalk(s,{id:'studio-review',from:lead.id,to:studio.id,request:'Did the host receive the message?',reply:'The host saved the message. The agent has not read it yet.'},0)
  recordTalk(s,{id:'app-draft',from:lead.id,to:app.id,request:'Did the draft survive?',reply:'The unsent draft is still in the same session.'},1)
  recordTalk(s,{id:'app-status',from:lead.id,to:app.id,request:'What happens if I click again?',reply:'The same session opens without a second process.'},2)
  recordTalk(s,{id:'app-receipt',from:lead.id,to:app.id,request:'Did any message run twice?',reply:'Each of the four messages arrived once.'},3)
  s.prefs.desk.checked=true
  beginDevUpdate(s,'desk',0,'success',0)
  advanceDevUpdate(s,700)
  advanceDevUpdate(s,1600)
  reopenRecipient(s,'desk',lead.id)
  settleTalk(s,1700)
 },
 terminalRecover:s=>{
  s.profiles.push({id:'company-codex',host:'pc',account:'work',tool:'Codex',label:'Company',mail:'connected'})
  const x=newSession('delivery','Togle Stu - Delivery','pc','Codex','work','togle','receipt-check','company-codex',s)
  const team=newSession('app','Togle Opensource - Continue','pc','Codex','work','togle',undefined,'work-codex',s)
  const task={id:x.taskId,agent:x.id,host:x.host,account:x.account,status:'ready',title:'Check message delivery',
   prompt:'Verify that a saved message arrives only once after reconnecting.',
   answer:'I checked the reconnect. All five messages arrived once.',time:'12 min ago'}
  s.sessions=[x,team]
  s.tasks=[task]
  s.earlier=[]
  agentPane(x).log.push({cmd:task.prompt,lines:[task.answer]})
  writePrompt(s,'desk:delivery:root','Share the results with me first.')
  closeForUpdate(s,x)
  // The archived index is not a separate session. These are opaque,
  // simulated results of the host's check, never transcript matching in JS.
  x.recovery={state:'verified',session:x.id,taskId:x.taskId,thread:'saved-delivery',copy:'earlier-delivery',version:1}
 },
 terminalAmbiguous:s=>{
  fixtures.terminalRecover(s)
  const [x]=s.sessions
  x.recovery={state:'ambiguous'}
  // Only the messages in Togle's own record are safe to show.
  agentPane(x).log[0].lines=['The reply could not be verified.']
  delete s.tasks[0].answer
  s.tasks[0].status='waiting'
 },
 terminalRestore:s=>{
  fixtures.terminalContinue(s)
  writePrompt(s,'desk:studio:root','Review the result with me first.')
  for(const q of s.talkLog)withdrawUnread(s,q.id,q.to)
  for(const x of s.sessions.slice(0,2))x.archived=true
  settleTalk(s,1800)
 },
 terminalReopen:s=>{
  const x=newSession('reviewer','Reviewer','pc','Codex','work','storefront',undefined,'work-codex',s)
  Object.assign(x,{channelMode:'checking',checkEditor:true,promptState:'empty',closed:true})
  s.sessions.push(x)
  s.talkHold={...s.talkHold,[x.id]:'interrupted'}
  s.deliveryExample='reopen'
  recordTalk(s,{id:'saved-check',from:'store',to:x.id,request:'Which build did the local tests cover?',reply:'The local tests covered 3bf18a2.'},0)
 },
 terminalWithdrawn:s=>{
  fixtures.terminalReopen(s)
  const prior=sessionById(s,'reviewer')
  withdrawUnread(s,'saved-check',prior.id)
  prior.archived=true
  s.sessions.push(newSession('reviewer-new','Reviewer','pc','Codex','work','storefront',undefined,'work-codex',s))
  s.deliveryExample='withdrawn'
 },
 terminalPaused:s=>{
  fixtures.terminalReopen(s)
  const x=sessionById(s,'reviewer')
  delete x.closed
  x.channelMode='pull'
  s.deliveryExample='paused'
 },
 terminalHumanResume:s=>{
  fixtures.terminalPaused(s)
  const x=sessionById(s,'reviewer')
  x.channelMode='checking'
  s.deliveryExample='human-resume'
  recordTalk(s,{id:'saved-followup',from:'web',to:x.id,request:'Is this a staging result?',reply:'No. Staging is still unconfirmed.'},1)
 },
 terminalStalled:s=>{
  const x=newSession('reviewer','Reviewer','pc','Claude Code','work','storefront',undefined,'local-claude',s)
  Object.assign(x,{channelMode:'checking',checkEditor:true,promptState:'unknown'})
  s.sessions.push(x)
  s.deliveryExample='stalled'
  const questions=[
   ['Can you check the mobile layout?','The total wraps at 360 px.'],
   ['Does the button still fit?','The button fits in the sample.'],
   ['Which label needs another look?','Check the long German label.']
  ]
  for(const [i,[request,reply]] of questions.entries())recordTalk(s,{id:'layout-'+i,from:'store',to:x.id,request,reply},0)
  settleTalk(s,500)
 },
 terminalPickup:s=>{
  fixtures.terminalTeam(s)
  const receiver=sessionById(s,'reviewer')
  receiver.channelMode='pull'
  receiver.promptState='empty'
  const sent=Date.now()-3*24*60*60*1000
  recordTalk(s,{id:'weekend-layout',from:'store',to:receiver.id,request:'Check the checkout total on a narrow screen.',reply:'The total wraps at 360 px.'},sent)
  // The receiving computer reserved the request. The connection dropped
  // before its adapter could report whether the tool result arrived.
  if(!offerMail(s,receiver.id))return false
  s.live.vps=false
  s.deliveryExample='pickup'
  settleTalk(s,sent+500)
 },
 terminalIdle:s=>{
  fixtures.terminalTeam(s)
  for(const id of ['store','reviewer'])sessionById(s,id).channelMode='pull'
  recordTalk(s,{id:'check-width',from:'store',to:'reviewer',request:'What width did you check?',reply:'I checked 360 px.'},0)
  recordTalk(s,{id:'check-build',from:'reviewer',to:'store',request:'Which build should I use?',reply:'Check build 3bf18a2.'},0)
  s.deliveryExample='idle'
  settleTalk(s,500)
 },
 terminalUnknown:s=>{
  fixtures.terminalTeam(s)
  recordTalk(s,{from:'store',to:'release',id:'receipt',request:'Please check the dates in the release notes.',reply:'The dates match.'},0)
  settleTalk(s,500)
  recordTalk(s,{from:'store',to:'release',id:'later',request:'Is staging ready?',reply:'One staging check is still open.'},600)
  reloadTalk(s)
 },
 terminalLateReply:s=>{
  fixtures.terminalTeam(s)
  // Begin just after a busy host has rotated its recent history.
  recordTalk(s,{from:'store',to:'release',id:'earlier-check',request:'Check Tokyo in the final CSV.'},0)
  settleTalk(s,500)
  keepReplyAddress(s,'earlier-check')
  reloadTalk(s)
  s.deliveryExample='late-reply'
 },
 terminalOffline:s=>{
  fixtures.terminalTeam(s)
  recordTalk(s,{from:'store',to:'release',id:'notes-offline',request:'Check the dates in the notes.',reply:'They match the report.'},0)
  s.live.vps=false
  settleTalk(s,500)
 },
 terminalRecovery:s=>{
  fixtures.terminalTeam(s)
  const request='Which date should I use in the notes?'
  recordTalk(s,{from:'store',to:'release',id:'check-date',request,reply:'Use the date in the report’s time zone.'},0)
  settleTalk(s,500)
  settleTalk(s,1500)
  // The destination saved the answer. The network failed before the sender
  // observed it. The lost reply must not start a second turn.
  s.talkLog[0].state='check'
  recordTalk(s,{from:'store',to:'release',id:'check-staging',request:'Which build is on staging?',reply:'One staging check is still open.'},1600)
  s.live.vps=false
  reloadTalk(s)
  s.deliveryExample='recovery'
 },
 teamTogle:s=>{
  fixtures.directTeam(s)
  for(const [id,title,tool] of [['lead','Market & Design','Codex'],['review','Design Reviewer','Claude Code'],['open','Togle Open','Codex'],['stu','Togle Stu','Codex']]){
   const x=newSession(id,title,'pc',tool,'work','togle',undefined,tool==='Codex'?'work-codex':'local-claude',s)
   if(!x)return false
   // The example directory knows these short and full session labels.
   if(id==='open')x.teamAliases=['Togle Opensource','Togle Opensource - Continue']
   if(id==='stu')x.teamAliases=['Stu','Togle Stu - Delivery']
   x.channelMode='checking'
   s.sessions.push(x)
  }
  s.teamExample=true
 },
 teamDirectory:s=>{
  if(fixtures.teamTogle(s)===false)return false
  for(const x of s.sessions.filter(x=>x.teamAliases)){
   const title=x.teamAliases.at(-1)
   delete x.teamAliases
   x.title=title
  }
 },
 teamStopped:s=>{
  if(fixtures.teamDirectory(s)===false)return false
  const x=sessionById(s,'open')
  writePrompt(s,'desk:open:'+agentPane(x).id,'Keep my notes for tomorrow.')
  return closeForUpdate(s,x)
 },
 teamPickup:s=>{
  if(fixtures.teamDirectory(s)===false)return false
  if(!saveRoom(s,'desk',{name:'Togle',members:['lead','open'],roles:{lead:'Lead',open:'App engineer'},
    levels:{lead:0,open:1},reply:'lead'},'togle'))return false
  const lead=sessionById(s,'lead')
  lead.channelMode='pull'
  if(!closeForUpdate(s,lead))return false
  return roomAsk(s,'desk','togle',roomById(s,'togle').version,'lead','Check the team editor after the update.',Date.now(),'saved-goal')
 },
 teamLayoutIssue:s=>{
  if(fixtures.teamDirectory(s)===false)return false
  s.teamLayoutIssue=true
 },
 teamInbox:s=>{
  if(fixtures.teamDirectory(s)===false)return false
  return saveInboxTeam(s)
 },
 teamWorkerDraft:s=>{
  if(fixtures.teamDirectory(s)===false||!saveInboxTeam(s,true))return false
  const x=sessionById(s,'open')
  writePrompt(s,'desk:open:'+agentPane(x).id,'Keep my notes for tomorrow.')
 },
 teamInboxRemote:s=>{
  const local=seed('local')
  if(fixtures.teamDirectory(local)===false)return false
  const worker=newSession('stu','Togle Stu - Delivery','vps','Codex','work','togle',undefined,'work-codex-remote',s)
  if(!worker)return false
  worker.channelMode='checking'
  s.sessions.push(...local.sessions.filter(x=>['lead','review','open'].includes(x.id)),worker)
  s.teamExample=true
  return saveInboxTeam(s,true)
 },
 teamChoices:s=>{
  if(fixtures.teamDirectory(s)===false)return false
  const other=newSession('stu2','Stu','pc','Codex','personal','experiments',undefined,'personal-codex',s)
  if(!other)return false
  other.channelMode='checking'
  s.sessions.push(other)
 },
 teamMemberships:s=>{
  if(!fixtures.localTeam(s))return false
  const r=s.rooms.find(t=>t.id==='release')
  return saveRoom(s,'desk',{...r,levels:{planner:1,store:0,api:2},roles:{...r.roles,store:'Lead'},prompts:{},reply:'store'},r.id)
 },
 terminalLevels:s=>{
  fixtures.terminalTeam(s)
  s.deliveryExample='levels'
  const team=s.rooms.find(t=>t.id==='checks')
  if(!team||!saveRoom(s,'desk',{...team,roles:{store:'Engineer',release:'Lead',reviewer:'Reviewer',api:'Test engineer',web:'Designer'},
   levels:{store:1,release:0,api:2,reviewer:1,web:2},reply:'release',prompts:{}},team.id))return false
  recordTalk(s,{action:'discuss',from:'store',to:'reviewer',request:'Can an older build prove this release is safe?',
   reply:'No. The staging result needs to match the current build.'},0)
  settleTalk(s,1000)
  settleTalk(s,5000)
  writePrompt(s,'desk:store:root','Ask Reviewer to check staging for 3bf18a2.')
 },
 terminalLeader:s=>{
  fixtures.terminalTeam(s)
  const tests=newSession('tests','Local tests','pc','Claude Code','work','storefront',undefined,'local-claude',s)
  tests.channelMode='checking'
  s.sessions.push(tests)
  const team=s.rooms.find(t=>t.id==='checks')
  if(!team||!saveRoom(s,'desk',{...team,members:['store','tests','reviewer'],prompts:{}},team.id))return false
  s.deliveryExample='leader'
  const review=sessionPermissionReview(s,'desk','store','leader')
  if(!review||!beginSessionPermission(s,'desk',review)||!enableSessionPermission(s,'desk',review))return false
  writePrompt(s,'desk:store:root',leadExample)
 },
 terminalProviders:s=>{
  s.deliveryExample='providers'
  s.profiles.push({id:'remote-grok',host:'vps',account:'work',tool:'Grok Build',label:'Grok',mail:'connected'},
   {id:'local-hermes',host:'pc',account:'work',tool:'Hermes',label:'Hermes',mail:'connecting'},
   {id:'local-opencode',host:'pc',account:'work',tool:'OpenCode',label:'OpenCode',mail:'failed'})
  s.profiles.find(p=>p.id==='remote-antigravity').mail='connected'
  for(const [id,title,host,tool] of [
   ['layout','Layout review','vps','Antigravity'],['earlier-layout','Layout archive','vps','Antigravity'],
   ['grok','Build review','vps','Grok Build'],['hermes','Notes','pc','Hermes'],['opencode','Web checks','pc','OpenCode']
  ]){
   const x=newSession(id,title,host,tool,'work','storefront',undefined,undefined,s)
   if(id==='earlier-layout')openMailbox(x,'legacy')
   s.sessions.push(x)
  }
 },
 terminalTeam:s=>{
  s.sampleAction='assign'
  const x=newSession('reviewer','Reviewer','vps','Claude Code','work','togle',undefined,'work-claude',s)
  s.sessions.push(x)
  if(!saveRoom(s,'desk',{name:'checks',members:['store','reviewer','release','api','web'],reply:'store',
   roles:{store:'Lead',reviewer:'Reviewer',release:'Writer',api:'Test engineer',web:'Designer'},levels:{store:0}},'checks'))return false
  s.teamScope={store:'checks'}
  // Explicitly model participating CLIs checking the channel. The design
  // cannot infer this capability from a product or a tool name alone.
  s.simulateChecking=true
  for(const session of s.sessions)session.channelMode='checking'
  s.profiles.find(p=>p.id==='work-codex-remote').label='CodexRoman'
  s.tasks.find(t=>t.id==='notes').status='ready'
 },
 codexMail:s=>{
  const email=structuredClone(s.agents.find(a=>a.id==='home').tools.mail)
  s.agents.push({id:'personal-email',profile:'personal-codex',host:'pc',project:'experiments',name:'Codex',tools:{mail:email}})
  if(!bind(s,'personal',{mail:'personal-email'}))return false
  s.bindings.work={cal:s.bindings.work.cal}
  email.issue='missing'
  email.actions=['read']
  email.appOnly=true
  // Two connected Gmail links. No choice inferred from list order.
  email.links=[
   {id:'secondary',providerId:'google-team',mailboxId:'personal/mail/team',address:'alex.team@example.net',source:email.source,items:[]},
   {id:'primary',providerId:'google-42',mailboxId:email.source,address:'alex.m@example.net',source:email.source,items:structuredClone(s.data[email.source])}
  ]
 },
 splitInbox:s=>{
  const work=accountRecipients(s,'desk','inbox').find(a=>a.account==='work')
  if(!postAccountQuestion(s,'desk',work,'mail-review','Which email needs a reply before 3 PM?'))return false
  return bind(s,'work',{slack:'planner'})
 },
 emptyMailbox:s=>{
  fixtures.codexMail(s)
  const t=recoveryTarget(s,'desk','personal','mail')
  return chooseMailbox(s,'desk',t,'secondary').ok&&retrySource(s,'desk',t).ok
 },
 emailAccess:s=>{
  s.bindings.work={cal:s.bindings.work.cal}
  s.agents.find(a=>a.id==='home').tools.mail.issue='expired'
 },
 partialMail:s=>{s.agents.find(a=>a.id==='home').tools.mail.issue='missing'},
 calendarAccess:s=>{
  const tool=s.agents.find(a=>a.id==='home').tools.cal
  tool.issue='expired'
 },
 freeGuest:s=>{s.liveAI=null;signIn(s,'desk',false)},
 directTeam:s=>{
  fixtures.freeGuest(s)
  // These particular demo sessions have automatic pickup already enabled.
  for(const x of s.sessions)if(agentPane(x))x.channelMode='checking'
  const task=s.tasks.find(t=>t.id===sessionById(s,'api').taskId)
  task.status='ready'
  s.release.reportRevision='76ccf01'
  task.progress='Staging tested 76ccf01 at 9:14 AM. The current build 3bf18a2 needs verification.'
 },
 localTeam:s=>{
  fixtures.directTeam(s)
  const x=newSession('planner','Product','pc','Claude Code','work','storefront',undefined,'local-claude',s)
  x.channelMode='checking'
  s.sessions.push(x)
  saveRoom(s,'desk',{name:'website',topic:'Landing page copy',members:['store'],levels:{store:2},roles:{store:'Reviewer'}},'website')
  return saveRoom(s,'desk',{name:'release',topic:'Check the CSV export and staging results before Maya’s call',
   members:['planner','store','api'],levels:{planner:0,store:1,api:2},roles:{planner:'Product manager',store:'Engineer',api:'Reviewer'},reply:'planner'},'release')
 },
 teamHistory:s=>{
  if(!fixtures.localTeam(s))return false
  const r=s.rooms[0],time=Date.now()-10000
  roomAsk(s,'desk',r.id,r.version,'planner','Compare the local CSV result with staging before Maya’s call.',time)
  for(let n=1;n<=8&&r.pending;n++){
   const now=time+n*1000
   settleRooms(s,now)
   if(r.pending?.stage==='review')reviewRoomPost(s,'desk',r.id,r.pending.id,'once',now)
  }
  return !r.pending&&r.posts.length===6
 },
 teamMixed:s=>{
  if(!fixtures.localTeam(s))return false
  const r=s.rooms[0]
  roomAsk(s,'desk',r.id,r.version,'store','Check the CSV dates.',Date.now()-2000)
  agentPane(sessionById(s,'store')).log.push({cmd:'Private question',lines:['Private draft for tomorrow']})
  settleRooms(s,Date.now())
  return r.pending?.reason==='mixed'
 },
 teamNoTools:s=>{
  if(!fixtures.localTeam(s))return false
  sessionById(s,'store').noRoomTool=true
 },
 teamBusy:s=>{
  if(!fixtures.localTeam(s))return false
  s.tasks.find(t=>t.id===sessionById(s,'api').taskId).status='working'
 },
 teamYolo:s=>{
  if(!fixtures.localTeam(s))return false
  const review=sessionPermissionReview(s,'desk','store','sample-terminal')
  return !!review&&beginSessionPermission(s,'desk',review)&&enableSessionPermission(s,'desk',review)
 },
 teamRemote:s=>{
  for(const id of ['store','api'])sessionById(s,id).channelMode='checking'
  const task=s.tasks.find(t=>t.id==='api')
  task.status='ready'
  task.answer='The staging report covers 76ccf01. The export fix on 3bf18a2 is still unverified.'
  task.progress=null
  s.release.reportRevision='76ccf01'
  return saveRoom(s,'desk',{name:'release',topic:'Check the CSV export before confirming Friday',
   members:['store','api'],roles:{store:'Engineer',api:'Reviewer'}},'release')
 },
 teamPaired:s=>{
  for(const id of ['store','web'])sessionById(s,id).channelMode='checking'
  if(!saveRoom(s,'desk',{name:'release',topic:'Verify the CSV dates',members:['store','web'],roles:{store:'Engineer',web:'Designer'}},'release'))return false
  const r=s.rooms[0]
  roomAsk(s,'desk',r.id,r.version,'store','@Storefront Which dates did the local CSV test use?',Date.now()-1500)
  settleRooms(s,Date.now())
  return !r.pending
 },
 waitlist:s=>{s.plan.waitlisted=true},
 backup:s=>{
  setSync(s,'desk',true)
  s.routines.find(r=>r.id==='weekly').history=[]
 },
 outage:s=>setSync(s,'desk',true)&&planAction(s,'desk','outage'),
 sourceHistory:s=>{
  const ref=threadRef(s,'inbox','launch')
  postThread(s,'desk',ref,{id:'source-history',intent:'thread',account:'work',text:'Summarize Maya’s launch request',mailId:'launch'})
  s.threads[0].pinned=true
 },
 liveInterrupted:s=>{
  if(!s.call&&!startMeeting(s,agentView(s).events.find(e=>e.id==='standup'),'desk',Date.now()-24000))return false
  s.live.pc=false
  s.call.paused=Date.now()
  s.call.draft='Who owns the last check?'
 },
 liveComplete:s=>{
  library(s)
  s.localNotes['desk-standup']='Private reminder to check the export before the next call.'
 },
 temporaryHistory:s=>setPhoneGrant(s,'desk','pc','history',false),
 inboxSummaries:s=>setPhoneGrant(s,'desk','pc','inboxChat',false),
 noAI:s=>{s.liveAI=null},
 noGeni:s=>{s.assistants.pc.enabled=false},
 noProfile:s=>{s.profiles.find(p=>p.id==='work-codex').hidden=true},
 viewOnly:s=>setPhoneGrant(s,'desk','pc','terminal',false),
 noProject:s=>setPhoneGrant(s,'desk','pc','tasks',false),
 noAssistant:s=>setPhoneGrant(s,'desk','pc','geni',false),
 noInbox:s=>setPhoneGrant(s,'desk','pc','inbox',false),
 noCalendar:s=>setPhoneGrant(s,'desk','pc','calendar',false),
 noRequests:s=>setPhoneGrant(s,'desk','pc','brief',false),
 phoneOffline:s=>{s.live.phone=false},
 readOnly:s=>{s.prefs.shared.worker='Read only'},
 reader:s=>bind(s,'work',{mail:'reader'}),
 commandPending:s=>sampleCommand(s),
 commandDraft:s=>{
  s.drafts['desk:release:root']='Keep this question for later.'
  return sampleCommand(s)
 },
 commandLocalOnly:s=>sampleCommand(s,true),
 commandReadOnly:s=>setPhoneGrant(s,'desk','vps','terminal',false)&&sampleCommand(s),
 privateTask:s=>s.tasks.unshift({id:'phone-list',title:'Check the launch copy',prompt:'Review the new labels.',status:'todo',time:'now',host:'phone',account:'personal'}),
 overlapping:s=>{
  const question=s.tasks.find(t=>t.id==='review')
  s.tasks.push({...question,id:'review-mobile',title:'Check the mobile welcome screen',agent:'web-mobile'})
  s.sessions.push(newSession('web-mobile','Mobile welcome','pc','Codex','work','web','review-mobile','work-codex',s))
  s.tasks.push({id:'cleanup',title:'Clean up the web project',prompt:'Review unused assets in this folder.',account:'work',host:'pc',
   agent:'assets',status:'working',time:'3m',progress:'Comparing the list of draft assets…'})
  s.sessions.push(newSession('assets','Web assets','pc','Antigravity','work','web','cleanup','local-antigravity',s))
 },
 privateUsage:s=>{
  setPhoneGrant(s,'desk','pc','usage',false)
  return setPhoneGrant(s,'desk','pc','checks',true)
 },
 privateOffline:s=>{
  fixtures.privateTask(s)
  for(const h of ['pc','vps'])setPhoneGrant(s,'desk',h,'tasks',false)
 },
 checkLimit:s=>{
  for(let n=1;n<=11;n++)s.tasks.push({id:'review-'+n,account:'work',host:'pc',status:'todo',
   title:'Check checkout example '+n,prompt:'Review the small-screen layout in example '+n+'.',time:'now'})
 },
 checkMeeting:s=>startMeeting(s,agentView(s).events.find(e=>e.id==='standup'),'desk',Date.now()-24000),
 checkBusy:s=>{s.tasks.find(t=>t.id==='export').status='waiting'},
 noSchedule:s=>setPhoneGrant(s,'desk','vps','schedule',false),
 buildSchedule:s=>{
  s.routines.unshift({kind:'job',id:'build-schedule',version:1,host:'vps',zone:'UTC',creator:'desk',grant:'desktop',
   account:'work',title:'Review builds',project:'api-server',profile:'work-codex-remote',tool:'Codex',
   when:'Weekdays',cadence:'weekdays',next:'2026-09-18',at:'09:00',active:true,history:[]})
  s.jobInstructions={...s.jobInstructions,'build-schedule':'Review the most recent release build and flag test regressions.'}
 },
 offlineSchedule:s=>{fixtures.buildSchedule(s);s.live.vps=false},
 staleSchedule:s=>{fixtures.buildSchedule(s);s.checkAllowance={vps:{profile:'work-codex-remote',remaining:58,fresh:false}}},
 lowReserve:s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:9,fresh:true}}},
 staleUsage:s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:58,fresh:false}}},
 phoneChecks:s=>setPhoneGrant(s,'desk','pc','checks',true),
 noTasks:s=>{s.tasks=[];s.suggestions=[];s.routines=[];for(const x of s.sessions)delete x.taskId},
 noSessions:s=>{s.sessions=[];s.tasks=[];s.routines=[];s.suggestions=[]},
 noSources:s=>{s.bindings={work:{},personal:{}}},
 emptyInbox:s=>{for(const [id,items] of Object.entries(s.data))if(items.some(m=>m.subject))s.data[id]=[]},
 emptyCalendar:s=>{for(const [id,items] of Object.entries(s.data))if(items.some(e=>e.guests&&e.duration))s.data[id]=[]},
 prepared:s=>prepareBrief(s,'desk','standup'),
 sharedBrief:s=>{
  prepareBrief(s,'desk','standup')
  return shareBrief(s,'desk','standup',s.briefVersions.standup,'Review Friday’s release status with Leo.',briefStatus(s,'desk','standup').recipient)
 },
 standby:s=>{s.live.vps=false},
 reminderDue:s=>{
  s.replies.ship=['I’ll check and update you before your 3 PM call.']
  s.release.followUp=true
  s.previewTime=885
  s.clockOrigin-=330*60000
  if(!watchRelease(s,'desk'))return false
  s.live.vps=false
  return markDue(s)
 },
 lostMailbox:s=>{
  s.replies.ship=['I’ll check and update you before your 3 PM call.']
  s.release.followUp=true
  unbind(s,'work','mail')
 },
 releasePromise:s=>{
  fixtures.freeGuest(s)
  // A developer already replied, promised an update, and approved the
  // release task as a source for a private standup brief. No paid services.
  s.tasks=s.tasks.filter(t=>['export','api'].includes(t.id))
  s.sessions=s.sessions.filter(x=>['shell','store','api'].includes(x.id))
  s.tasks.find(t=>t.id==='export').status='done'
  Object.assign(s.tasks.find(t=>t.id==='api'),{status:'waiting',progress:null,answer:'The New York export failed on staging.'})
  for(const items of Object.values(s.data))for(const item of items)if(item.id!=='ship'&&item.priority)item.priority=false
  s.routines=[]
  s.suggestions=[]
  s.replies.ship=['I’ll check the export and update you before your 3 PM call.']
  Object.assign(s.release,{failed:true,followUp:true})
  s.sources.standup=['task-api']
  return prepareBrief(s,'desk','standup')
 },
 newRevision:s=>{
  const draft='Hi Maya,\n\n47 of 48 checks passed on staging. I’ll update you before your 3 PM call. Please hold off on confirming Friday.\n\nAlex'
  setReplyDraft(s,'ship',draft,s.release.version)
  s.release.version++
  s.release.revision='b61c0de'
  return watchRelease(s,'desk')&&finishRelease(s)
 },

 unpaired:s=>changeMembership(s,'desk','remove',s.membership.version),
 statusFailed:s=>{
  s.failedSourceCheck='work:mail'
  return applySourceCheck(s,'desk',reviewSourceCheck(s,'desk','work','mail'),'schedule')
 },
 statusSetup:s=>setPhoneGrant(s,'desk','pc','setupChecks',true),
 statusScheduled:s=>fixtures.statusSetup(s)&&applySourceCheck(s,'desk',reviewSourceCheck(s,'desk','work','mail'),'schedule'),
 statusDelegated:s=>{
  setPhoneGrant(s,'desk','pc','inboxChat',false)
  return fixtures.statusSetup(s)&&applySourceCheck(s,'phone',reviewSourceCheck(s,'phone','work','mail'),'schedule')
 },
 studioMissing:s=>{s.studioReady=false},
 fullMemory:s=>{s.assistants.pc.memories=Array.from({length:20},(_,i)=>'Example preference '+(i+1))},
 studio:s=>{s.prefs.shared.studio=true},
 studioMeeting:s=>{s.prefs.shared.studio=true;s.prefs.desk.studioMeetings=true},
 studioUnavailable:s=>{s.prefs.desk.studioMeetings=true;s.studioReady=false},
}
export function sampleState(mode,preview,layout,trial){
 const state=seed(mode==='setup'?'first':mode)
 // First launch is a local workspace. The paired-device examples and the
 // connected demo inbox must not populate its tasks or start scheduled work.
 if(mode==='setup'){
  state.plan=newPlan('free')
  fixtures.freeGuest(state)
  state.tasks=[]
  // Sample provider labels from this computer. They never choose a mailbox.
  for(const p of state.profiles)if(p.host==='pc'&&['Codex','Claude Code'].includes(p.tool))
   p.signIn={email:p.account==='work'?'alex@northstar.example':'alex@home.example'}
  state.sessions=state.sessions.filter(x=>x.id==='shell')
  state.earlier=[
   {id:'prior-checkout',location:'saved',host:'pc',tool:'Codex',profile:'work-codex',version:1,
    title:'Checkout layout',project:'storefront',account:'work',request:'Check the checkout page at phone width.',
    answer:'The order total wraps at 360 px. The button still fits. I haven’t changed any files.'},
   {id:'prior-search',location:'window',host:'pc',tool:'Claude Code',profile:'local-claude',version:1,
    title:'Search filters',project:'storefront',account:'work',request:'Check clearing a search.',
    answer:'The filter stays active after the search field is cleared.'}
  ]
  state.routines=[]
  state.suggestions=[]
  state.profiles=state.profiles.filter(p=>p.id!=='local-staging')
 }
 state.clockOrigin=Date.now()
 // Use the same schedule controls and history for the default example.
 const weekly=state.routines.find(r=>r.id==='weekly')
 if(weekly){
  Object.assign(weekly,{kind:'job',version:1,zone:jobZone(weekly.host),creator:'desk',grant:'desktop',
   project:'storefront',profile:weekly.host==='pc'?'work-codex':'work-codex-remote',tool:'Codex',
   when:'Weekly',cadence:'weekly',next:'2026-09-18',history:[{id:'release-summary',state:'Ready',scheduled:true,
    when:'2026-09-11 16:30',summary:'The checkout changes passed staging. Review the updated release notes before sharing.'}]})
  state.jobInstructions={[weekly.id]:weekly.title}
 }
 // The single-computer design opens on Free. Existing guided scenarios
 // that exercise paired devices or live answers use a sample Pro account.
 if(trial?.tier)state.plan=newPlan(trial.tier)
 if(!trial&&mode==='local'&&!['history','live','live-setup'].includes(preview)){
  state.plan=newPlan()
  fixtures.freeGuest(state)
 }
 if(!trial&&preview==='rooms'&&mode==='local')fixtures.teamHistory(state)
 if(preview==='history')library(state)
 if(preview==='checks'||mode==='local')extraTask(state)
 if(preview==='live-setup')state.liveAI=null
 if(preview==='live'&&layout!=='phone')startMeeting(state,agentView(state).events.find(e=>e.id==='standup'),'desk',Date.now()-24000)
 if(trial?.fixture){
  const configure=fixtures[trial.fixture]
  if(!configure||configure(state)===false)throw Error('Invalid case setup for '+trial.id)
 }
 return state
}

export function caseView(trial,device){
 if(!trial)return {}
 const phone=device==='phone'
 const view={...trial.view,...(phone?trial.phone:trial.desk)}
 const entry=trial.entry
 if(entry==='meeting-prep')view.calMode='agenda'
 const selected=trial.layout==='phone'?phone:!phone
 const dialog=!selected?undefined:trial.dialog||(trial.settings?{name:'settings',tab:trial.settings,host:trial.host||'pc'}:undefined)
 return {view,dialog,geni:trial.dock===device||trial.dock==='both'}
}
