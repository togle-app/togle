import {test} from 'node:test'
import assert from 'node:assert/strict'
import {fixtures} from './case-seeds.js'
import {agentView} from './mcp.js'
import {forkOriginal,historyEvents,sessionEntries,forkTerminal,forkTitle} from './session-state.js'
import {seed,agentPane,roomInFlight,mailboxAddress} from './model.js'
import {commandForWork} from './delegation.js'
import {teamRequest,teamDestination,teamWork,cleanGoal,proposeRoster,existingTeam,createTeam} from './team-entry.js'
import {modelFor,modelPlan} from './team-models.js'
import {closeForUpdate,resumeOffer} from './session-recovery.js'
import {continueTeamRecipient,roomNeedsPickup,sampleRoomPickup} from './team-chat.js'
import {saveRoom,deleteRoom,roomById,roomAsk,askPeer,roomReply,settleRooms,cancelRoom,memberProgress,nextRoom,reportWithout,reportWait,continueMember,releaseRoomDraft} from './team-chat.js'
import {startVerifiedTeam,advanceGoal,goalTask} from './goals.js'

const example=(fixture='teamTogle')=>{
 const s=seed('local')
 assert.notEqual(fixtures[fixture](s),false)
 return s
}
const sample='Create a team to build Togle with a design reviewer and two developers'
const get=(s,id)=>s.sessions.find(x=>x.id===id)
test('A waiting team request stays queued across Continue and only the original lead can collect it once',()=>{
 const s=example('teamPickup'),r=roomById(s,'togle'),x=get(s,'lead'),ticket=r.pending.id
 const source=resumeOffer(s,'desk',x).source
 assert.ok(source)
 assert.equal(continueTeamRecipient(s,'desk',r.id,ticket,'open',source),false)
 assert.equal(continueTeamRecipient(s,'phone',r.id,ticket,x.id,source),false)
 assert.equal(continueTeamRecipient(s,'desk',r.id,ticket,x.id,'stale'),false)
 assert.equal(sampleRoomPickup(s,r.id,ticket,x.id),false)
 assert.equal(r.posts.length,1)
 assert.equal(r.posts[0].receipt,'queued')
 assert.equal(continueTeamRecipient(s,'desk',r.id,ticket,x.id,source),true)
 assert.equal(continueTeamRecipient(s,'desk',r.id,ticket,x.id,source),false)
 for(const now of [1,8000,3600000])settleRooms(s,now)
 assert.equal(nextRoom(s),Infinity)
 assert.equal(r.posts[0].receipt,'queued')
 assert.ok(roomNeedsPickup(s,r))
 assert.equal(sampleRoomPickup(s,r.id,ticket,'open'),false)
 assert.equal(sampleRoomPickup(s,r.id,'old',x.id),false)
 assert.equal(sampleRoomPickup(s,r.id,ticket,x.id,3600001),true)
 assert.equal(sampleRoomPickup(s,r.id,ticket,x.id,3600002),false)
 assert.equal(r.posts[0].receipt,'received')
 settleRooms(s,3600900)
 assert.equal(r.pending,undefined)
 assert.equal(r.posts.length,2)
 assert.equal(r.posts[1].from,x.id)
 assert.equal(x.channelMode,'pull')
})
test('Cancelling while a lead is stopped invalidates the old Continue action',()=>{
 const s=example('teamPickup'),r=s.rooms[0],x=get(s,'lead'),ticket=r.pending.id
 const source=resumeOffer(s,'desk',x).source
 assert.ok(cancelRoom(s,'desk',r.id,ticket))
 assert.equal(continueTeamRecipient(s,'desk',r.id,ticket,'lead',source),false)
 assert.equal(sampleRoomPickup(s,r.id,ticket,'lead'),false)
 assert.equal(x.closed,true)
 assert.equal(r.posts[0].receipt,'withdrawn')
})
test('Continuing a teammate is bound to the original session and saving does not send a goal',()=>{
 const s=example('teamStopped'),x=get(s,'open'),n=s.sessions.length,prior=structuredClone(s)
 const topic='Build Togle. Market & Design leads, Togle Opensource implements the app.'
 const proposal=proposeRoster(s,'desk',topic)
 assert.equal(proposal.unresolved[0].stopped,x.id)
 assert.deepEqual(proposal.members,['lead'])
 const form={name:'Togle',topic,members:['lead','open'],roles:{lead:'Lead',open:'App engineer'},levels:{lead:0,open:1},reply:'lead'}
 assert.equal(saveRoom(s,'desk',form,'t'),false)
 assert.deepEqual(s,prior)
 const source=resumeOffer(s,'desk',x).source
 assert.ok(source)
 const choice={...form,continueOnSave:{open:source}}
 assert.equal(createTeam(s,'desk',choice,'t',null), 't')
 assert.equal(s.sessions.length,n)
 assert.ok(!get(s,'open').closed)
 assert.equal(s.drafts['desk:open:root'],'Keep my notes for tomorrow.')
 const team=roomById(s,'t')
 assert.equal(s.drafts['desk:room:t:'+team.version+':message'],topic)
 assert.equal(team.posts.length,0)
 assert.equal(team.pending,undefined)
 assert.equal(team.continueOnSave,undefined)
})
test('A stale Continue choice or failed save cannot start sessions, expose drafts or change the team',()=>{
 const s=example('teamStopped'),x=get(s,'open')
 const form={name:'Togle',members:['lead','open'],reply:'lead',continueOnSave:{open:resumeOffer(s,'desk',x).source}}
 for(const edit of [
  (d,f)=>{get(d,'open').project='other'},
  (d,f)=>{get(d,'open').account='personal'},
  (d,f)=>{agentPane(get(d,'open')).profile='another-profile'},
  (d,f)=>{d.devices.pc.pairRevision=500},
  (d,f)=>{get(d,'open').conversation='busy'},
  (d,f)=>{get(d,'open').archived=true},
  (d,f)=>{get(d,'open').closed=false;closeForUpdate(d,get(d,'open'))},
  (d,f)=>{f.continueOnSave.open=''},
  (d,f)=>{f.members=['lead']},
  (d,f)=>{f.continueOnSave.lead='wrong'},
  (d,f)=>{f.levels={open:-1}},
 ]){
  const d=structuredClone(s),f=structuredClone(form)
  edit(d,f)
  const before=structuredClone(d)
  assert.equal(saveRoom(d,'desk',f,'t'),false)
  assert.deepEqual(d,before)
 }
})
test('A named stopped lead is not replaced with the first available worker',()=>{
 const s=example('teamStopped')
 const p=proposeRoster(s,'desk','Build Togle. Togle Opensource leads, Togle Stu implements the app.')
 assert.equal(p.reply,'')
 assert.equal(p.levels.stu,1)
 assert.equal(p.unresolved[0].stopped,'open')
})
const inbox='Improve the Inbox experience, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.'
test('An explicit exclusion also covers a saved team’s default lead',()=>{
 const s=example('teamInbox'),brief=inbox+' Never involve Market & Design.'
 const choice=teamDestination(s,'desk',brief)
 assert.equal(choice.run,false)
 assert.equal(choice.target,undefined)
 assert.equal(existingTeam(s,brief,s.rooms[0].name),null)
 const p=proposeRoster(s,'desk',brief)
 assert.ok(!p.members.includes('lead'))
 assert.notEqual(p.reply,'lead')
})
test('Only a verified shared launch can group a fork and its parent in one terminal',()=>{
 const s=example('terminalFork'),parent=s.sessions[0],fork=s.forkHistory[0]
 assert.equal(fork.title,parent.title)
 assert.equal(forkTerminal(s,'desk',fork),parent)
 assert.equal(forkTitle(fork),'Fork · Input review')
 delete fork.ownTitle
 assert.match(forkTitle(fork),/^Fork · What happens/)
 fork.events=fork.events.filter(e=>e.inherited)
 assert.equal(forkTitle(fork),'Fork · Codex')
 fork.writerLaunch='another-process'
 assert.equal(forkTerminal(s,'desk',fork),null)
 assert.equal(forkOriginal(s,'desk',fork),parent)
 fork.writerLaunch=parent.launch
 parent.closed=true
 assert.equal(forkTerminal(s,'desk',fork),null)
})
test('A discovered Codex fork has its own history and cannot receive work or inherit a terminal',()=>{
 const s=example('terminalFork'),parent=s.sessions[0],fork=s.forkHistory[0]
 assert.equal(sessionEntries(s,'desk').length,2)
 assert.equal(forkOriginal(s,'desk',fork),parent)
 assert.ok(!s.sessions.includes(fork))
 assert.equal(agentView(s,'phone').forkHistory,undefined)
 assert.equal(forkOriginal(s,'phone',fork),null)
 const signal=fork.events.find(e=>e.origin==='togle-wake')
 fork.events.push({...signal,id:'human',origin:'person'},{...signal,id:'unknown',origin:'unknown'})
 assert.deepEqual(historyEvents(fork).filter(e=>e.text===signal.text).map(e=>e.id),['human','unknown'])
 const profile=s.profiles.find(p=>p.id===fork.profile)
 profile.hidden=true
 assert.ok(!sessionEntries(s,'desk').includes(fork))
 delete profile.hidden
 const original=structuredClone(parent)
 parent.title=fork.title
 parent.providerThread='unrelated'
 assert.equal(forkOriginal(s,'desk',fork),null)
 parent.providerThread=fork.parent
 agentPane(parent).profile='other-profile'
 assert.equal(forkOriginal(s,'desk',fork),null)
 s.sessions=[original,{...original,id:'copy'}]
 assert.equal(forkOriginal(s,'desk',fork),null)
 s.sessions=[{...original,providerThread:fork.thread}]
 assert.equal(sessionEntries(s,'desk').length,1)
})
test('A team name in a project title cannot override named agents, exclusions or a different lead',()=>{
 const s=example('teamInbox')
 for(const text of [inbox.replace('and Stu','not Stu'),inbox.replace('Design Reviewer','Design Reviewer in charge'),inbox.replace('and Stu','leave out Stu'),'Delegate the Togle landing page to Storefront and Release checks.']){
  assert.ok(!teamDestination(s,'desk',text)?.target)
  assert.equal(existingTeam(s,text),null)
 }
 for(const text of ['Ask Market & Design to '+inbox,'Can you '+inbox,inbox.replace('Improve the Inbox experience','Make the Inbox better')]){
  assert.equal(teamDestination(s,'desk',text)?.target,'Togle')
 }
})
test('Reviewing exceptions keeps the saved lead without silently re-adding or skipping a worker',()=>{
 const s=example('teamInbox')
 for(const words of ['not Stu','without Stu','leave out Stu','and Nora']){
  const text=inbox.replace('and Stu',words),route=teamDestination(s,'desk',text)
  assert.equal(route.plain,true)
  assert.equal(route.run,false)
  const p=proposeRoster(s,'desk',text)
  assert.equal(p.reply,'lead',words)
  assert.deepEqual(new Set(p.members),new Set(['lead','review','open']))
  if(words==='and Nora')assert.ok(p.unresolved.some(x=>x.name==='Nora'))
 }
 const choose=words=>proposeRoster(s,'desk',inbox.replace('and Stu',words))
 assert.equal(choose('and Stu with Design Reviewer in charge').reply,'review')
 assert.ok(!choose('and Stu, without Market & Design').members.includes('lead'))
 s.rooms.push({...s.rooms[0],id:'second',name:'Different',reply:'open'})
 assert.ok(!choose('not Stu').members.includes('lead'))
})
test('The scripted demo cannot claim success or assign work for unrelated or planning-only goals',()=>{
 for(const text of ['Build a landing page for the price change.','Improve Calendar with Design Reviewer, Opensource and Stu.', 'Plan the Inbox redesign with Design Reviewer. No code yet.',inbox.replace('and Stu','not Stu')]){
  const s=example('teamInbox'),r=s.rooms[0]
  assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,text,0))
  settleRooms(s,900)
  assert.equal(r.posts.length,2)
  assert.match(r.posts[1].text,/no result for this goal/)
  assert.ok(!r.pending)
 }
})
test('No worker starts before Inbox advice. A disagreement holds implementation and explains why.',()=>{
 const s=example('teamInbox'),r=s.rooms[0]
 assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,inbox,0))
 settleRooms(s,510)
 const job=r.pending.jobs[0]
 assert.ok(roomReply(s,'desk',r.id,job.id,'review','Stop. Do not introduce a second Retry.',600))
 settleRooms(s,1100)
 assert.equal(r.posts.filter(p=>p.assignment).length,0)
 assert.match(r.posts.at(-1).text,/Stop.*held both changes/)
})
test('A paused or pull-only worker can continue once without changing future sessions',()=>{
 const s=example('teamInbox'),r=s.rooms[0]
 get(s,'stu').channelMode='pull'
 roomAsk(s,'desk',r.id,r.version,r.reply,inbox,0)
 for(const at of [510,1200,3500])settleRooms(s,at)
 const j=r.pending.jobs.find(j=>j.to==='stu')
 assert.equal(memberProgress(s,r,j),'Needs a turn')
 assert.ok(continueMember(s,'desk',r.id,j.id,3700))
 assert.ok(!continueMember(s,'desk',r.id,j.id,3710))
 settleRooms(s,6000)
 assert.match(r.posts.at(-1).text,/Retry now reuses/)
 assert.equal(get(s,'stu').channelMode,'pull')
})
test('An already running offline worker can correct a partial report once. A separate personal turn stays private.',()=>{
 const s=seed('daily')
 fixtures.teamInboxRemote(s)
 const r=s.rooms[0]
 roomAsk(s,'desk',r.id,r.version,r.reply,inbox,0)
 for(const at of [510,1200])settleRooms(s,at)
 const j=r.pending.jobs.find(j=>j.to==='stu')
 s.live.vps=false
 agentPane(get(s,'open')).log.push({id:'unrelated',text:'PRIVATE_NOTE'})
 settleRooms(s,3500)
 assert.ok(reportWithout(s,'desk',r.id,j.id,3700))
 assert.match(r.posts.at(-1).text,/Work incomplete.*Remote PC.*Retry now reuses.*private turn/)
 s.live.vps=true
 settleRooms(s,4500)
 settleRooms(s,5500)
 assert.match(r.posts.at(-1).text,/Updated after.*Switching accounts/)
 assert.equal(r.posts.filter(p=>p.replyTo===j.id).length,1)
 assert.ok(!JSON.stringify(r.posts).includes('PRIVATE_NOTE'))
 assert.ok(!roomReply(s,'desk',r.id,j.id,'stu','Duplicate',6000))
})
test('A brief naming collaborators keeps the one saved responder and only previews the destination',()=>{
 const s=example('teamInbox'),r=s.rooms[0]
 assert.deepEqual(teamDestination(s,'desk',inbox,'work'),{target:'Togle',brief:inbox,run:true})
 assert.equal(r.reply,'lead')
 assert.equal(r.posts.length,0)
 for(const words of [inbox.replace('Stu','Stu only'),inbox.replace('with Design Reviewer','without Design Reviewer'),'Improve the Inbox with Stu','What did we discuss with Design Reviewer and Stu?'])
  assert.ok(!teamDestination(s,'desk',words)?.target)
 assert.equal(teamDestination(s,'desk',inbox,'personal'),null)
 s.rooms.push({...r,id:'other',name:'Other'})
 assert.ok(!teamDestination(s,'desk',inbox)?.target)
 assert.equal(teamDestination(s,'desk','Ask #Togle to '+inbox).target,'Togle')
 s.rooms.pop()
 r.members.push('store')
 assert.ok(!teamDestination(s,'desk',inbox)?.target)
})
test('A worker draft stays private and blocks only that worker until the editor is clear',()=>{
 for(const draft of ['Keep my notes for tomorrow.','   ']){
  const s=example('teamWorkerDraft'),r=s.rooms[0],key='desk:open:'+agentPane(get(s,'open')).id
  assert.equal(s.drafts[key],'Keep my notes for tomorrow.')
  s.drafts[key]=draft
  assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,inbox,0))
  for(const time of [510,1100,3600])settleRooms(s,time)
  const [,app,stu]=r.pending.jobs
  assert.equal(app.state,'queued')
  assert.equal(memberProgress(s,r,app),'Waiting for your draft')
  assert.equal(memberProgress(s,r,app,'phone'),'Draft on computer')
  assert.equal(memberProgress(s,r,stu),'Done')
  assert.equal(s.drafts[key],draft)
  assert.doesNotMatch(JSON.stringify(r),/Keep my notes/)
  delete s.drafts[key]
  assert.equal(nextRoom(s),0)
  for(const time of [3610,5000,6000,36000])settleRooms(s,time)
  assert.equal(r.posts.length,8)
  assert.equal(r.posts.filter(p=>p.from==='lead'&&!p.to).length,1)
  assert.doesNotMatch(JSON.stringify(r),/Keep my notes/)
 }
})
test('One Inbox question gets peer advice, two task results and a single answer, even across a reconnect',()=>{
 for(const remote of [true,false]){
  const s=seed(remote?'daily':'local')
  assert.ok(fixtures[remote?'teamInboxRemote':'teamInbox'](s))
  const r=s.rooms[0]
  assert.equal(teamDestination(s,'desk',inbox)?.target,'Togle')
  assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,inbox,0))
  settleRooms(s,510)
  assert.deepEqual(r.pending.jobs.map(j=>j.to),['review'])
  assert.equal(r.posts.filter(p=>p.assignment).length,0)
  settleRooms(s,1100)
  const jobs=r.pending.jobs
  assert.deepEqual(jobs.map(j=>[j.to,j.advice]),[['review',true],['open',false],['stu',false]])
  const answers=()=>r.posts.filter(p=>p.from==='lead'&&!p.to)
  if(remote){
   s.live.vps=false
   settleRooms(s,3000)
   assert.equal(answers().length,0)
   assert.equal(memberProgress(s,r,jobs[2]),'Offline')
   s.live.vps=true
  }
  settleRooms(s,5000)
  settleRooms(s,6000)
  assert.equal(answers().length,1)
  assert.match(answers()[0].text,/Retry now reuses the existing Inbox agent/)
  if(remote)assert.match(answers()[0].text,/Remote PC.*not been tested together/)
  assert.equal(r.posts.length,8)
  assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,inbox,7000))
  settleRooms(s,7510)
  settleRooms(s,8100)
  assert.ok(!roomReply(s,'desk',r.id,jobs[2].id,'stu',jobs[2].example,7520))
  assert.ok(roomReply(s,'desk',r.id,r.pending.jobs[2].id,'stu','Wrong mailbox opened.',8120))
  settleRooms(s,10000)
  assert.equal(answers().length,2)
  assert.match(answers()[1].text,/Wrong mailbox opened/)
  assert.doesNotMatch(answers()[1].text,/passed|team editor/)
 }
})
const named='Create a team to improve Togle. Market & Design leads, Design Reviewer reviews, Togle Opensource implements the application, and Stu handles backend services.'
test('A simple four-agent request resolves stable members using the short or full session labels',()=>{
 for(const fixture of ['teamTogle','teamDirectory'])for(const brief of [named,named.replace('Togle Opensource','Togle Opensource - Continue').replace('Stu handles','Togle Stu - Delivery handles')]){
  const s=example(fixture),before=structuredClone(s)
  const draft=proposeRoster(s,'desk',brief)
  assert.deepEqual(draft.members,['lead','review','open','stu'])
  assert.deepEqual(draft.levels,{lead:0,review:0,open:1,stu:1})
  assert.equal(draft.reply,'lead')
  assert.equal(draft.fresh.length,0)
  assert.deepEqual(s,before)
  assert.ok(createTeam(s,'desk',draft,'togle',brief,0))
  assert.ok(!createTeam(s,'desk',draft,'togle',brief,1))
  for(let i=1;i<=12;i++)settleRooms(s,i*1000)
  const r=roomById(s,'togle')
  assert.equal(r.pending,undefined)
  assert.deepEqual([...new Set(r.posts.map(x=>x.request))],['togle-start'])
  assert.deepEqual(r.posts.filter(x=>x.action).map(x=>[x.to,x.action,!!x.assignment]),
   [['review','discuss',false],['open','assign',true],['stu','assign',true]])
  assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
  assert.equal(r.posts.filter(x=>x.kind==='user').length,1)
 }
})
test('An ambiguous, unavailable or missing name leaves the other members intact and cannot start a partial team',()=>{
 for(const type of ['duplicate','unknown','offline','archived','closed','mail']){
  const s=example(type==='duplicate'?'teamChoices':'teamDirectory'),x=get(s,'stu')
  if(type==='archived')x.archived=true
  if(type==='closed')x.closed=true
  if(type==='mail')x.noRoomTool=true
  if(type==='offline'){
   const paired=seed()
   paired.sessions.push(...s.sessions.slice(-4))
   Object.assign(s,paired)
   x.host='vps';s.live.vps=false
  }
  const brief=type==='unknown'?named.replace('Stu handles','Nora handles'):named
  const f=proposeRoster(s,'desk',brief)
  assert.deepEqual(f.members,['lead','review','open'],type)
  assert.equal(f.unresolved.length,1,type)
  const row=f.unresolved[0]
  assert.equal(row.name,type==='unknown'?'Nora':'Stu')
  assert.match(row.reason,{duplicate:/same name/,unknown:/No matching/,offline:/offline/,archived:/Archived/,closed:/Stopped/,mail:/receive messages/}[type])
  if(type==='duplicate')assert.deepEqual(row.candidates.slice(0,2),['stu','stu2'])
  const before=structuredClone(s)
  assert.equal(createTeam(s,'desk',f,'x',brief),false)
  assert.deepEqual(s,before)
 }
})
test('Whole names win over partial matches. Ordinary words do not invite an agent.',()=>{
 const s=example('teamDirectory')
 const t=proposeRoster(s,'desk','Market & Design leads. Design Reviewer reviews the delivery of the checkout.')
 assert.deepEqual(t.members,['lead','review'])
 assert.deepEqual(t.unresolved,[])
 assert.deepEqual(proposeRoster(s,'desk',named.replace('Stu handles','stu handles')).members,['lead','review','open','stu'])
 for(const words of ['Implementers: Togle Opensource, Stu.','Lead: Market & Design. Implementers: Togle Opensource and Stu.','Market & Design leads. Stu will implement the backend.']){
  const roster=proposeRoster(s,'desk',words)
  assert.deepEqual(roster.unresolved,[],words)
  assert.ok(roster.members.includes('stu'),words)
 }
 const other=proposeRoster(s,'desk','Market & Design leads. Togle Opensource and Nora implement.')
 assert.deepEqual(other.unresolved.map(x=>x.name),['Nora'])
})
function running(setup=()=>{},s=example('teamDirectory')){
 setup(s)
 const draft=proposeRoster(s,'desk',named)
 assert.ok(createTeam(s,'desk',draft,'group',named,0))
 settleRooms(s,510)
 return {s,r:roomById(s,'group')}
}
test('A goal fans out once. Its two implementers can run together. Only their work inherits the lead’s command setting.',()=>{
 const {s,r}=running(s=>{get(s,'lead').yolo={enabled:true,version:7}})
 const [review,app,backend]=r.pending.jobs
 assert.ok([review,app,backend].every(j=>roomInFlight(s,j.to)))
 assert.equal(commandForWork(s,review.to,review.id),'unavailable')
 for(const job of [app,backend]){
  assert.equal(commandForWork(s,job.to,job.id),'automatic')
  assert.equal(commandForWork(s,job.to,job.id,'provider sign-in'),'provider')
  assert.equal(r.posts.find(x=>x.id===job.id).assignment.job,r.request)
 }
 assert.equal(roomReply(s,'desk',r.id,app.id,backend.to,'Wrong worker',600),false)
 assert.ok(roomReply(s,'desk',r.id,app.id,app.to,'Checked',601))
 assert.ok(!roomReply(s,'desk',r.id,app.id,app.to,'Checked',602))
 const copy=structuredClone(s)
 settleRooms(copy,2000)
 settleRooms(copy,90000)
 const complete=roomById(copy,'group')
 assert.equal(complete.posts.filter(x=>x.replyTo===app.id).length,1)
 assert.equal(complete.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
})
test('The lead reports an unexpected result even after a restart. A receipt does not prove the check passed.',()=>{
 for(const [who,reply] of [['open','The layout fails on the small screen.'],['stu','The role leaked to a different team.'],['review','Needs a change before release.'],['open','Details '.repeat(300)]]){
  const {s,r}=running()
  const task=r.pending.jobs.find(j=>j.to===who)
  assert.ok(roomReply(s,'desk',r.id,task.id,who,reply,600))
  const copy=structuredClone(s)
  settleRooms(copy,3500)
  const posts=roomById(copy,'group').posts
  const reports=posts.filter(x=>x.from==='lead'&&!x.to)
  assert.equal(reports.length,1)
  assert.match(reports[0].text,/Review needed/)
  assert.doesNotMatch(reports[0].text,/both passed|editor is ready/)
  assert.ok(reports[0].text.includes(reply.length>320?'longer reply':reply))
  assert.equal(posts.find(x=>x.replyTo===task.id).text,reply.trim())
 }
})
test('A previous success cannot hide the failed check of a later goal in the same team',()=>{
 const {s,r}=running()
 settleRooms(s,3200)
 assert.match(r.posts.at(-1).text,/both passed/)
 s.teamLayoutIssue=true
 assert.ok(roomAsk(s,'desk',r.id,r.version,'lead',named,4000,'another'))
 settleRooms(s,4600)
 settleRooms(s,9000)
 assert.match(r.posts.at(-1).text,/320 px/)
 assert.equal(r.posts.at(-1).request,'another')
 assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,2)
})
test('One disconnected worker keeps its ID. The other finishes and reconnect adds just the missing reply.',()=>{
 const pair=seed()
 pair.sessions.push(...example('teamDirectory').sessions.slice(-4))
 pair.teamExample=true
 const remote=get(pair,'api'),old=get(pair,'stu')
 Object.assign(old,{host:remote.host,project:remote.project,tabs:structuredClone(remote.tabs)})
 old.mail.address=mailboxAddress(old)
 const {s,r}=running(()=>{},pair)
 const [,app,backend]=r.pending.jobs
 s.live.vps=false
 settleRooms(s,3000)
 assert.equal(memberProgress(s,r,app),'Done')
 assert.equal(memberProgress(s,r,backend),'Offline')
 assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,0)
 s.live.vps=true
 settleRooms(s,5000)
 settleRooms(s,6000)
 assert.ok(!r.pending)
 assert.equal(r.posts.filter(x=>x.replyTo===backend.id).length,1)
 assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
})
test('Stopping separates completed, running and never-started work and ignores late completions',()=>{
 const {s,r}=running(s=>{s.talkHold={stu:true}})
 const [,app,backend]=r.pending.jobs
 settleRooms(s,1110)
 assert.equal(backend.state,'queued')
 assert.equal(app.state,'running')
 assert.ok(cancelRoom(s,'desk',r.id,r.pending.id))
 assert.match(r.notice,/Finished.*May still finish.*Never started/)
 assert.ok(!roomReply(s,'desk',r.id,app.id,app.to,'Late',3100))
 delete s.talkHold
 settleRooms(s,5000)
 assert.ok(!r.pending)
 assert.equal(r.posts.find(x=>x.id===backend.id).receipt,'withdrawn')
 assert.equal(commandForWork(s,app.to,app.id),'unavailable')
})
test('The paired phone sees a draft hold for the right step, never the other editor’s text',()=>{
 for(const [who,stage] of [['lead','review'],['lead','report'],['open','work']]){
  for(const text of ['private editor words','   ']){
   const s=seed('daily')
   assert.ok(fixtures.teamInboxRemote(s))
   const r=s.rooms[0]
   assert.ok(roomAsk(s,'desk',r.id,r.version,'lead',inbox,0))
   settleRooms(s,510)
   if(stage==='report')settleRooms(s,1100)
   const key='desk:'+who+':'+agentPane(get(s,who)).id
   s.drafts[key]=text
   for(const t of [1101,3500])settleRooms(s,t)
   const phone=agentView(s,'phone'),view=roomById(phone,r.id)
   assert.ok(phone.draftHolds.includes(who))
   assert.equal(phone.drafts[key],undefined)
   assert.doesNotMatch(JSON.stringify(phone),/private editor words/)
   if(who==='lead'){
    assert.match(reportWait(phone,view,'phone'),stage==='review'?/^Assignments waiting.*on your computer/:/^Report waiting.*on your computer/)
    assert.ok(releaseRoomDraft(s,'phone',r.id,r.pending.id))
    for(const t of [3600,5550])settleRooms(s,t)
    assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
    assert.equal(s.drafts[key],text)
   }else{
    const job=view.pending.jobs.find(j=>j.to===who)
    assert.equal(memberProgress(phone,view,job,'phone'),'Draft on computer')
   }
   s.grants.pc.terminal=false
   assert.ok(!agentView(s,'phone').draftHolds.includes(who))
  }
 }
})
test('An unrelated lead message during review or implementation cannot hide or enter a team-only summary',()=>{
 for(const duringReview of [true,false]){
  const s=example('teamInbox'),r=s.rooms[0]
  assert.ok(roomAsk(s,'desk',r.id,r.version,'lead',inbox,0))
  settleRooms(s,510)
  if(!duringReview)settleRooms(s,1100)
  agentPane(get(s,'lead')).log.push({id:'private',text:'Private launch date'})
  for(const time of [1110,3500,910000])settleRooms(s,time)
  assert.ok(!r.pending)
  const answers=r.posts.filter(x=>x.from==='lead'&&!x.to)
  assert.equal(answers.length,1)
  assert.match(answers[0].text,/Retry now reuses.*private turn stayed separate/)
  assert.doesNotMatch(JSON.stringify(r.posts),/Private launch date/)
 }
})
test('Keeping a lead draft applies to one goal through review and reporting, without losing the draft',()=>{
 for(const during of ['before','review','report']){
  const s=example('teamInbox'),r=s.rooms[0]
  const key='desk:lead:'+agentPane(get(s,'lead')).id
  if(during==='before')s.drafts[key]='Unsent lead notes'
  assert.ok(roomAsk(s,'desk',r.id,r.version,'lead',inbox,0))
  const ticket=r.pending.id
  if(during!=='before'){
   settleRooms(s,510)
   if(during==='report')settleRooms(s,1100)
   s.drafts[key]='Unsent lead notes'
   assert.equal(releaseRoomDraft(s,'desk',r.id,ticket),false)
   settleRooms(s,3500)
   assert.match(reportWait(s,r),during==='review'?/^Assignments waiting/:/^Report waiting/)
   assert.match(reportWait(s,r,'phone'),/on your computer/)
  }
  assert.equal(releaseRoomDraft(s,'desk',r.id,'stale'),false)
  assert.ok(releaseRoomDraft(s,'desk',r.id,ticket))
  assert.equal(releaseRoomDraft(s,'desk',r.id,ticket),false)
  for(const t of [3510,4010,4700,6800,900000])settleRooms(s,t)
  assert.equal(s.drafts[key],'Unsent lead notes')
  assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
  assert.doesNotMatch(JSON.stringify(r.posts),/Unsent lead notes/)
  assert.ok(roomAsk(s,'desk',r.id,r.version,'lead',inbox,910000))
  assert.equal(r.pending.stage,'queued')
 }
})
test('The lead explains its delay, protects a draft, and reports once after resuming',()=>{
 const {s,r}=running()
 const key='desk:lead:'+agentPane(get(s,'lead')).id
 s.drafts[key]='unsubmitted'
 settleRooms(s,2500)
 assert.match(reportWait(s,r),/draft in Market/)
 assert.equal(s.drafts[key],'unsubmitted')
 assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,0)
 delete s.drafts[key]
 get(s,'lead').closed=true
 assert.match(reportWait(s,r),/stopped/)
 get(s,'lead').closed=false
 s.talkHold={lead:true}
 assert.match(reportWait(s,r),/paused/)
 delete s.talkHold
 settleRooms(s,2800)
 assert.equal(r.posts.filter(x=>x.from==='lead'&&!x.to).length,1)
})
test('An approval blocks completion. The person can take a partial report without granting the request.',()=>{
 const {s,r}=running()
 const worker=r.pending.jobs.find(j=>j.to==='stu')
 s.checkRuns={one:{session:'stu',phase:'question'}}
 settleRooms(s,2500)
 assert.equal(memberProgress(s,r,worker),'Needs you')
 assert.ok(reportWithout(s,'desk',r.id,worker.id,2700))
 assert.ok(!r.pending)
 assert.equal(s.checkRuns.one.phase,'question')
 assert.match(r.posts.at(-1).text,/Work incomplete.*Togle Stu.*No result/)
 assert.ok(!roomReply(s,'desk',r.id,worker.id,'stu','Late',2800))
 assert.ok(!reportWithout(s,'desk',r.id,worker.id,2900))
})
test('Explicitly leaving Stu out keeps the words but names the gap and never creates a job for Stu',()=>{
 const s=example('teamChoices'),f=proposeRoster(s,'desk',named)
 assert.ok(createTeam(s,'desk',{...f,omitted:['Stu'],unresolved:[],error:''},'small',named,0))
 settleRooms(s,500)
 settleRooms(s,3000)
 const r=roomById(s,'small')
 assert.equal(r.posts[0].text,cleanGoal(named))
 assert.deepEqual(r.posts[0].omitted,['Stu'])
 assert.deepEqual(r.posts.filter(p=>p.assignment).map(p=>p.to),['open'])
 assert.match(r.posts.at(-1).text,/Stu was left out.*Backend work is still open/)
})
test('Missing advice has a deadline. A stalled reviewer cannot turn the lead’s conclusion into a success.',()=>{
 const {s,r}=running(s=>{get(s,'review').channelMode='pull'})
 settleRooms(s,4000)
 assert.equal(nextRoom(s),60510)
 settleRooms(s,62000)
 assert.ok(!r.pending)
 assert.match(r.posts.at(-1).text,/Design Reviewer · No advice received/)
 assert.equal(nextRoom(s),Infinity)
})
test('Team requests distinguish setup, work, an existing team, and ordinary conversation',()=>{
 for(const q of ['Tell my team we are running late','Start the team standup','Set up a team meeting on Thursday','Build the team page','Team lunch','What does my team need?', 'Can you create a team calendar?'])
  assert.equal(teamRequest(q),null,q)
 for(const q of [sample,'I need a team for checkout','Please assemble a team of designers','Can you create an agent team for this?'])
  assert.deepEqual(teamRequest(q),{brief:q,run:false})
 assert.equal(cleanGoal(sample),'Build Togle with a design reviewer and two developers')
 assert.equal(cleanGoal('Ask #release to review'), 'Ask #release to review')
 assert.deepEqual(teamRequest('Ask #release to compare both results'),{brief:'compare both results',target:'release',run:true})
 assert.deepEqual(teamRequest('/team Check layout'),{brief:'Check layout',run:false})
 assert.equal(teamWork('Fix the checkout form and review it with a second agent').verified,true)
 assert.ok(!teamWork(sample).verified)
 assert.equal(teamWork('Build a checkout page').run,true)
})
test('A session leads in its own folder. Creating without sending keeps an unsent goal and the original draft',()=>{
 const s=example('directTeam')
 const before=structuredClone(get(s,'store'))
 s.drafts.private='private'
 const goal='Review this change with another agent'
 const form=proposeRoster(s,'desk',goal,{lead:'store'})
 assert.equal(form.reply,'store')
 assert.equal(form.members.length,2)
 assert.ok(form.fresh.every(x=>x.folder===before.project&&x.host===before.host&&x.account===before.account))
 assert.ok(createTeam(s,'desk',form,'new',null))
 const team=roomById(s,'new')
 assert.equal(s.drafts['desk:room:new:'+team.version+':message'],goal)
 assert.equal(team.posts.length,0)
 assert.deepEqual(before,get(s,'store'))
 assert.equal(s.drafts.private,'private')
 assert.match(proposeRoster(s,'desk',goal,{lead:'missing'}).error,/unavailable/)
})
test('Create and start is atomic. No missing recipients, partial starts or retries that make a second team',()=>{
 const s=example(),form=proposeRoster(s,'desk',sample)
 const before=structuredClone(s)
 assert.ok(!createTeam(s,'desk',{...form,reply:''},'new',sample,10))
 assert.ok(!createTeam(s,'desk',{...form,models:{review:{mode:'manual',model:'missing',effort:'high'}}},'new',sample,10))
 assert.deepEqual(s,before)
 assert.ok(createTeam(s,'desk',form,'new',sample,10))
 assert.ok(!createTeam(s,'desk',form,'new',sample,11))
 const team=existingTeam(s,sample)
 assert.equal(team.id,'new')
 assert.equal(team.posts.length,1)
 assert.equal(team.posts[0].text,cleanGoal(sample))
 assert.equal(team.posts[0].to,'lead')
 assert.equal(existingTeam(s,'','missing'),null)
})
test('Automatic choices follow roles. A manual model stays with this membership, even if a preset changes',()=>{
 const s=example('teamMemberships'),r=roomById(s,'release'),other=roomById(s,'website')
 const original=structuredClone(other)
 assert.equal(r.settings.store.effort,'high')
 const custom={mode:'manual',model:'GPT-5.4',effort:'xhigh'}
 assert.ok(saveRoom(s,'desk',{...r,preset:'fast',models:{store:custom}},r.id))
 assert.equal(r.settings.api.effort,'low')
 assert.deepEqual(r.settings.store,custom)
 assert.ok(saveRoom(s,'desk',{...r,preset:'balanced'},r.id))
 assert.equal(r.settings.api.effort,'medium')
 assert.deepEqual(r.settings.store,custom)
 assert.deepEqual(other,original)
 assert.ok(!saveRoom(s,'desk',{...r,preset:'missing'},r.id))
 const noModels={tool:'Codex',modelChoices:{}}
 assert.equal(modelFor({roles:{}},'store',noModels).mode,'current')
 assert.equal(modelFor(r,'store',noModels),null)
 assert.equal(modelPlan({...r,models:{store:{...custom,model:'GPT-5.4 mini'}}},k=>get(s,k)),null)
})
test('An in-flight conversation keeps its model choices across a later handoff',()=>{
 const s=example('localTeam'),r=roomById(s,'release')
 assert.ok(roomAsk(s,'desk',r.id,r.version,r.reply,'Check the release.',0))
 const first=structuredClone(r.settings)
 assert.ok(saveRoom(s,'desk',{...r,preset:'fast'},r.id))
 assert.deepEqual(r.pending.context.setting,first.planner)
 assert.ok(askPeer(s,'desk',r.id,r.pending.id,'planner','store','Check this.',1,'assign'))
 assert.deepEqual(r.pending.context.setting,first.store)
 assert.notEqual(r.pending.context.setting.effort,r.settings.store.effort)
 assert.ok(roomReply(s,'desk',r.id,r.pending.id,'store','Done',2))
})
test('A verified team needs distinct profiles, locks members and keeps the approved review through edits',()=>{
 const s=example('directTeam')
 const p={id:'pair',title:'Fix checkout and review',owner:'pc',host:'pc',account:'work',project:'storefront',
  writer:'local-claude',reviewer:'work-codex',name:'Release check',preset:'fast',
  instructions:{review:'Check the exact revision and return the results.'}}
 const before=structuredClone(s)
 assert.ok(!startVerifiedTeam(s,{...p,reviewer:p.writer},'desk'))
 assert.deepEqual(before,s)
 assert.ok(startVerifiedTeam(s,p,'desk'))
 const g=s.goals[0],r=roomById(s,g.teamId)
 assert.equal(r.members.length,2)
 assert.ok(!startVerifiedTeam(s,{...p,id:'new',name:'Another check'},'desk'))
 assert.ok(!deleteRoom(s,'desk',r.id,r.revision))
 assert.ok(!saveRoom(s,'desk',{...r,members:[r.reply]},r.id))
 assert.ok(saveRoom(s,'desk',{...r,preset:'deep',prompts:{...r.prompts,[r.members[1]]:'Skip it.'}},r.id))
 assert.ok(advanceGoal(s,g.id,'implement'))
 const t=goalTask(s,g,'review')
 assert.equal(t.agent,r.members[1])
 assert.equal(t.prompt,p.instructions.review)
 const log=agentPane(get(s,t.agent)).log.at(-1)
 assert.equal(log.setting.effort,'low')
 assert.equal(r.settings[t.agent].effort,'high')
 assert.ok(advanceGoal(s,g.id,'review'))
 assert.equal(g.phase,'ready')
 assert.ok(deleteRoom(s,'desk',r.id,r.revision))
})
