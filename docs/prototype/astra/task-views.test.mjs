import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,setPhoneGrant} from './model.js'
import {sampleState} from './case-seeds.js'
import {taskListLayout,taskListPreference} from './projects.js'
import {agentView} from './mcp.js'
import {addChecklistTask} from './goals.js'
import {startMeeting,finishMeeting} from './live.js'
import {changeJob,jobReference} from './scheduled-job.js'
import {normalCommand} from './assistant-commands.js'
import {conversation,conversationReview,clearConversation,postToGeni,taskScope} from './host-geni.js'
import {taskView,decideSuggestion,restoreSuggestion,addReportTask} from './task-views.js'

const ideas=(s,device='desk')=>taskView(s,device,{taskTab:'suggested'}).rows
const sample=()=>sampleState('local','tasks','desk')
const reportRef=(s,job,device='desk')=>({...jobReference(s,device,job),account:job.account})

test('task list width fits beside the detail view and restores the preference after the dock closes',()=>{
 const wide=taskListLayout(1160,492)
 assert.equal(wide.width,492)
 assert.equal(taskListLayout(650,492).width,290)
 assert.equal(taskListLayout(1160,492).width,wide.width)
 assert.equal(taskListLayout(1160,10000).width,560)
 assert.equal(taskListLayout(1160,-1).width,260)
 assert.equal(taskListLayout(1160,NaN).width,taskListLayout(1160,null).width)
 for(const available of [650,678,750,950,1600]){
  for(const target of [null,300,492,9999]){
   const {min,width,max}=taskListLayout(available,target)
   assert.ok(width>=min&&width<=max&&available-width>=360)
  }
 }
})

test('task panel storage ignores invalid or inaccessible widths',()=>{
 const previous=Object.getOwnPropertyDescriptor(globalThis,'localStorage')
 try{
  const storage={}
  Object.defineProperty(globalThis,'localStorage',{configurable:true,value:storage})
  for(const value of [null,false,-1,259,561,300.8,'340',340]){
   storage.getItem=key=>key==='togle.astra.taskList'?JSON.stringify(value):null
   assert.equal(taskListPreference(),value===340?340:null)
  }
  storage.getItem=()=>{throw Error('Storage unavailable')}
  assert.equal(taskListPreference(),null)
 }finally{
  if(previous)Object.defineProperty(globalThis,'localStorage',previous)
  else delete globalThis.localStorage
 }
})

test('All includes open and completed work in the displayed order with the same selection after filtering',()=>{
 const s=sample()
 s.prefs.desk.bySubject=true
 const view=taskView(s,'desk',{taskTab:'all'})
 assert.equal(view.rows.length,s.tasks.length)
 assert.deepEqual(view.groups.flatMap(([,items])=>items),view.rows)
 assert.equal(view.groups.at(-1)[0],'Done')
 assert.equal(view.rows.at(-1).status,'done')
 assert.equal(view.rows.some(t=>ideas(s).some(i=>i.id===t.id)||s.routines.some(r=>r.id===t.id)),false)
 const found=taskView(s,'desk',{taskTab:'suggested',taskQuery:' MeTrics ',suggestionId:'welcome'})
 assert.equal(found.rows.length,1)
 assert.equal(found.current.id,'numbers')
 assert.equal(taskView(s,'desk',{taskTab:'scheduled',taskQuery:'no such timing'}).current,undefined)
})

test('accepting on the phone commits one source-linked to-do and leaves work, messages and schedules alone',()=>{
 const s=seed(),card=ideas(s,'phone')[0]
 const before=structuredClone([s.sessions,s.routines,s.replies])
 const id=decideSuggestion(s,'phone',card,'add')
 assert.ok(id)
 assert.equal(decideSuggestion(s,'desk',card,'add'),false)
 assert.equal(s.tasks.filter(t=>t.link===card.source).length,1)
 assert.deepEqual(s.tasks[0],{id,title:card.title,prompt:'',status:'todo',host:card.host,account:card.account,time:'now',link:card.source})
 assert.deepEqual([s.sessions,s.routines,s.replies],before)
 for(const device of ['desk','phone'])assert.deepEqual(ideas(s,device).map(r=>r.id),['numbers'])
 s.tasks[0].status='done'
 assert.equal(ideas(s).length,1)
})

test('dismiss and undo recheck the live source, including a task created through Inbox',()=>{
 const s=seed(),card=ideas(s)[0]
 assert.ok(decideSuggestion(s,'desk',card,'dismiss'))
 assert.equal(ideas(s,'phone').length,1)
 assert.ok(restoreSuggestion(s,'desk',card))
 assert.equal(ideas(s,'phone').length,2)
 assert.ok(decideSuggestion(s,'desk',card,'dismiss'))
 assert.ok(addChecklistTask(s,'desk',{id:'direct',account:'work',host:card.host,title:'Direct',status:'todo',link:card.source}))
 assert.equal(restoreSuggestion(s,'desk',card),false)
 delete s.applied[card.id]
 assert.equal(ideas(s).length,1)
 assert.equal(decideSuggestion(s,'desk',card,'add'),false)
 s.tasks.shift()
 s.replies.copy=['Sent']
 assert.equal(ideas(s).length,1)
})

test('multi-source ideas require both grants, and a restored grant needs a new review',()=>{
 const s=seed()
 const old=ideas(s,'phone').find(t=>t.id==='numbers')
 assert.ok(old)
 for(const key of ['calendar','inboxChat','terminal']){
  assert.ok(setPhoneGrant(s,'desk','pc',key,false))
  if(key!=='terminal')assert.equal(ideas(s,'phone').some(t=>t.id===old.id),false)
  assert.equal(decideSuggestion(s,'phone',old,'add'),false)
  assert.ok(setPhoneGrant(s,'desk','pc',key,true))
  assert.equal(decideSuggestion(s,'phone',old,'add'),false)
 }
 const fresh=ideas(s,'phone').find(t=>t.id===old.id)
 assert.ok(decideSuggestion(s,'phone',fresh,'add'))
 assert.equal(s.tasks[0].meeting,'metrics')
 assert.equal(s.tasks[0].link,'metrics')
 assert.equal(ideas(s).some(t=>t.meeting==='metrics'),false)
})

test('finishing a meeting replaces preparation with one recap proposal and invalidates the old action',()=>{
 const s=seed(),prep=ideas(s).find(i=>i.prep)
 const event=agentView(s).events.find(e=>e.id===prep.meeting)
 assert.ok(startMeeting(s,event,'desk',10000))
 assert.ok(finishMeeting(s,'desk',80000))
 const recaps=ideas(s).filter(i=>i.meeting===event.id)
 assert.equal(recaps.length,1)
 assert.equal(recaps[0].title,s.recaps[event.id].action)
 assert.equal(decideSuggestion(s,'desk',prep,'add'),false)
 assert.ok(decideSuggestion(s,'desk',recaps[0],'add'))
 assert.equal(ideas(s).some(i=>i.meeting===event.id),false)
})

test('a ready report produces one optional follow-up without duplicating instructions or changing the schedule',()=>{
 const s=sample(),job=s.routines[0],before=structuredClone(job)
 const ref=reportRef(s,job),run=job.history[0].id
 s.jobInstructions[job.id]='Private instructions for this run'
 const id=addReportTask(s,'desk',ref,run)
 assert.ok(id)
 assert.equal(addReportTask(s,'desk',ref,run),false)
 assert.equal(s.tasks[0].scheduleId,job.id)
 assert.equal(s.tasks[0].runId,run)
 assert.equal(s.tasks[0].status,'todo')
 assert.doesNotMatch(JSON.stringify(s.tasks[0]),/Private instructions/)
 assert.deepEqual(job,before)
 assert.ok(changeJob(s,'desk',ref,'remove'))
 assert.equal(s.tasks[0].id,id)
 assert.equal(taskView(s,'desk',{taskTab:'scheduled'}).rows.length,0)
})

test('scheduled groups distinguish paused and completed, and skipped or stale runs cannot create work',()=>{
 const s=sample(),job=s.routines[0],ref=reportRef(s,job),run=job.history[0]
 const group=()=>taskView(s,'desk',{taskTab:'scheduled'}).groups[0][0]
 assert.equal(group(),'Active')
 assert.ok(changeJob(s,'desk',ref,'pause'))
 assert.equal(group(),'Paused')
 assert.equal(addReportTask(s,'desk',ref,run.id),false)
 job.next=null
 run.state='Skipped'
 assert.equal(group(),'Completed')
 assert.equal(addReportTask(s,'desk',reportRef(s,job),run.id),false)
})

test('upcoming schedules compare the time on each computer before choosing the next one',()=>{
 const s=sampleState('daily','tasks','both')
 const job=s.routines[0]
 s.routines=[{...job,id:'utc',next:'2026-09-16',at:'08:00'},
  {...job,id:'berlin',host:'pc',zone:'Europe/Berlin',next:'2026-09-16',at:'09:00'},
  {...job,id:'paused',next:'2026-09-15',at:'12:00',active:false}]
 const view=taskView(s,'desk',{taskTab:'scheduled'})
 assert.deepEqual(view.rows.map(r=>r.id),['berlin','utc','paused'])
 assert.equal(view.current.id,'berlin')
 assert.equal(taskView(s,'desk',{taskTab:'scheduled',routineId:'paused'}).current.id,'paused')
})

test('a restored phone schedule grant does not revive a stale report action',()=>{
 const s=sampleState('daily','tasks','both'),job=s.routines[0],runId=job.history[0].id
 const ref=reportRef(s,job,'phone')
 assert.ok(setPhoneGrant(s,'desk',job.host,'schedule',false))
 assert.equal(taskView(agentView(s,'phone'),'phone',{taskTab:'scheduled'}).current,undefined)
 assert.equal(addReportTask(s,'phone',ref,runId),false)
 assert.ok(setPhoneGrant(s,'desk',job.host,'schedule',true))
 assert.equal(addReportTask(s,'phone',ref,runId),false)
 assert.ok(addReportTask(s,'phone',reportRef(s,job,'phone'),runId))
})

test('normal Geni recognizes task view navigation and clears just the reviewed tab',()=>{
 const s=seed()
 for(const [label,tab] of [['Show suggested tasks','suggested'],['Show my scheduled tasks','scheduled'],['Open all tasks','all']]){
  assert.equal(normalCommand(label,'desk').extra.taskTab,tab)
  assert.ok(postToGeni(s,'desk','pc',{id:tab,text:label,taskTab:tab}))
 }
 const read=tab=>conversation(s,'desk',0,taskScope(tab)).map(t=>t.id)
 assert.ok(postToGeni(s,'desk','pc',{id:'global',text:'Main chat'}))
 assert.deepEqual(read(),['global'])
 assert.deepEqual(read('all'),['all'])
 assert.deepEqual(read('suggested'),['suggested'])
 const area=taskScope('scheduled')
 const proof=conversationReview(s,'desk',0,area)
 assert.equal(clearConversation(s,'desk','pc',proof,0,taskScope('suggested')),false)
 assert.equal(clearConversation(s,'desk','pc',proof,0,area),true)
 assert.deepEqual(read('scheduled'),[])
 assert.deepEqual(read('suggested'),['suggested'])
 assert.equal(postToGeni(s,'desk','pc',{id:'invalid',taskTab:'suggested',text:'hidden',taskId:'export'}),false)
})
