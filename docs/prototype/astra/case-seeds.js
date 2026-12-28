// All trials get a new copy of the same model used by Design. Fixtures only
// establish the starting condition. The normal UI still performs each action.
import {seed,agentPane,setPhoneGrant,newSession} from './model.js'
import {agentView,bind,threadRef,prepareBrief,postThread,shareBrief,briefStatus} from './mcp.js'
import {startMeeting,finishMeeting} from './live.js'
import {sampleCommand,sessionById} from './session-state.js'
import {saveRoom,roomAsk,settleRooms,reviewRoomPost} from './team-chat.js'
import {sessionPermissionReview,beginSessionPermission,enableSessionPermission} from './session-permission.js'
import {applySourceCheck,reviewSourceCheck} from './check-status.js'
import {changeMembership,planAction,signIn} from './access.js'
import {newPlan,setSync} from './plans.js'
import {jobZone} from './scheduled-job.js'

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
export const fixtures={
 codexMail:s=>{
  const email=structuredClone(s.agents.find(a=>a.id==='home').tools.mail)
  s.agents.push({id:'personal-email',profile:'personal-codex',host:'pc',project:'experiments',name:'Codex',tools:{mail:email}})
  if(!bind(s,'personal',{mail:'personal-email'}))return false
  s.bindings.work={cal:s.bindings.work.cal}
  email.issue='missing'
  email.appOnly=true
  // Two connected Gmail links. No choice inferred from list order.
  email.links=[
   {id:'secondary',address:'alex.team@example.net',source:email.source,items:[]},
   {id:'primary',address:'alex.m@example.net',source:email.source}
  ]
 },
 emailAccess:s=>{
  s.bindings.work={cal:s.bindings.work.cal}
  s.agents.find(a=>a.id==='home').tools.mail.issue='expired'
 },
 partialMail:s=>{s.agents.find(a=>a.id==='home').tools.mail.issue='missing'},
 calendarAccess:s=>{s.agents.find(a=>a.id==='home').tools.cal.issue='expired'},
 freeGuest:s=>{s.liveAI=null;signIn(s,'desk',false)},
 directTeam:s=>{
  fixtures.freeGuest(s)
  const task=s.tasks.find(t=>t.id===sessionById(s,'api').taskId)
  task.status='ready'
  task.progress='A staging report is available for an earlier build.'
 },
 localTeam:s=>{
  fixtures.directTeam(s)
  const x=newSession('planner','Product','pc','Claude Code','work','storefront',undefined,'local-claude',s)
  s.sessions.push(x)
  saveRoom(s,'desk',{name:'website',topic:'Landing page copy',members:['store'],roles:{store:'Reviewer'}},[],'website')
  return saveRoom(s,'desk',{name:'release',topic:'Check the CSV export and staging results before Maya’s call',
   members:['planner','store','api'],roles:{planner:'Product manager',store:'Engineer',api:'Reviewer'},reply:'planner'},[],'release')
 },
 teamHistory:(s,choice='once')=>{
  if(!fixtures.localTeam(s))return false
  const r=s.rooms[0],time=Date.now()-10000
  roomAsk(s,'desk',r.id,r.version,'planner','Compare the local CSV result with staging before Maya’s call.',time)
  for(let n=1;n<=8&&r.pending;n++){
   const now=time+n*1000
   settleRooms(s,now)
   if(r.pending?.stage==='review')reviewRoomPost(s,'desk',r.id,r.pending.id,choice,now)
  }
  return !r.pending&&r.posts.length===6
 },
 teamTrusted:s=>fixtures.teamHistory(s,'goal'),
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
 teamPaired:s=>{
  if(!saveRoom(s,'desk',{name:'release',topic:'Verify the CSV dates',members:['store','web'],roles:{store:'Engineer',web:'Designer'}},[],'release'))return false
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
 const state=seed(!trial&&mode==='setup'?'first':mode)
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
 if(!trial&&['local','setup'].includes(mode)&&!['history','live','live-setup'].includes(preview)){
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
