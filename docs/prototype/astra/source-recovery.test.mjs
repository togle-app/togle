import test from 'node:test'
import assert from 'node:assert/strict'
import {seed} from './model.js'
import {agentView,connectionOwner,inspect,inboxItems,repair} from './mcp.js'
import {saveThreadReminder,threadReminder} from './follow-up.js'
import {fixtures} from './case-seeds.js'
import {sourceStatus} from './check-status.js'
import {replaceMailbox,replacementChoices,accountTerminal,inspectTerminal,chooseMailbox,linkedMailbox,mailboxChoices,terminalEvents,currentRecovery,failedSources,recoveryTarget,retrySource,previewSetup,setupPending} from './source-recovery.js'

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
 assert.ok(previewSetup(s,'desk',t,sourceOwner(s,'desk',t)))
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
import {signInSource,sourceOwner} from './source-recovery.js'
test('calendar sign-in rechecks only the matching identity and returns to the same agenda',()=>{
 const {s,t}=fixture('calendarAccess','cal')
 const previous=structuredClone(s.sourceChecks)
 const owner=sourceOwner(s,'desk',t)
 assert.match(signInSource(s,'desk',t,{...owner,providerId:'other-google-account'}).error,/No events were read/)
 assert.deepEqual(s.sourceChecks,previous)
 assert.ok(!setupPending(s,'desk',t))
 assert.ok(!signInSource(s,'phone',t,owner).ok)
 assert.ok(signInSource(s,'desk',t,owner).ok)
 assert.equal(inspect(s,'personal','cal').ready,true)
 assert.ok(!signInSource(s,'desk',t,owner).ok)
 assert.equal(sourceOwner(agentView(s,'phone'),'phone',t),null)
})
test('an expired Inbox rejects a missing, different or stale callback before any read',()=>{
 const {s,t}=fixture('emailAccess')
 const owner=sourceOwner(s,'desk',t)
 assert.equal(owner.address,'alex.m@example.net')
 for(const callback of [null,{...owner,providerId:'another-id'},{...owner,route:'another-session'}]){
  assert.match(signInSource(s,'desk',t,callback).error,/No messages were read/)
  assert.equal(setupPending(s,'desk',t),false)
  assert.ok(retrySource(s,'desk',t).error)
  assert.equal(inboxItems(s).length,0)
 }
 assert.equal(previewSetup(s,'desk',t),false)
 const other=structuredClone(s)
 other.profiles.find(p=>p.id===t.profile).generation=99
 assert.ok(signInSource(other,'desk',t,owner).error)
 assert.ok(signInSource(s,'desk',t,owner).ok)
 assert.ok(inboxItems(s).some(m=>m.id==='dinner'))
 assert.equal(s.sourceChecks['personal:mail'].schedule,'off')
})
test('remote setup shares the account and profile checks used by local recovery',()=>{
 const s=seed('expired'),r=inspect(s,'work','cal'),owner=connectionOwner(s,r)
 const verify=callback=>repair(s,'work','cal','planner','desk',callback)
 assert.equal(verify(),false)
 assert.equal(verify({...owner,providerId:'other-user'}),false)
 assert.equal(verify({...owner,route:'other-computer'}),false)
 s.profiles.find(p=>p.id===r.profile).generation=49
 assert.equal(verify(owner),false)
 assert.equal(inspect(s,'work','cal').issue,'expired')
 const fresh=connectionOwner(s,inspect(s,'work','cal'))
 assert.ok(verify(fresh))
 assert.equal(verify(fresh),false)
})
test('a reminder follows the verified original Gmail mailbox to another CLI only',()=>{
 for(const id of ['primary','secondary']){
  const s=seed(),m=inboxItems(s).find(m=>m.id==='dinner')
  saveThreadReminder(s,m,800,null)
  const key=threadReminder(s,m).key
  fixtures.codexMail(s)
  const t=recoveryTarget(s,'desk','personal','mail')
  assert.ok(chooseMailbox(s,'desk',t,id).ok)
  assert.ok(retrySource(s,'desk',t).ok)
  if(id==='primary')assert.equal(threadReminder(s,inboxItems(s).find(row=>row.id===m.id)).key,key)
  else assert.equal(threadReminder(s,m),undefined)
  assert.deepEqual(Object.keys(s.followUps),[key])
 }
})
test('a failed read after setup keeps recovery open and preserves the last good report',()=>{
 const {s,t}=fixture('calendarAccess','cal')
 const key='personal:cal'
 const report={count:3,at:530}
 s.sourceChecks={[key]:{binding:t.binding,version:3,schedule:'off',report}}
 s.failedSourceCheck=key
 assert.ok(previewSetup(s,'desk',t,sourceOwner(s,'desk',t)))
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
test('two Gmail links require a local, explicit choice and a successful read on the same agent',()=>{
 const {s,t}=fixture('codexMail')
 assert.equal(t.cli,'Codex')
 assert.equal(t.appOnly,true)
 const normal=structuredClone(s.sessions)
 assert.equal(mailboxChoices(s,'desk',t).length,2)
 assert.equal(mailboxChoices(s,'phone',t).length,0)
 assert.equal(linkedMailbox(s,'desk',t),null)
 assert.match(retrySource(s,'desk',t).error,/Choose the Gmail mailbox/)
 assert.equal(inspect(s,'personal','mail').ready,false)
 assert.equal(previewSetup(s,'desk',t),false)
 assert.ok(!chooseMailbox(s,'desk',t,'missing').ok)
 assert.ok(!chooseMailbox(s,'phone',t,'primary').ok)
 assert.ok(chooseMailbox(s,'desk',t,'primary').ok)
 assert.equal(linkedMailbox(s,'desk',t),'alex.m@example.net')
 assert.equal(inspect(s,'personal','mail').ready,false)
 assert.ok(inspectTerminal(s,'desk',t,'/mcp'))
 assert.match(terminalEvents(s,'desk',t).at(-1).status,/No direct mail tools/)
 assert.ok(inspectTerminal(s,'desk',t,'status'))
 assert.equal(terminalEvents(s,'desk',t).at(-1).status,'Read access available')
 assert.equal(inspectTerminal(s,'desk',t,'send something'),false)
 const phone=agentView(s,'phone')
 assert.ok(!phone.accountTerminals)
 assert.ok(!JSON.stringify(phone.agents).includes('alex.team@example.net'))
 assert.equal(terminalEvents(s,'phone',t).length,0)
 assert.deepEqual(normal,s.sessions)
 assert.ok(retrySource(s,'desk',t).ok)
 assert.ok(inspect(s,'personal','mail').ready)
 assert.equal(setupPending(s,'desk',t),false)
 assert.equal(s.sent.length,0)
 const after=accountTerminal(s,'desk','personal','mail')
 assert.equal(after.key,t.key)
 assert.equal(after.link,'primary')
 assert.equal(terminalEvents(s,'desk',after).length,4)
 assert.equal(terminalEvents(s,'desk',after).at(-1).status,'Check complete · Read only')
 assert.equal(terminalEvents(s,'desk',accountTerminal(s,'desk','personal','cal')).length,0)
 assert.deepEqual(s.sessions,normal)
 inspect(s,'personal','mail').tool.links.shift()
 assert.ok(inspect(s,'personal','mail').ready)
 inspect(s,'personal','mail').tool.links=[]
 assert.equal(inspect(s,'personal','mail').issue,'identity')
 assert.equal(terminalEvents(s,'desk',after).length,0)
})
test('an explicitly chosen empty mailbox does not expose mail from another link',()=>{
 const {s,t}=fixture('codexMail')
 assert.ok(chooseMailbox(s,'desk',t,'secondary').ok)
 assert.ok(retrySource(s,'desk',t).ok)
 assert.equal(accountTerminal(s,'desk','personal','mail').link,'secondary')
 assert.equal(sourceStatus(s,'desk','personal','mail').count,0)
 assert.deepEqual(agentView(s).mail,[])
})
test('changed links cannot be used for stale selection or recovery',()=>{
 const {s,t}=fixture('codexMail')
 assert.ok(chooseMailbox(s,'desk',t,'primary').ok)
 inspect(s,'personal','mail').tool.links.pop()
 assert.ok(!currentRecovery(s,'desk',t))
 assert.ok(!retrySource(s,'desk',t).ok)
 assert.ok(!chooseMailbox(s,'desk',t,'primary').ok)
 assert.equal(agentView(s).mail.length,0)
})
test('one transcript follows an account, area and assignment while other agents remain separate',()=>{
 const s=seed()
 const mail=accountTerminal(s,'desk','work','mail')
 const slack=accountTerminal(s,'desk','work','slack')
 const cal=accountTerminal(s,'desk','work','cal')
 const home=accountTerminal(s,'desk','personal','mail')
 assert.equal(mail.key,slack.key)
 assert.notEqual(mail.key,cal.key)
 assert.notEqual(mail.key,home.key)
 const original=structuredClone(s)
 for(let i=0;i<50;i++)assert.equal(accountTerminal(s,'desk','work','mail').key,mail.key)
 assert.deepEqual(s,original)
 assert.ok(inspectTerminal(s,'desk',mail,'/mcp'))
 assert.ok(inspectTerminal(s,'desk',slack,'status'))
 assert.equal(terminalEvents(s,'desk',mail).length,2)
 assert.equal(terminalEvents(s,'desk',cal).length,0)
 assert.equal(terminalEvents(s,'desk',home).length,0)
 s.bindings.work.mail.version++
 assert.equal(terminalEvents(s,'desk',mail).length,0)
 assert.equal(inspectTerminal(s,'desk',mail,'status'),false)
 assert.deepEqual(s.sessions,original.sessions)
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

test('a successful check can be changed only after a verified mailbox switch',()=>{
 const s=seed('local')
 fixtures.emptyMailbox(s)
 const original=accountTerminal(s,'desk','personal','mail')
 assert.equal(replacementChoices(s,'desk',original).length,2)
 assert.deepEqual(replacementChoices(s,'phone',original),[])
 s.failedSourceCheck='personal:mail'
 assert.ok(replaceMailbox(s,'desk',original,'primary').error)
 assert.equal(sourceStatus(s,'desk','personal','mail').count,0)
 assert.equal(accountTerminal(s,'desk','personal','mail').link,'secondary')
 assert.ok(replaceMailbox(s,'desk',original,'primary').ok)
 const current=accountTerminal(s,'desk','personal','mail')
 assert.equal(current.link,'primary')
 assert.notEqual(original.binding,current.binding)
 assert.ok(terminalEvents(s,'desk',current).every(x=>!x.status.includes('team@example')))
 assert.ok(replaceMailbox(s,'desk',original,'secondary').error)
 const id=agentView(s).mail[0].id
 s.drafts[id]='Saved for this mailbox'
 assert.ok(replaceMailbox(s,'desk',current,'secondary').ok)
 assert.equal(agentView(s).mail.length,0)
 assert.ok(replaceMailbox(s,'desk',accountTerminal(s,'desk','personal','mail'),'primary').ok)
 assert.equal(s.drafts[id],'Saved for this mailbox')
 assert.equal(agentView(s).mail[0].id,id)
 assert.equal(s.sent.length,0)
})
