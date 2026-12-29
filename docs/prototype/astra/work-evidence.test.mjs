import test from 'node:test'
import assert from 'node:assert/strict'
import {sampleState} from './case-seeds.js'
import {agentView,execute,inboxItems,inspect,writeReview} from './mcp.js'
import {mailGroup,attention} from './attention.js'
import {replyChoices} from './intents.js'
import {setReplyDraft,restoreReplyDraft} from './release-drafts.js'
import {changeIssue,checkPlan,mailProof,runCheck,sourceId} from './work-evidence.js'
import {stagingStamp} from './release-report.js'
import {startMeeting,finishMeeting} from './live.js'
import {linkRecap} from './goals.js'
import {advanceWork,latePatch,alternatives,originalDraft,verifiedLayout} from './continuation.js'
import {builds,checkBuild,recommendation,pairKey,testTogether} from './build-review.js'

const sample=fixture=>sampleState('daily','email','desk',{fixture})
const source={mailId:'bug-218'}
const plan=s=>checkPlan(s,'desk',source,'work-codex')
const run=(s,token)=>runCheck(s,'desk',source,'work-codex',token)
const message=(s,id)=>inboxItems(s).find(m=>m.id===id)
const draft=(s,id)=>agentView(s).inbox.find(m=>m.id===id).draft
function request(s,id){
 const kind=id==='csv'?'mail':'jira'
 return {account:'work',kind,mailId:id,device:'desk',action:kind==='mail'?'send':'comment',
  version:inspect(s,'work',kind).version,review:writeReview(s,'desk','work',kind,id),
  item:{id:'out-'+id,account:'work',text:s.drafts[id],channel:message(s,id).channel}}
}

test('one recipient and one revision can have two different questions and results',()=>{
 const s=sample(),messages=inboxItems(s)
 for(const text of ['Draft a reply to Leo','Reply to Leo that the check passed']){
  assert.deepEqual(replyChoices(text,messages).map(m=>m.id).sort(),['bug-218','csv'])
 }
 const first=plan(s)
 assert.ok(first.text.includes('verify the Android layout'))
 assert.ok(run(s,first.token))
 assert.equal(run(s,first.token),false)
 assert.equal(s.tasks.filter(t=>t.link==='bug-218').length,1)
 assert.match(draft(s,'bug-218'),/Android emulator/)
 assert.doesNotMatch(draft(s,'bug-218'),/passed|18 tests/)
 assert.match(draft(s,'csv'),/local export tests/)
 assert.doesNotMatch(draft(s,'csv'),/Android/)
 const proof=mailProof(s,message(s,'bug-218'))
 assert.equal(proof.request,first.text)
 assert.equal(proof.revision,'3bf18a2')
 assert.match(proof.time,/AM/)
 setReplyDraft(s,'bug-218',draft(s,'bug-218'))
 const post=request(s,'bug-218')
 assert.ok(execute(s,post))
 assert.equal(execute(s,post),false)
 assert.equal(s.replies.csv,undefined)
})
test('changes to the request, profile or project invalidate the check review',()=>{
 for(const mutate of [
  s=>{s.data[inspect(s,'work','jira').tool.source].find(m=>m.id==='bug-218').body=['Check a real phone.']},
  s=>s.profiles.find(p=>p.id==='work-codex').generation=7,
  s=>s.checkouts={'pc/storefront':'b61c0de'},
  s=>s.live.pc=false
 ]){
  const s=sample(),p=plan(s),count=s.sessions.length
  mutate(s)
  assert.equal(run(s,p.token),false)
  assert.equal(s.sessions.length,count)
 }
})
test('an edited issue cannot reuse a draft, including after discard and undo',()=>{
 const s=sample()
 assert.ok(run(s,plan(s).token))
 setReplyDraft(s,'bug-218',draft(s,'bug-218'))
 const post=request(s,'bug-218'),proof=mailProof(s,message(s,'bug-218'))
 assert.ok(changeIssue(s,'desk',proof))
 assert.equal(mailProof(s,message(s,'bug-218')),null)
 assert.equal(execute(s,post),false)
 const old=agentView(structuredClone(s))
 setReplyDraft(s,'bug-218','')
 restoreReplyDraft(s,'bug-218',old)
 assert.equal(request(s,'bug-218').review,null)
 assert.equal(execute(s,request(s,'bug-218')),false)
 assert.match(s.drafts['bug-218'],/320 px/)
})
test('same number of local tests on a later checkout cannot authorize the Tokyo reply',()=>{
 const s=sample()
 setReplyDraft(s,'csv',draft(s,'csv'))
 const post=request(s,'csv')
 assert.ok(post.review)
 s.checkouts={'pc/storefront':'b61c0de'}
 assert.equal(execute(s,post),false)
 assert.equal(request(s,'csv').review,null)
 assert.match(s.drafts.csv,/3bf18a2/)
})
test('a staging request uses the meeting and release, never the local test count',()=>{
 const s=sample(),id='standup'
 assert.ok(startMeeting(s,agentView(s).events.find(e=>e.id===id),'desk',0))
 finishMeeting(s,'desk',94000)
 assert.ok(linkRecap(s,'desk',id))
 setReplyDraft(s,'csv','Recheck New York on staging?')
 s.stagingRequest={id,stamp:stagingStamp(s,id),destination:sourceId(message(s,'csv')),calendar:inspect(s,'work','cal').version}
 const post=request(s,'csv'),changed=structuredClone(s)
 assert.ok(post.review)
 changed.release.reportRevision='b61c0de'
 assert.equal(execute(changed,post),false)
 assert.ok(execute(s,post))
 assert.equal(s.recaps[id].requested,true)
 assert.ok(!s.recaps[id].done)
 assert.equal(s.replies['bug-218'],undefined)
 assert.equal(mailGroup(s,message(s,'csv'),'desk'),'Your turn')
 assert.ok(attention(s,'desk').some(x=>x.mail?.id==='csv'))
 assert.deepEqual(s.replies.csv,[{purpose:'question',text:'Recheck New York on staging?'}])
 setReplyDraft(s,'csv','Here is the separate Tokyo result.')
 const tokyo=request(s,'csv')
 tokyo.item.id='out-tokyo-answer'
 assert.ok(execute(s,tokyo))
 assert.equal(mailGroup(s,message(s,'csv'),'desk'),'Waiting on others')
 assert.equal(s.replies.csv.length,2)
 assert.ok(!s.recaps[id].done)
})

const checkout=s=>s.tasks.find(t=>t.id==='checkout')
const offer=s=>alternatives(s,checkout(s)).find(row=>row.host==='vps'&&!row.issue).token
test('reclaim invalidates late acceptance even after losing target identity or connection',()=>{
 for(const mutate of [
  s=>s.profiles.find(p=>p.id==='work-codex-remote').generation=5,
  s=>s.live.vps=false,
  s=>checkout(s).handoff.files='other'
 ]){
  const s=sample('interrupted'),t=checkout(s),h=t.handoff,token=offer(s)
  assert.ok(advanceWork(s,'desk',h.rev,'uncertain',token))
  const rev=h.rev
  mutate(s)
  assert.equal(advanceWork(s,'desk',rev,'receipt'),false)
  assert.ok(advanceWork(s,'desk',rev,'reclaim'))
  assert.equal(advanceWork(s,'desk',rev,'receipt'),false)
  assert.ok(latePatch(s,'desk',token))
  assert.equal(latePatch(s,'desk',token),false)
  assert.equal(t.agent,h.original)
  assert.equal(s.sessions.find(x=>x.id===t.agent).frozen,false)
  assert.ok(originalDraft(s))
  assert.equal(verifiedLayout(t),false)
 }
})
test('the draft stays local unless selected and the result stays with the checked files',()=>{
 const s=sample('interrupted'),t=checkout(s),h=t.handoff,extra=originalDraft(s)
 assert.equal(advanceWork(s,'desk',h.rev,'handoff',offer(s),Date.now(),'different'),false)
 assert.ok(advanceWork(s,'desk',h.rev,'handoff',offer(s),Date.now(),extra))
 assert.ok(s.sessions.find(x=>x.id===t.agent).tabs[0].log[0].cmd.includes(extra))
 assert.equal(originalDraft(s),extra)
 assert.ok(verifiedLayout(t))
 h.files='next'
 assert.equal(verifiedLayout(t),false)
})
test('a late reset asks before resuming and runs at most once',()=>{
 const s=sample('interrupted'),h=checkout(s).handoff
 assert.ok(advanceWork(s,'desk',h.rev,'schedule'))
 assert.ok(advanceWork(s,'desk',h.rev,'resume',null,h.reset+3600000))
 assert.ok(h.missed&&!h.schedule&&!h.finished)
 assert.ok(advanceWork(s,'desk',h.rev,'manual'))
 assert.equal(advanceWork(s,'desk',h.rev,'manual'),false)
})
test('integration evidence names both builds and expires if either changes',()=>{
 const s=sample()
 assert.ok(checkBuild(s,'desk',builds(s)[1].key,'check'))
 const rows=builds(s)
 assert.match(rows[1].time,/AM/)
 assert.match(recommendation(rows),/Not tested together/)
 assert.ok(testTogether(s,'desk',pairKey(rows)))
 assert.match(recommendation(rows,s.integration),/3bf18a2.*ec4301b/)
 s.apiUpdated=true
 assert.equal(testTogether(s,'desk',pairKey(rows)),false)
 assert.match(recommendation(builds(s),s.integration),/Hold/)
})
