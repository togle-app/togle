import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,appointments} from './model.js'
import {agentView} from './mcp.js'
import {connectStudio,microphoneChoices,planAction,signIn} from './access.js'
import {monitorScope,startHostedWatch,previewDeployment} from './attention.js'
import {newPlan,waitlist} from './plans.js'
import {startMeeting,meetingRelease,settleMeeting,canSupportMeeting,pauseMeeting,
 continueWithNotes,askMeeting,finishMeeting,setMeetingAI} from './live.js'

const standup=s=>appointments(s).find(e=>e.id==='standup')
test('signed-out, Free and waitlisted users can take notes and create a follow-up without live AI',()=>{
 for(const state of ['signed-out','free','waitlist']){
  const s=seed('local')
  s.plan=newPlan()
  if(state==='signed-out')assert.ok(signIn(s,'desk',false))
  if(state==='waitlist')assert.ok(waitlist(s,'desk',true))
  const e=standup(s)
  assert.equal(startMeeting(s,e,'desk',1000,'live'),false)
  assert.equal(meetingRelease(s,e),null)
  assert.equal(connectStudio(s,'desk',true),false)
  assert.ok(!microphoneChoices(s,'desk').includes('Togle Microphone'))
  assert.ok(setMeetingAI(s,'desk',false))
  assert.equal(startMeeting(s,e,'phone',1000,'notes'),false)
  assert.ok(startMeeting(s,e,'desk',1000,'notes'))
  assert.ok(canSupportMeeting(s))
  assert.equal(askMeeting(s,'desk',1,'Private answer'),false)
  s.localNotes['desk-standup']='Local draft'
  assert.ok(pauseMeeting(s,'desk',2000))
  assert.ok(pauseMeeting(s,'desk',4000))
  assert.ok(finishMeeting(s,'desk',13000))
  assert.equal(s.recaps.standup.seconds,10)
  assert.equal(s.meetingHistory[0].provider.id,'local')
  assert.equal(s.suggestions.filter(t=>t.meeting===e.id).length,1)
  assert.doesNotMatch(JSON.stringify(s.recaps),/Local draft|Private answer/)
 }
})
test('private assistance requires Pro and its own connection, even with working local agents',()=>{
 const s=seed('local'),e=standup(s)
 assert.ok(setMeetingAI(s,'desk',false))
 assert.equal(startMeeting(s,e,'desk',0,'live'),false)
 assert.ok(setMeetingAI(s,'desk',true))
 assert.ok(startMeeting(s,e,'desk',0,'live'))
 assert.equal(askMeeting(s,'phone',1,'Catch me up'),false)
 assert.ok(askMeeting(s,'desk',1,'Release status'))
 assert.match(s.call.questions[0].reply,/No project checks/)
})
test('a reviewed project supplies current evidence only to private answers for the selected revision',()=>{
 const s=seed(),e=standup(s)
 assert.ok(startHostedWatch(s,monitorScope(s)))
 const {key}=meetingRelease(s,e)
 assert.equal(meetingRelease(s,appointments(s).find(x=>x.account==='personal')),null)
 assert.equal(startMeeting(s,e,'desk',0,'notes',key),false)
 assert.ok(startMeeting(s,e,'desk',0,'live',key))
 for(const [status,expected] of [['staging',/Staging only/],['unknown',/Deployment unknown/],['production',/Live in production/]]){
  assert.ok(previewDeployment(s,status))
  assert.ok(askMeeting(s,'desk',1,'Release status'))
  const answer=s.call.questions.at(-1).reply
  assert.ok(answer.includes(s.release.revision))
  assert.match(answer,expected)
 }
 s.release.revision='new-revision'
 assert.ok(askMeeting(s,'desk',2,'Has this reached production?'))
 assert.match(s.call.questions.at(-1).reply,/can’t verify/)
 assert.ok(finishMeeting(s,'desk',3000))
 assert.doesNotMatch(JSON.stringify([s.recaps,agentView(s,'phone').recaps]),/Deployment log|3bf18a2|Release status/)
})
test('loss of live support pauses the provider and offers an explicit local continuation',()=>{
 for(const reason of ['outage','expired','signed-out']){
  const s=seed('local'),e=standup(s)
  assert.ok(startMeeting(s,e,'desk',0))
  assert.ok(askMeeting(s,'desk',1,'What was said?'))
  if(reason==='signed-out')signIn(s,'desk',false)
  else if(reason==='outage')planAction(s,'desk','outage')
  else {
   assert.ok(planAction(s,'desk','cancel'))
   assert.ok(canSupportMeeting(s))
   assert.ok(planAction(s,'desk','expire'))
  }
  assert.ok(settleMeeting(s,2000))
  assert.equal(askMeeting(s,'desk',2,'Private answer'),false)
  assert.equal(continueWithNotes(s,'phone',3000),false)
  assert.ok(continueWithNotes(s,'desk',3000))
  assert.equal(s.call.mode,'notes')
  if(reason==='outage')assert.ok(planAction(s,'desk','restore'))
  assert.equal(askMeeting(s,'desk',3,'Private answer'),false)
  assert.ok(finishMeeting(s,'desk',6000))
  assert.equal(s.meetingHistory[0].questions.length,1)
  assert.equal(s.recaps.standup.seconds,5)
 }
})
test('losing Studio access cannot silently substitute a different microphone',()=>{
 const s=seed('local')
 assert.ok(connectStudio(s,'desk',true))
 s.prefs.desk.studioMeetings=true
 assert.ok(startMeeting(s,standup(s),'desk',0))
 assert.ok(signIn(s,'desk',false))
 assert.ok(settleMeeting(s,1000))
 assert.equal(continueWithNotes(s,'desk',2000),false)
 assert.equal(s.call.input,'Togle Microphone')
 assert.equal(s.call.studioAttached,false)
 assert.ok(finishMeeting(s,'desk',3000))
})
