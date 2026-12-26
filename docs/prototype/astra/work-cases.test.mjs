import test from 'node:test'
import assert from 'node:assert/strict'
import {agentPane,canControlTask,seed,setPhoneGrant,startTaskTurn,taskGroup,updateTask,visible} from './model.js'
import {agentView,inspect} from './mcp.js'
import {selectAssistant} from './host-geni.js'
import {canStopWatch,finishRelease,releaseState,resumeRelease,stopWatch,watchRelease} from './attention.js'
import {replyGate,setReplyDraft} from './release-drafts.js'
import {addChecklistTask,advanceGoal,canLinkRecap,canReadRecap,changeRoutine,changeTask,controlGoal,goalTask,linkRecap,releasePrompt,setRecapDone,startGoal,stepAvailable,taskControl} from './goals.js'
import {applyChecks,checkCandidates,checkContext,checkReference,checkReserve,checkSettings,checksProblem,nextDelivery} from './task-checks.js'
import {canEditJob,changeJob,firstDay,jobProblem,jobReference,jobVisible,reviewJob,reviewProblem,saveJob,scheduleIntent} from './scheduled-job.js'
import {taskExcerpt,taskMessageText,taskQuote,taskTextLimit,validTaskQuote} from './task-chat.js'

const task=(s,id)=>s.tasks.find(t=>t.id===id)
const item=(id,host='pc',account='work')=>({id,title:'Check '+id,prompt:'Read the copy.',status:'todo',host,account,time:'now'})
const grant=(s,key,on,host='pc')=>assert.ok(setPhoneGrant(s,'desk',host,key,on))
const stage=(s,release=false)=>({
 id:'goal',title:release?releasePrompt:'Improve checkout search',owner:'pc',host:'pc',account:'work',project:'storefront',
 writer:'local-claude',reviewer:'work-codex',release,session:'api',version:s.release.version,route:inspect(s,'work','mail').version
})

test('task replies, stop and mark recheck input permission, job and reciprocal session links',()=>{
 const s=seed(),t=task(s,'review')
 assert.ok(taskControl(s,'phone',t,'reply'))
 assert.ok(startTaskTurn(s,'phone',t.id,t.agent,'First-time visitors','one'))
 const running={...t}
 grant(s,'terminal',false)
 assert.equal(changeTask(s,'phone',running,'stop'),false)
 assert.equal(changeTask(s,'phone',task(s,'checkout'),'mark'),false)
 grant(s,'terminal',true)
 assert.ok(changeTask(s,'phone',running,'stop'))
 assert.ok(startTaskTurn(s,'desk',t.id,t.agent,'Look again','two'))
 assert.equal(changeTask(s,'phone',running,'stop'),false)
 assert.equal(t.job,'two')
 taskGroup(s,t).taskId='someone-else'
 assert.equal(changeTask(s,'desk',t,'stop'),false)
})

test('a private Geni link and read-only scheduled task stay protected on phone',()=>{
 const s=seed(),t=task(s,'export'),r=s.routines[0]
 taskGroup(s,t).geni={name:'Private'}
 grant(s,'geni',false)
 assert.equal(taskControl(s,'phone',t,'reply'),false)
 assert.equal(changeTask(s,'phone',t,'mark'),false)
 assert.ok(taskControl(s,'desk',t,'reply'))
 grant(s,'terminal',false,r.host)
 assert.equal(changeRoutine(s,'phone',r),false)
 const stale={...r}
 assert.ok(changeRoutine(s,'desk',r))
 assert.equal(changeRoutine(s,'desk',stale),false)
 assert.equal(r.active,false)
})

test('a private phone checklist has no CLI or desktop row, and sends one reviewed copy without personal history',()=>{
 const s=seed(),local=item('local','phone','personal')
 assert.equal(addChecklistTask(s,'desk',local),false)
 assert.equal(addChecklistTask(s,'phone',{...local,link:'ship'}),false)
 assert.ok(addChecklistTask(s,'phone',local))
 const original=task(s,'local')
 assert.equal(visible(s,'desk',original.host),false)
 assert.equal(taskControl(s,'phone',original,'reply'),false)
 assert.equal(startTaskTurn(s,'phone','local','api','Run','one'),false)
 assert.ok(changeTask(s,'phone',original,'mark'))
 assert.equal(original.status,'done')
 const copy={...item('reviewed'),log:['private'],prompt:'Only reviewed text'}
 assert.equal(addChecklistTask(s,'phone',copy,local),false)
 grant(s,'terminal',false)
 assert.equal(addChecklistTask(s,'phone',copy,original),false)
 grant(s,'terminal',true)
 assert.ok(addChecklistTask(s,'phone',copy,original))
 assert.deepEqual(task(s,'reviewed'),{...item('reviewed'),prompt:copy.prompt})
 assert.equal(original.copyId,'reviewed')
 assert.equal(original.status,'done')
 assert.equal(addChecklistTask(s,'phone',item('duplicate'),original),false)
 assert.ok(changeTask(s,'phone',original,'mark'))
 assert.equal(original.status,'todo')
})

test('a repair follows the reviewed owner and staging project, and resumes only with the required access',()=>{
 const s=seed('failed')
 assert.ok(startGoal(s,stage(s,true),'desk'))
 const g=s.goals[0],staging=taskGroup(s,task(s,'api'))
 assert.ok(controlGoal(s,g.id,'desk','pause'))
 assert.equal(controlGoal(s,g.id,'desk','pause'),false)
 grant(s,'terminal',false,'vps')
 assert.equal(controlGoal(s,g.id,'phone','resume'),false)
 grant(s,'terminal',true,'vps')
 assert.ok(controlGoal(s,g.id,'phone','resume'))
 const original=staging.project
 staging.project='replacement'
 assert.equal(advanceGoal(s,g.id,'implement'),false)
 staging.project=original
 assert.ok(selectAssistant(s,g.owner,'local-claude'))
 assert.equal(stepAvailable(s,g),false)
 assert.ok(selectAssistant(s,g.owner,g.ownerProfile))
 assert.ok(advanceGoal(s,g.id,'implement'))
 assert.equal(changeTask(s,'desk',goalTask(s,g,'implement'),'mark'),false)
 assert.equal(changeTask(s,'desk',task(s,'api'),'mark'),false)
 assert.ok(advanceGoal(s,g.id,'review'))
 assert.ok(releaseState(s,'desk').watching)
 assert.deepEqual(s.sent,[])
})

test('review and task completion stay in sync, even after an explicit reopen',()=>{
 const s=seed('setup')
 assert.ok(startGoal(s,stage(s),'desk'))
 const g=s.goals[0]
 assert.ok(advanceGoal(s,g.id,'implement'))
 assert.ok(advanceGoal(s,g.id,'review'))
 const review=goalTask(s,g,'review')
 grant(s,'terminal',false)
 assert.equal(changeTask(s,'phone',review,'mark'),false)
 assert.ok(changeTask(s,'desk',review,'mark'))
 assert.equal(g.phase,'done')
 assert.ok(changeTask(s,'desk',review,'mark'))
 assert.equal(review.status,'ready')
 assert.equal(g.phase,'ready')
 assert.ok(controlGoal(s,g.id,'desk','finish'))
})

test('release follow, stop and simulated completion recheck source identity and device access',()=>{
 const s=seed()
 assert.ok(watchRelease(s,'phone'))
 const host=inspect(s,'work','mail').host
 grant(s,'inbox',false,host)
 assert.equal(canStopWatch(s,'phone'),false)
 assert.equal(stopWatch(s,'phone'),false)
 assert.equal(finishRelease(s),false)
 assert.equal(s.release.watch,null)
 grant(s,'inbox',true,host)
 assert.equal(watchRelease(s,'phone'),false)
 grant(s,'inboxChat',true,host)
 assert.equal(finishRelease(s),false)
 assert.ok(watchRelease(s,'phone'))
 assert.ok(stopWatch(s,'desk'))
 assert.ok(watchRelease(s,'desk'))
 agentPane(taskGroup(s,task(s,'api'))).profile='different'
 assert.equal(finishRelease(s),false)
 assert.ok(stopWatch(s,'desk'))
 grant(s,'terminal',false,'vps')
 assert.equal(finishRelease(s,'phone'),false)
 assert.equal(s.release.passed,47)
})

test('resume restores only the stopped staging session and leaves previously approved watching off',()=>{
 const s=seed(),api=task(s,'api')
 const initial=releaseState(s,'desk')
 setReplyDraft(s,'ship',initial.reply,initial.version)
 assert.ok(watchRelease(s,'desk'))
 assert.ok(changeTask(s,'desk',api,'stop'))
 const stopped=releaseState(s,'desk')
 assert.ok(stopped.stopped)
 assert.equal(stopped.ready,false)
 assert.equal(s.release.watch,null)
 assert.ok(replyGate(s,stopped,s.drafts.ship,stopped.version,true).blocked)
 assert.equal(finishRelease(s,'desk'),false)
 assert.equal(watchRelease(s,'desk'),false)
 assert.equal(resumeRelease(s,'desk',initial.version),false)
 grant(s,'terminal',false,'vps')
 assert.equal(resumeRelease(s,'phone',stopped.version),false)
 const group=taskGroup(s,api),project=group.project
 group.project='unexpected'
 assert.equal(resumeRelease(s,'desk',stopped.version),false)
 group.project=project
 assert.ok(resumeRelease(s,'desk',stopped.version))
 assert.equal(resumeRelease(s,'desk',stopped.version),false)
 assert.equal(s.release.passed,47)
 assert.equal(s.release.watch,null)
 assert.ok(watchRelease(s,'desk'))
})

test('a desktop can review a private unscheduled meeting follow-up without a calendar',()=>{
 const s=seed('setup'),id='local-meeting'
 s.recaps[id]={event:{id,adhoc:true,account:'work'},device:'desk',action:'Review the notes'}
 assert.equal(canReadRecap(s,'desk',id),false)
 s.meetingHistory.push({id,device:'desk'})
 assert.ok(canReadRecap(s,'desk',id))
 assert.equal(canReadRecap(s,'phone',id),false)
 assert.equal(canLinkRecap(s,'desk',id),false)
})

test('both the meeting and the linked computer must be available to change a follow-up',()=>{
 const s=seed(),event=agentView(s).events.find(e=>e.id==='standup')
 s.recaps.standup={event,action:'Ask about staging'}
 const host=inspect(s,'work','cal').host
 grant(s,'calendar',false,host)
 assert.equal(canLinkRecap(s,'phone',event.id),false)
 assert.ok(linkRecap(s,'desk',event.id))
 assert.equal(setRecapDone(s,'phone',event.id,false,true),false)
 grant(s,'calendar',true,host)
 grant(s,'terminal',false,'vps')
 assert.equal(setRecapDone(s,'phone',event.id,false,true),false)
 assert.ok(setRecapDone(s,'desk',event.id,false,true))
 assert.equal(setRecapDone(s,'desk',event.id,false,false),false)
 assert.ok(s.recaps.standup.done)
})

function queueState(device='desk'){
 const s=seed()
 s.tasks.push(item('copy'),item('summary'))
 if(device==='phone')grant(s,'checks',true)
 return s
}
function planFor(s,device='desk'){
 return {...checkContext(s,device,'pc'),cadence:checkSettings(s,'pc').cadence,account:'work',profile:'work-codex',tool:'Codex',
  project:'storefront',items:['copy','checkout','summary'].map(id=>checkReference(task(s,id)))}
}
function launch(s,action,group,device='desk'){
 const plan=planFor(s,device),delivery=nextDelivery(s,device,plan,action,group)
 assert.ok(delivery,checksProblem(s,device,plan,action))
 assert.ok(applyChecks(s,device,plan,action,group))
 assert.ok(startTaskTurn(s,device,delivery.taskId,group,delivery.text,'job-'+group))
 return task(s,delivery.taskId)
}
function finish(s,t){
 updateTask(s,t.id,{status:'ready',job:null,log:[...t.log,{by:'agent',text:'Ready to review.'}]})
}

test('checks deliver one reviewed task per explicit check, waiting for a real reply and idle prompt',()=>{
 const s=queueState(),start=planFor(s)
 assert.equal(checksProblem(s,'desk',start,'start'),'')
 assert.equal(task(s,'copy').agent,undefined)
 const first=launch(s,'start','one')
 assert.equal(first.id,'copy')
 assert.equal(applyChecks(s,'desk',start,'start','duplicate'),false)
 assert.equal(checkSettings(s,'pc').queue.items.length,2)
 assert.match(checksProblem(s,'desk',planFor(s),'advance'),/reply/)
 updateTask(s,first.id,{status:'done',job:null})
 assert.equal(applyChecks(s,'desk',planFor(s),'advance','premature'),false)
 finish(s,first)
 const second=launch(s,'advance','two')
 assert.equal(second.id,'checkout')
 assert.equal(task(s,'summary').agent,undefined)
 finish(s,second)
 assert.equal(launch(s,'advance','three').id,'summary')
 assert.equal(checkSettings(s,'pc').queue,null)
 assert.equal(applyChecks(s,'desk',planFor(s),'advance','four'),false)
})

test('the queue excludes phone, foreign, linked, oversized, mailbox and secret tasks and caps review at 12',()=>{
 const s=queueState()
 const items=Array.from({length:13},(_,i)=>item('case-'+i))
 s.tasks.push(...items,item('private','phone','personal'),item('remote','vps'),{...item('mail'),prompt:'Read my inbox'},
  {...item('command'),title:' /status'},{...item('control'),prompt:'Use\tthis'},{...item('company'),prompt:'Find company email'},
  {...item('secret'),prompt:'Use the password'},{...item('long'),prompt:'a'.repeat(1001)})
 const ids=checkCandidates(s,'desk','pc','work').map(t=>t.id)
 assert.deepEqual(ids,['checkout','copy','summary',...items.map(t=>t.id)])
 const plan=planFor(s)
 assert.equal(checksProblem(s,'desk',{...plan,items:items.slice(0,12).map(checkReference)},'start'),'')
 for(const selection of [items,[],[items[1],items[1]],['remote'],['mail'],['secret'],['long'],['private'],['export'],['plan'],['command'],['control'],['company']]){
  const refs=selection.map(x=>checkReference(typeof x==='string'?task(s,x):x))
  assert.equal(applyChecks(s,'desk',{...plan,items:refs},'start','invalid'),false)
 }
 assert.equal(applyChecks(s,'desk',{...plan,cadence:'off'},'start','off'),false)
 assert.ok(applyChecks(s,'desk',{...plan,cadence:'off',items:[plan.items[0]]},'start','single'))
 assert.equal(checkSettings(s,'pc').queue,null)
})

test('low or stale allowance, live meetings, a busy CLI and stale approval each prevent a batch from starting',()=>{
 for(const alter of [
  s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:10,fresh:true}}},
  s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:58,fresh:false}}},
  s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:70,fresh:true,subscribed:false}}},
  s=>{s.prefs.shared.reserve=58},
  s=>{s.call={id:'current'}},
  s=>{s.checksDeferred=true},
  s=>{task(s,'export').status='waiting'},
  s=>{s.live.pc=false},
  s=>{s.prefs.shared.worker='Read only'},
  s=>{task(s,'checkout').title='Changed after review'},
  s=>{task(s,'checkout').time='Updated since the review'},
  s=>{s.profiles.find(p=>p.id==='work-codex').hidden=true},
  s=>{selectAssistant(s,'pc','local-claude')}
 ]){
  const s=queueState(),plan=planFor(s)
  alter(s)
  const before=structuredClone(s)
  assert.equal(applyChecks(s,'desk',plan,'start','first'),false,String(alter))
  assert.deepEqual(s,before)
 }
 const s=queueState()
 s.prefs.shared.reserve=5
 assert.equal(checkReserve(s),10)
})

test('an approved queue stays bound to its original phone grant, task snapshot, account and session',()=>{
 const denied=queueState()
 assert.match(checksProblem(denied,'phone',planFor(denied,'phone'),'start'),/Allow automatic tasks/)
 for(const alter of [
  s=>{grant(s,'checks',false);grant(s,'checks',true)},
  s=>{s.prefs.phone.geniHost='vps'},
  s=>{s.prefs.shared.signedIn=false},
  s=>{s.call={id:'standup'}},
  s=>{task(s,'summary').account='personal'},
  s=>{task(s,'checkout').prompt='Different'},
  s=>{s.sessions.find(x=>x.id==='one').project='other'},
  s=>{taskGroup(s,task(s,'copy')).geni={name:'New coordinator'}},
  s=>{task(s,'copy').log[1].text=''},
  s=>{s.checkAllowance={pc:{profile:'work-codex',remaining:9,fresh:true}}}
 ]){
  const s=queueState('phone')
  finish(s,launch(s,'start','one','phone'))
  alter(s)
  assert.equal(applyChecks(s,'desk',planFor(s),'advance','second'),false,String(alter))
  assert.equal(task(s,'checkout').agent,undefined)
  assert.ok(checkSettings(s,'pc').queue)
 }
})

test('clearing or changing the schedule does not cancel work already started',()=>{
 const s=queueState(),first=launch(s,'start','first'),plan=planFor(s)
 assert.equal(applyChecks(s,'desk',{...plan,cadence:'daily'},'save'),false)
 assert.ok(applyChecks(s,'desk',{...plan,cadence:'off'},'clear'))
 assert.equal(first.status,'working')
 assert.ok(canControlTask(s,'desk',first))
 assert.equal(checkSettings(s,'pc').queue,null)
 assert.equal(checkSettings(s,'pc').cadence,'off')
 assert.equal(applyChecks(s,'desk',plan,'advance','two'),false)
})

test('a pending command requires terminal review and cannot be bypassed in Tasks',()=>{
 const s=seed(),notes=task(s,'notes')
 notes.status='waiting'
 notes.commandReview={state:'pending'}
 for(const action of ['mark','reply','stop'])assert.equal(taskControl(s,'desk',notes,action),false)
})

function jobPlan(host='vps',options={}){
 return {id:'sample-job',host,account:'work',project:host==='vps'?'api-server':'storefront',
  title:'Review builds',instructions:'Report regressions from the release branch.',tool:'Codex',
  profile:host==='vps'?'work-codex-remote':'work-codex',cadence:'weekdays',day:'2026-09-18',at:'09:00',...options}
}
function createJob(s,device='phone',p=jobPlan()){
 const review=reviewJob(s,device,p)
 assert.ok(review,jobProblem(s,device,p))
 assert.ok(saveJob(s,device,review))
 return s.routines.find(j=>j.id===p.id)
}

test('the scheduling request names the execution computer independently of Ask Geni',()=>{
 const s=seed(),ask=text=>scheduleIntent(s,'phone',text)
 const parsed=ask('Review builds on staging every weekday at 9 AM on Remote PC')
 assert.equal(parsed.host,'vps')
 assert.equal(parsed.instructions,'Review builds on staging')
 assert.equal(parsed.at,'09:00')
 assert.equal(parsed.cadence,'weekdays')
 assert.equal(ask('/schedule-agent Review builds daily at 9 PM on this computer').host,'pc')
 assert.equal(ask('Review builds daily at 9 PM').at,'21:00')
 assert.equal(ask('Review builds on weekdays').cadence,'weekdays')
 assert.equal(ask('Schedule a task').instructions,'')
 assert.equal(ask('Review builds daily at 9 AM on Atlas').host,'')
 assert.equal(ask('Review builds daily at 9 AM').host,'vps')
 grant(s,'schedule',false,'vps')
 assert.equal(ask('Review builds daily at 9 AM on Remote PC').host,'vps')
 assert.equal(ask('Review builds daily at 9 AM').host,'pc')
 assert.equal(reviewJob(s,'phone',jobPlan()),null)
})

test('the sample clock is host-local and rejects impossible or past one-off dates',()=>{
 assert.equal(firstDay('vps','once','09:00'),'2026-09-15')
 assert.equal(firstDay('pc','once','09:00'),'2026-09-16')
 assert.equal(firstDay('vps','weekdays','09:00','2026-09-19'),'2026-09-21')
 const s=seed()
 for(const edit of [{at:'24:00'},{at:'9:00'},{day:'2026-09-14'},{day:'2026-02-30'},{cadence:'hourly'},
  {instructions:'  '},{title:'界'.repeat(61)},{project:''},{instructions:'a'.repeat(12001)}]){
  assert.equal(reviewJob(s,'desk',jobPlan('vps',edit)),null,JSON.stringify(edit).slice(0,80))
 }
})

test('schedule approval is short-lived, device-bound, exact and consumed once without starting work',()=>{
 const s=seed(),proposal=jobPlan(),before=structuredClone(s)
 const review=reviewJob(s,'phone',proposal,1000)
 assert.deepEqual(s,before)
 assert.equal(saveJob(s,'desk',review,1100),false)
 assert.equal(saveJob(s,'phone',review,review.expires),false)
 assert.equal(saveJob(s,'phone',{...review,proposal:{...proposal,at:'11:00'}},1100),false)
 assert.deepEqual(s,before)
 assert.ok(saveJob(s,'phone',review,1100))
 const job=s.routines[0]
 assert.equal(job.creator,'phone')
 assert.equal(job.host,'vps')
 assert.equal(job.zone,'UTC')
 assert.equal(JSON.stringify(s.routines).includes(proposal.instructions),false)
 assert.deepEqual(job.history,[])
 assert.deepEqual(s.tasks,before.tasks)
 assert.deepEqual(s.sessions,before.sessions)
 assert.equal(reviewJob(s,'phone',{...proposal,id:'duplicate'}),null)
 assert.ok(changeJob(s,'phone',job,'remove'))
 assert.equal(saveJob(s,'phone',review,1100),false)
 assert.equal(s.jobInstructions[job.id],undefined)
 assert.equal(s.routines[0].id,'weekly')
})

test('offline, replacement agent, allowance change and revoked phone grants invalidate the reviewed job',()=>{
 for(const alter of [
  s=>{s.live.vps=false},
  s=>{s.prefs.shared.reserve=40},
  s=>{s.prefs.shared.worker='Read only'},
  s=>{s.checkAllowance={vps:{profile:'work-codex-remote',remaining:9,fresh:true}}},
  s=>{s.profiles.find(p=>p.id==='work-codex-remote').hidden=true},
  s=>{grant(s,'schedule',false,'vps');grant(s,'schedule',true,'vps')}
 ]){
  const s=seed(),review=reviewJob(s,'phone',jobPlan())
  alter(s)
  assert.ok(reviewProblem(s,'phone',review))
  assert.equal(saveJob(s,'phone',review),false)
  assert.equal(s.routines.length,1)
 }
})

test('only the creating device or local host can edit or remove. Other permitted devices can run and pause',()=>{
 const s=seed(),job=createJob(s)
 assert.equal(canEditJob(s,'desk',job),false)
 assert.equal(changeJob(s,'desk',job,'remove'),false)
 const stale={...job}
 assert.ok(changeJob(s,'desk',job,'pause'))
 assert.equal(changeJob(s,'phone',stale,'resume'),false)
 assert.equal(changeJob(s,'phone',job,'preview'),false)
 assert.ok(changeJob(s,'phone',job,'run'))
 assert.equal(job.active,false)
 assert.equal(job.history[0].scheduled,false)
 assert.ok(changeJob(s,'phone',job,'resume'))
 const originalGrant=jobReference(s,'phone',job)
 grant(s,'schedule',false,'vps')
 assert.equal(jobVisible(s,'phone',job),false)
 assert.equal(changeJob(s,'phone',job,'pause'),false)
 grant(s,'schedule',true,'vps')
 assert.equal(changeJob(s,'phone',originalGrant,'run'),false)
 assert.equal(canEditJob(s,'phone',job),false)
 assert.equal(jobVisible(s,'phone',job),true)
 const local=createJob(s,'phone',jobPlan('pc',{id:'home'}))
 assert.ok(canEditJob(s,'desk',local))
 const edit=jobPlan('pc',{id:'home',version:local.version,at:'11:30'})
 const edited=createJob(s,'desk',edit)
 assert.equal(edited.creator,'desk')
 assert.equal(canEditJob(s,'phone',edited),false)
})

test('manual runs preserve the due slot, automatic previews skip weekends, enforce allowance and bound history',()=>{
 const s=seed(),job=createJob(s)
 assert.ok(changeJob(s,'desk',job,'run'))
 assert.equal(job.next,'2026-09-18')
 assert.ok(changeJob(s,'desk',job,'preview'))
 assert.equal(job.next,'2026-09-21')
 s.live.vps=false
 assert.equal(changeJob(s,'desk',job,'run'),false)
 assert.equal(changeJob(s,'desk',job,'preview'),false)
 assert.equal(job.history.length,2)
 s.live.vps=true
 s.checkAllowance={vps:{profile:job.profile,remaining:0,fresh:true}}
 assert.equal(changeJob(s,'desk',job,'run'),false)
 assert.ok(changeJob(s,'desk',job,'preview'))
 assert.equal(job.history[0].state,'Skipped')
 assert.equal(job.next,'2026-09-22')
 delete s.checkAllowance
 for(let i=0;i<14;i++)assert.ok(changeJob(s,'desk',job,'preview'))
 assert.equal(job.history.length,12)
 assert.equal(job.history[0].state,'Ready')
})

test('a scheduled one-off can be consumed only once, with no implicit move to another host',()=>{
 const s=seed(),job=createJob(s,'phone',jobPlan('pc',{cadence:'once'}))
 const old={...job}
 assert.ok(changeJob(s,'phone',job,'preview'))
 assert.equal(job.next,null)
 assert.equal(job.active,false)
 assert.equal(changeJob(s,'desk',old,'preview'),false)
 assert.equal(changeJob(s,'phone',job,'run'),false)
 assert.equal(changeJob(s,'phone',job,'resume'),false)
 assert.equal(job.history.length,1)
 const replacement=jobPlan('vps',{version:job.version})
 assert.equal(reviewJob(s,'phone',replacement),null)
})

test('copy retains original Markdown while quotes use 500 visible UTF-16 units and no hidden link targets',()=>{
 const t={id:'sample',agent:'group',answer:'See [build notes](https://example.test/(a)/b) and **tests**.',result:['Checks passed.']}
 assert.equal(taskMessageText(t,'answer'),t.answer+'\n- Checks passed.')
 assert.equal(taskQuote(t,'answer').text,'See build notes and tests. Checks passed.')
 assert.equal(taskExcerpt('Review [changes][ref]\n[ref]: https://example.test'), 'Review changes')
 assert.equal(taskExcerpt('“Done” \n \u202e\u001b[31mnow\u001b[0m\u001b]0;hidden\u0007'),'"Done" now')
 assert.equal(taskExcerpt('💡'.repeat(250)).length,500)
 assert.equal(taskExcerpt('💡'.repeat(251)),'💡'.repeat(249)+'…')
 assert.equal(taskExcerpt('a'.repeat(501)),'a'.repeat(499)+'…')
})

test('quote selection identifies the exact agent row and refuses pending instructions, expired text and other groups',()=>{
 const s=seed(),t=task(s,'export')
 t.log=[{by:'agent',text:'Verified'},{by:'me',text:'Verified'},{by:'agent',text:'Verified'}]
 const first=taskQuote(t,0),second=taskQuote(t,2)
 assert.equal(first.text,second.text)
 assert.notEqual(first.source,second.source)
 assert.equal(taskQuote(t,1),null)
 assert.equal(taskQuote(task(s,'review'),'answer'),null)
 for(const forged of [{...first,taskId:'another'},{...first,groupId:'other'},{...first,source:1},
  {...first,source:'0'},{...first,text:'Invented'},{...first,raw:'hidden'}])assert.equal(validTaskQuote(t,forged),false)
 t.log[0].text='Changed'
 assert.equal(validTaskQuote(t,first),false)
 assert.equal(validTaskQuote(t,second),true)
 t.commandReview={state:'pending'}
 assert.equal(validTaskQuote(t,second),false)
})

test('a full reply excludes the quote, logs a separate excerpt, and clears only that screen and task',()=>{
 const s=seed(),t=task(s,'export'),quote=taskQuote(t,'answer'),key='phone:task:export'
 const text='💡'.repeat(taskTextLimit/2)
 const unrelated={'desk:task:export':quote,'phone:task:other':{...quote,taskId:'other'}}
 s.taskQuotes={...unrelated,[key]:quote}
 s.drafts={[key]:text,'desk:task:export':'My own draft','phone:task:other':'Another task'}
 const before=structuredClone(s)
 assert.equal(startTaskTurn(s,'phone',t.id,t.agent,text+'!','long',quote),false)
 assert.deepEqual(s,before)
 assert.ok(startTaskTurn(s,'phone',t.id,t.agent,text,'full',quote))
 assert.deepEqual(t.log.at(-1),{by:'me',text,quote})
 const sent=agentPane(taskGroup(s,t)).log.at(-1)
 assert.equal(sent.cmd,text)
 assert.deepEqual(sent.quote,quote)
 assert.deepEqual(s.taskQuotes,unrelated)
 assert.deepEqual(s.drafts,{'desk:task:export':'My own draft','phone:task:other':'Another task'})
 quote.text='Edited later'
 assert.notEqual(sent.quote.text,quote.text)
 assert.notEqual(t.log.at(-1).quote.text,quote.text)
})

test('revocation, stale replies and relinking block the quote without consuming the local draft',()=>{
 for(const mutate of [
  s=>grant(s,'terminal',false),
  s=>{s.live.pc=false},
  s=>{task(s,'export').answer='Changed reply'},
  s=>{const t=task(s,'export');taskGroup(s,t).id='replacement';t.agent='replacement'}
 ]){
  const s=seed(),t=task(s,'export'),quote=taskQuote(t,'answer'),key='phone:task:export'
  s.drafts[key]='Keep this text'
  s.taskQuotes={[key]:quote}
  mutate(s)
  const before=structuredClone(s)
  assert.equal(startTaskTurn(s,'phone',t.id,t.agent,s.drafts[key],'blocked',quote),false)
  assert.deepEqual(s,before)
 }
})

test('quick answers preserve local drafts. Explicit quote removal sends only the matching reply',()=>{
 const s=seed(),t=task(s,'export'),key='desk:task:export'
 s.drafts[key]='Review the result'
 s.taskQuotes={[key]:taskQuote(t,'answer')}
 assert.ok(startTaskTurn(s,'desk',t.id,t.agent,s.drafts[key],'quick'))
 assert.equal(s.drafts[key],'Review the result')
 assert.ok(s.taskQuotes[key])
 updateTask(s,t.id,{status:'ready',job:null})
 delete s.taskQuotes[key]
 assert.ok(startTaskTurn(s,'desk',t.id,t.agent,s.drafts[key],'explicit',null))
 assert.equal(s.drafts[key],undefined)
 assert.equal('quote' in t.log.at(-1),false)
})
