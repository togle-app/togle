import test from 'node:test'
import assert from 'node:assert/strict'
import {sampleState} from './case-seeds.js'
import {agentView} from './mcp.js'
import {seed,setPhoneGrant,startTaskTurn,updateTask} from './model.js'
import {normalCommand} from './assistant-commands.js'
import {requestWork,afterTaskReply,stopWork} from './automatic-tasks.js'
import {changeTask} from './goals.js'
import {changeJob,jobReference,sampleNow,scheduleFromText,scheduleText,settleSchedules} from './scheduled-job.js'
import {timeRequest} from './time-request.js'

const solo=()=>sampleState('local','checks','desk')
const tasks=normalCommand('Work through my to-dos','desk')
test('explicit task requests preserve the title and account for review',()=>{
 assert.deepEqual(normalCommand('Please create a personal task to Call Kim','desk'),{kind:'newTask',title:'Call Kim',account:'personal'})
 assert.equal(normalCommand('New task: Check PDF export daily at 9 AM','phone').title,'Check PDF export daily at 9 AM')
 assert.equal(normalCommand('Add a to-do called “Read notes”','desk').title,'Read notes')
 assert.equal(normalCommand('Make a task from this thread','desk'),null)
 assert.equal(normalCommand('Create a meeting tomorrow','desk'),null)
 assert.equal(normalCommand('Show my tasks','desk').page,'tasks')
})
function deliver(s,outcome){
 const {taskId,groupId,text}=outcome.delivery
 assert.ok(startTaskTurn(s,outcome.device,taskId,groupId,text,'turn-'+taskId))
 return s.tasks.find(t=>t.id===taskId)
}
function reply(s,t){
 updateTask(s,t.id,{status:'ready',job:null,log:[...t.log,{by:'agent',text:'Ready.'}]})
 return afterTaskReply(s,t.host,t.id,t.agent)
}

test('one request drives sequential work through replies without adopting new or personal reminders',()=>{
 const s=solo()
 const first=requestWork(s,'desk',tasks)
 const current=deliver(s,first)
 assert.equal(current.id,'checkout')
 assert.equal(requestWork(s,'desk',tasks).delivery,undefined)
 s.tasks.unshift({id:'later',title:'New request',host:'pc',account:'work',status:'todo'})
 const next=reply(s,current)
 assert.equal(afterTaskReply(s,current.host,current.id,current.agent),null)
 const second=deliver(s,next)
 assert.equal(second.id,'checkout-copy')
 assert.equal(reply(s,second),null)
 for(const id of ['plan','later'])assert.equal(s.tasks.find(t=>t.id===id).agent,undefined)
 assert.equal(s.taskChecks.pc.automatic.started,2)
 assert.equal(requestWork(s,'desk',normalCommand('Handle my personal tasks','desk')).delivery.taskId,'plan')
})

test('automatic handoffs revalidate task, allowance, conversation and original permission',()=>{
 for(const edit of [
  s=>{s.tasks.find(t=>t.id==='checkout-copy').prompt='Different work'},
  s=>{s.prefs.shared.reserve=80},
  s=>{s.assistants.pc.profile='local-claude'},
  s=>{s.call={id:'standup'}},
  s=>{setPhoneGrant(s,'desk','pc','checks',false);setPhoneGrant(s,'desk','pc','checks',true)}
 ]){
  const s=sampleState('daily','checks','phone')
  setPhoneGrant(s,'desk','pc','checks',true)
  const current=deliver(s,requestWork(s,'phone',tasks))
  const phone=agentView(s,'phone')
  assert.equal(phone.taskChecks.pc.queue,true)
  assert.doesNotMatch(JSON.stringify(phone.taskChecks),/revised labels|checkout-copy|storefront/)
  edit(s)
  assert.ok(reply(s,current).error)
  assert.equal(s.tasks.find(t=>t.id==='checkout-copy').agent,undefined)
  assert.equal(s.taskChecks.pc.queue,null)
 }
})

test('stop applies only to the live request and never replaces the running result',()=>{
 const s=solo(),first=requestWork(s,'desk',tasks)
 const current=deliver(s,first)
 assert.equal(stopWork(s,'desk','pc','old'),false)
 assert.ok(stopWork(s,'desk','pc',first.request))
 assert.equal(current.status,'working')
 assert.equal(reply(s,current),null)
 assert.equal(s.tasks.find(t=>t.id==='checkout-copy').status,'todo')
 const next=solo(),item=deliver(next,requestWork(next,'desk',tasks))
 assert.ok(changeTask(next,'desk',item,'stop'))
 assert.equal(next.taskChecks.pc.queue,null)
 assert.equal(next.taskChecks.pc.automatic.stopped,true)
})

test('an explicit request for this task never expands to other work',()=>{
 const s=solo(),one=normalCommand('Start this task','desk')
 assert.ok(requestWork(s,'desk',one,{}).error)
 assert.ok(requestWork(s,'desk',one,{taskId:'export'}).error)
 const first=requestWork(s,'desk',one,{taskId:'checkout-copy'})
 assert.equal(first.delivery.taskId,'checkout-copy')
 assert.equal(s.taskChecks.pc.queue,null)
})

test('recognize a time at either end, weekly days, noon, and a short relative delay',()=>{
 const s=solo()
 for(const [text,day,at,cadence] of [
  ['Every weekday at 9 AM, review builds','2026-09-16','09:00','weekdays'],
  ['Check staging tomorrow at 3 PM','2026-09-16','15:00','once'],
  ['Every Monday at noon, test exports','2026-09-21','12:00','weekly'],
  ['Review changes daily at 17:30','2026-09-15','17:30','daily'],
  ['Review logs in 5 minutes','2026-09-15','09:20','once']
 ]){
  assert.equal(normalCommand(text,'desk').kind,'job')
  const result=scheduleFromText(s,'desk',text)
  const job=s.routines.find(r=>r.id===result.jobId)
  assert.ok(job,result.error)
  assert.deepEqual([job.next,job.at,job.cadence],[day,at,cadence])
 }
 assert.equal(timeRequest('at 4 PM').work,'')
 for(const request of ['What needs attention today?','Find 30 free minutes today','Do I have an appointment tomorrow?','Show my tasks tomorrow','Review my email every weekday','Move the meeting tomorrow at 11','Open my calendar tomorrow','What time is my call today?'])
  assert.notEqual(normalCommand(request,'desk')?.kind,'job',request)
})

test('missing, invalid, stale, or duplicate schedules cannot silently change the list',()=>{
 const s=solo()
 for(const request of ['Review builds','At noon','Review builds today at 8 AM','Run tests at 28:00','Run tests in 0 minutes','Run tests at 10 AM on Unknown machine']){
  assert.ok(scheduleFromText(s,'desk',request).error,request)
 }
 assert.equal(s.routines.length,1)
 const text='Review builds every weekday at 10 AM'
 const result=scheduleFromText(s,'desk',text)
 assert.ok(result.jobId)
 assert.ok(scheduleFromText(s,'desk',text).error)
 const editing=structuredClone(s.routines[0])
 assert.ok(changeJob(s,'desk',jobReference(s,'desk',editing),'pause'))
 assert.ok(scheduleFromText(s,'desk','Review builds daily at 5 PM',{editing}).error)
 assert.equal(s.routines.length,2)
 assert.equal(s.routines[0].active,false)
})

test('the clock consumes each due slot only once and advances a weekly request by seven days',()=>{
 const s=solo()
 const start=s.clockOrigin
 assert.equal(sampleNow(s,'pc',start),'2026-09-15 09:15')
 scheduleFromText(s,'desk','Review tests in 1 minute')
 scheduleFromText(s,'desk','Inspect builds every Tuesday at 9:16 AM')
 const [weekly,once]=s.routines
 settleSchedules(s,start+59_999)
 assert.deepEqual(once.history,[])
 for(let i=0;i<3;i++)settleSchedules(s,start+60_000)
 assert.equal(once.history.length,1)
 assert.equal(once.next,null)
 assert.equal(weekly.history.length,1)
 assert.equal(weekly.next,'2026-09-22')
 assert.equal(weekly.history[0].state,'Ready')
})

test('offline, missed and revoked runs never migrate or execute late',()=>{
 for(const condition of ['offline','late','revoked']){
  const s=sampleState('daily','scheduled','phone')
  const {jobId}=scheduleFromText(s,'phone','Check builds in 1 minute')
  const job=s.routines.find(j=>j.id===jobId)
  assert.equal(job.host,'vps')
  if(condition==='offline')s.live.vps=false
  if(condition==='revoked')setPhoneGrant(s,'desk','vps','schedule',false)
  settleSchedules(s,s.clockOrigin+(condition==='late'?120000:60000))
  assert.equal(job.history[0].state,'Skipped')
  assert.equal(job.next,null)
  assert.equal(job.host,'vps')
 }
})

test('one-line editing keeps the host fixed and private work out of shared titles',()=>{
 const s=seed()
 const {jobId}=scheduleFromText(s,'desk','Review builds. Include the private release notes daily at noon on Remote PC')
 const job=s.routines.find(j=>j.id===jobId)
 assert.equal(job.title,'Review builds')
 assert.equal(agentView(s,'phone').jobInstructions[jobId],undefined)
 assert.match(scheduleText(s,job),/private release notes/)
 assert.ok(scheduleFromText(s,'desk','Review builds every Monday at 10 on My computer',{editing:job}).error)
 assert.ok(scheduleFromText(s,'desk','Review builds every Monday at 10',{editing:job}).jobId)
 assert.equal(s.routines[0].host,'vps')
 assert.equal(s.routines[0].next,'2026-09-21')
})
