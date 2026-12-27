import assert from 'node:assert/strict'
import test from 'node:test'
import {agentPane,seed,setPhoneGrant,startTaskTurn,taskGroup,unlinkTask} from './model.js'
import {changeTask,taskControl} from './goals.js'
import {finishRelease,resumeRelease} from './attention.js'
import {sessionCases} from './cases-sessions.js'
import {sampleState} from './case-seeds.js'
import {commandOffer,currentCommand,decideCommand,sessionById,sessionStatus,settleCommandOffers} from './session-state.js'

const terminal=(s,id)=>agentPane(sessionById(s,id)).log
const current=(s,id)=>s.tasks.find(t=>t.id===id)
const sessionTrial=(area,slug)=>{
 const trial=sessionCases.find(group=>group.key===area).items.find(item=>item[0]===slug)[2]
 return sampleState('daily',trial.entry,trial.layout,trial)
}

test('command reviews are live, device bound, single use and never run or replay command text',()=>{
 for(const [action,device] of [['approve','desk'],['deny','phone']]){
  const s=sessionTrial('commands','approve')
  const task=current(s,'notes'),session=taskGroup(s,task)
  const drafts=structuredClone(s.drafts)
  const peer=device==='phone'?'desk':'phone'
  const offer=commandOffer(s,device,'notes'),other=commandOffer(s,peer,'notes')
  assert.ok(offer&&other)
  assert.notEqual(offer.token,other.token)
  assert.equal(currentCommand(s,device,offer),session)
  assert.equal(decideCommand(s,peer,offer,action),false)
  assert.equal(decideCommand(s,peer,{...offer,device:peer},action),false)
  assert.equal(decideCommand(s,device,{...offer,command:'git status'},action),false)
  assert.equal(decideCommand(s,device,{...offer,request:'older'},action),false)
  assert.equal(decideCommand(s,device,offer,'always'),false)
  assert.equal(terminal(s,'release').length,0)
  assert.ok(decideCommand(s,device,offer,action))
  settleCommandOffers(s)
  assert.equal(task.status,'ready')
  assert.equal(task.commandReview.state,action==='approve'?'approved':'denied')
  assert.equal(terminal(s,'release').length,1)
  assert.deepEqual(agentPane(session).history,[])
  assert.deepEqual(s.drafts,drafts)
  assert.ok(!JSON.stringify(terminal(s,'release')).includes(offer.command))
  assert.match(task.answer,/No command ran/)
  assert.equal(commandOffer(s,peer,'notes'),null)
  assert.equal(decideCommand(s,device,offer,action),false)
  assert.equal(decideCommand(s,peer,other,action==='approve'?'deny':'approve'),false)
  assert.equal(terminal(s,'release').length,1)
 }
})

test('a pending request protects the master runner, task, draft and link until a live decision',()=>{
 const s=sessionTrial('commands','approve'),task=current(s,'notes')
 const before=structuredClone(s)
 assert.equal(sessionStatus(s,'desk',taskGroup(s,task)),'waiting')
 for(const action of ['stop','reply','mark'])assert.equal(taskControl(s,'desk',task,action),false)
 assert.equal(startTaskTurn(s,'phone','notes','release','yes','bad-job'),false)
 assert.equal(unlinkTask(s,'desk','release','notes'),false)
 assert.deepEqual(s,before)
 assert.ok(decideCommand(s,'phone',commandOffer(s,'phone','notes'),'deny'))
 assert.equal(startTaskTurn(s,'desk','notes','release','Revise the summary','first-job'),true)
 assert.equal(commandOffer(s,'desk','notes'),null)
})

test('revocation and reconnection discard the old offer without answering or replaying it',()=>{
 for(const [drop,restore] of [
  [s=>setPhoneGrant(s,'desk','vps','terminal',false),s=>setPhoneGrant(s,'desk','vps','terminal',true)],
  [s=>{s.live.vps=false},s=>{s.live.vps=true}],
  [s=>{s.live.phone=false},s=>{s.live.phone=true}],
  [s=>{s.membership.paired=false},s=>{s.membership.paired=true}],
  [s=>{s.prefs.shared.signedIn=false},s=>{s.prefs.shared.signedIn=true}],
  [s=>{agentPane(sessionById(s,'release')).cwd='outside'},s=>{agentPane(sessionById(s,'release')).cwd='storefront'}],
  [s=>{agentPane(sessionById(s,'release')).id='other'},s=>{agentPane(sessionById(s,'release')).id='root'}]
 ]){
  const s=sessionTrial('commands','revoke')
  const previous=commandOffer(s,'phone','notes')
  drop(s)
  assert.equal(decideCommand(s,'phone',previous,'approve'),false)
  settleCommandOffers(s)
  assert.equal(commandOffer(s,'phone','notes'),null)
  restore(s)
  settleCommandOffers(s)
  assert.equal(decideCommand(s,'phone',previous,'approve'),false)
  assert.equal(current(s,'notes').commandReview.state,'pending')
  assert.equal(terminal(s,'release').length,0)
  const fresh=commandOffer(s,'phone','notes')
  assert.notEqual(fresh.token,previous.token)
  assert.ok(decideCommand(s,'phone',fresh,'deny'))
 }
})

test('no remote command is exposed from an unsupported, incomplete, read-only or transcript-only request',()=>{
 const locked=sessionTrial('commands','view')
 assert.equal(commandOffer(locked,'phone','notes'),null)
 assert.ok(commandOffer(locked,'desk','notes'))
 const local=sessionTrial('commands','local')
 for(const device of ['desk','phone'])assert.equal(commandOffer(local,device,'notes'),null)
 const s=sessionTrial('commands','race')
 const before=commandOffer(s,'desk','notes')
 const request=current(s,'notes').commandReview
 request.command+='\u200b'
 assert.equal(decideCommand(s,'desk',before,'approve'),false)
 assert.equal(commandOffer(s,'desk','notes'),null)
 terminal(s,'release').push({cmd:before.command,lines:['Approve once']})
 delete current(s,'notes').commandReview
 settleCommandOffers(s)
 assert.equal(commandOffer(s,'desk','notes'),null)
 assert.equal(decideCommand(s,'desk',before,'approve'),false)
})

test('stopped staging stays on its owning CLI until resumed from the task',()=>{
 const s=seed(),task=current(s,'api')
 assert.ok(changeTask(s,'desk',task,'stop'))
 assert.equal(s.release.stopped.session,'api')
 assert.equal(startTaskTurn(s,'desk','api','api','test','bad-job'),false)
 assert.equal(unlinkTask(s,'desk','api','api'),false)
 assert.equal(finishRelease(s,'desk'),false)
 assert.ok(resumeRelease(s,'desk',s.release.version))
 assert.ok(finishRelease(s,'desk'))
})
