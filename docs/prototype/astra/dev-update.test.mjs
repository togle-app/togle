import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,scheduleSample} from './model.js'
import {agentView} from './mcp.js'
import {beginDevUpdate,devState,advanceDevUpdate} from './dev-update.js'
import {fixtures} from './case-seeds.js'
import {continueSaved,savedSource} from './session-state.js'
import {closeForUpdate,reopenRecipient,resumeOffer,restoreOffer,restoreSavedSession} from './session-recovery.js'
import {recordTalk,sampleAgentCheck,settleTalk,waitReason,nextTalk,writePrompt,withdrawUnread,sessionMessages,submitPrompt} from './terminal-talk.js'

const afterUpdate=()=>{
 const s=seed('local')
 fixtures.terminalContinue(s)
 return structuredClone(s)
}
test('The first outgoing message keeps a restored teammate resumable after another update',()=>{
 const s=afterUpdate(),[x]=s.sessions
 for(const q of s.talkLog)assert.ok(withdrawUnread(s,q.id,q.to))
 x.archived=true
 assert.ok(restoreSavedSession(s,'desk',x.id,restoreOffer(s,'desk',x)))
 assert.ok(reopenRecipient(s,'desk',x.id,resumeOffer(s,'desk',x).source))
 const request='Ask Market & Design to review'
 writePrompt(s,'desk:'+x.id+':'+x.tabs[0].id,request)
 assert.deepEqual(submitPrompt(s,'desk',x.id,request).contacts,['lead'])
 assert.ok(closeForUpdate(s,x))
 assert.ok(resumeOffer(s,'desk',x).source)
 assert.equal(x.conversation,'saved')
})
test('Continue attaches a verified earlier conversation to its original task once',()=>{
 const s=seed('local')
 fixtures.terminalRecover(s)
 const [x,other]=s.sessions
 const task=structuredClone(s.tasks[0])
 const earlier={id:x.recovery.copy,tool:x.tool,host:x.host,profile:x.tabs[0].profile,account:x.account,project:x.project,location:'saved',version:1}
 const log=structuredClone(x.tabs[0].log)
 const window1=resumeOffer(s,'desk',x)
 const window2=resumeOffer(s,'desk',x)
 assert.ok(window1.source)
 assert.equal(window1.first,false)
 assert.ok(x.closed)
 s.earlier=[earlier]
 assert.equal(savedSource(s,'desk',earlier),null)
 assert.ok(reopenRecipient(s,'desk',x.id,window1.source))
 assert.equal(reopenRecipient(s,'desk',x.id,window2.source),false)
 assert.equal(continueSaved(s,'desk',earlier.id,'stale'),false)
 assert.equal(x.thread,'saved-delivery')
 assert.equal(x.historyCopy,earlier.id)
 assert.equal(x.title,'Togle Stu - Delivery')
 assert.deepEqual(x.tabs[0].log,log)
 assert.equal(s.drafts['desk:delivery:root'],'Share the results with me first.')
 assert.deepEqual(s.tasks[0],task)
 assert.equal(x.id,task.agent)
 assert.equal(s.sessions.length,2)
 assert.equal(other.closed,undefined)
})
test('a changed task, competing owner, or changed verification invalidates a saved click',()=>{
 for(const mutate of [
  (s,x)=>x.recovery.version++,
  (s,x)=>x.recovery.thread='changed',
  (s,x)=>x.recovery.state='ambiguous',
  (s,x)=>x.recovery.state='in-use',
  (s,x)=>x.recovery.state='interrupted',
  (s,x)=>x.recovery.state='independent',
  (s,x)=>s.sessions[1].thread=x.recovery.thread,
  (s,x)=>s.sessions[1].id=x.recovery.copy,
  (s,x)=>s.tasks[0].agent=s.sessions[1].id,
  (s,x)=>x.archived=true,
  (s,x)=>x.tabs[0].cwd='elsewhere'
 ]){
  const s=seed('local')
  fixtures.terminalRecover(s)
  const [x]=s.sessions
  const ticket=resumeOffer(s,'desk',x).source
  mutate(s,x)
  assert.equal(reopenRecipient(s,'desk',x.id,ticket),false)
  assert.ok(x.closed)
  assert.equal(x.thread,undefined)
  assert.ok(s.drafts['desk:delivery:root'])
 }
})
test('ambiguous history keeps only the local request available to read',()=>{
 const s=seed('local')
 fixtures.terminalAmbiguous(s)
 const [x]=s.sessions
 const offer=resumeOffer(s,'desk',x)
 assert.match(offer.problem,/Two saved conversations/)
 assert.equal(offer.source,null)
 assert.equal(reopenRecipient(s,'desk',x.id),false)
 assert.equal(x.tabs[0].log[0].cmd,s.tasks[0].prompt)
 assert.equal(s.tasks[0].answer,undefined)
})
test('restoring archived first-turn sessions never repeats withdrawn work or blocks a new request',()=>{
 const s=afterUpdate(),[app,stu,source]=s.sessions
 const original=s.talkLog.map(q=>[q.id,q.request])
 const stale=new Map([app,stu].map(x=>[x.id,resumeOffer(s,'desk',x).source]))
 assert.equal(original.length,5)
 // Only the original mailbox can confirm withdrawal. A stopped process alone cannot.
 for(const q of s.talkLog)assert.ok(withdrawUnread(s,q.id,q.to))
 for(const target of [app,stu]){
  target.archived=true
  assert.equal(resumeOffer(s,'desk',target),null)
  assert.equal(reopenRecipient(s,'desk',target.id),false)
 }
 settleTalk(s,3000)
 for(const target of [app,stu]){
  const restore=restoreOffer(s,'desk',target)
  assert.ok(restoreSavedSession(s,'desk',target.id,restore))
  assert.equal(target.closed,true)
  assert.equal(restoreSavedSession(s,'desk',target.id,restore),false)
  assert.equal(reopenRecipient(s,'desk',target.id,stale.get(target.id)),false)
  const offer=resumeOffer(s,'desk',target)
  assert.equal(offer.count,0)
  assert.ok(reopenRecipient(s,'desk',target.id,offer.source))
  assert.equal(sessionMessages(s,target).length,0)
 }
 settleTalk(s,5000)
 assert.deepEqual(sessionMessages(s,source).map(q=>[q.id,q.request]),original)
 assert.ok(s.talkLog.every(q=>q.state==='withdrawn'))
 const next=recordTalk(s,{id:'fresh-after-restore',from:source.id,to:app.id,request:'Run a new check',reply:'Checked'},5500)
 for(let now=6000;now<10000;now+=1000)settleTalk(s,now)
 assert.equal(next.state,'done')
 assert.deepEqual(s.channelReads.map(q=>q.id),['fresh-after-restore'])
})
test('a restore belongs to one local archive row and preserves its private draft',()=>{
 const s=seed('local')
 fixtures.terminalRestore(s)
 const [app,studio]=s.sessions
 const ticket=restoreOffer(s,'desk',studio)
 assert.ok(ticket)
 assert.equal(restoreSavedSession(s,'phone',studio.id,ticket),false)
 assert.equal(restoreSavedSession(s,'desk',app.id,ticket),false)
 s.live.pc=false
 assert.equal(restoreSavedSession(s,'desk',studio.id,ticket),false)
 s.live.pc=true
 studio.project='other'
 assert.equal(restoreSavedSession(s,'desk',studio.id,ticket),false)
 studio.project='togle'
 assert.ok(restoreSavedSession(s,'desk',studio.id,ticket))
 assert.equal(app.archived,true)
 assert.equal(studio.closed,true)
 assert.ok(reopenRecipient(s,'desk',studio.id,resumeOffer(s,'desk',studio).source))
 settleTalk(s,4400)
 assert.equal(s.drafts['desk:studio:root'],'Review the result with me first.')
 assert.ok(s.talkLog.every(q=>q.state==='withdrawn'))
})
test('an early wake after Continue cannot strand the last reply or fire after leaving the sample',()=>{
 const s=afterUpdate(),x=s.sessions[1]
 let now=2000,index=0
 const pending=new Map()
 const clock={Date:{now:()=>now},setTimeout(fn){pending.set(++index,fn);return index},clearTimeout(id){pending.delete(id)}}
 function wake(time){
  now=time
  assert.equal(pending.size,1)
  const [id,fn]=pending.entries().next().value
  pending.delete(id)
  fn()
 }
 assert.ok(reopenRecipient(s,'desk',x.id))
 settleTalk(s,now)
 const message=s.talkLog.find(q=>q.to===x.id)
 const due=nextTalk(s)
 assert.equal(message.state,'running')
 assert.ok(Number.isFinite(due))
 scheduleSample(due,()=>settleTalk(s,now),clock)
 wake(due-100)
 wake(due-1)
 assert.equal(message.state,'running')
 wake(due)
 assert.equal(message.state,'done')
 assert.equal(s.channelReads.length,1)
 assert.equal(scheduleSample(nextTalk(s),()=>assert.fail(),clock),undefined)
 const cancel=scheduleSample(now+200,()=>assert.fail(),clock)
 wake(now+150)
 cancel()
 assert.equal(pending.size,0)
})
test('both original first-turn Codex sessions can continue in either order without replacing a mailbox',()=>{
 for(const order of [[0,1],[1,0]]){
  const s=afterUpdate(),[a,b]=order.map(i=>s.sessions[i])
  const snapshot=()=>s.sessions.map(x=>[x.id,x.title,x.host,x.project,x.tabs[0].profile,x.account])
  const ids=snapshot(),queued=s.talkLog.map(q=>q.id)
  const messages=x=>s.talkLog.filter(q=>q.to===x.id)
  assert.deepEqual(s.sessions.slice(0,2).map(x=>resumeOffer(s,'desk',x).count),[4,1])
  assert.ok(s.talkLog.every(q=>waitReason(s,q)==='closed'))
  assert.equal(nextTalk(s),Infinity)
  const offer=resumeOffer(s,'desk',a)
  assert.equal(offer.count,messages(a).length)
  assert.ok(offer.first)
  assert.equal(reopenRecipient(s,'desk',b.id,offer.source),false)
  assert.equal(reopenRecipient(s,'phone',a.id),false)
  assert.ok(reopenRecipient(s,'desk',a.id,offer.source))
  assert.equal(reopenRecipient(s,'desk',a.id,offer.source),false)
  for(let now=2000;now<=6000;now+=1000)settleTalk(s,now)
  assert.ok(messages(a).every(q=>q.state==='done'))
  assert.ok(messages(b).every(q=>waitReason(s,q)==='closed'))
  assert.equal(resumeOffer(s,'desk',b).count,messages(b).length)
  assert.ok(reopenRecipient(s,'desk',b.id))
  for(let now=7000;now<=11000;now+=1000)settleTalk(s,now)
  assert.deepEqual(snapshot(),ids)
  assert.deepEqual(s.talkLog.map(q=>q.id),queued)
  assert.ok(s.talkLog.every(q=>q.state==='done'))
  assert.deepEqual(s.channelReads.map(q=>q.id),[...messages(a),...messages(b)].map(q=>q.id))
  assert.ok(closeForUpdate(s,a))
  assert.equal(resumeOffer(s,'desk',a).first,false)
  assert.equal(reopenRecipient(s,'desk',a.id,offer.source),false)
  assert.ok(reopenRecipient(s,'desk',a.id))
  settleTalk(s,12000)
  assert.equal(s.channelReads.length,5)
 }
})
test('a stopped sender does not have to return and a draft at the receiver is still private',()=>{
 const s=afterUpdate(),[a,,lead]=s.sessions
 closeForUpdate(s,lead)
 assert.equal(recordTalk(s,{from:lead.id,to:a.id,request:'A stopped sender cannot start work.'}),null)
 const key='desk:'+a.id+':root'
 writePrompt(s,key,'Keep this private')
 assert.ok(reopenRecipient(s,'desk',a.id))
 settleTalk(s,2000)
 assert.equal(waitReason(s,s.talkLog[0]),'draft')
 assert.equal(s.drafts[key],'Keep this private')
 writePrompt(s,key,'')
 for(let now=3000;now<=7000;now+=1000)settleTalk(s,now)
 assert.equal(s.talkLog[0].state,'done')
 assert.equal(lead.closed,true)
 assert.equal(a.tabs[0].log.length,0)
 assert.equal(s.channelReads.length,4)
})
test('a direct mailbox pickup after Continue preserves the draft and checks both addresses',()=>{
 for(const retired of [false,true]){
  const s=afterUpdate(),[,studio,lead]=s.sessions
  closeForUpdate(s,lead)
  studio.channelMode='pull'
  assert.ok(reopenRecipient(s,'desk',studio.id))
  if(retired)lead.archived=true
  writePrompt(s,'desk:studio:root','Still typing')
  assert.equal(sampleAgentCheck(s,studio.id),!retired)
  assert.equal(sampleAgentCheck(s,studio.id),false)
  settleTalk(s,3000);settleTalk(s,4000)
  assert.equal(s.drafts['desk:studio:root'],'Still typing')
  assert.equal(s.talkLog.find(q=>q.to===studio.id).state,retired?'held':'done')
  assert.equal(s.channelReads?.length||0,retired?0:1)
 }
})
test('Continue rechecks the original profile and folder and never guesses from a matching title',()=>{
 for(const alter of [
  (s,x)=>{x.project='other'},(s,x)=>{x.tabs[0].cwd='other'},(s,x)=>{x.conversation='missing'},
  (s,x)=>{x.conversation='busy'},(s,x)=>{x.archived=true},(s,x)=>{x.frozen=true},
  (s,x)=>{x.tabs[0].profile='studio-codex'},(s,x)=>{x.tabs[0].history.push('prior work')},
  (s,x)=>{s.profiles.find(p=>p.id===x.tabs[0].profile).generation=8},
  (s,x)=>{s.profiles.find(p=>p.id===x.tabs[0].profile).needsLogin=true},
  s=>{s.live.pc=false},s=>{s.devices.pc.pairRevision=8},s=>{s.devUpdate.phase='switching'}
 ]){
  const s=afterUpdate(),[a,b]=s.sessions
  const original=resumeOffer(s,'desk',a)
  b.title=a.title
  alter(s,a)
  assert.ok(!resumeOffer(s,'desk',a)?.source)
  assert.equal(reopenRecipient(s,'desk',a.id,original.source),false)
  assert.ok(a.closed&&b.closed)
  assert.equal(s.talkLog[0].state,'queued')
  assert.equal(s.channelReads?.length||0,0)
 }
})
test('the updater holds an in-flight delivery for verification without replaying it or closing remote sessions',()=>{
 const s=seed(),local=s.sessions.find(x=>x.id==='store'),remote=s.sessions.find(x=>x.host==='vps')
 const q=recordTalk(s,{id:'uncertain',from:remote.id,to:local.id,request:'Do this once'},0)
 assert.ok(sampleAgentCheck(s,local.id))
 settleTalk(s,500)
 assert.equal(q.state,'running')
 s.prefs.desk.checked=true
 assert.ok(beginDevUpdate(s,'desk',0,'success',501))
 advanceDevUpdate(s,1160);advanceDevUpdate(s,1900)
 assert.equal(local.closed,true)
 assert.ok(!remote.closed)
 assert.equal(q.state,'check')
 assert.ok(reopenRecipient(s,'desk',local.id))
 settleTalk(s,3000);settleTalk(s,5000)
 assert.equal(q.state,'check')
 assert.equal(s.channelReads.length,1)
 const mobile=agentView(s,'phone')
 assert.ok(mobile.sessions.every(x=>!Object.hasOwn(x,'savedBinding')))
})

test('one explicit Windows update verifies the new desktop and host without repeating a restart',()=>{
 const s=seed()
 assert.equal(beginDevUpdate(s,'desk',0),false)
 s.prefs.desk.checked=true
 assert.equal(beginDevUpdate(s,'phone',0),false)
 assert.equal(devState(s).stops,0)
 assert.ok(beginDevUpdate(s,'desk',0,'success',100))
 assert.equal(beginDevUpdate(s,'desk',0,'success',101),false)
 assert.equal(beginDevUpdate(s,'desk',1,'success',102),false)
 advanceDevUpdate(s,730)
 assert.equal(s.devUpdate.phase,'checking')
 assert.equal(s.devUpdate.stops,0)
 advanceDevUpdate(s,800)
 assert.equal(s.devUpdate.phase,'switching')
 advanceDevUpdate(s,1650)
 advanceDevUpdate(s,2550)
 assert.equal(s.devUpdate.phase,'current')
 assert.equal(s.devUpdate.stops,1)
 assert.equal(s.devUpdate.desktop,s.devUpdate.goal)
 assert.equal(s.devUpdate.host,s.devUpdate.goal)
 assert.equal(beginDevUpdate(s,'desk',1),false)
 assert.equal(agentView(s,'phone').devUpdate,undefined)
})

test('a verification failure, a dependent launcher and a desktop-only switch never claim success',()=>{
 for(const [scenario,phase] of [['inside','external'],['invalid','failed'],['mixed','mixed'],['rollback','restored']]){
  const s=seed()
  s.prefs.desk.checked=true
  const first=devState(s)
  assert.ok(beginDevUpdate(s,'desk',first.version,scenario,1))
  advanceDevUpdate(s,1000)
  advanceDevUpdate(s,2000)
  assert.equal(devState(s).phase,phase)
  assert.equal(s.devUpdate.stops,scenario==='rollback'?1:0)
  assert.equal(s.devUpdate.host,first.host)
  assert.equal(s.devUpdate.desktop,scenario==='mixed'?first.goal:first.desktop)
  assert.equal(beginDevUpdate(s,'desk',first.version),false)
  assert.ok(beginDevUpdate(s,'desk',s.devUpdate.version,'success',2010))
  advanceDevUpdate(s,3010)
  advanceDevUpdate(s,4010)
  assert.equal(s.devUpdate.phase,'current')
 }
})
