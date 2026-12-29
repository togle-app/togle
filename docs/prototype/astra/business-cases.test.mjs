import test from 'node:test'
import assert from 'node:assert/strict'
import {areas,cases,caseRoute,findCases,kindName,deviceName,reviewText} from './cases.js'
import {fixtures,caseView,sampleState} from './case-seeds.js'
import {agentView,serviceAllowed} from './mcp.js'
import {seed,setPhoneGrant,canControlTask,canWrite,startTaskTurn,taskGroup,unlinkTask,visible} from './model.js'
import {changeMembership,phoneMember,signIn,connectStudio,microphoneChoices} from './access.js'
import {geniAccess} from './host-geni.js'
import {commandList,normalCommand,expandSkill,validSkill,preferenceIssue,savePreferenceReview} from './assistant-commands.js'
import {sections} from './preferences.js'
import {sampleCommand} from './session-state.js'
import {decisionRecords} from './design-decisions.js'
import {staticCases} from './static-cases.mjs'
import {reviewRecord,embeddedReview} from './review-copy.js'
import {attention,dependencies,finishRelease,watchRelease} from './attention.js'
import {grantProof} from './access.js'
import {startMeeting,settleMeeting,canSupportMeeting,pauseMeeting,finishMeeting,meetingStartProblem} from './live.js'

const initial=c=>c.mode||(c.entry==='start'?'setup':['failed','offline'].includes(c.entry)?c.entry:'daily')
const make=c=>sampleState(initial(c),c.entry,c.layout,c)
const playable=cases.filter(c=>c.playable)
test('each business case has a stable route, an owner for the decision, a starting condition, steps, result and recovery',()=>{
 const all=new Set()
 for(const a of areas){
  assert.ok(a.items.length)
  for(const key of ['title','basis','source','rule','reason'])assert.ok(a[key]?.trim(),a.key+' '+key)
 }
 for(const c of cases){
  for(const key of ['id','title','code','given','outcome','recovery']){
   assert.ok(c[key]?.trim(),c.id+' '+key)
   if(['id','code','title'].includes(key)){
    assert.ok(!all.has(c[key]),'Duplicate '+key+' for '+c.id)
    all.add(c[key])
   }
  }
  assert.match(c.id,/^[a-z0-9-]+$/)
  assert.ok(c.type in kindName,c.id)
  assert.ok(c.layout in deviceName,c.id)
  assert.ok(c.steps.length&&c.steps.every(step=>step.trim().length>0),c.id)
  assert.equal(c.playable,['flow','guard'].includes(c.type),c.id)
  assert.deepEqual(caseRoute('#cases/'+c.id),{id:c.id,run:false})
  if(c.playable)assert.deepEqual(caseRoute('#try/'+c.id),{id:c.id,run:true})
  assert.equal(findCases(c.code).length,1,c.code)
 }
 assert.equal(caseRoute('#rooms'),null)
 assert.equal(caseRoute('#research'),null)
 assert.deepEqual(caseRoute('#TRY/ROOM-SHARED'),{id:'room-shared',run:true})
 assert.deepEqual(caseRoute('#cases'),{id:'',run:false})
 assert.equal(findCases('','', 'play').length,playable.length)
 assert.deepEqual(findCases('','', 'open').map(c=>c.id),cases.filter(c=>c.type==='open').map(c=>c.id))
})
test('every playable case initializes with an actual workspace, both device views and a replayable fixture',()=>{
 const known=new Set(['rooms','tasks','terminal','history','geni','offline','today','failed','goal','inbox','checks','scheduled','email','calendar','meeting-prep','live-setup','live','start','settings','devices'])
 for(const c of playable){
  assert.ok(known.has(c.entry),c.id)
  if(c.settings)assert.ok(sections.some(s=>s.id===c.settings),c.id)
  const s=make(c)
  for(const device of ['desk','phone']){
   const v=caseView(c,device)
   assert.ok(v.view,c.id)
   if(c.settings&&device===(c.layout==='phone'?'phone':'desk'))assert.equal(v.dialog?.tab,c.settings,c.id)
   const view=agentView(s,device)
   assert.ok(Array.isArray(view.inbox)&&Array.isArray(view.events),c.id)
   for(const t of view.tasks)if(t.agent)assert.ok(taskGroup(view,t),c.id+' task '+t.id)
   if(device==='phone'){
    assert.equal(view.liveAI,null,c.id)
    assert.deepEqual(view.localNotes,{},c.id)
    assert.deepEqual(view.meetingHistory,[],c.id)
   }
  }
  s.prefs.shared.reserve=99
  s.sessions.length=0
  assert.notEqual(make(c).prefs.shared.reserve,99,c.id)
 }
 assert.deepEqual(Object.keys(fixtures).filter(k=>!playable.some(c=>c.fixture===k)),[])
 assert.throws(()=>sampleState('daily','today','desk',{id:'unknown',fixture:'never-defined'}),/Invalid case setup/)
})
test('review export includes every case once and only the explicit review record',()=>{
 const id='room-shared'
 const notes={[id]:{status:'issue',text:'Check both screens.\n<source> & notes'},other:{text:'not from the case library'}}
 const md=reviewText(notes)
 assert.equal((md.match(/^### [A-Z0-9]+-\d+ · /gm)||[]).length,cases.length)
 for(const c of cases){
  assert.ok(md.includes('#cases/'+c.id),c.id)
  assert.equal(md.includes('#try/'+c.id+'\n'),c.playable,c.id)
 }
 assert.match(md,/Needs work/)
 assert.match(md,/&lt;source&gt; &amp; notes/)
 assert.doesNotMatch(md,/not from the case library/)
 assert.deepEqual(findCases('screens','','','issue',notes).map(c=>c.id),[id])
 assert.equal(findCases('','','','pending',notes).length,cases.length-1)
 const archive=staticCases()
 for(const d of decisionRecords(cases)){
  assert.ok(md.includes('#cases/rules/'+d.id),d.id)
  assert.ok(archive.includes('id="decision-'+d.id+'"'),d.id)
 }
 assert.equal((archive.match(/<details /g)||[]).length,cases.length)
 assert.doesNotMatch(archive,/<script|<iframe|<\/noscript/i)
 for(const c of cases)assert.ok(archive.includes('id="record-'+c.id+'"'),c.id)
})
test('a case keeps its own decision and evidence in both offline exports',()=>{
 const md=reviewText(),archive=staticCases()
 const encode=text=>text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')
 for(const c of cases){
  const group=areas.find(a=>a.key===c.area)
  const changes=['basis','source','rule','reason'].filter(k=>c[k]!==group[k])
  if(!changes.length)continue
  const html=archive.slice(archive.indexOf('<details id="record-'+c.id+'"')).split('</details>',1)[0]
  const text=md.slice(md.indexOf('### '+c.code+' · ')).split('\n### ',1)[0]
  for(const key of changes){
   assert.ok(html.includes(encode(c[key])),c.id+' HTML '+key)
   assert.ok(text.includes(c[key]),c.id+' Markdown '+key)
  }
 }
})
test('portable reviews keep only the current case ID, valid marks and bounded plain text',()=>{
 const id='room-shared',text='Your review\n</noscript> & <b>example</b>'
 const record=reviewRecord({[id]:{status:'issue',text,draft:'never export'},unknown:{text:'never export'}},id)
 assert.deepEqual(record,{selected:id,entries:{[id]:{text,status:'issue'}}})
 assert.deepEqual(embeddedReview(encodeURIComponent(JSON.stringify(record))),record)
 assert.equal(embeddedReview('malformed%'),null)
 assert.equal(reviewRecord({},'unknown').selected,'')
 const safe=reviewRecord({[id]:{text:'x'.repeat(3400),status:'unknown'}},id)
 assert.equal(safe.entries[id].text.length,3000)
 assert.equal(safe.entries[id].status,'pending')
 const archive=staticCases(record.entries)
 assert.doesNotMatch(archive,/<\/noscript>|<b>example|never export/)
 assert.match(archive,/&lt;\/noscript&gt; &amp; &lt;b&gt;example/)
})
test('phone permissions depend on current membership, stay host-specific and do not silently revive',()=>{
 const s=seed()
 assert.equal(setPhoneGrant(s,'phone','pc','tasks',false),false)
 assert.equal(setPhoneGrant(s,'desk','phone','tasks',true),false)
 assert.equal(setPhoneGrant(s,'desk','pc','unknown',true),false)
 const grant=(key,value)=>setPhoneGrant(s,'desk','pc',key,value)
 assert.ok(grant('checks',true)&&grant('yolo',true))
 assert.ok(grant('tasks',false))
 for(const key of ['terminal','checks','schedule','yolo']){
  assert.equal(s.grants.pc[key],false,key)
  assert.equal(grant(key,true),false,key)
 }
 assert.equal(grant('tasks',true),true)
 assert.equal(canWrite(s,'pc','phone'),false)
 assert.equal(canWrite(s,'vps','phone'),true)
 assert.equal(grant('terminal',true),true)
 for(const key of ['schedule','checks','yolo'])assert.equal(s.grants.pc[key],false)
 assert.equal(grant('calendar',false),true)
 assert.equal(grant('brief',true),false)
 assert.equal(grant('calendar',true),true)
 assert.equal(s.grants.pc.brief,false)
 assert.equal(grant('geni',false),true)
 assert.equal(grant('history',true),false)
 assert.ok(grant('geni',true))
 assert.equal(s.grants.pc.history,false)
 assert.equal(grant('history',true),true)
 assert.ok(serviceAllowed(s,'phone','pc','inbox'))
 assert.ok(grant('setupChecks',true))
 const revision=grantProof(s,'phone','pc','inbox')
 assert.ok(grant('inbox',false))
 assert.equal(grant('inboxChat',true),false)
 assert.ok(grant('inbox',true))
 assert.equal(s.grants.pc.inboxChat,false)
 assert.equal(s.grants.pc.setupChecks,false)
 assert.notEqual(grantProof(s,'phone','pc','inbox'),revision)
 assert.equal(serviceAllowed(s,'phone','pc','inboxChat'),false)
 assert.equal(serviceAllowed(s,'phone','pc','inbox'),true)
})
test('removal, mismatch and fresh approval do not reuse an old invitation, review, watch, brief or grant',()=>{
 const s=seed()
 const change=action=>changeMembership(s,'desk',action,s.membership.version)
 s.assistants.pc.transient={turns:['sample']}
 s.sharedBriefs={example:{text:'summary'}}
 s.release.watch={device:'phone'}
 s.taskChecks={pc:{version:7,queue:{device:'phone'}},vps:{version:2,queue:{device:'desk'}}}
 s.goals=[{device:'phone',phase:'implement'},{device:'desk',phase:'review'}]
 assert.equal(changeMembership(s,'phone','remove',1),false)
 assert.equal(change('approve'),false)
 assert.ok(change('remove'))
 assert.equal(phoneMember(s),false)
 assert.equal(visible(s,'phone','pc'),false)
 assert.equal(canWrite(s,'pc','phone'),false)
 assert.equal(geniAccess(s,'phone'),'denied')
 assert.equal(serviceAllowed(s,'phone','pc','inbox'),false)
 assert.equal(s.assistants.pc.transient,undefined)
 assert.equal(s.release.watch,null)
 assert.deepEqual(s.sharedBriefs,{})
 assert.equal(s.taskChecks.pc.queue,null)
 assert.equal(s.taskChecks.vps.queue.device,'desk')
 assert.equal(s.goals[0].paused,true)
 assert.equal(s.goals[1].paused,undefined)
 assert.equal(setPhoneGrant(s,'desk','pc','tasks',true),false)
 assert.ok(change('invite'))
 const stale=s.membership.version
 assert.ok(change('cancel'))
 assert.ok(change('invite'))
 assert.equal(changeMembership(s,'desk','approve',stale),false)
 s.live.phone=false
 assert.equal(change('approve'),false)
 s.live.phone=true
 assert.ok(change('approve'))
 assert.equal(change('approve'),false)
 const view=agentView(s,'phone')
 assert.deepEqual(view.inbox,[])
 assert.deepEqual(view.events,[])
 assert.deepEqual(attention(view,'phone'),[])
 for(const host of ['pc','vps']){
  assert.deepEqual(dependencies(view,host,'phone').feeds,[])
  assert.equal(visible(s,'phone',host),false)
  assert.equal(s.assistants[host].phoneAccess,false)
  assert.ok(Object.values(s.grants[host]).filter(v=>typeof v==='boolean').every(v=>!v))
 }
 assert.equal(s.sessions.length,seed().sessions.length)
})
test('temporary outages keep the same watch while removing its phone authority retires it',()=>{
 const s=seed()
 assert.ok(watchRelease(s,'phone'))
 const host=s.bindings.work.mail.host
 s.live.vps=false
 assert.equal(finishRelease(s),false)
 assert.ok(s.release.watch)
 s.live.vps=true
 assert.ok(setPhoneGrant(s,'desk',host,'inboxChat',false))
 assert.ok(setPhoneGrant(s,'desk',host,'inboxChat',true))
 assert.equal(s.release.watch,null)
 assert.equal(finishRelease(s),false)
 assert.ok(watchRelease(s,'desk'))
 assert.ok(setPhoneGrant(s,'desk',host,'inboxChat',false))
 assert.ok(finishRelease(s))
})
test('sign-out loses shared access while the local desktop retains its sessions',()=>{
 const s=seed()
 assert.equal(signIn(s,'phone',false),false)
 assert.ok(signIn(s,'desk',false))
 assert.equal(canWrite(s,'pc','desk'),true)
 assert.equal(canWrite(s,'pc','phone'),false)
 assert.equal(visible(s,'phone','pc'),false)
 assert.equal(geniAccess(s,'phone'),'denied')
 assert.equal(agentView(s,'phone').inbox.length,0)
 assert.equal(changeMembership(s,'desk','remove',s.membership.version),false)
 assert.ok(signIn(s,'desk',true))
 assert.equal(canWrite(s,'pc','phone'),true)
})
test('one reviewed task reply cannot replace pending work or redirect to an unrelated host',()=>{
 const s=seed(),t=s.tasks.find(t=>t.id==='review')
 assert.equal(startTaskTurn(s,'phone','review','store','wrong','no'),false)
 assert.equal(startTaskTurn(s,'desk','review','web','  ','empty'),false)
 setPhoneGrant(s,'desk','pc','terminal',false)
 assert.equal(canControlTask(s,'phone',t),false)
 assert.equal(startTaskTurn(s,'phone','review','web','test','phone'),false)
 assert.equal(unlinkTask(s,'phone','web','review'),false)
 assert.ok(startTaskTurn(s,'desk','review','web','one answer','first'))
 assert.equal(startTaskTurn(s,'desk','review','web','second answer','second'),false)
 assert.equal(t.job,'first')
 assert.equal(taskGroup(s,t).tabs[0].log.at(-1).cmd,'one answer')
 assert.equal(unlinkTask(s,'desk','web','review'),false)
})
test('a pending terminal decision and stopped staging cannot be bypassed through a task action',()=>{
 const s=seed()
 sampleCommand(s)
 const notes=s.tasks.find(t=>t.id==='notes')
 assert.equal(notes.commandReview?.state,'pending')
 assert.equal(startTaskTurn(s,'desk',notes.id,notes.agent,'another request','id'),false)
 assert.equal(unlinkTask(s,'desk',notes.agent,notes.id),false)
 const api=s.tasks.find(t=>t.id==='api')
 api.status='waiting'
 s.release.stopped={version:s.release.version}
 assert.equal(startTaskTurn(s,'desk','api','api','another request','id'),false)
 assert.equal(unlinkTask(s,'desk','api','api'),false)
})
test('Studio offers exactly one desktop endpoint, handling a missing driver or disconnect without changing phone audio',()=>{
 const s=seed(),mic='Togle Microphone'
 assert.equal(connectStudio(s,'phone',true),false)
 s.studioReady=false
 assert.equal(connectStudio(s,'desk',true),false)
 assert.ok(!microphoneChoices(s,'desk').includes(mic))
 s.studioReady=true
 assert.ok(connectStudio(s,'desk',true))
 assert.ok(connectStudio(s,'desk',true))
 assert.equal(microphoneChoices(s,'desk').filter(x=>x===mic).length,1)
 assert.ok(!microphoneChoices(s,'phone').includes(mic))
 s.prefs.desk.microphone=mic
 assert.ok(connectStudio(s,'desk',false))
 assert.equal(s.prefs.desk.microphone,'System default')
 assert.ok(!microphoneChoices(s,'desk').includes(mic))
})
test('Studio is opt-in for live support and never switches an active meeting to an unreviewed input',()=>{
 const s=seed()
 const event=agentView(s).events.find(e=>e.id==='standup')
 assert.equal(s.prefs.desk.studioMeetings,false)
 assert.ok(connectStudio(s,'desk',true))
 s.prefs.desk.studioMeetings=true
 assert.ok(startMeeting(s,event,'desk',2000))
 assert.equal(s.call.input,'Togle Microphone')
 assert.equal(s.call.studioAttached,true)
 assert.ok(connectStudio(s,'desk',false))
 assert.ok(settleMeeting(s,4400))
 assert.equal(s.call.paused,4400)
 assert.equal(s.call.studioAttached,false)
 assert.equal(s.call.input,'Togle Microphone')
 assert.equal(agentView(s,'phone').call.input,undefined)
 assert.equal(canSupportMeeting(s),false)
 assert.equal(pauseMeeting(s,'desk',5000),false)
 assert.ok(connectStudio(s,'desk',true))
 assert.equal(settleMeeting(s,6000),false)
 assert.equal(s.call.paused,4400)
 assert.ok(pauseMeeting(s,'desk',6500))
 assert.equal(s.call.studioAttached,true)
 assert.ok(finishMeeting(s,'desk',7000))
 assert.equal(s.call,null)
 assert.equal(s.prefs.shared.studio,true)
})
test('the missing Studio endpoint blocks the call until the user chooses a different input',()=>{
 const s=seed()
 fixtures.studioUnavailable(s)
 const event=agentView(s).events.find(e=>e.id==='standup')
 assert.match(meetingStartProblem(s,event,'desk'),/Microphone is unavailable/)
 assert.equal(startMeeting(s,event,'desk',1000),false)
 s.prefs.desk.studioMeetings=false
 s.prefs.desk.microphone='Headset'
 assert.ok(startMeeting(s,event,'desk',2000))
 assert.equal(s.call.input,'Headset')
 assert.equal(s.call.studioAttached,false)
 assert.equal(settleMeeting(s,3000),false)
})
test('normal Geni shortcuts preserve the difference between navigating, reviewing and reading',()=>{
 for(const [cmd] of commandList){
  assert.equal(validSkill(cmd),false,cmd)
  assert.ok(normalCommand('/'+cmd,'desk'),cmd)
 }
 assert.equal(normalCommand('/goal Check checkout','desk'),null)
 assert.equal(normalCommand('/unknown','desk').kind,'guide')
 assert.equal(normalCommand('/updates Remote PC','desk').filter,'Remote PC')
 assert.equal(normalCommand('/connect-profile','phone').kind,'desktop')
 assert.equal(normalCommand('open inbox','phone').page,'inbox')
 assert.equal(normalCommand('open calendar','phone').page,'meetings')
 assert.equal(normalCommand('/calendar','desk').kind,'sourceChecks')
 assert.equal(normalCommand('/calendar Personal','desk').account,'personal')
 assert.equal(normalCommand('/email-agent Work','desk').service,'mail')
 assert.equal(normalCommand('/jira-agent not-an-account','desk').kind,'guide')
 assert.equal(normalCommand('Check my to-dos daily','desk').cadence,'daily')
 assert.equal(normalCommand('Review builds every weekday at 9 AM on Remote PC','phone').kind,'job')
 assert.equal(normalCommand('Review my email every weekday','desk'),null)
 const skills=[{name:'report',text:'/updates {input}'}]
 assert.equal(validSkill('report',skills),false)
 assert.equal(validSkill('progress',skills),true)
 assert.deepEqual(expandSkill('/report',skills),{missing:'/report'})
 assert.deepEqual(expandSkill('/report $&',skills),{text:'/updates $&'})
})
test('preferences require the original CLI, real scope and explicit desktop review',()=>{
 const s=seed()
 const a=s.assistants.pc
 const review={host:'pc',profile:a.profile,scope:'Meetings',text:'Start with next steps.'}
 assert.equal(savePreferenceReview(s,'phone',review),false)
 assert.equal(savePreferenceReview(s,'desk',{...review,profile:'other'}),false)
 assert.equal(savePreferenceReview(s,'desk',{...review,scope:'bad scope'}),false)
 assert.ok(savePreferenceReview(s,'desk',review))
 assert.equal(a.scopes[review.text],'Meetings')
 assert.equal(savePreferenceReview(s,'desk',review),false)
 assert.ok(preferenceIssue(a,review.scope,'p'.repeat(241)))
 a.memories=Array(20).fill('existing')
 assert.equal(savePreferenceReview(s,'desk',{...review,text:'Another'}),false)
})
