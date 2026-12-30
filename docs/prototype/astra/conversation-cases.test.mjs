import test from 'node:test'
import assert from 'node:assert/strict'
import {appointments,scheduleDefaults,seed,setPhoneGrant} from './model.js'
import {agentView,bind,briefStatus,calendarVersion,connectionIssues,connectionOwner,execute,inspect,postThread,prepareBrief,repair,serviceAllowed,shareBrief,threadRef,unbind,validThread,writeReview} from './mcp.js'
import {clearConversation,clearTransient,conversation,conversationKey,conversationReview,geniAccess,historyShared,phoneAssistants,postToGeni,selectAssistant} from './host-geni.js'
import {elapsed,finishMeeting,meetingClock,meetingStartProblem,pauseMeeting,setMeetingAI,settleMeeting,startMeeting} from './live.js'
import {changeMembership,signIn} from './access.js'
import {areaContext,areaParticipants,areaReport,currentArea} from './account-scope.js'
import {routeText} from './intents.js'

const phone=s=>agentView(s,'phone')
const meeting=(s,id='standup')=>appointments(s).find(e=>e.id===id)
const deny=(s,permission,host='pc')=>assert.ok(setPhoneGrant(s,'desk',host,permission,false))
const route=(s,kind)=>inspect(s,'work',kind).version

test('Inbox and Calendar each coordinate one participant per authorized account',()=>{
 const s=seed('split'),view=agentView(s)
 const inbox=areaContext(s,'desk','inbox')
 const calendar=areaContext(s,'desk','meetings')
 assert.deepEqual(inbox.agents.map(a=>[a.account,a.inputs.map(r=>r.kind)]),[
  ['work',['mail','slack','jira']],['personal',['mail']]
 ])
 assert.deepEqual(calendar.agents.map(a=>[a.account,a.inputs.map(r=>r.kind)]),[
  ['work',['cal']],['personal',['cal']]
 ])
 assert.notEqual(inbox.key,calendar.key)
 assert.equal(areaContext(s,'desk','tasks'),null)
 assert.equal(areaContext(s,'desk','meetings','work','mail'),null)
 assert.deepEqual(areaParticipants(inbox,'personal','jira'),[])
 assert.deepEqual(areaReport(view,inbox).messages,view.inbox)
 assert.deepEqual(areaReport(view,inbox).events,[])
 assert.deepEqual(areaReport(view,calendar).events,view.events)
 assert.deepEqual(areaReport(view,calendar).messages,[])
 assert.deepEqual(areaReport(view,inbox,'work','slack').messages.map(x=>x.id),['chat-launch'])
 assert.equal(s.threads.length,0)
 assert.equal(s.sessions.length,5)
 assert.equal(routeText('What needs a reply in Work and Personal?','inbox').account,undefined)
 assert.equal(routeText('Find 30 minutes of free time across both calendars','meetings').intent,'free')
})

test('area history and clearing stay separate from main chat, filtered questions and item contexts',()=>{
 const s=seed(),now=Date.now()
 const inbox=areaContext(s,'desk','inbox'),work=areaContext(s,'desk','inbox','work')
 const calendar=areaContext(s,'desk','meetings')
 const history=area=>conversation(s,'desk',now,area).map(t=>t.id)
 for(const [id,area] of [['main',null],['inbox',inbox],['work',work],['calendar',calendar]]){
  assert.ok(postToGeni(s,'desk','pc',{id,text:'Priorities',area},now))
  assert.deepEqual(history(area),[id])
 }
 assert.equal(postToGeni(s,'desk','pc',{id:'invalid',text:'Wrong context',area:inbox,mailId:'ship'}),false)
 const key=conversationKey(s,'desk','pc',inbox)
 assert.equal(postToGeni(s,'desk','pc',{id:'wrong',text:'Late result',area:calendar},now,key),false)
 const review=conversationReview(s,'desk',now,inbox)
 assert.equal(clearConversation(s,'desk','pc',review,now,calendar),false)
 assert.ok(clearConversation(s,'desk','pc',review,now,inbox))
 assert.deepEqual(history(inbox),[])
 assert.deepEqual(history(calendar),['calendar'])
 assert.deepEqual(history(work),['work'])
 assert.deepEqual(history(null),['main'])
 assert.equal(s.threads.length,0)
})

test('account replacement, revoked access and summary-only grants cannot recover older area questions',()=>{
 const s=seed(),inbox=areaContext(s,'desk','inbox'),calendar=areaContext(s,'desk','meetings')
 const question={id:'one',area:inbox,text:'Which threads need me?'}
 assert.ok(postToGeni(s,'desk','pc',question))
 assert.equal(phone(s).assistants.pc.turns.length,1)
 deny(s,'inboxChat')
 const summary=areaContext(s,'phone','inbox')
 assert.ok(summary.agents.every(a=>a.inputs.every(i=>i.summaryOnly)))
 assert.equal(phone(s).assistants.pc.turns.length,0)
 assert.ok(areaReport(phone(s),summary).messages.every(m=>m.summaryOnly&&!m.body))
 deny(s,'inbox')
 assert.equal(areaContext(s,'phone','inbox').agents.length,0)
 assert.ok(currentArea(s,'phone',calendar))
 assert.ok(bind(s,'work',{mail:'planner'}))
 assert.equal(currentArea(s,'desk',inbox),false)
 assert.equal(postToGeni(s,'desk','pc',{...question,id:'late'}),false)
 assert.deepEqual(conversation(s,'desk',Date.now(),inbox),[])
 assert.ok(currentArea(s,'desk',calendar))
})

test('unavailable accounts and failed checks produce partial results without a new agent',()=>{
 const s=seed('expired'),calendar=areaContext(s,'desk','meetings')
 const report=areaReport(agentView(s),calendar)
 assert.deepEqual(report.notices,[{account:'work',kind:'cal',stale:false}])
 assert.ok(report.events.length&&report.events.every(e=>e.account==='personal'))
 s.sourceChecks={'work:mail':{binding:route(s,'mail'),last:{failed:true}}}
 const result=areaReport(agentView(s),areaContext(s,'desk','inbox'))
 assert.deepEqual(result.notices,[{account:'work',kind:'mail',stale:true}])
 assert.ok(result.messages.some(m=>m.id==='ship'))
 assert.equal(s.threads.length,0)
})

test('clearing a temporary Inbox conversation preserves the temporary Calendar conversation',()=>{
 const s=seed(),now=Date.now()
 deny(s,'history')
 const inbox=areaContext(s,'phone','inbox'),calendar=areaContext(s,'phone','meetings')
 assert.ok(postToGeni(s,'phone','pc',{id:'a',text:'Inbox',area:inbox},now))
 assert.ok(postToGeni(s,'phone','pc',{id:'b',text:'Plan',area:calendar},now))
 assert.ok(clearConversation(s,'phone','pc',conversationReview(s,'phone',now,inbox),now,inbox))
 assert.equal(conversation(s,'phone',now,calendar).length,1)
 assert.equal(conversation(s,'desk',now,calendar).length,0)
 assert.equal(conversation(s,'phone',now+20*60*1000,calendar).length,0)
})

test('normal Geni, inbox conversations and prepared briefs work without live AI',()=>{
 const s=seed()
 assert.ok(setMeetingAI(s,'desk',false))
 const sessionCount=s.sessions.length
 assert.ok(postToGeni(s,'phone','pc',{id:'q',text:'Show my tasks'}))
 const inbox=phone(s).inbox
 assert.ok(inbox.length)
 assert.equal(s.threads.length,0)
 for(const mailId of ['metrics','chat-launch','bug-218']){
  const ref=threadRef(s,'inbox',mailId)
  const question={id:'draft',account:'work',mailId,text:'Suggest a response'}
  assert.ok(postThread(s,'phone',ref,question))
  assert.equal(postThread(s,'desk',ref,question),false)
 }
 // The sample email and calendar event share an id. Their contexts cannot.
 assert.ok(prepareBrief(s,'desk','metrics'))
 assert.equal(s.threads.length,4)
 assert.equal(phone(s).threads.length,3)
 assert.equal(s.sessions.length,sessionCount)
 assert.deepEqual(conversation(s,'desk').map(t=>t.id),['q'])
 assert.match(meetingStartProblem(s,meeting(s),'desk'),/Connect a live AI/)
})

test('each service follows its own authorized computer, independently of terminal access',()=>{
 const s=seed()
 assert.ok(bind(s,'work',{cal:'planner'}))
 deny(s,'tasks')
 assert.ok(phone(s).access.work.mail)
 assert.equal(serviceAllowed(s,'phone','pc','yolo'),false)
 deny(s,'inbox')
 assert.deepEqual(phone(s).inbox,[])
 assert.ok(phone(s).access.work.cal)
 assert.ok(phone(s).access.personal.cal)
 deny(s,'calendar')
 assert.ok(phone(s).access.work.cal)
 assert.equal(phone(s).access.personal.cal,null)
 assert.equal(s.grants.pc.brief,false)
 assert.ok(prepareBrief(s,'phone','standup'))
 assert.equal(prepareBrief(s,'phone','lunch'),false)
 deny(s,'calendar','vps')
 assert.deepEqual(phone(s).events,[])
 assert.equal(prepareBrief(s,'phone','standup'),false)
 assert.ok(agentView(s).inbox.length)
 assert.ok(agentView(s).events.length)
})

test('phones may review shared tools, never change their credentials or assignments',()=>{
 const s=seed('expired')
 const previous=structuredClone(s.bindings)
 for(const model of [s,phone(s)]){
  assert.equal(bind(model,'work',{mail:'planner'},'phone'),false)
  assert.equal(unbind(model,'work','mail','phone'),false)
  assert.equal(repair(model,'work','cal','planner','phone'),false)
 }
 assert.equal(bind(phone(s),'work',{mail:'planner'}),false)
 assert.equal(repair(phone(s),'work','cal','planner'),false)
 assert.deepEqual(s.bindings,previous)
 assert.equal(inspect(s,'work','cal').issue,'expired')
 assert.ok(repair(s,'work','cal','planner','desk',connectionOwner(s,inspect(s,'work','cal'))))
 assert.ok(phone(s).access.work.cal)
})

test('revoking Inbox removes its drafts, history, dismissed suggestions and sent activity',()=>{
 const s=seed()
 assert.ok(postThread(s,'phone',threadRef(s,'inbox','copy'),{id:'help',account:'work',mailId:'copy',text:'Draft a reply'}))
 const req={device:'phone',account:'work',kind:'mail',action:'send',version:route(s,'mail'),mailId:'copy',review:writeReview(phone(s),'phone','work','mail','copy'),item:{id:'one',text:'Approved',account:'work'}}
 assert.ok(execute(s,req))
 assert.equal(execute(s,req),false)
 s.drafts.copy='Another draft'
 s.applied.welcome='dismissed'
 s.drafts['desk:task:export']='Desktop draft'
 s.drafts['phone:task:export']='Phone draft'
 assert.equal(phone(s).threads.length,1)
 deny(s,'inbox')
 const view=phone(s)
 for(const name of ['inbox','sent','threads','agentRuns','suggestions'])assert.deepEqual(view[name],[])
 for(const name of ['handled','seen','snoozed','replies','applied'])assert.deepEqual(view[name],{})
 assert.equal(view.drafts.copy,undefined)
 assert.equal(view.drafts['desk:task:export'],undefined)
 assert.equal(view.drafts['phone:task:export'],'Phone draft')
 assert.equal(execute(s,{...req,item:{...req.item,id:'two'}}),false)
 assert.equal(s.sent.length,1)
 assert.equal(s.drafts.copy,'Another draft')
 assert.equal(agentView(s).replies.copy[0],'Approved')
})

test('a saved meeting request cannot read the owner’s prep conversation or sources',()=>{
 const s=seed()
 s.sources.standup=['private source']
 const ref=threadRef(s,'meetings','standup')
 const q={id:'question',eventId:'standup',account:'work',text:'Private question'}
 assert.ok(prepareBrief(s,'phone','standup'))
 assert.equal(validThread(s,'phone',ref),false)
 assert.equal(postThread(s,'phone',ref,q),false)
 assert.ok(postThread(s,'desk',ref,q))
 const view=phone(s)
 assert.equal(threadRef(view,'meetings','standup'),null)
 assert.deepEqual(view.threads,[])
 assert.deepEqual(view.sources,{})
 const status=briefStatus(view,'phone','standup')
 assert.equal(status.ready,true)
 assert.equal(status.shared,'')
 assert.equal(shareBrief(s,'phone','standup',status.version,'A private answer',status.recipient),false)
 assert.equal(shareBrief(s,'desk','standup',status.version,'  ',status.recipient),false)
 assert.ok(shareBrief(s,'desk','standup',status.version,'Reviewed excerpt',status.recipient))
 s.sources.standup.push('Another private source')
 deny(s,'brief')
 assert.equal(prepareBrief(s,'phone','standup'),false)
 assert.equal(briefStatus(phone(s),'phone','standup').shared,'Reviewed excerpt')
 assert.ok(shareBrief(s,'desk','standup',status.version,null))
 assert.equal(briefStatus(phone(s),'phone','standup').shared,'')
})

test('fresh prep, a changed account route and a revoked calendar invalidate shared excerpts',()=>{
 const s=seed()
 const share=()=>{
  const {version,recipient}=briefStatus(s,'desk','standup')
  assert.ok(shareBrief(s,'desk','standup',version,'Reviewed',recipient))
  return version
 }
 assert.ok(prepareBrief(s,'desk','standup'))
 const stale=share()
 assert.ok(prepareBrief(s,'phone','standup'))
 assert.equal(shareBrief(s,'desk','standup',stale,'Outdated review'),false)
 assert.deepEqual(phone(s).sharedBriefs,{})
 assert.equal(s.threads.length,1)
 share()
 assert.ok(bind(s,'work',{cal:'planner'}))
 assert.equal(briefStatus(s,'desk','standup').ready,false)
 assert.deepEqual(phone(s).sharedBriefs,{})
 assert.ok(prepareBrief(s,'desk','standup'))
 share()
 deny(s,'calendar','vps')
 assert.deepEqual(phone(s).sharedBriefs,{})
 assert.equal(briefStatus(s,'phone','standup').allowed,false)
})

test('the last approval rechecks the invitation, calendar conflicts and original email',()=>{
 const s=seed()
 const existing=meeting(s)
 const update={kind:'cal',account:'work',device:'desk',version:route(s,'cal'),action:'update',
  original:calendarVersion(existing),item:{...existing,title:'Updated standup'}}
 assert.ok(prepareBrief(s,'desk','standup'))
 assert.ok(startMeeting(s,existing,'desk',0))
 assert.equal(execute(s,update),false)
 assert.ok(finishMeeting(s,'desk',10000))
 assert.ok(execute(s,update))
 assert.equal(briefStatus(s,'desk','standup').ready,false)
 assert.equal(execute(s,{...update,item:{...existing,title:'Stale edit'}}),false)
 assert.equal(meeting(s).title,'Updated standup')
 const item={...scheduleDefaults(phone(s).inbox.find(m=>m.id==='launch')),id:'invite',invited:true}
 const request={kind:'cal',account:'work',device:'phone',version:route(s,'cal'),action:'create',item,review:writeReview(phone(s),'phone','work','cal','launch')}
 for(const changes of [{at:900},{duration:60},{at:300},{duration:0},{title:'  '}])
  assert.equal(execute(s,{...request,item:{...item,...changes}}),false)
 deny(s,'inbox')
 assert.equal(execute(s,request),false)
 const desktop={...request,device:'desk',review:writeReview(s,'desk','work','cal','launch')}
 assert.ok(execute(s,desktop))
 assert.equal(execute(s,{...desktop,item:{...item,id:'copy',at:960}}),false)
 assert.equal(appointments(s).filter(e=>e.source==='launch').length,1)
})

test('abandoned shares, unknown devices and hidden CLI profiles cannot send approved actions',()=>{
 for(const revoke of [
  s=>{s.live.phone=false},
  s=>{s.prefs.shared.signedIn=false},
  s=>{s.live.pc=false},
  s=>{s.profiles.find(p=>p.id==='work-codex').hidden=true},
  s=>{s.agents.find(a=>a.id==='office').project='another-project'},
  s=>{s.agents.find(a=>a.id==='office').tools.mail=null},
  s=>{deny(s,'inbox')}
 ]){
  const s=seed()
  const ref=threadRef(s,'inbox','ship')
  const request={device:'phone',kind:'mail',account:'work',version:route(s,'mail'),action:'send',mailId:'ship',review:writeReview(phone(s),'phone','work','mail','ship'),item:{id:'new',text:'Reviewed',account:'work'}}
  assert.equal(execute(s,{...request,device:'unknown'}),false)
  assert.equal(execute(s,{...request,item:{...request.item,text:'  '}}),false)
  revoke(s)
  assert.equal(validThread(s,'phone',ref),false)
  assert.equal(execute(s,request),false)
  assert.equal(phone(s).access.work.mail,null)
  assert.deepEqual(s.agentRuns,[])
 }
})

test('reassigning a calendar or changing an invitation closes pending live review',()=>{
 const s=seed()
 const old=meeting(s)
 assert.equal(startMeeting(s,old,'phone',0),false)
 assert.ok(bind(s,'work',{cal:'planner'}))
 assert.match(meetingStartProblem(s,old,'desk'),/changed/)
 const fresh=meeting(s)
 assert.equal(startMeeting(s,{...fresh,title:'Edited'},'desk',0),false)
 assert.ok(startMeeting(s,fresh,'desk',0))
 assert.equal(startMeeting(s,meeting(s,'sync'),'desk',2),false)
 assert.ok(finishMeeting(s,'desk',9000))
 assert.equal(startMeeting(s,fresh,'desk',10000),false)
})

test('interrupted live support freezes until explicitly resumed and publishes only a recap',()=>{
 const s=seed()
 assert.ok(startMeeting(s,meeting(s),'desk',0))
 s.call.questions.push({text:'Private question',reply:'Private answer'})
 s.call.draft='Private input'
 s.localNotes['desk-standup']='Private note'
 assert.deepEqual(phone(s).call,{device:'desk',id:'standup'})
 assert.equal(setMeetingAI(s,'desk',false),false)
 assert.equal(finishMeeting(s,'phone',4000),false)
 s.live.pc=false
 assert.ok(settleMeeting(s,5000))
 assert.equal(elapsed(s.call,30000),5)
 assert.equal(pauseMeeting(s,'desk',30000),false)
 assert.equal(phone(s).call,null)
 assert.equal(phone(s).checksDeferred,true)
 s.live.pc=true
 assert.equal(settleMeeting(s,40000),false)
 assert.equal(elapsed(s.call,40000),5)
 assert.ok(pauseMeeting(s,'desk',41000))
 assert.equal(s.call.draft,'Private input')
 assert.ok(finishMeeting(s,'desk',45000))
 assert.equal(s.recaps.standup.seconds,9)
 assert.equal(s.meetingHistory[0].questions.length,1)
 const view=phone(s)
 assert.ok(view.recaps.standup.summary)
 assert.equal(view.liveAI,null)
 assert.deepEqual(view.localNotes,{})
 assert.deepEqual(view.meetingHistory,[])
 assert.equal(view.checksDeferred,false)
 assert.equal(JSON.stringify(view).includes('Private question'),false)
 deny(s,'calendar')
 assert.deepEqual(phone(s).recaps,{})
 assert.ok(!phone(s).suggestions.some(t=>t.meeting==='standup'))
})

test('an unscheduled desktop call never adds an invitation or private phone transcript',()=>{
 const s=seed('setup')
 const call={id:'adhoc',title:'Unscheduled meeting',account:'work',guests:[],adhoc:true}
 assert.ok(setMeetingAI(s,'desk',true))
 assert.ok(startMeeting(s,call,'desk',1000))
 assert.equal(phone(s).call,null)
 assert.ok(finishMeeting(s,'desk',11000))
 assert.deepEqual(appointments(s),[])
 assert.ok(s.recaps.adhoc)
 assert.deepEqual(phone(s).recaps,{})
})

test('the phone loses the linked turn when a project or Geni grant is withdrawn',()=>{
 const s=seed()
 const turn={id:'one',agentId:'store',text:'How is this session doing?'}
 assert.ok(postToGeni(s,'phone','pc',turn))
 assert.equal(postToGeni(s,'phone','pc',turn),false)
 assert.equal(conversation(phone(s),'phone').length,1)
 deny(s,'tasks')
 assert.deepEqual(conversation(phone(s),'phone'),[])
 assert.deepEqual(phone(s).assistants.pc.turns,[])
 assert.equal(postToGeni(s,'phone','pc',{...turn,id:'another'}),false)
 assert.ok(postToGeni(s,'phone','pc',{id:'two',text:'Show my calendar'}))
 deny(s,'geni')
 assert.equal(geniAccess(s,'phone'),'denied')
 assert.deepEqual(conversation(phone(s),'phone'),[])
 assert.equal(conversation(s,'desk').length,2)
 assert.ok(phone(s).access.work.cal)
})

test('temporary phone context has six exchanges and expires twenty minutes from the last answer',()=>{
 const s=seed()
 const lifetime=20*60*1000
 assert.ok(postToGeni(s,'desk','pc',{id:'saved',text:'Keep on desktop'}))
 deny(s,'history')
 assert.equal(historyShared(s,'phone'),false)
 assert.deepEqual(conversation(s,'phone'),[])
 for(let i=1;i<=8;i++)assert.ok(postToGeni(s,'phone','pc',{id:String(i),text:'Phone question '+i},1000*i))
 assert.equal(postToGeni(s,'phone','pc',{id:'8',text:'Duplicate'},20000),false)
 const ids=now=>conversation(s,'phone',now).map(turn=>turn.id)
 assert.deepEqual(ids(lifetime+7999),['3','4','5','6','7','8'])
 const projected=phoneAssistants(s,10000)
 assert.deepEqual(projected.pc.turns,[])
 assert.deepEqual(projected.pc.history,{})
 assert.equal(projected.pc.transient.turns.length,6)
 assert.equal(JSON.stringify(projected).includes('Keep on desktop'),false)
 assert.deepEqual(ids(lifetime+8000),[])
 clearTransient(s,lifetime+8000)
 assert.equal(s.assistants.pc.transient,undefined)
 assert.deepEqual(conversation(s,'desk').map(turn=>turn.id),['saved'])
})

test('temporary conversations are scoped to the authorized host, connection and CLI',()=>{
 const s=seed()
 for(const host of ['pc','vps'])deny(s,'history',host)
 assert.ok(postToGeni(s,'phone','pc',{id:'pc',text:'Private PC context'}))
 s.prefs.phone.geniHost='vps'
 assert.deepEqual(conversation(phone(s),'phone'),[])
 assert.ok(postToGeni(s,'phone','vps',{id:'vps',text:'Private Remote PC context'}))
 assert.equal(phone(s).assistants.pc.transient,undefined)
 s.prefs.phone.geniHost='pc'
 assert.deepEqual(conversation(phone(s),'phone').map(t=>t.id),['pc'])
 const old=conversationKey(s,'phone')
 assert.ok(selectAssistant(s,'pc','personal-codex'))
 assert.deepEqual(conversation(phone(s),'phone'),[])
 assert.equal(postToGeni(s,'phone','pc',{id:'stale',text:'For a different profile'},Date.now(),old),false)
 assert.ok(selectAssistant(s,'pc','work-codex'))
 assert.deepEqual(conversation(phone(s),'phone'),[])
 s.prefs.phone.geniHost='vps'
 assert.deepEqual(conversation(phone(s),'phone').map(t=>t.id),['vps'])
 s.profiles.find(p=>p.id==='work-claude').account='personal'
 clearTransient(s)
 assert.equal(s.assistants.vps.transient,undefined)
 assert.deepEqual(conversation(phone(s),'phone'),[])
})

test('a change in host, membership or history access discards the temporary context',()=>{
 for(const loseAccess of [
  s=>setPhoneGrant(s,'desk','pc','history',true),
  s=>deny(s,'geni'),
  s=>signIn(s,'desk',false),
  s=>changeMembership(s,'desk','remove',s.membership.version),
  s=>{s.live.pc=false},
  s=>{s.live.phone=false},
  s=>{s.assistants.pc.enabled=false},
  s=>{s.profiles.find(p=>p.id==='work-codex').hidden=true}
 ]){
  const s=seed()
  deny(s,'history')
  assert.ok(postToGeni(s,'phone','pc',{id:'private',text:'Discard on loss of access'}))
  assert.equal(conversation(s,'phone').length,1)
  loseAccess(s)
  clearTransient(s)
  assert.equal(s.assistants.pc.transient,undefined)
  assert.deepEqual(conversation(s,'phone'),[])
  assert.deepEqual(conversation(s,'desk'),[])
 }
})

test('clearing phone history requires a current review and preserves restricted project turns',()=>{
 const s=seed()
 assert.ok(postToGeni(s,'desk','pc',{id:'project',agentId:'api',text:'Remote PC output'}))
 assert.ok(postToGeni(s,'desk','pc',{id:'shared',text:'Public question'}))
 const prior=conversationReview(phone(s),'phone')
 deny(s,'tasks','vps')
 assert.equal(clearConversation(s,'phone','pc',prior),false)
 const review=conversationReview(phone(s),'phone')
 assert.equal(clearConversation(s,'phone','vps',review),false)
 assert.ok(clearConversation(s,'phone','pc',review))
 assert.deepEqual(conversation(s,'desk').map(t=>t.id),['project'])
 deny(s,'history')
 assert.ok(postToGeni(s,'phone','pc',{id:'temporary',text:'A recent turn'}))
 const temporary=conversationReview(phone(s),'phone')
 assert.ok(clearConversation(s,'phone','pc',temporary))
 assert.deepEqual(conversation(s,'phone'),[])
 assert.deepEqual(conversation(s,'desk').map(t=>t.id),['project'])
 assert.ok(setPhoneGrant(s,'desk','pc','history',true))
 assert.equal(clearConversation(s,'phone','pc',temporary),false)
 assert.deepEqual(conversation(s,'desk').map(t=>t.id),['project'])
})

test('an interrupted wall clock never rewinds live support or fakes a completed meeting',()=>{
 const s=seed()
 assert.ok(startMeeting(s,meeting(s),'desk',900000))
 let clock=meetingClock(s.call,924000)
 assert.equal(elapsed(s.call,clock.at),24)
 assert.equal(finishMeeting(s,'desk',1000),false)
 assert.deepEqual(s.recaps,{})
 clock=meetingClock(s.call,1000,clock)
 assert.equal(elapsed(s.call,clock.at),24)
 assert.ok(pauseMeeting(s,'desk',clock.at))
 clock=meetingClock(s.call,21000,clock)
 assert.ok(pauseMeeting(s,'desk',clock.at))
 clock=meetingClock(s.call,24000,clock)
 assert.equal(elapsed(s.call,clock.at),27)
 assert.equal(finishMeeting(s,'desk',NaN),false)
 assert.ok(finishMeeting(s,'desk',clock.at))
 assert.equal(s.recaps.standup.seconds,27)
 assert.equal(s.meetingHistory.length,1)
})

test('sharing only Inbox summaries omits private fields, chats, sent activity and scheduling actions',()=>{
 const s=seed()
 const ref=threadRef(s,'inbox','launch')
 assert.ok(postThread(s,'desk',ref,{id:'private',text:'Private mail turn',account:'work',mailId:'launch'}))
 s.drafts.launch='Hidden draft'
 s.replies.launch=['Hidden answer']
 s.sent.push({account:'work',text:'Hidden sent mail'})
 s.release.draftBase='Hidden release draft'
 s.routines.push({id:'brief-work',account:'work',title:'Morning brief'})
 deny(s,'inboxChat')
 const view=phone(s)
 assert.ok(serviceAllowed(s,'phone','pc','inbox'))
 assert.equal(serviceAllowed(s,'phone','pc','inboxChat'),false)
 assert.ok(view.inbox.length)
 for(const m of view.inbox){
  assert.ok(m.summaryOnly&&m.subject&&m.summary)
  assert.equal(m.preview,m.summary)
  for(const field of ['draft','body','guests'])assert.equal(m[field],undefined)
  assert.equal(threadRef(view,'inbox',m.id),null)
 }
 assert.ok(Object.values(view.data).flat().filter(m=>m.subject).every(m=>m.summaryOnly&&!m.body&&!m.draft))
 assert.equal(Object.keys(view.drafts).length,0)
 assert.deepEqual(view.replies,{})
 assert.deepEqual(view.sent,[])
 assert.equal(view.release.draftBase,undefined)
 assert.deepEqual(view.threads,[])
 assert.deepEqual(view.suggestions,[])
 assert.ok(!view.routines.some(row=>row.id==='brief-work'))
 assert.equal(writeReview(view,'phone','work','mail'),null)
 assert.equal(writeReview(view,'phone','work','cal','launch'),null)
 assert.equal(validThread(s,'phone',ref),false)
 assert.ok(agentView(s).inbox.find(m=>m.id==='launch').body.length)
})

test('a newly paired phone sees no hidden connections, issues, jobs or source metadata',()=>{
 const s=seed('expired')
 s.sourceChecks={'work:mail':{last:'09:20'},'personal:cal':{last:'08:30'}}
 for(const action of ['remove','invite','approve'])assert.ok(changeMembership(s,'desk',action,s.membership.version))
 const view=phone(s)
 assert.deepEqual(view.bindings,{work:{},personal:{}})
 assert.deepEqual(view.agents,[])
 assert.deepEqual(view.data,{})
 assert.deepEqual(view.sourceChecks,{})
 assert.deepEqual(connectionIssues(view),[])
 for(const field of ['inbox','events','threads','suggestions','routines','agentRuns'])assert.deepEqual(view[field],[])
 assert.equal(serviceAllowed(s,'phone','pc','inboxChat'),false)
 assert.equal(setPhoneGrant(s,'desk','pc','inboxChat',true),false)
 assert.ok(setPhoneGrant(s,'desk','pc','inbox',true))
 assert.ok(phone(s).inbox.every(m=>m.summaryOnly))
 assert.deepEqual(Object.keys(phone(s).sourceChecks),['work:mail'])
})

test('phone mail, compose, Slack and Jira reviews are invalid after access returns',()=>{
 for(const [kind,mailId,action,channel] of [
  ['mail','launch','send'],['mail',undefined,'send'],['slack','chat-launch','post','#launch'],['jira','bug-218','comment','WEB-218']
 ]){
  const s=seed()
  const review=()=>writeReview(phone(s),'phone','work',kind,mailId)
  const request={device:'phone',kind,mailId,account:'work',action,version:route(s,kind),review:review(),item:{id:'sample',account:'work',channel,text:'Approved'}}
  assert.ok(request.review)
  assert.equal(execute(s,{...request,review:undefined}),false)
  deny(s,'inboxChat')
  assert.equal(execute(s,request),false)
  assert.ok(setPhoneGrant(s,'desk','pc','inboxChat',true))
  assert.notEqual(review(),request.review)
  assert.equal(execute(s,request),false)
  assert.deepEqual(s.agentRuns,[])
  assert.ok(execute(s,{...request,review:review()}))
 }
})

test('calendar review follows its own grant and any linked message grant through restoration',()=>{
 for(const permission of ['calendar','inboxChat','membership']){
  const s=seed()
  assert.ok(bind(s,'work',{cal:'planner'}))
  const item={...scheduleDefaults(phone(s).mail.find(m=>m.id==='launch')),id:'invite',invited:true}
  const review=()=>writeReview(phone(s),'phone','work','cal','launch')
  const request={kind:'cal',account:'work',device:'phone',action:'create',version:route(s,'cal'),item,review:review()}
  if(permission==='membership'){
   assert.ok(signIn(s,'desk',false))
   assert.ok(signIn(s,'desk',true))
  }else{
   const host=permission==='calendar'?'vps':'pc'
   deny(s,permission,host)
   assert.ok(setPhoneGrant(s,'desk',host,permission,true))
  }
  assert.notEqual(review(),request.review)
  assert.equal(execute(s,request),false)
  assert.equal(meeting(s,'invite'),undefined)
  assert.ok(execute(s,{...request,review:review()}))
 }
})

test('restoring calendar access never republishes a shared excerpt or accepts an older recipient review',()=>{
 const s=seed()
 assert.ok(prepareBrief(s,'desk','standup'))
 const status=()=>briefStatus(s,'desk','standup')
 const {version,recipient}=status()
 assert.equal(shareBrief(s,'desk','standup',version,'Missing recipient'),false)
 assert.ok(shareBrief(s,'desk','standup',version,'Initial',recipient))
 deny(s,'calendar')
 assert.ok(setPhoneGrant(s,'desk','pc','calendar',true))
 assert.notEqual(status().recipient,recipient)
 assert.equal(briefStatus(phone(s),'phone','standup').shared,'')
 assert.equal(shareBrief(s,'desk','standup',version,'Stale',recipient),false)
 assert.ok(shareBrief(s,'desk','standup',version,'Reviewed again',status().recipient))
})
