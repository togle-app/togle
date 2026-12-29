import assert from 'node:assert/strict'
import test from 'node:test'
import {planAction,signIn,connectStudio} from './access.js'
import {evidenceScope,checkDeployment,deploymentResult} from './attention.js'
import {cases} from './cases.js'
import {sampleState} from './case-seeds.js'
import {agentView} from './mcp.js'
import {hasPro,missingReports,planStatus,restoreReports,serviceReady,setSync,syncReports,waitlist} from './plans.js'

function sample(id){
 const c=cases.find(row=>row.id==='plans-'+id)
 return sampleState(c.mode,c.entry,c.layout,c)
}
const job=s=>s.routines.find(r=>r.id==='weekly')
test('Free and waitlist are independent of sign-in, Pro and provider access',()=>{
 const s=sample('free')
 assert.equal(planStatus(s),'free')
 assert.equal(waitlist(s,'desk',true),false)
 assert.equal(planAction(s,'desk','preview'),false)
 assert.equal(signIn(s,'desk',true),true)
 assert.equal(waitlist(s,'phone',true),false)
 assert.ok(waitlist(s,'desk',true))
 assert.equal(planStatus(s),'waitlist')
 assert.ok(!hasPro(s)&&!setSync(s,'desk',true)&&!connectStudio(s,'desk',true))
 assert.ok(signIn(s,'desk',false))
 assert.equal(planStatus(s),'free')
 assert.ok(signIn(s,'desk',true))
 assert.equal(planStatus(s),'waitlist')
 assert.ok(waitlist(s,'desk',false))
 assert.ok(planAction(s,'desk','preview'))
 assert.ok(hasPro(s))
 assert.ok(!s.liveAI&&!s.plan.sync&&!s.prefs.shared.studio)
 assert.equal(waitlist(s,'desk',true),false)
})
test('renewal is reversible and period end releases only managed work',()=>{
 const s=sample('pro')
 s.drafts.ship='Leave my draft here'
 const history=structuredClone(job(s).history)
 assert.ok(setSync(s,'desk',true))
 assert.ok(connectStudio(s,'desk',true))
 s.prefs.desk.microphone='Togle Microphone'
 s.prefs.desk.studioMeetings=true
 assert.ok(checkDeployment(s,evidenceScope(s),'staging'))
 const version=s.release.version
 assert.equal(planAction(s,'desk','expire'),false)
 assert.equal(planAction(s,'phone','cancel'),false)
 assert.ok(planAction(s,'desk','cancel')&&serviceReady(s))
 assert.ok(planAction(s,'desk','resume'))
 assert.equal(planAction(s,'desk','expire'),false)
 assert.ok(planAction(s,'desk','cancel')&&planAction(s,'desk','expire'))
 assert.equal(planStatus(s),'expired')
 assert.ok(deploymentResult(s)&&s.release.version===version&&!s.plan.sync)
 assert.ok(!s.prefs.shared.studio&&!s.prefs.desk.studioMeetings)
 assert.equal(s.prefs.desk.microphone,'System default')
 assert.equal(s.drafts.ship,'Leave my draft here')
 assert.deepEqual(job(s).history,history)
 assert.equal(restoreReports(s,'desk'),false)
})
test('a hosted outage pauses opt-in report sync and recovery adds only new rows',()=>{
 const s=sample('outage')
 assert.ok(!serviceReady(s)&&hasPro(s))
 const report=job(s).history[0]
 job(s).history.push({...report,id:'new',private:'never upload'})
 syncReports(s)
 assert.equal(s.plan.backup.length,1)
 assert.ok(planAction(s,'desk','restore'))
 syncReports(s)
 assert.equal(s.plan.backup.length,2)
 assert.equal(s.plan.backup[1].private,undefined)
 assert.ok(setSync(s,'desk',false))
 job(s).history.push({...report,id:'third'})
 syncReports(s)
 assert.equal(s.plan.backup.length,2)
})
test('restoring reports preserves current data and the phone never inherits backup or private deployment evidence',()=>{
 const s=sample('restore')
 assert.equal(missingReports(s).length,1)
 assert.equal(restoreReports(s,'phone'),false)
 assert.ok(restoreReports(s,'desk'))
 job(s).history[0].summary='Newer local changes'
 assert.ok(!restoreReports(s,'desk'))
 assert.equal(job(s).history[0].summary,'Newer local changes')
 assert.ok(checkDeployment(s,evidenceScope(s),'staging'))
 const projected=agentView(s,'phone')
 assert.equal(projected.release.deployment,undefined)
 assert.equal(projected.plan.backup,undefined)
 assert.ok(signIn(s,'desk',false))
 assert.ok(deploymentResult(s)&&!s.plan.sync)
})
