import assert from 'node:assert/strict'
import test from 'node:test'
import {seed} from './model.js'
import {agentView} from './mcp.js'
import {newPlan,stopManagedWork} from './plans.js'
import {hostedRelease,monitorScope,startHostedWatch,previewDeployment,stopHostedWatch,releaseState,watchRelease,finishRelease,mailGroup} from './attention.js'
import {setReplyDraft,replyGate,outdatedDraft} from './release-drafts.js'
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
  assert.equal(monitorScope(s),null,state)
  assert.equal(startHostedWatch(s,monitorScope(laptop())),false,state)
  assert.equal(watchRelease(s,'desk'),true,state)
  assert.equal(finishRelease(s),true,state)
  assert.match(releaseState(s,'desk').reply,/Production still needs confirmation/)
  assert.deepEqual(s.sent,[])
 }
})

test('the deployment watch needs explicit, current permission for a single revision',()=>{
 const s=laptop()
 const scope=monitorScope(agentView(s))
 assert.ok(scope)
 assert.equal(hostedRelease(s),null)
 assert.equal(previewDeployment(s,'production'),false)
 for(const change of [
  d=>d.release.revision='deadbee',d=>d.bindings.work.mail.version++,
  d=>d.prefs.shared.signedIn=false,d=>d.plan.online=false,
  d=>d.plan.tier='expired',d=>d.sessions.find(x=>x.id==='api').project='different'
 ]){
  const other=structuredClone(s)
  change(other)
  assert.equal(startHostedWatch(other,scope),false)
 }
 assert.ok(startHostedWatch(s,scope))
 assert.equal(startHostedWatch(s,scope),false)
 assert.equal(hostedRelease(agentView(s,'phone')),null)
 assert.equal(previewDeployment(s,'invented'),false)
 s.release.revision='abcdef0'
 assert.equal(previewDeployment(s,'production'),false)
 assert.equal(hostedRelease(s),null)
 assert.ok(stopHostedWatch(s))
})

test('a hosted event during sleep cannot complete a local task or send a reply',()=>{
 const s=laptop()
 const mail=agentView(s).inbox.find(x=>x.id==='ship')
 assert.ok(startHostedWatch(s,monitorScope(s)))
 assert.equal(mailGroup(s,mail,'desk'),'Geni is watching')
 const tasks=structuredClone(s.tasks)
 s.live.pc=false
 assert.ok(previewDeployment(s,'staging'))
 assert.equal(hostedRelease(s).title,'Staging only')
 assert.equal(s.release.passed,47)
 assert.equal(finishRelease(s,'desk'),false)
 assert.deepEqual(s.tasks,tasks)
 s.live.pc=true
 assert.equal(mailGroup(s,mail,'desk'),'Your turn')
 const check=releaseState(s,'desk')
 assert.match(check.reply,/staging only/)
 assert.equal(s.drafts.ship,undefined)
 setReplyDraft(s,'ship',check.reply,check.version)
 assert.ok(previewDeployment(s,'production'))
 const production=releaseState(s,'desk')
 assert.match(production.reply,/live in production/)
 assert.ok(replyGate(s,production,s.drafts.ship,check.version,true).blocked)
 assert.ok(previewDeployment(s,'unknown'))
 assert.match(releaseState(s,'desk').reply,/couldn’t verify/)
 assert.equal(s.drafts.ship,check.reply)
 assert.deepEqual(s.sent,[])
 assert.deepEqual(s.agentRuns,[])
})

test('service interruptions and cancellation preserve the draft and require fresh evidence',()=>{
 const s=laptop()
 assert.ok(startHostedWatch(s,monitorScope(s)))
 assert.ok(previewDeployment(s,'production'))
 const check=releaseState(s,'desk')
 setReplyDraft(s,'ship',check.reply,check.version)
 s.plan.online=false
 assert.equal(hostedRelease(s),null)
 assert.equal(previewDeployment(s,'staging'),false)
 assert.ok(stopHostedWatch(s))
 assert.ok(outdatedDraft(s,releaseState(s,'desk'),s.drafts.ship))
 s.plan.online=true
 assert.ok(startHostedWatch(s,monitorScope(s)))
 stopManagedWork(s)
 assert.equal(hostedRelease(s),null)
 assert.equal(s.drafts.ship,check.reply)
 assert.ok(watchRelease(s,'desk'))
})
