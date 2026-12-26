import assert from 'node:assert/strict'
import test from 'node:test'
import {seed,setPhoneGrant} from './model.js'
import {agentView,bind,unbind} from './mcp.js'
import {sampleState} from './case-seeds.js'
import {statusCases} from './cases-status.js'
import {
 applySourceCheck,removeSourceCheck,reviewSourceCheck,reviewSourceRemoval,scheduledSources,
 settleSourceChecks,sourceReviewLifetime,sourceReviewProblem,sourceRows,sourceStatus
} from './check-status.js'

const stateFor=slug=>{
 const trial=statusCases[0].items.find(row=>row[0]===slug)[2]
 return sampleState(trial.mode||'daily',trial.entry,trial.layout,trial)
}
const status=(s,device='desk',account='work',service='mail')=>sourceStatus(s,device,account,service)
const plan=(s,device='desk',account='work',service='mail')=>reviewSourceCheck(s,device,account,service)
const removal=(s,device='desk')=>reviewSourceRemoval(s,device,'work','mail')
const worker=s=>s.agents.find(a=>a.id==='office')

test('browsing source status reads no private content and starts no work',()=>{
 const s=seed(),before=structuredClone(s)
 const all=sourceRows(s,'desk','inbox')
 assert.deepEqual(all.map(x=>x.key),['work:mail','work:slack','work:jira','personal:mail'])
 assert.deepEqual(sourceRows(s,'desk','calendar','personal').map(x=>x.key),['personal:cal'])
 assert.deepEqual(sourceRows(s,'phone','unknown'),[])
 assert.equal(plan(s,'desk','work','github'),null)
 assert.equal(plan(s,'desk','personal','jira'),null)
 assert.equal(plan(s,'other'),null)
 assert.doesNotMatch(JSON.stringify(all),/draft|Maya|work-codex|storefront|northstar/i)
 assert.deepEqual(s,before)
})

test('a one-time read never creates a schedule or changes an existing one',()=>{
 const s=stateFor('inbox'),before=structuredClone(s)
 const reviewed=plan(s)
 assert.ok(applySourceCheck(s,'desk',reviewed,'once'))
 assert.equal(status(s).schedule,'off')
 assert.equal(status(s).updated,'9:15 AM')
 assert.equal(applySourceCheck(s,'desk',reviewed,'schedule'),false)
 assert.ok(applySourceCheck(s,'desk',plan(s),'schedule'))
 assert.equal(status(s).next,'Tomorrow at 9:00 AM')
 assert.ok(applySourceCheck(s,'desk',plan(s),'once'))
 assert.equal(status(s).schedule,'active')
 assert.ok(applySourceCheck(s,'desk',plan(s),'pause'))
 assert.ok(applySourceCheck(s,'desk',plan(s),'once'))
 assert.equal(status(s).next,'Paused')
 assert.ok(applySourceCheck(s,'desk',plan(s),'resume'))
 assert.equal(scheduledSources(s,'desk').length,1)
 assert.equal(status(s,'desk','work','slack').schedule,'off')
 assert.equal(status(s,'desk','personal').schedule,'off')
 const {sourceChecks,...rest}=s
 assert.deepEqual(rest,before)
 assert.deepEqual(Object.keys(sourceChecks),['work:mail'])
})

test('calendar checks have their own cadence and the local Claude CLI can only check once',()=>{
 const s=stateFor('calendar')
 const calendar=plan(s,'desk','work','cal')
 assert.equal(calendar.cadence,'Every 30 minutes')
 assert.ok(applySourceCheck(s,'desk',calendar,'schedule'))
 assert.equal(status(s,'desk','work','cal').next,'Today at 9:30 AM')
 assert.deepEqual(s.sent,[])
 const local=plan(s,'desk','personal','cal')
 assert.equal(local.tool,'Claude Code')
 assert.equal(applySourceCheck(s,'desk',local,'schedule'),false)
 assert.ok(applySourceCheck(s,'desk',local,'once'))
 assert.equal(status(s,'desk','personal','cal').schedule,'off')
 assert.ok(setPhoneGrant(s,'desk','pc','setupChecks',true))
 assert.equal(applySourceCheck(s,'phone',plan(s,'phone','personal','cal'),'once'),false)
 const split=stateFor('host')
 const remote=plan(split,'desk','work','cal')
 assert.equal(remote.host,'vps')
 assert.equal(remote.zone,'UTC')
 assert.equal(applySourceCheck(split,'desk',remote,'once'),false)
 assert.equal(split.sourceChecks,undefined)
})

test('failed verification keeps the last good update, report count and source data',()=>{
 const s=stateFor('failed')
 const prior=structuredClone(s.data)
 assert.equal(status(s).latest.failed,true)
 assert.equal(status(s).updated,'9:14 AM')
 assert.equal(status(s).schedule,'off')
 const count=status(s).count
 assert.ok(applySourceCheck(s,'desk',plan(s),'schedule'))
 assert.equal(status(s).latest.failed,false)
 assert.equal(status(s).schedule,'active')
 s.failedSourceCheck='work:mail'
 assert.ok(applySourceCheck(s,'desk',plan(s),'once'))
 assert.equal(status(s).latest.failed,true)
 assert.equal(status(s).schedule,'active')
 assert.equal(status(s).count,count)
 assert.deepEqual(s.data,prior)
 // A new result with a mismatched tenant cannot be published.
 s.data[s.bindings.work.mail.source].push({id:'wrong',account:'personal',subject:'Other tenant'})
 assert.ok(applySourceCheck(s,'desk',plan(s),'once'))
 assert.equal(status(s).latest.failed,true)
 assert.equal(status(s).count,count)
})

test('a Codex read requires an idle worker and a valid subscription reading strictly above reserve',()=>{
 for(const patch of [
  {fresh:false},{remaining:20},{remaining:9},{remaining:101},{remaining:NaN},
  {signedIn:false},{subscribed:false}
 ]){
  const s=stateFor('reserve')
  s.checkAllowance.pc={profile:'work-codex',fresh:true,remaining:58,...patch}
  for(const action of ['once','schedule'])assert.equal(applySourceCheck(s,'desk',plan(s),action),false)
  assert.equal(status(s).latest,null)
 }
 const s=seed()
 assert.ok(bind(s,'work',{mail:'reader'}))
 assert.match(plan(s).problem,/busy/)
 assert.equal(applySourceCheck(s,'desk',plan(s),'schedule'),false)
 s.tasks.find(t=>t.id==='api').status='ready'
 assert.ok(applySourceCheck(s,'desk',plan(s),'schedule'))
 assert.equal(status(s).next,'Today at 11:00 AM')
 s.checkAllowance={vps:{profile:'work-codex-remote',fresh:false}}
 assert.ok(applySourceCheck(s,'desk',plan(s),'pause'))
 assert.equal(applySourceCheck(s,'desk',plan(s),'resume'),false)
})

test('a review expires in five minutes and cannot cross identities, grants, workers or versions',()=>{
 const s=seed(),at=123456,review=reviewSourceCheck(s,'desk','work','mail',at)
 assert.equal(sourceReviewLifetime,300000)
 assert.equal(sourceReviewProblem(s,'desk',review,at+sourceReviewLifetime-1),'')
 for(const now of [at-1,at+sourceReviewLifetime,NaN])assert.equal(applySourceCheck(s,'desk',review,'once',now),false)
 assert.equal(applySourceCheck(s,'phone',review,'once',at),false)
 assert.equal(applySourceCheck(s,'desk',review,'pause',at),false)
 assert.equal(applySourceCheck(s,'desk',review,'other',at),false)
 for(const mutate of [
  x=>{worker(x).project='other'},x=>{worker(x).profile='other'},x=>{worker(x).host='vps'},
  x=>{worker(x).tools.mail.source='personal/mail/42'},x=>{worker(x).tools.mail.actions=[]},
  x=>{x.live.pc=false},x=>{x.profiles.find(p=>p.id==='work-codex').hidden=true},
  x=>{x.prefs.shared.reserve=45},x=>unbind(x,'work','mail'),x=>bind(x,'work',{mail:'reader'})
 ]){
  const changed=structuredClone(s)
  mutate(changed)
  assert.equal(applySourceCheck(changed,'desk',review,'schedule',at),false,String(mutate))
  assert.equal(changed.sourceChecks,undefined)
 }
 assert.ok(applySourceCheck(s,'desk',review,'once',at))
 assert.equal(applySourceCheck(s,'desk',review,'once',at),false)
})

test('summary, private conversation and setup grants are independent on the phone',()=>{
 const s=stateFor('reports')
 const projected=agentView(s,'phone')
 assert.equal(status(projected,'phone').summaryOnly,true)
 assert.equal(plan(projected,'phone'),null)
 assert.equal(plan(projected,'desk'),null)
 assert.ok(setPhoneGrant(s,'desk','pc','setupChecks',true))
 const p=plan(agentView(s,'phone'),'phone')
 assert.ok(applySourceCheck(s,'phone',p,'once'))
 assert.equal(status(s,'phone').summaryOnly,true)
 assert.ok(setPhoneGrant(s,'desk','pc','inbox',false))
 settleSourceChecks(s)
 const hidden=agentView(s,'phone')
 assert.equal(status(hidden,'phone'),null)
 assert.deepEqual(sourceRows(hidden,'phone','inbox'),[])
 assert.deepEqual(hidden.sourceChecks,{})
 assert.ok(status(s,'desk'))
})

test('regranting setup never restarts delegated checks without a new verified read',()=>{
 const s=stateFor('revoke')
 const first=plan(s,'phone')
 assert.equal(status(s,'phone').schedule,'active')
 assert.ok(setPhoneGrant(s,'desk','pc','setupChecks',false))
 settleSourceChecks(s)
 assert.equal(status(s).schedule,'verify')
 assert.equal(plan(s,'phone'),null)
 assert.ok(setPhoneGrant(s,'desk','pc','setupChecks',true))
 settleSourceChecks(s)
 assert.equal(status(s,'phone').next,'Paused')
 assert.equal(applySourceCheck(s,'phone',first,'pause'),false)
 assert.equal(applySourceCheck(s,'phone',plan(s,'phone'),'resume'),false)
 assert.ok(applySourceCheck(s,'phone',plan(s,'phone'),'once'))
 assert.equal(status(s).schedule,'verify')
 assert.ok(applySourceCheck(s,'phone',plan(s,'phone'),'schedule'))
 assert.equal(status(s).schedule,'active')
 assert.equal(status(s,'phone').summaryOnly,true)
})

test('temporary disconnection never moves a binding, and reassignment does not adopt its schedule',()=>{
 const s=stateFor('revoke')
 s.live.pc=false
 settleSourceChecks(s)
 assert.equal(plan(s),null)
 assert.equal(status(s).schedule,'active')
 assert.equal(status(s).updated,'9:15 AM')
 s.live.pc=true
 assert.ok(bind(s,'work',{mail:'reader'}))
 settleSourceChecks(s)
 assert.equal(status(s).host,'vps')
 assert.equal(status(s).schedule,'off')
 assert.equal(status(s).latest,null)
 assert.equal(scheduledSources(s,'phone').length,0)
})

test('losing the read grant or device membership retires delegated work but leaves local checks alone',()=>{
 for(const revoke of [
  s=>setPhoneGrant(s,'desk','pc','inbox',false),
  s=>{s.membership.paired=false},
  s=>{s.prefs.shared.signedIn=false}
 ]){
  const s=stateFor('revoke')
  assert.ok(applySourceCheck(s,'desk',plan(s,'desk','work','cal'),'schedule'))
  const open=plan(s,'phone')
  revoke(s)
  settleSourceChecks(s)
  assert.equal(status(s).schedule,'verify')
  assert.equal(status(s,'desk','work','cal').schedule,'active')
  assert.equal(status(s,'phone'),null)
  assert.equal(applySourceCheck(s,'phone',open,'pause'),false)
 }
})

test('removal needs an owner, current review and schedule access, and keeps the last report',()=>{
 const s=stateFor('remove')
 const previous=structuredClone(s)
 assert.equal(removal(s,'phone'),null)
 const approved=removal(s)
 assert.equal(removeSourceCheck(s,'phone',approved),false)
 assert.equal(removeSourceCheck(s,'desk',approved,approved.plan.issued+sourceReviewLifetime),false)
 assert.equal(removeSourceCheck(s,'desk',{...approved,action:'pause'}),false)
 assert.ok(removeSourceCheck(s,'desk',approved))
 assert.equal(removeSourceCheck(s,'desk',approved),false)
 assert.equal(status(s).schedule,'off')
 assert.equal(status(s).updated,'9:15 AM')
 assert.deepEqual(status(s).latest,status(previous).latest)
 assert.deepEqual(scheduledSources(s,'desk'),[])
 for(const key of ['bindings','agents','threads','routines','data','drafts'])assert.deepEqual(s[key],previous[key])
 assert.ok(applySourceCheck(s,'desk',plan(s),'once'))
})

test('another device can invalidate a pending removal by pausing or withdrawing access',()=>{
 for(const key of ['pause','schedule','setupChecks','terminal','tasks']){
  const s=stateFor('remove-stale')
  const previous=removal(agentView(s,'phone'),'phone')
  assert.ok(previous)
  if(key==='pause')assert.ok(applySourceCheck(s,'desk',plan(s),'pause'))
  else assert.ok(setPhoneGrant(s,'desk','pc',key,false))
  settleSourceChecks(s)
  assert.equal(removeSourceCheck(s,'phone',previous),false)
  if(key==='pause')assert.ok(removeSourceCheck(s,'phone',removal(s,'phone')))
  else{
   assert.equal(removal(s,'phone'),null)
   if(key!=='setupChecks')assert.equal(scheduledSources(s,'phone').length,0)
   assert.ok(removeSourceCheck(s,'desk',removal(s)))
  }
  assert.equal(status(s).schedule,'off')
 }
})

test('restoring ordinary schedule access does not revive an earlier removal confirmation',()=>{
 const s=stateFor('remove-stale')
 const old=removal(s,'phone')
 assert.ok(setPhoneGrant(s,'desk','pc','schedule',false))
 assert.ok(setPhoneGrant(s,'desk','pc','schedule',true))
 settleSourceChecks(s)
 assert.equal(status(s).schedule,'active')
 assert.equal(removeSourceCheck(s,'phone',old),false)
 assert.ok(removeSourceCheck(s,'phone',removal(s,'phone')))
})
