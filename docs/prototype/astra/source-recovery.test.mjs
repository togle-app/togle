import test from 'node:test'
import assert from 'node:assert/strict'
import {seed} from './model.js'
import {agentView,inspect} from './mcp.js'
import {fixtures} from './case-seeds.js'
import {sourceStatus} from './check-status.js'
import {currentRecovery,failedSources,recoveryTarget,retrySource,previewSetup,setupPending} from './source-recovery.js'

function fixture(name='partialMail',kind='mail'){
 const s=seed()
 fixtures[name](s)
 const t=recoveryTarget(agentView(s,'desk'),'desk','personal',kind)
 assert.ok(t)
 return {s,t}
}
test('opening an access failure does not run a check, start another session or clear the failure',()=>{
 const {s,t}=fixture()
 const before=structuredClone(s)
 assert.deepEqual([t.profile,t.host,t.project,t.tool],['personal-claude','pc','experiments','Gmail'])
 assert.equal(currentRecovery(s,'desk',t),true)
 assert.match(retrySource(s,'desk',t).error,/unavailable/)
 assert.deepEqual(s,before)
 assert.ok(previewSetup(s,'desk',t))
 assert.ok(retrySource(s,'desk',t).ok)
 assert.equal(inspect(s,'personal','mail').ready,true)
 assert.equal(sourceStatus(s,'desk','personal','mail').schedule,'off')
 assert.equal(currentRecovery(s,'desk',t),false)
 for(const key of ['bindings','data','sessions','drafts','replies','agentRuns','accountChats'])
  assert.deepEqual(s[key],before[key])
 assert.deepEqual(Object.keys(s.sourceChecks),['personal:mail'])
})
test('a tool issue cannot mask changed identity, permissions or ownership',()=>{
 for(const mutate of [
  (s,a)=>{a.tools.mail.source=s.bindings.work.mail.source},
  (s,a)=>{a.project='different'},
  (s,a)=>{a.profile='personal-codex'},
  (s,a)=>{a.host='vps'},
  (s,a)=>{delete a.tools.mail},
  (s,a)=>{s.live[a.host]=false},
  (s,a)=>{s.profiles.find(p=>p.id===a.profile).hidden=true},
  s=>{s.bindings.personal.mail.version++},
  s=>{delete s.bindings.personal.mail},
 ]){
  const {s,t}=fixture()
  mutate(s,s.agents.find(a=>a.id===t.id))
  const before=structuredClone(s)
  assert.ok(!currentRecovery(s,'desk',t))
  assert.ok(!previewSetup(s,'desk',t))
  assert.ok(!retrySource(s,'desk',t).ok)
  assert.deepEqual(s,before)
 }
})
test('phone feed access does not grant a setup terminal, and remote work stays on the remote computer',()=>{
 const {s,t}=fixture()
 assert.equal(recoveryTarget(s,'phone','personal','mail'),null)
 assert.equal(recoveryTarget(agentView(s,'phone'),'desk','personal','mail'),null)
 assert.ok(!previewSetup(s,'phone',t))
 assert.ok(!retrySource(s,'phone',t).ok)
 const remote=seed('expired')
 const other=recoveryTarget(remote,'desk','work','cal')
 assert.equal(other.host,'vps')
 assert.match(retrySource(remote,'desk',other).error,/owns this connection/)
})
test('a failed read after setup keeps recovery open and preserves the last good report',()=>{
 const {s,t}=fixture('calendarAccess','cal')
 const key='personal:cal'
 const report={count:3,at:530}
 s.sourceChecks={[key]:{binding:t.binding,version:3,schedule:'off',report}}
 s.failedSourceCheck=key
 assert.ok(previewSetup(s,'desk',t))
 assert.ok(retrySource(s,'desk',t).error)
 assert.deepEqual(s.sourceChecks[key].report,report)
 assert.equal(s.sourceChecks[key].last.failed,true)
 assert.ok(currentRecovery(s,'desk',t))
 assert.ok(setupPending(s,'desk',t))
 assert.ok(retrySource(s,'desk',t).ok)
 assert.equal(s.sourceChecks[key].last.failed,false)
 assert.equal(inspect(s,'personal','mail').ready,true)
 assert.equal(inspect(s,'personal','cal').ready,true)
})
test('an interactive app does not grant background access',()=>{
 const {s,t}=fixture('codexMail')
 assert.equal(t.cli,'Codex')
 assert.equal(t.appOnly,true)
 assert.match(retrySource(s,'desk',t).error,/no mail MCP/)
 assert.equal(inspect(s,'personal','mail').ready,false)
 assert.ok(previewSetup(s,'desk',t))
 assert.ok(retrySource(s,'desk',t).ok)
 assert.ok(inspect(s,'personal','mail').ready)
 assert.equal(setupPending(s,'desk',t),false)
 assert.equal(s.sent.length,0)
})
test('a transient report failure can retry without setup and without enabling a schedule',()=>{
 const s=seed()
 fixtures.statusFailed(s)
 const t=recoveryTarget(s,'desk','work','mail')
 assert.equal(t.issue,'check')
 assert.equal(failedSources(s,['mail'],'personal').length,0)
 assert.equal(failedSources(s,['cal'],'all').length,0)
 assert.equal(failedSources(s,['mail'],'all')[0].stale,true)
 assert.ok(retrySource(s,'desk',t).ok)
 assert.equal(sourceStatus(s,'desk','work','mail').schedule,'off')
 assert.equal(recoveryTarget(s,'desk','work','mail'),null)
})
