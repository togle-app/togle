import test from 'node:test'
import assert from 'node:assert/strict'
import {agentPane,checkTurn,seed,startTaskTurn} from './model.js'
import {sessionStatus} from './session-state.js'
import {recordTalk,scriptProblem,submitPrompt,waitReason} from './terminal-talk.js'
import {advanceDevUpdate,beginDevUpdate,updateImpact} from './dev-update.js'
import {agentView,inboxItems,execute,inspect,replyAction,writeReview,bind,dismissThreadReminder} from './mcp.js'
import {fixtures} from './case-seeds.js'
import {mailGroup,attention,dependencies} from './attention.js'
import {accountOverview} from './account-overview.js'
import {advanceReminders,nextReminder,threadReminder,suggestedReminder,reminderMinute,saveThreadReminder} from './follow-up.js'
import {compareCheckedReply,reconcileReply,setReplyDraft} from './release-drafts.js'
import {acknowledgeCheck,undoCheckNotice,activeCheck,changeIssue,checkCommand,checkPlan,nextCheck,restoreChecks,runCheck,settleChecks,startCheck,updateDemo,mailProof} from './work-evidence.js'
import {userFirst,writePrompt,nextTalk,scriptTarget,submitScript,settleTalk,stopMessage,sampleAgentCheck,resolveMessage,reloadTalk,continueMessages} from './terminal-talk.js'

const message=(s,id)=>inboxItems(s).find(m=>m.id===id)
function reply(s,id,reminder,text='I will follow up.'){
 const {account,kind='mail',channel}=message(s,id)
 setReplyDraft(s,id,text)
 return {account,kind,mailId:id,device:'desk',action:replyAction[kind],
  version:inspect(s,account,kind).version,review:writeReview(s,'desk',account,kind,id),
  item:{id:'out-'+id+'-'+s.agentRuns.length,account,text,channel},reminder}
}
test('one daily overview counts working sessions once and keeps private usage on its computer',()=>{
 const s=seed()
 fixtures.accountOverview(s)
 const desktop=agentView(s),phone=agentView(s,'phone')
 for(const [device,view] of [['desk',desktop],['phone',phone]]){
  const {rows,active,hosts}=accountOverview(view,device)
  assert.equal(rows.length,2)
  assert.equal(active,hosts.reduce((n,h)=>n+dependencies(view,h,device).active.length,0))
  const items=rows.flatMap(r=>r.items)
  assert.equal(new Set(items.map(x=>x.id)).size,items.length)
  assert.equal(items.find(x=>x.id==='personal-note').allowance,'86% remaining')
  if(device==='phone'){
   assert.ok(rows.every(r=>!r.address))
   assert.ok(items.every(i=>!i.identity))
   assert.ok(items.some(i=>i.host==='vps'&&i.allowance==='Usage private'))
   assert.ok(items.every(i=>i.host!=='vps'||i.allowance==='Usage private'))
  }
 }
})
test('matching session names keep their accounts, counts and screen drafts separate',()=>{
 const s=seed()
 fixtures.accountOverview(s)
 const personal=s.sessions.find(x=>x.id==='personal-note')
 s.sessions.find(x=>x.id==='web').title=personal.title
 personal.taskId='trip-progress'
 s.tasks.push({id:personal.taskId,title:personal.title,account:personal.account,host:personal.host,agent:personal.id,
  status:'working',time:'1m',prompt:'Plan the trip.'})
 s.live.vps=false
 for(const device of ['desk','phone'])writePrompt(s,device+':personal-note:root','unsent-'+device)
 for(const device of ['desk','phone']){
  const view=agentView(s,device),{rows,hosts,active}=accountOverview(view,device)
  assert.equal(active,1)
  assert.equal(active,hosts.reduce((n,h)=>n+dependencies(view,h,device).active.length,0))
  const find=account=>rows.find(x=>x.account===account).items.find(item=>item.title===personal.title)
  assert.equal(find('work').status,'waiting')
  assert.equal(find('work').id,'web')
  assert.equal(find('personal').status,'working')
  assert.equal(find('personal').id,personal.id)
  assert.equal(view.drafts[device+':'+find('personal').id+':root'],'unsent-'+device)
  const offline=rows.flatMap(row=>row.items).filter(x=>x.host==='vps')
  assert.equal(offline.length,2)
  assert.ok(offline.every(x=>x.status==='offline'))
  if(device==='phone'){
   assert.ok(offline.every(x=>x.allowance==='Usage private'))
   assert.equal(view.drafts['desk:personal-note:root'],undefined)
  }
 }
})
test('two promises to Leo stay separate through time changes and final replies',()=>{
 const s=seed(),email=message(s,'csv'),issue=message(s,'bug-218')
 assert.equal(suggestedReminder(s,email,'I’ll check before 3 PM').at,885)
 assert.equal(suggestedReminder(s,email,'I’ll check by noon').at,705)
 for(const text of ['I’ll check tomorrow by 3 PM','The call is by 3 PM','I’ll check by 9 AM','I’ll check by 14 PM'])
  assert.equal(suggestedReminder(s,email,text).on,false)
 const first=reply(s,'csv',885)
 assert.ok(execute(s,first))
 assert.equal(execute(s,first),false)
 assert.ok(execute(s,reply(s,'bug-218',705)))
 assert.equal(Object.keys(s.followUps).length,2)
 assert.equal(nextReminder(s),705)
 assert.equal(advanceReminders(s,885),false)
 assert.ok(advanceReminders(s,705))
 assert.equal(mailGroup(s,issue,'desk'),'Your turn')
 assert.equal(mailGroup(s,email,'desk'),'Follow up')
 assert.ok(execute(s,reply(s,'bug-218',null)))
 assert.equal(threadReminder(s,issue),undefined)
 assert.ok(advanceReminders(s,885))
 assert.equal(attention(s,'desk').filter(e=>e.mail?.id==='csv').length,1)
 assert.equal(nextReminder(s),Infinity)
})
test('an old screen cannot dismiss or finish a reminder after a change, even at the same time',()=>{
 const s=seed(),m=message(s,'csv')
 saveThreadReminder(s,m,705,'before')
 const phone=agentView(s,'phone'),shown=threadReminder(phone,message(phone,m.id))
 const route=writeReview(phone,'phone','work','mail')
 assert.ok(shown.version&&route)
 assert.equal(shown.stamp,undefined)
 const finish=reply(s,m.id,null,'Keep my wording.')
 for(const at of [825,705]){
  saveThreadReminder(s,m,at,'after')
  assert.equal(dismissThreadReminder(s,'phone',shown,route),false)
  assert.equal(execute(s,finish),false)
  assert.equal(threadReminder(s,m).at,at)
 }
 const current=threadReminder(s,m)
 s.membership.version++
 assert.equal(dismissThreadReminder(s,'phone',current,route),false)
 assert.equal(dismissThreadReminder(s,'phone',current,writeReview(s,'phone','work','mail')),true)
 assert.equal(threadReminder(s,m),undefined)
 assert.equal(s.drafts[m.id],'Keep my wording.')
 assert.equal(s.replies[m.id],undefined)
})
test('only a still detached reminder can be dismissed from the local Today list',()=>{
 const s=seed(),m=message(s,'csv'),other=message(s,'bug-218')
 saveThreadReminder(s,m,705,'mail')
 saveThreadReminder(s,other,825,'issue')
 setReplyDraft(s,m.id,'Leave this text here.')
 const original=threadReminder(s,m),source=s.bindings.work.mail.source
 const route=writeReview(s,'desk','work','mail')
 s.bindings.work.mail.source='different-mailbox'
 assert.equal(dismissThreadReminder(s,'desk',original,route),false)
 assert.equal(dismissThreadReminder(s,'phone',original),false)
 s.bindings.work.mail.source=source
 assert.equal(dismissThreadReminder(s,'desk',original),false)
 assert.equal(threadReminder(s,m).at,705)
 s.bindings.work.mail.source='different-mailbox'
 assert.equal(dismissThreadReminder(s,'desk',original),true)
 assert.equal(dismissThreadReminder(s,'desk',original),false)
 assert.equal(s.drafts[m.id],'Leave this text here.')
 assert.equal(threadReminder(s,other).at,825)
 assert.equal(Object.keys(s.followUps).length,1)
})
test('edited reminder time works even if a browser exposes a plain text field',()=>{
 assert.equal(reminderMinute('14:45'),885)
 assert.equal(reminderMinute('00:00'),0)
 assert.equal(reminderMinute('23:59'),1439)
 for(const value of ['','14:','24:00','14:60','NaN:NaN','08:00 pm'])
  assert.equal(reminderMinute(value),null)
})
test('invalid times or a different mailbox cannot adopt a reviewed follow-up',()=>{
 for(const at of [-1,1440,1.5,'885']){
  const s=seed()
  assert.equal(execute(s,reply(s,'csv',at)),false)
  assert.equal(threadReminder(s,message(s,'csv')),undefined)
 }
 const s=seed(),m=message(s,'csv')
 assert.ok(execute(s,reply(s,m.id,885)))
 const post=reply(s,m.id,950)
 assert.ok(bind(s,'work',{mail:'planner'}))
 assert.equal(execute(s,post),false)
 assert.equal(threadReminder(s,m).at,885)
 assert.equal(mailGroup(s,message(s,m.id),'desk'),'Follow up')
 s.bindings.work.mail.source='unrelated-mailbox'
 assert.equal(threadReminder(s,m),undefined)
 assert.equal(Object.keys(s.followUps).length,1)
})
test('a demo draft waits for evidence before recommending a screen',()=>{
 const s=seed(),mailId='chat-launch'
 const suggestion=()=>agentView(s).inbox.find(m=>m.id===mailId).draft
 const pending=suggestion()
 assert.match(pending,/check which welcome screen/i)
 begin(s,{mailId})
 assert.equal(suggestion(),pending)
 const preview=reply(s,mailId,null,pending)
 assert.ok(preview.review)
 settleChecks(s,2000)
 const proof=mailProof(s,message(s,mailId))
 assert.match(proof.draft,/current screen.*3bf18a2/)
 assert.equal(suggestion(),proof.draft)
 assert.equal(execute(s,preview),false)
 assert.equal(s.drafts[mailId],pending)
 assert.ok(updateDemo(s,'desk',proof))
 assert.equal(suggestion(),pending)
})
test('a changed local build reopens the same Slack request and cannot validate an earlier draft',()=>{
 const s=seed(),mailId='chat-launch',source={mailId},m=message(s,mailId)
 const check=()=>checkPlan(s,'desk',source,'work-codex')
 const run=()=>runCheck(s,'desk',source,'work-codex',check().token)
 assert.ok(execute(s,reply(s,mailId,885)))
 assert.ok(run())
 assert.equal(mailGroup(s,m,'desk'),'Your turn')
 const first=mailProof(s,m)
 assert.ok(execute(s,reply(s,mailId,885,first.draft)))
 assert.equal(mailGroup(s,m,'desk'),'Follow up')
 const prior=reply(s,mailId,null,first.draft)
 assert.ok(updateDemo(s,'desk',first))
 assert.equal(execute(s,prior),false)
 assert.equal(s.drafts[mailId],first.draft)
 assert.equal(mailGroup(s,m,'desk'),'Your turn')
 const count=s.sessions.length
 assert.ok(run())
 const second=mailProof(s,m)
 assert.equal(first.session,second.session)
 assert.notEqual(first.revision,second.revision)
 assert.notEqual(first.draft,second.draft)
 assert.equal(s.sessions.length,count)
 assert.equal(s.tasks.filter(t=>t.link===mailId).length,1)
 assert.equal(execute(s,prior),false)
 s.checkouts['pc/web']='untested'
 assert.equal(check(),null)
})
function begin(s,source,outcome='complete'){
 const plan=checkPlan(s,'desk',source,'work-codex')
 assert.ok(plan)
 assert.ok(startCheck(s,'desk',source,'work-codex',plan.token,outcome,100))
 assert.equal(startCheck(s,'desk',source,'work-codex',plan.token,outcome,101),false)
 return structuredClone(activeCheck(s,source))
}
test('a newer request wins over any previous triage, reply, check or reminder after reopening',()=>{
 for(const state of ['handled','later','waiting','promise','promise after check']){
  let s=seed()
  const mailId='bug-218',source={mailId}
  if(state==='promise')assert.ok(execute(s,reply(s,mailId,885)))
  begin(s,source)
  settleChecks(s,2000)
  const result=mailProof(s,message(s,mailId))
  assert.ok(result)
  if(state==='handled')s.handled[mailId]=true
  if(state==='later')s.snoozed[mailId]=true
  if(state==='waiting'||state==='promise after check')assert.ok(execute(s,reply(s,mailId,state==='waiting'?null:885,result.draft)))
  setReplyDraft(s,mailId,'I will keep my notes.')
  assert.ok(changeIssue(s,'desk',result))
  s=structuredClone(s)
  restoreChecks(s)
  const m=message(s,mailId)
  assert.equal(mailGroup(s,m,'desk'),'Your turn',state)
  assert.equal(mailProof(s,m),null)
  assert.equal(writeReview(s,'desk','work','jira',mailId),null)
  assert.equal(s.drafts[mailId],'I will keep my notes.')
  const items=attention(agentView(s),'desk').filter(e=>e.mail?.id===mailId||e.task?.link===mailId)
  assert.equal(items.length,1,state)
  assert.match(items[0].detail,/New request/)
  if(state.startsWith('promise'))assert.equal(threadReminder(s,m).at,885)
 }
})
test('after posting a checked reply both the request and its linked result leave Today',()=>{
 const s=seed(),mailId='chat-launch'
 begin(s,{mailId})
 settleChecks(s,2000)
 const proof=mailProof(s,message(s,mailId))
 assert.ok(execute(s,reply(s,mailId,null,proof.draft)))
 assert.ok(!attention(agentView(structuredClone(s)),'desk').some(e=>e.mail?.id===mailId||e.task?.link===mailId))
 assert.equal(s.tasks.filter(t=>t.link===mailId).length,1)
})
test('stale manual wording needs a new review and the choice preserves text through restart',()=>{
 for(const choice of ['keep','refresh']){
  const s=seed(),mailId='chat-launch',source={mailId}
  begin(s,source)
  settleChecks(s,2000)
  const m=message(s,mailId),first=mailProof(s,m)
  const text=choice==='keep'?'Let’s discuss the demo.':first.draft+' My extra sentence.'
  const old=reply(s,mailId,null,text)
  assert.ok(updateDemo(s,'desk',first))
  assert.equal(writeReview(s,'desk','work','slack',mailId),null)
  begin(s,source)
  settleChecks(s,2000)
  assert.equal(execute(s,old),false)
  const before=compareCheckedReply(s,m,'desk')
  const restored=structuredClone(s)
  setReplyDraft(s,mailId,text+' Another edit')
  assert.equal(reconcileReply(s,mailId,choice,before),false)
  assert.ok(reconcileReply(restored,mailId,choice,before))
  assert.equal(restored.drafts[mailId],choice==='keep'?text:mailProof(restored,m).draft+' My extra sentence.')
  assert.ok(writeReview(restored,'desk','work','slack',mailId))
  assert.equal(execute(restored,old),false)
 }
})
test('retries are explicit, an interrupted check cannot finish late, and an existing session is reused',()=>{
 for(const outcome of ['question','fail','restart','stop']){
  let s=seed()
  fixtures.demoReviewer(s)
  const mailId='chat-launch',source={mailId},count=s.sessions.length,m=message(s,mailId)
  const run=begin(s,source,['question','fail'].includes(outcome)?outcome:'complete')
  assert.equal(run.session,'demo-reviewer')
  assert.equal(agentView(s,'phone').checkRuns,undefined)
  assert.equal(nextCheck(s),1500)
  if(outcome==='stop')assert.ok(checkCommand(s,'desk',run,'stop'))
  if(outcome==='restart'){s=structuredClone(s);restoreChecks(s)}
  settleChecks(s,5000)
  const held=structuredClone(activeCheck(s,source))
  assert.equal(held.phase,outcome==='question'?'question':outcome==='fail'?'failed':'interrupted')
  assert.equal(nextCheck(s),Infinity)
  assert.equal(mailProof(s,m),null)
  assert.equal(s.sessions.length,count)
  const action=outcome==='question'?'continue':'retry'
  assert.equal(checkCommand(s,'phone',held,action),false)
  assert.ok(checkCommand(s,'desk',held,action,5100))
  assert.equal(checkCommand(s,'desk',held,action,5200),false)
  assert.equal(checkCommand(s,'desk',run,'stop'),false)
  settleChecks(s,6600)
  settleChecks(s,9000)
  assert.equal(mailProof(s,m).session,'demo-reviewer')
  assert.equal(s.sessions.length,count)
  assert.equal(agentPane(s.sessions.find(x=>x.id===run.session)).log.length,1)
 }
})
test('a new terminal turn, closed session or revision invalidates a check before a result counts',()=>{
 for(const reason of ['turn','checkout','closed']){
  const s=seed(),source={mailId:'chat-launch'}
  fixtures.demoReviewer(s)
  const run=begin(s,source)
  const x=s.sessions.find(x=>x.id===run.session)
  if(reason==='turn')agentPane(x).log.push({cmd:'My new turn',lines:[]})
  else if(reason==='checkout')s.checkouts={'pc/web':'d41e70c'}
  else if(reason==='closed')x.closed=true
  settleChecks(s,2000)
  assert.equal(activeCheck(s,source).phase,'changed',reason)
  assert.equal(x.taskId,undefined)
  assert.equal(mailProof(s,message(s,source.mailId)),null)
  assert.ok(checkCommand(s,'desk',activeCheck(s,source),'dismiss'))
  assert.ok(!activeCheck(s,source))
 }
})
test('an accepted check keeps the session while a draft or another agent waits',()=>{
 for(const device of ['desk','phone'])for(const reuse of [true,false]){
  const s=seed(),source={mailId:'chat-launch'}
  if(reuse)fixtures.demoReviewer(s)
  const run=begin(s,source,'question'),x=s.sessions.find(row=>row.id===run.session)
  assert.ok(x)
  assert.equal(sessionStatus(s,'desk',x),'working')
  assert.equal(updateImpact(s).running.includes(x.title),true)
  assert.equal(checkTurn(s,x.id).id,run.id)
  const key=device+':'+x.id+':root',note='Which flag turns it on?'
  writePrompt(s,key,note)
  const q=recordTalk(s,{from:'store',to:x.id,request:'One more thing.',reply:'After the check.'},110)
  assert.ok(q)
  settleTalk(s,1200)
  assert.equal(waitReason(s,q),'busy')
  assert.equal(submitPrompt(s,device,x.id,note).error,'Finish or stop the check first. Your draft is saved.')
  settleChecks(s,2000)
  assert.equal(sessionStatus(s,'desk',x),'waiting')
  assert.equal(q.state,'queued')
  assert.ok(checkCommand(s,'desk',activeCheck(s,source),'continue',2300))
  settleChecks(s,5000)
  assert.equal(checkTurn(s,x.id),null)
  assert.equal(mailProof(s,message(s,source.mailId)).session,x.id)
  assert.equal(agentPane(x).log.length,1)
  assert.equal(s.drafts[key],note)
  assert.equal(q.state,'queued')
  assert.equal(s.tasks.filter(t=>t.agent===x.id).length,1)
 }
})
test('an ordinary follow-up never supersedes a verified request or reopens an answered one',()=>{
 const s=seed(),mailId='chat-launch',source={mailId},m=message(s,mailId)
 fixtures.demoReviewer(s)
 begin(s,source)
 settleChecks(s,1800)
 const x=s.sessions.find(x=>x.id==='demo-reviewer'),t=s.tasks.find(t=>t.link===mailId),proof=mailProof(s,m)
 setReplyDraft(s,mailId,proof.draft)
 agentPane(x).log.push({cmd:'Which flag?',lines:['That is outside this preview.']})
 assert.deepEqual(mailProof(s,m),proof)
 assert.equal(attention(s,'desk').filter(e=>e.task?.id===t.id||e.mail?.id===mailId).length,1)
 assert.ok(execute(s,reply(s,mailId,null,proof.draft)))
 assert.equal(t.status,'done')
 assert.equal(t.agent,undefined)
 assert.equal(x.taskId,undefined)
 assert.equal(sessionStatus(s,'desk',x),'idle')
 agentPane(x).log.push({cmd:'Thanks!',lines:['Any time.']})
 assert.equal(attention(s,'desk').filter(e=>e.task?.id===t.id||e.mail?.id===mailId).length,0)
 assert.deepEqual(mailProof(s,m),proof)
 assert.ok(updateDemo(s,'desk',proof))
 const recheck=begin(s,source)
 assert.equal(recheck.session,x.id)
 assert.equal(startTaskTurn(s,'desk',t.id,x.id,'Interrupt','wrong-owner'),false)
 settleChecks(s,2200)
 assert.equal(mailProof(s,m).revision,'d41e70c')
 assert.equal(x.taskId,t.id)
 assert.equal(s.tasks.filter(row=>row.link===mailId).length,1)
})
test('a first result and an edited question invalidate a pre-check draft across both screens',()=>{
 for(const mailId of ['chat-launch','bug-218']){
  const s=seed(),text='I checked on my phone. Closing this now.',old=reply(s,mailId,null,text)
  assert.ok(old.review)
  begin(s,{mailId})
  settleChecks(s,2000)
  const m=message(s,mailId),proof=mailProof(s,m)
  assert.equal(writeReview(s,'desk','work',m.kind,mailId),null)
  assert.equal(execute(s,old),false)
  assert.equal(s.drafts[mailId],text)
  const preview=compareCheckedReply(s,m,'desk')
  assert.equal(preview.exact,false)
  assert.ok(reconcileReply(s,mailId,'keep',preview))
  assert.ok(writeReview(s,'desk','work',m.kind,mailId))
  const phone=agentView(s,'phone')
  assert.equal(phone.keptWording[mailId],true)
  assert.ok(writeReview(phone,'phone','work',m.kind,mailId))
  s.grants.pc.inboxChat=false
  assert.equal(agentView(s,'phone').keptWording[mailId],undefined)
  s.grants.pc.inboxChat=true
  assert.equal(phone.draftEvidence,undefined)
  if(mailId==='bug-218')assert.ok(changeIssue(s,'desk',proof))
  else assert.ok(updateDemo(s,'desk',proof))
  assert.equal(writeReview(s,'desk','work',m.kind,mailId),null)
  assert.equal(execute(s,old),false)
  assert.equal(s.drafts[mailId],text)
  assert.equal(s.replies[mailId],undefined)
 }
})
test('a question, failed run or invalidated check takes priority over Later and pending reminders',()=>{
 for(const outcome of ['question','fail','changed'])for(const state of ['later','reminder','handled']){
  const s=seed(),mailId='chat-launch',m=message(s,mailId)
  if(state==='reminder')assert.ok(execute(s,reply(s,mailId,645,'I will check before 11 AM.')))
  if(state==='later')s.snoozed[mailId]='In an hour'
  if(state==='handled')s.handled[mailId]=true
  begin(s,{mailId},outcome==='changed'?'complete':outcome)
  if(outcome==='changed')s.checkouts={'pc/web':'updated'}
  settleChecks(s,2500)
  assert.equal(mailGroup(s,m,'desk'),'Your turn')
  const items=attention(agentView(s),'desk').filter(e=>e.mail?.id===mailId||e.task?.link===mailId)
  assert.equal(items.length,1)
  assert.ok(items[0].detail.includes({question:'Check needs your input',fail:'Check failed',changed:'Check changed'}[outcome]))
  if(state==='reminder')assert.equal(threadReminder(s,m).at,645)
 }
})
test('failed package preparation keeps work running, a real restart interrupts a pending check once',()=>{
 const s=seed(),source={mailId:'chat-launch'}
 fixtures.demoReviewer(s)
 begin(s,source,'question')
 settleChecks(s,2000)
 const question=structuredClone(activeCheck(s,source))
 writePrompt(s,'desk:demo-reviewer:root','Private unsent text.')
 writePrompt(s,'phone:demo-reviewer:root','Phone-only draft')
 const preview=updateImpact(s)
 assert.equal(preview.drafts.filter(d=>d==='Demo reviewer').length,1)
 assert.doesNotMatch(JSON.stringify(preview),/Private unsent|Phone-only/)
 assert.equal(updateImpact(agentView(s,'phone')),null)
 s.prefs.desk.checked=true
 assert.ok(beginDevUpdate(s,'desk',0,'locked',2000))
 advanceDevUpdate(s,3000)
 assert.equal(s.devUpdate.retries,1)
 advanceDevUpdate(s,4000)
 assert.equal(s.devUpdate.phase,'blocked')
 assert.equal(s.devUpdate.stops,0)
 assert.deepEqual(activeCheck(s,source),question)
 assert.ok(beginDevUpdate(s,'desk',1,'transient',4200))
 for(const now of [5000,6000,7000])advanceDevUpdate(s,now)
 assert.equal(s.devUpdate.phase,'current')
 assert.equal(s.devUpdate.stops,1)
 assert.equal(checkCommand(s,'desk',question,'continue'),false)
 assert.equal(activeCheck(s,source).phase,'interrupted')
 assert.equal(s.drafts['desk:demo-reviewer:root'],'Private unsent text.')
 assert.equal(mailProof(s,message(s,source.mailId)),null)
})
test('only new notices overrule a reply or manual triage and undo belongs to the original attempt',()=>{
 const mailId='chat-launch',source={mailId}
 for(const outcome of ['fail','question'])for(const action of ['reply','handled','later']){
  const s=seed(),m=message(s,mailId)
  begin(s,source,outcome)
  settleChecks(s,1600)
  const hasAlert=()=>attention(s,'desk').some(e=>e.mail?.id===mailId)
  assert.ok(hasAlert())
  if(action==='reply')assert.ok(execute(s,reply(s,mailId,null,'Use the current screen, Sofia.')))
  if(action==='handled')s.handled[mailId]=true
  if(action==='later')s.snoozed[mailId]='Tomorrow'
  const seen=acknowledgeCheck(s,mailId)
  assert.equal(hasAlert(),false)
  assert.notEqual(mailGroup(agentView(s,'phone'),m,'phone'),'Your turn')
  if(outcome==='question')assert.ok(checkCommand(s,'desk',activeCheck(s,source),'stop'))
  assert.ok(checkCommand(s,'desk',activeCheck(s,source),'dismiss'))
  begin(s,source,'fail')
  settleChecks(s,1900)
  assert.ok(hasAlert())
  const latest=acknowledgeCheck(s,mailId)
  undoCheckNotice(s,mailId,seen)
  assert.ok(activeCheck(s,source).acknowledged)
  undoCheckNotice(s,mailId,latest)
  assert.ok(hasAlert())
 }
})
test('an unchecked draft travels through ordinary commits but needs comparison at the first result',()=>{
 const s=seed(),id='bug-218',m=message(s,id),text='I’ll answer this tomorrow.'
 setReplyDraft(s,id,text)
 s.checkouts={'pc/storefront':'c0ffee0'}
 assert.ok(writeReview(s,'desk','work',m.kind,id))
 begin(s,{mailId:id})
 settleChecks(s,1700)
 assert.equal(writeReview(s,'desk','work',m.kind,id),null)
 assert.ok(compareCheckedReply(s,m,'desk'))
 assert.equal(s.drafts[id],text)
})
test('a restart surfaces an outstanding question even with a reminder, a deliberate Stop holds queued mail',()=>{
 const mailId='chat-launch',source={mailId}
 for(const action of ['restart','stop']){
  const s=seed(),m=message(s,mailId)
  assert.ok(execute(s,reply(s,mailId,645,'I will check before 11 AM.')))
  assert.ok(fixtures.demoInterrupted(s))
  const question=structuredClone(activeCheck(s,source))
  assert.ok(updateImpact(s).waiting.includes('Demo reviewer'))
  if(action==='restart')restoreChecks(s)
  else assert.ok(checkCommand(s,'desk',question,'stop'))
  assert.equal(checkCommand(s,'desk',question,'continue'),false)
  assert.equal(mailGroup(s,m,'desk'),action==='restart'?'Your turn':'Follow up')
  assert.equal(mailGroup(agentView(s,'phone'),m,'phone'),action==='restart'?'Your turn':'Follow up')
  if(action==='stop'){
   settleTalk(s,10000)
   const q=s.talkLog.find(q=>q.id==='screen-copy')
   assert.equal(waitReason(s,q),'paused')
   assert.ok(continueMessages(s,'desk',question.session))
   settleTalk(s,11000)
   assert.equal(q.state,'running')
   assert.equal(activeCheck(s,source).phase,'interrupted')
  }
 }
})
test('script warnings cover values before a command and still allow ordinary code questions',()=>{
 for(const input of ['API_KEY=sample-value node example.js','env APP_TOKEN=sample-value test',
    'token=sample-secret','export PROJECT_API_KEY=sample-value command','API_KEY=value '+'x'.repeat(3000)])
  assert.equal(scriptProblem(input),'Remove credentials before sending.')
 assert.equal(scriptProblem('Explain why password = value is marked as unused.'),'')
})
test('a pre-acceptance failure can retry once without duplicating input or exposing script mail',()=>{
 const s=seed(),x=s.sessions.find(x=>x.id==='store'),log=structuredClone(agentPane(x).log)
 const spec={to:x.id,target:scriptTarget(s,x),id:'local-only',request:'Which test failed?'}
 assert.ok(submitScript(s,{...spec,scenario:'failed'}).retry)
 assert.ok(!s.talkLog?.length)
 assert.equal(submitScript(s,spec).id,spec.id)
 assert.equal(submitScript(s,spec).id,spec.id)
 assert.ok(submitScript(s,{...spec,request:'Different text'}).error)
 const now=s.talkLog[0].ready
 settleTalk(s,now)
 settleTalk(s,now+900)
 assert.equal(submitScript(s,spec).id,spec.id)
 assert.equal(s.talkLog.length,1)
 assert.equal(s.channelReads.length,1)
 assert.equal(s.talkLog[0].state,'done')
 assert.deepEqual(agentPane(x).log,log)
 assert.equal(agentView(s,'phone').talkLog.length,0)
})
test('a blocked script cannot spin the timer or release the following message early',()=>{
 const s=seed(),x=s.sessions.find(x=>x.id==='store')
 const spec={to:x.id,target:scriptTarget(s,x),request:'Status?'}
 assert.ok(submitScript(s,{...spec,id:'one',scenario:'busy'}).id)
 assert.ok(submitScript(s,{...spec,id:'two'}).id)
 settleTalk(s,Date.now()+2000)
 assert.equal(nextTalk(s),Infinity)
 assert.ok(stopMessage(s,'desk','one'))
 assert.equal(nextTalk(s),s.talkLog[1].ready)
 s.checkAllowance={pc:{profile:'work-codex',remaining:1,fresh:true}}
 assert.equal(scriptTarget(s,x),null)
 settleTalk(s,Date.now()+3000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['cancelled','held'])
 assert.ok(!s.channelReads?.length)
})
test('only deliberate human submission clears Stop and two saved messages resume once in order',()=>{
 const s=seed()
 fixtures.terminalHumanResume(s)
 const x=s.sessions.find(x=>x.id==='reviewer'),key='desk:reviewer:root'
 assert.equal(s.talkLog.length,2)
 assert.equal(userFirst(s,'desk',x.id,''),false)
 for(const type of ['approval','password','unknown']){
  x.promptState=type
  writePrompt(s,key,'1')
  assert.equal(userFirst(s,'desk',x.id,'1'),false)
  assert.ok(s.talkHold[x.id])
 }
 x.promptState='empty'
 writePrompt(s,key,'Where did we leave off?')
 reloadTalk(s)
 assert.equal(nextTalk(s),Infinity)
 assert.ok(userFirst(s,'desk',x.id,s.drafts[key]))
 const now=Date.now()+10
 settleTalk(s,now)
 assert.deepEqual(s.talkLog.map(m=>m.state),['queued','queued','running'])
 for(let i=1;i<=4;i++)settleTalk(s,now+i*1000)
 reloadTalk(s)
 assert.deepEqual(s.channelReads.map(r=>r.id),['saved-check','saved-followup'])
 assert.deepEqual(agentPane(x).log.map(l=>l.cmd),['Where did we leave off?'])
 assert.ok(s.talkLog.every(m=>m.state==='done'))
})
test('an agent may collect mail during a human turn without starting two turns',()=>{
 const s=seed()
 fixtures.terminalPaused(s)
 const key='desk:reviewer:root'
 writePrompt(s,key,'Summarize the work')
 assert.ok(userFirst(s,'desk','reviewer',s.drafts[key]))
 assert.equal(sampleAgentCheck(s,'reviewer'),false)
 const now=Date.now()+10
 settleTalk(s,now)
 assert.ok(sampleAgentCheck(s,'reviewer'))
 assert.equal(sampleAgentCheck(s,'reviewer'),false)
 settleTalk(s,now+1)
 assert.deepEqual(s.talkLog.map(q=>q.state),['queued','running'])
 settleTalk(s,now+1000)
 settleTalk(s,now+2000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['done','done'])
 assert.equal(s.channelReads.length,1)
})
test('continuing before an agent reads the message never replays the stopped work',()=>{
 const s=seed()
 fixtures.terminalPaused(s)
 const [q]=s.talkLog
 assert.ok(continueMessages(s,'desk',q.to))
 assert.equal(continueMessages(s,'desk',q.to),false)
 settleTalk(s,4000)
 assert.equal(q.state,'queued')
 assert.ok(sampleAgentCheck(s,q.to))
 settleTalk(s,5000)
 settleTalk(s,6000)
 assert.equal(q.state,'done')
 assert.deepEqual(s.channelReads.map(r=>r.id),[q.id])
})
test('an offline restart after pickup keeps the outcome uncertain until confirmed',()=>{
 const s=seed()
 fixtures.terminalPaused(s)
 assert.ok(continueMessages(s,'desk','reviewer'))
 assert.ok(sampleAgentCheck(s,'reviewer'))
 s.live.pc=false
 settleTalk(s)
 assert.equal(s.talkLog[0].state,'offline')
 reloadTalk(s)
 s.live.pc=true
 continueMessages(s,'desk','reviewer')
 settleTalk(s)
 assert.equal(s.talkLog[0].state,'check')
 assert.equal(sampleAgentCheck(s,'reviewer'),false)
 assert.equal(s.channelReads.length,0)
 assert.ok(resolveMessage(s,'desk',s.talkLog[0].id,'arrived'))
 settleTalk(s)
 assert.equal(s.talkLog[0].state,'acknowledged')
 assert.equal(s.channelReads.length,0)
})
test('an explicit retry after a read interrupted by restart needs a fresh pickup',()=>{
 const s=seed()
 fixtures.terminalPaused(s)
 const [q]=s.talkLog
 assert.ok(continueMessages(s,'desk',q.to))
 assert.ok(sampleAgentCheck(s,q.to))
 reloadTalk(s)
 assert.equal(s.talkLog[0].state,'check')
 assert.ok(resolveMessage(s,'desk',q.id,'again'))
 continueMessages(s,'desk',q.to)
 settleTalk(s,5000)
 assert.equal(s.talkLog[0].state,'queued')
 assert.ok(sampleAgentCheck(s,q.to))
 assert.equal(sampleAgentCheck(s,q.to),false)
 settleTalk(s,5000)
 settleTalk(s,6000)
 assert.equal(s.talkLog[0].state,'done')
 assert.equal(s.channelReads.length,1)
 assert.equal(s.channelReads[0].attempt,2)
})
