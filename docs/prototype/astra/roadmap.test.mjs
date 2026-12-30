import test from 'node:test'
import assert from 'node:assert/strict'
import {cases} from './cases.js'
import {sampleState} from './case-seeds.js'
import {canControlTask,startTaskTurn,taskGroup,agentPane} from './model.js'
import {agentView} from './mcp.js'
import {openProject} from './projects.js'
import {advanceWork,alternatives,workPacket} from './continuation.js'
import {checkBuild,builds,recommendation} from './build-review.js'
import {seedRules,rulesAt,ruleKey,editRules,expectedRoute,reviewFile} from './project-rules.js'

const sample=(fixture,mode='daily')=>sampleState(mode,'tasks','desk',{fixture})
const task=s=>s.tasks.find(t=>t.id==='checkout')
const step=(s,action,token,now)=>advanceWork(s,'desk',task(s).handoff.rev,action,token,now)
const offer=(s,host='pc')=>alternatives(s,task(s)).find(p=>p.host===host&&!p.issue)
const store=s=>s.sessions.find(x=>x.id==='store')
const project={folder:'storefront',account:'work',host:'pc'}

test('a reset and a replacement racing in either order cannot acquire the same edit',()=>{
 for(const action of ['resume','handoff']){
  const s=sample('interrupted'),t=task(s),h=t.handoff
  assert.equal(canControlTask(s,'desk',t),false)
  assert.equal(startTaskTurn(s,'desk',t.id,t.agent,'bypass','job'),false)
  assert.ok(step(s,'schedule'))
  const {rev,reset}=h,{token}=offer(s)
  assert.equal(step(s,'resume',null,reset-1),false)
  assert.equal(advanceWork(s,'phone',rev,action,token,reset),false)
  assert.ok(advanceWork(s,'desk',rev,action,token,reset))
  for(const later of ['resume','handoff']){
   assert.equal(advanceWork(s,'desk',rev,later,token,reset),false)
   assert.equal(step(s,later,token,reset),false)
  }
  assert.equal(s.sessions.filter(x=>x.taskId===t.id).length,1)
  assert.equal(taskGroup(s,t).id,h.owner)
  assert.ok(s.drafts['desk:layout:root'].includes('German'))
  assert.equal(h.schedule,false)
 }
})
test('lost receipts, reconnect and cancellation preserve the original checkout and drafts',()=>{
 const s=sample('resetUnknown'),t=task(s)
 assert.equal(step(s,'schedule'),false)
 assert.ok(step(s,'check'))
 assert.ok(step(s,'schedule'))
 assert.ok(step(s,'cancel'))
 assert.equal(step(s,'resume',null,t.handoff.reset),false)
 const {token}=offer(s,'vps')
 assert.ok(step(s,'uncertain',token))
 assert.equal(step(s,'handoff',token),false)
 assert.equal(step(s,'schedule'),false)
 s.live.vps=false
 assert.equal(step(s,'receipt'),false)
 s.live.vps=true
 assert.ok(step(s,'receipt'))
 assert.equal(step(s,'receipt'),false)
 assert.equal(t.host,'vps')
 assert.equal(agentPane(taskGroup(s,t)).log[0].cmd,workPacket(t))
 assert.doesNotMatch(workPacket(t),/German|@|YOLO|Maya/)
 assert.equal(s.sessions.find(x=>x.id==='layout').frozen,false)
})
test('handoff identity covers provider, host, checkout, reviewed scope and working tree',()=>{
 for(const mutate of [
  s=>s.live.pc=false,s=>s.live.vps=false,s=>s.plan.online=false,s=>task(s).prompt='change',
  s=>s.projectOrigins[1].origin='other',s=>s.projectOrigins[0].verified='other',
  s=>s.profiles.find(p=>p.id==='work-codex-remote').generation=2,
  s=>s.profiles.find(p=>p.id==='work-codex-remote').needsLogin=true,
  s=>task(s).handoff.targets.vps='conflict',
  s=>seedRules(s,{body:'new instructions'},{...project,host:'vps'})
 ]){
  const s=sample('interrupted'),{token}=offer(s,'vps')
  mutate(s)
  assert.equal(step(s,'handoff',token),false,String(mutate))
  assert.equal(task(s).agent,'layout')
 }
})
test('an import is explicit, not duplicated, checkout-local and never copied to the phone',()=>{
 const s=sample('interrupted'),x=store(s),key=ruleKey(s,x,'work-codex')
 const before=rulesAt(s,x).claude
 assert.equal(editRules(s,'phone',x.id,key,'import'),false)
 assert.ok(editRules(s,'desk',x.id,key,'import'))
 assert.equal(editRules(s,'desk',x.id,key,'import'),false)
 assert.equal(editRules(s,'desk',x.id,ruleKey(s,x,'work-codex'),'import'),false)
 assert.equal(rulesAt(s,x).claude,'@AGENTS.md\n\n'+before)
 assert.equal(rulesAt(s,{...project,host:'vps'}).claude,before)
 assert.equal(agentView(s,'phone').ruleFiles,undefined)
 assert.equal(step(s,'schedule'),false)
})
test('changed guidance gates launch, including a stale approval and a different profile limit',()=>{
 const s=sample('rulesChange'),x=store(s)
 const launch=()=>openProject(s,project,{profile:'work-codex',title:'Review'},'desk')
 const key=ruleKey(s,x,'work-codex')
 assert.equal(launch(),null)
 seedRules(s,{body:'another change'})
 assert.equal(reviewFile(s,'desk',x,key),false)
 assert.equal(launch(),null)
 assert.ok(reviewFile(s,'desk',x,ruleKey(s,x,'work-codex')))
 assert.equal(launch().ruleStart.route,'AGENTS.md')
 assert.match(expectedRoute(rulesAt(s,x),{tool:'Codex',earlierBytes:32764}),/incomplete/)
 assert.match(expectedRoute(rulesAt(s,x),{tool:'Claude Code',instructions:false}),/disabled/)
 seedRules(s,{blocked:true})
 assert.equal(launch(),null)
})
test('a passing repository cannot cover a stale one or approve a new revision',()=>{
 const s=sample(null,'local'),api=()=>builds(s)[1]
 assert.match(recommendation(builds(s)),/Hold/)
 assert.equal(checkBuild(s,'desk',api().key,'review'),false)
 assert.equal(checkBuild(s,'phone',api().key,'check'),false)
 assert.ok(checkBuild(s,'desk',api().key,'check'))
 assert.ok(checkBuild(s,'desk',api().key,'review'))
 assert.ok(api().reviewed)
 assert.match(recommendation(builds(s)),/deployment confirmation/)
 const prev=api().key
 s.apiUpdated=true
 assert.equal(checkBuild(s,'desk',prev,'check'),false)
 assert.equal(api().reviewed,false)
 assert.equal(builds(s)[0].current,true)
 s.live.pc=false
 assert.equal(checkBuild(s,'desk',api().key,'check'),false)
})

import {setPhoneGrant} from './model.js'
import {previewNotice,settleTalk,recordTalk,sampleAgentCheck} from './terminal-talk.js'
import {resultTrial} from './result-copy.js'

test('only an authorized phone can retrieve the newer copy and deletion prevents a later read',()=>{
 for(const stop of ['off','delete','revoke','different build','read']){
  const s=sample('compareCopy')
  if(stop!=='off')assert.ok(resultTrial(s,'desk','enable'))
  assert.ok(resultTrial(s,'desk','advance'))
  assert.equal(s.live.vps,false)
  assert.equal(agentView(s,'phone').resultCopy.sealed,undefined)
  if(stop==='delete')assert.ok(resultTrial(s,'desk','delete'))
  if(stop==='different build')s.resultCopy.sealed.rev='other'
  if(stop==='revoke'){
   setPhoneGrant(s,'desk','vps','tasks',false)
   setPhoneGrant(s,'desk','vps','tasks',true)
   assert.equal(agentView(s,'phone').resultCopy,null)
   assert.equal(resultTrial(s,'phone','read'),false)
  }else{
   assert.ok(resultTrial(s,'phone','read'))
   assert.equal(resultTrial(s,'phone','read'),false)
   const view=agentView(s,'phone').resultCopy
   assert.equal(view.previous.passed,47)
   assert.equal(view.received?.passed,stop==='read'?48:undefined)
  }
 }
})
test('an idle session needs a verified connection, and one signal covers a burst without marking it read',()=>{
 for(const block of [
  s=>s.drafts['desk:store:root']='draft',
  s=>s.drafts['phone:store:root']='draft',
  s=>store(s).promptState='password',
  s=>store(s).promptState='approval',
  s=>store(s).promptState='unknown',
  s=>s.talkHold={store:'interrupted'},
  s=>s.tasks.find(t=>t.id==='export').commandReview={state:'pending'}
 ]){
  const s=sample('terminalIncoming')
  store(s).quietBridge=true
  block(s)
  assert.equal(previewNotice(s,'store'),false)
 }
 const s=sample('terminalIncoming'),before=structuredClone(agentPane(store(s)))
 assert.equal(previewNotice(s,'store'),false)
 store(s).quietBridge=true
 store(s).yolo={enabled:true}
 assert.equal(previewNotice(s,'store'),true)
 assert.equal(store(s).yolo.enabled,true)
 settleTalk(s)
 assert.equal(previewNotice(s,'store'),false)
 assert.ok(s.talkLog.every(q=>q.notified&&q.state==='queued'&&!q.checked))
 assert.ok(recordTalk(s,{from:'reviewer',to:'store',request:'One more question',id:'third'}))
 assert.equal(previewNotice(s,'store'),false)
 assert.ok(s.talkLog.every(q=>q.state==='queued'&&!q.checked))
 assert.deepEqual(agentPane(store(s)),before)
})
test('the connected sample answers twice without opening Agent messages or changing a terminal',()=>{
 const s=sample('terminalQuiet'),x=store(s),before=structuredClone(agentPane(x))
 assert.ok(s.talkLog.every(q=>q.notified&&q.state==='queued'))
 x.quietBridge=false
 settleTalk(s,x.clearAfter+1000)
 assert.ok(s.talkLog.every(q=>q.state==='queued'&&!q.checked))
 assert.equal(s.channelReads?.length||0,0)
 x.quietBridge=true
 // A simulated decision can appear after a signal but before pickup.
 x.promptState='approval'
 settleTalk(s,x.clearAfter+2000)
 assert.ok(s.talkLog.every(q=>q.state==='queued'))
 assert.equal(s.channelReads?.length||0,0)
 x.promptState='empty'
 for(let i=0;i<5;i++)settleTalk(s,x.clearAfter+3000+i*1000)
 assert.deepEqual(s.channelReads.map(q=>q.id),['csv-review','csv-test'])
 assert.ok(s.talkLog.every(q=>q.state==='done'))
 assert.deepEqual(agentPane(store(s)),before)
})
test('a mailbox-only client leaves the next prompt alone and does not read through a pending decision',()=>{
 const s=sample('terminalIncoming'),x=store(s),before=structuredClone(agentPane(x))
 for(const state of ['approval','password','sign-in']){
  x.promptState=state
  assert.equal(sampleAgentCheck(s,x.id),false)
 }
 x.promptState='empty'
 settleTalk(s,Date.now()+3600000)
 assert.ok(s.talkLog.every(q=>q.state==='queued'))
 assert.equal(sampleAgentCheck(s,x.id),true)
 settleTalk(s)
 assert.deepEqual(s.channelReads.map(q=>q.id),['csv-review'])
 assert.deepEqual(agentPane(x),before)
})
test('the two-repository comparison needs neither company mail nor a paid plan',()=>{
 const example=cases.find(c=>c.id==='roadmap-builds')
 const s=sampleState(example.mode,example.entry,example.layout,example)
 assert.equal(s.bindings.work.mail,undefined)
 assert.equal(s.plan.tier,'free')
 assert.ok(checkBuild(s,'desk',builds(s)[1].key,'check'))
 assert.ok(builds(s).every(r=>r.current))
 assert.equal(s.sent.length,0)
})
