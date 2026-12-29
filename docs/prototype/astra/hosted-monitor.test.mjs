import assert from 'node:assert/strict'
import test from 'node:test'
import {seed} from './model.js'
import {agentView,inspect,execute,writeReview} from './mcp.js'
import {newPlan} from './plans.js'
import {deploymentResult,evidenceScope,checkDeployment,releaseState,watchRelease,stopWatch,finishRelease,mailGroup,attention} from './attention.js'
import {answered,dismissReminder,followDue,followSuggested,markDue} from './follow-up.js'
import {setReplyDraft,replyGate} from './release-drafts.js'
import {normalCommand} from './assistant-commands.js'

function laptop(tier='pro'){
 const s=seed('local')
 s.plan=newPlan(tier)
 s.prefs.shared.signedIn=true
 return s
}

test('explicit away requests select a desktop review and leave other jobs alone',()=>{
 for(const text of ['Keep checking while my laptop is closed','Can you monitor the deployment while I’m away?',
  'Please continue watching the Friday release when my laptop sleeps.','Watch this even after I close my laptop']){
  assert.deepEqual(normalCommand(text,'desk'),{kind:'monitor'})
  assert.notEqual(normalCommand(text,'phone')?.kind,'monitor')
 }
 for(const text of ['What happens while my laptop is closed?','Check my email while I’m away','Stop watching while I’m away','Review the release daily at 9 AM']){
  assert.notEqual(normalCommand(text,'desk')?.kind,'monitor')
 }
 assert.equal(normalCommand('Create task to keep checking while my laptop is closed','desk').kind,'newTask')
})

test('Free, waitlisted, signed-out and expired workspaces can still check locally',()=>{
 for(const state of ['free','waitlist','signedOut','expired','unavailable']){
  const s=laptop(['signedOut','unavailable'].includes(state)?'pro':state==='expired'?'expired':'free')
  if(state==='signedOut')s.prefs.shared.signedIn=false
  if(state==='waitlist')s.plan.waitlisted=true
  if(state==='unavailable')s.plan.online=false
  assert.ok(evidenceScope(s),state)
  assert.equal(watchRelease(s,'desk'),true,state)
  assert.equal(finishRelease(s),true,state)
  assert.match(releaseState(s,'desk').reply,/Production is unconfirmed/)
  assert.deepEqual(s.sent,[])
 }
})

test('one linked agent can read deployment evidence only within the approved source',()=>{
 const s=laptop('free')
 const scope=evidenceScope(agentView(s))
 assert.ok(scope)
 for(const change of [
  d=>d.release.revision='deadbee',d=>d.release.branch='different',d=>d.bindings.work.mail.version++,
  d=>d.live.pc=false,d=>d.sessions.find(x=>x.id==='api').project='different'
 ]){
  const other=structuredClone(s)
  change(other)
  assert.equal(checkDeployment(other,scope,'production'),false)
 }
 assert.equal(checkDeployment(s,scope,'invented'),false)
 assert.ok(checkDeployment(s,scope,'production'))
 assert.equal(checkDeployment(s,scope,'production'),false)
 assert.equal(deploymentResult(agentView(s,'phone')),null)
 s.release.revision='abcdef0'
 assert.equal(deploymentResult(s),null)
})
test('evidence for another build, an inaccessible log or a sleeping agent cannot confirm production',()=>{
 const s=laptop()
 const scope=evidenceScope(s)
 const tasks=structuredClone(s.tasks)
 assert.ok(watchRelease(s,'desk'))
 assert.ok(checkDeployment(s,scope,'staging'))
 assert.equal(deploymentResult(s).title,'Staging only')
 const check=releaseState(s,'desk')
 assert.match(check.reply,/staging only/)
 setReplyDraft(s,'ship',check.reply,check.version)
 assert.ok(checkDeployment(s,scope,'production'))
 assert.match(releaseState(s,'desk').reply,/live in production/)
 assert.ok(replyGate(s,releaseState(s,'desk'),s.drafts.ship,check.version,true).blocked)
 assert.ok(checkDeployment(s,scope,'older'))
 assert.match(releaseState(s,'desk').reply,/earlier revision/)
 assert.ok(checkDeployment(s,scope,'unknown'))
 assert.match(releaseState(s,'desk').reply,/couldn’t verify/)
 assert.equal(s.drafts.ship,check.reply)
 s.live.pc=false
 assert.equal(deploymentResult(s),null)
 assert.equal(checkDeployment(s,scope,'production'),false)
 assert.equal(finishRelease(s),false)
 assert.deepEqual(s.tasks,tasks)
 s.live.pc=true
 assert.ok(finishRelease(s))
 assert.deepEqual(s.sent,[])
 assert.deepEqual(s.agentRuns,[])
})
function send(s,text,follow){
 return execute(s,{device:'desk',kind:'mail',action:'send',account:'work',mailId:'ship',version:inspect(s,'work','mail').version,
  review:writeReview(s,'desk','work','mail','ship'),item:{id:'message-'+s.sent.length,account:'work',text},follow})
}
test('progress is safe in any language and a later confirmed answer closes exactly one commitment',()=>{
 for(const text of ['We are fixing it','One check is still running.','Ich melde mich vor dem Anruf.','I’ll update you before 3 PM']){
  const s=seed()
  const mail=agentView(s).inbox.find(x=>x.id==='ship')
  assert.ok(watchRelease(s,'desk'))
  assert.ok(followSuggested(releaseState(s,'desk'),text))
  assert.ok(send(s,text))
  assert.equal(mailGroup(s,mail,'desk'),'Geni is watching')
  assert.ok(!answered(s))
  assert.equal(s.sent.length,1)
  s.live.vps=false
  assert.ok(!finishRelease(s))
  assert.ok(markDue(s))
  assert.equal(markDue(s),false)
  assert.ok(followDue(s))
  assert.equal(mailGroup(s,mail,'phone'),'Your turn')
  const decision=d=>attention(s,d).filter(x=>x.key==='task-api'||x.key==='mail-ship').length
  assert.equal(decision('desk'),1)
  assert.equal(decision('phone'),1)
  s.live.vps=true
  assert.ok(finishRelease(s))
  assert.equal(decision('phone'),1)
  const check=releaseState(s,'desk')
  assert.ok(!followSuggested(check,check.reply))
  assert.ok(send(s,check.reply,false))
  assert.ok(answered(s))
  assert.ok(!followDue(s))
  assert.equal(s.sent.length,2)
  assert.equal(decision('phone'),0)
 }
})
test('reminders never create a watch and stopping a watch never cancels the reminder',()=>{
 const s=laptop('free')
 assert.ok(send(s,'Checking now.',true))
 assert.equal(s.release.watch,null)
 assert.ok(watchRelease(s,'desk'))
 assert.ok(stopWatch(s,'desk'))
 assert.equal(s.release.followUp,true)
 assert.ok(!finishRelease(s))
 assert.ok(dismissReminder(s))
 assert.ok(!markDue(s))
 assert.equal(s.sent.length,1)
})
test('an explicit final response overrides any automatic suggestion',()=>{
 const s=laptop()
 assert.ok(watchRelease(s,'desk'))
 assert.ok(send(s,'Yes. I will send the release notes tomorrow.',false))
 assert.ok(answered(s))
 assert.ok(!finishRelease(s))
 assert.equal(s.release.watch,null)
 assert.equal(s.release.followUp,undefined)
})
