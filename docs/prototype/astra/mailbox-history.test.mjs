import {test} from 'node:test'
import assert from 'node:assert/strict'
import {seed,agentPane} from './model.js'
import {fixtures} from './case-seeds.js'
import {sessionById} from './session-state.js'
import {agentView} from './mcp.js'
import {answerUnconfirmed,deliveryAlerts,offerMail,reconcileMail,sessionMessages,waitReason} from './terminal-talk.js'
import {recordTalk,sampleAgentCheck,continueMessages,settleTalk,interruptMessages,stopMessage,resolveMessage,reloadTalk,reopenRecipient} from './terminal-talk.js'

// Deterministic mixed histories, including interrupted turns with unread mail.
// A retained wait or an uncertain outcome is valid. Replaying work or losing a
// draft is not. These are simulated state transitions, not real CLI processes.
test('1,000 mixed mailbox histories preserve every accepted message and the person’s draft',()=>{
 let hash=0x4debaf
 const rand=n=>{hash=(Math.imul(hash,1664525)+1013904223)>>>0;return hash%n}
 let doubleReads=0
 for(let t=0;t<1000;t++){
  const s=seed()
  fixtures.terminalPaused(s)
  const to='reviewer', x=sessionById(s,to)
  let clock=1_000_000,id=0
  const key='desk:'+to+':'+agentPane(x).id
  const original=new Map(s.talkLog.map(q=>[q.id,q.request]))
  const draft='Keep draft '+t
  s.drafts[key]=draft
  for(let i=0;i<45;i++){
   const r=rand(12),q=s.talkLog[rand(s.talkLog.length)]
   if(r<=2){
    const user=r===2, spec={id:'stress-'+(++id),from:user?to:'store',to,request:'question '+id,reply:'reply '+id,user}
    const a=recordTalk(s,spec,clock)
    if(a){
     original.set(a.id,spec.request)
     assert.equal(recordTalk(s,spec,clock),a)
    }
   }else if(r===3){sampleAgentCheck(s,to);if(sampleAgentCheck(s,to))doubleReads++}
   else if(r===4)continueMessages(s,'desk',to)
   else if(r===5){reloadTalk(s)}
   else if(r===6)stopMessage(s,'desk',q.id)
   else if(r===7&&q.state==='check')resolveMessage(s,'desk',q.id,'arrived')
   else if(r===8){interruptMessages(s,'desk',to)}
   else if(r===9){if(x.closed)reopenRecipient(s,'desk',to);else if(!s.talkLog.some(m=>m.to===to&&m.state==='running'))x.closed=true}
   clock+=rand(1300)
   settleTalk(s,clock)
   assert.equal(s.talkLog.length,original.size)
   assert.equal(s.drafts[key],draft)
   assert.ok(s.talkLog.filter(m=>m.state==='running').length<=1)
   for(const m of s.talkLog)assert.equal(m.request,original.get(m.id))
   if(s.talkHold?.[to])assert.ok(!s.talkLog.some(m=>!m.user&&m.state==='running'))
  }
  const ids=s.channelReads?.map(r=>r.id)||[]
  assert.equal(ids.length,new Set(ids).size)
  assert.ok(!agentPane(x).log.some(row=>row.delivery&&!s.talkLog.find(m=>m.id===row.delivery).user))
 }
 assert.equal(doubleReads,0)
})

const proofFor=({id,to,offer})=>({id,to,offer})
function lostOffer(){
 const s=seed()
 fixtures.terminalPickup(s)
 const [q]=s.talkLog
 assert.ok(q.offer)
 return {s,q,proof:proofFor(q)}
}
test('a weekend offline and a dropped tool response never become a read or a timeout retry',()=>{
 const {s,q,proof}=lostOffer()
 const original=JSON.parse(JSON.stringify(q))
 assert.equal(reconcileMail(s,proof,'never-started'),false)
 for(const days of [3,4,14,365]){
  reloadTalk(s)
  settleTalk(s,q.sentAt+days*86400000)
  assert.equal(s.talkLog.length,1)
  assert.deepEqual(s.talkLog[0],original)
  assert.equal(deliveryAlerts(s,'desk').length,0)
 }
 s.live.vps=true
 settleTalk(s)
 assert.equal(recordTalk(s,original),s.talkLog[0])
 assert.equal(recordTalk(s,{...original,request:'A different request'}),null)
 assert.equal(sampleAgentCheck(s,q.to),false)
 assert.equal(reconcileMail(s,{...proof,to:'release'},'accepted'),false)
 assert.equal(reconcileMail(s,proof,'timeout'),false)
 assert.equal(reconcileMail(s,proof,'never-started'),true)
 const current=offerMail(s,q.to)
 assert.equal(current.id,proof.id)
 assert.notEqual(current.offer,proof.offer)
 assert.equal(reconcileMail(s,proof,'accepted'),false)
 assert.equal(reconcileMail(s,current,'accepted'),true)
 assert.equal(reconcileMail(s,current,'accepted'),false)
 const x=sessionById(s,q.to)
 x.promptState='approval'
 settleTalk(s)
 assert.equal(s.channelReads?.length||0,0)
 x.promptState='empty'
 settleTalk(s)
 settleTalk(s,Date.now()+2000)
 reloadTalk(s)
 assert.equal(s.talkLog[0].state,'done')
 assert.deepEqual(s.channelReads.map(m=>m.id),[q.id])
 assert.equal(agentPane(x).log.length,0)
})
test('cancelling in flight needs an original receipt and can lose the race to an answer',()=>{
 for(const answer of [true,false]){
  const {s,q,proof}=lostOffer()
  assert.ok(stopMessage(s,'desk',q.id))
  assert.equal(waitReason(s,q),'cancelling')
  assert.equal(stopMessage(s,'desk',q.id),false)
  reloadTalk(s)
  const view=agentView(s,'phone')
  assert.equal(view.talkLog[0].offer,true)
  assert.equal(view.talkLog[0].serial,undefined)
  assert.equal(waitReason(view,view.talkLog[0]),'cancelling')
  s.live.vps=true
  if(answer){
   assert.equal(answerUnconfirmed(s,q.id,'release','Wrong sender'),false)
   assert.equal(answerUnconfirmed(s,q.id,q.to,'Already checked'),true)
  }
  assert.equal(reconcileMail(s,proof,'never-started'),!answer)
  assert.equal(answerUnconfirmed(s,q.id,q.to,'Extra answer'),false)
  reloadTalk(s)
  assert.equal(s.talkLog[0].state,answer?'done':'cancelled')
  assert.equal(s.talkLog[0].request,q.request)
  assert.equal(s.channelReads?.length||0,0)
 }
})
test('unknown tool delivery gives one conversation warning until a verified reply',()=>{
 const {s,q,proof}=lostOffer()
 s.live.vps=true
 assert.ok(reconcileMail(s,proof,'unknown'))
 reloadTalk(s)
 assert.equal(sampleAgentCheck(s,q.to),false)
 assert.equal(deliveryAlerts(s,'desk').length,1)
 assert.equal(deliveryAlerts(agentView(s,'phone'),'phone').length,1)
 const follow=recordTalk(s,{from:q.to,to:q.from,request:'Which version?',id:'same-conversation'},0)
 settleTalk(s,500)
 assert.equal(follow.state,'running')
 reloadTalk(s)
 assert.equal(deliveryAlerts(s,'desk').length,1)
 assert.equal(reconcileMail(s,proof,'never-started'),false)
 assert.equal(answerUnconfirmed(s,q.id,q.to,'Done'),true)
 assert.equal(deliveryAlerts(s,'desk').length,1)
 assert.equal(answerUnconfirmed(s,follow.id,follow.to,'Build 3bf18a2'),true)
 assert.equal(deliveryAlerts(s,'desk').length,0)
 assert.deepEqual(s.channelReads.map(m=>m.id),[follow.id])
})
test('a new login, folder, session or device cannot collect the earlier request after a restart',()=>{
 for(const change of ['login','profile','folder','device','archive']){
  const {s,q,proof}=lostOffer()
  const x=sessionById(s,q.to)
  if(change==='login')s.profiles.find(p=>p.id===agentPane(x).profile).generation=2
  if(change==='profile')agentPane(x).profile='another'
  if(change==='device')s.devices[x.host].pairRevision='another'
  if(change==='folder')x.project='new'
  if(change==='archive')x.archived=true
  s.live.vps=true
  reloadTalk(s)
  assert.equal(reconcileMail(s,proof,'accepted'),false)
  assert.equal(answerUnconfirmed(s,q.id,q.to,'Impostor'),false)
  assert.equal(s.talkLog[0].state,'held')
  assert.equal(sessionMessages(s,sessionById(s,q.from))[0].request,q.request)
  if(change!=='archive'){
   assert.equal(sessionMessages(s,x).length,0)
   assert.equal(agentView(s,'phone').talkLog.length,0)
  }
 }
})
