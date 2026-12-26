import test from 'node:test'
import assert from 'node:assert/strict'
import {changeMembership,phoneMember,planAction,signIn} from './access.js'
import {newPlan} from './plans.js'
import {seed,addComputer,canWrite,setPhoneGrant,visible} from './model.js'
import {hostAccess} from './host-geni.js'
import {agentView,inspect} from './mcp.js'
import {scheduleFromText,settleSchedules,jobVisible} from './scheduled-job.js'

function schedule(s,device='desk',host='pc'){
 s.clockOrigin=Date.now()
 const result=scheduleFromText(s,device,'Review builds in 1 minute',{host})
 assert.equal(result.error,undefined)
 const job=s.routines.find(r=>r.id===result.jobId)
 assert.equal(job.host,host)
 return job
}

test('Free jobs run locally with or without a Togle sign-in, including sign-out after scheduling',()=>{
 for(const session of ['signed in','signed out','sign out before run']){
  const s=seed('local')
  s.plan=newPlan()
  if(session==='signed out')signIn(s,'desk',false)
  const job=schedule(s)
  if(session==='sign out before run')signIn(s,'desk',false)
  settleSchedules(s,s.clockOrigin+60_000)
  assert.equal(job.history[0].state,'Ready',session)
  assert.equal(jobVisible(s,'desk',job),true)
 }
})

test('Free scheduling still needs an available computer, CLI allowance and write access',()=>{
 for(const [change,problem] of [
  [s=>{s.live.pc=false},/offline/],
  [s=>{s.checkAllowance={pc:{profile:'work-codex',fresh:true,remaining:5}}},/reserve/],
  [s=>{s.checkAllowance={pc:{profile:'work-codex',fresh:true,remaining:80,signedIn:false}}},/subscription/],
  [s=>{s.prefs.shared.worker='Read only'},/read only/]
 ]){
  const s=seed('local')
  s.plan=newPlan()
  signIn(s,'desk',false)
  const job=schedule(s)
  change(s)
  settleSchedules(s,s.clockOrigin+60_000)
  assert.equal(job.history[0].state,'Skipped')
  assert.match(job.history[0].summary,problem)
 }
})

test('without managed access local work remains usable, remote reads, writes and pairing stop',()=>{
 for(const stop of [
  s=>signIn(s,'desk',false),s=>{s.plan=newPlan()},s=>{s.plan.waitlisted=true;s.plan.tier='free'},
  s=>{s.plan.tier='expired'},s=>{s.plan.online=false}
 ]){
  const s=seed()
  assert.ok(changeMembership(s,'desk','remove',s.membership.version))
  assert.ok(changeMembership(s,'desk','invite',s.membership.version))
  stop(s)
  assert.equal(changeMembership(s,'desk','approve',s.membership.version),false)
  assert.equal(addComputer(s,'desk','Server'),null)
  assert.ok(canWrite(s,'pc','desk'))
  assert.ok(visible(s,'desk','pc'))
  assert.equal(hostAccess(s,'desk','pc'),'online')
  assert.equal(hostAccess(s,'desk','vps'),'denied')
  assert.equal(visible(s,'desk','vps'),false)
  assert.equal(canWrite(s,'vps','desk'),false)
  assert.equal(inspect(s,'work','mail','reader').issue,'denied')
  assert.ok(agentView(s,'desk').inbox.length)
 }
})

test('ending Pro or interrupting the service invalidates phone schedules even after access returns',()=>{
 for(const reason of ['outage','expire']){
  const s=seed()
  const job=schedule(s,'phone')
  if(reason==='expire'){
   assert.ok(planAction(s,'desk','cancel'))
   assert.ok(canWrite(s,'vps','desk'))
  }
  assert.ok(planAction(s,'desk',reason))
  assert.equal(canWrite(s,'vps','desk'),false)
  assert.ok(planAction(s,'desk',reason==='expire'?'preview':'restore'))
  assert.ok(canWrite(s,'vps','desk'))
  settleSchedules(s,s.clockOrigin+60_000)
  assert.equal(job.history[0].state,'Skipped')
  assert.equal(job.history[0].summary,'Access changed.')
 }
})

test('losing Pro or relay availability pauses phone access but owners can revoke shares and remove the phone',()=>{
 for(const stop of [s=>{s.plan.tier='expired'},s=>{s.plan.online=false}]){
  const s=seed()
  const job=schedule(s,'phone')
  assert.ok(phoneMember(s)&&canWrite(s,'pc','phone'))
  stop(s)
  assert.equal(phoneMember(s),false)
  assert.equal(canWrite(s,'pc','phone'),false)
  assert.equal(visible(s,'phone','pc'),false)
  assert.equal(agentView(s,'phone').inbox.length,0)
  assert.equal(hostAccess(s,'phone','pc'),'denied')
  settleSchedules(s,s.clockOrigin+60_000)
  assert.equal(job.history[0].state,'Skipped')
  assert.ok(setPhoneGrant(s,'desk','pc','tasks',false))
  assert.equal(setPhoneGrant(s,'desk','pc','tasks',true),false)
  assert.ok(changeMembership(s,'desk','remove',s.membership.version))
  assert.equal(changeMembership(s,'desk','invite',s.membership.version),false)
 }
})

test('an owned server runs its own saved task when relay access ends',()=>{
 const s=seed()
 const job=schedule(s,'desk','vps')
 s.plan.tier='expired'
 assert.equal(jobVisible(s,'desk',job),false)
 settleSchedules(s,s.clockOrigin+60_000)
 assert.equal(job.history[0].state,'Ready')
 assert.equal(job.host,'vps')
 assert.equal(scheduleFromText(s,'desk','Check logs in 1 minute',{host:'vps'}).jobId,undefined)
})
