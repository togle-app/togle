import assert from 'node:assert/strict'
import test from 'node:test'
import { initialWork, sources, profiles, linkedTask, changeWork, profileEntries, profileFor, targetOf } from './fixtures/work.mjs'
import {
  backgroundAgents, canDiscuss, checkedWork, conversation, discuss, latestReview, openReports, reportAt,
  requestedChats, reviewForJob, reviewForMessage, reviewJobs, reviewReply, reviews
} from './fixtures/reviews.mjs'
import { accountReply, profileReply } from './fixtures/account-chat.js'
import { dinnerKey, initialTodos, orderedTasks, resolveTask, taskForSession, taskRecords } from './fixtures/task-records.mjs'
import {
  approvedReferences, availableHelper, calendarGrants, combinedBrief, eligibleSources, liveAnswer, liveCue, meetingChange, meetingForReport, meetings,
  matchSources, planningId, preparation, recallMeeting, reviewId, sampleTranscript, sessionIndex, sourceDirectory, sourcePickerIntent, stageOf, syncId
} from './fixtures/meetings.mjs'

test('Tasks lists assignments and saved work independently of session titles and accounts',()=>{
  const todos=initialTodos.map((todo,line)=>({...todo,line}))
  const sample={todos,tasks:[{key:'codex:other',title:todos[0].text,state:'waiting'}]}
  assert.equal(taskRecords(sample).length,todos.length+initialWork.tasks.length)
  assert.equal(taskForSession(sample,'codex:other'),undefined)
  assert.equal(taskForSession(sample,dinnerKey,'mac'),undefined)
  assert.equal(taskForSession(sample,dinnerKey).title,'Plan the team dinner')
  assert.equal(taskForSession(sample,'claude:s3').title,'Fix the login redirect')
  assert.equal(taskForSession(sample,'claude:storefront').id,'export')
  assert.equal(taskForSession(sample,'codex:translations',profiles.office.device),undefined)
  const both={...sample,twoDevices:true}
  const remote=taskForSession(both,'codex:translations',profiles.office.device)
  assert.equal(resolveTask(remote,both).host,'Office Mac')
  assert.equal(taskForSession(both,remote.key,'work'),undefined)
})

test('a progress line stays temporary and a change in status moves the row once',()=>{
  const session={key:dinnerKey,state:'working',line:'Checking dates',updatedAt:100,
    activity:[{kind:'you',text:'Check my dates.'},{kind:'work',text:'Looking for tables'}]}
  const note={text:'Another task',done:false,line:1,createdAt:200}
  const sample={todos:[{...initialTodos[0],line:0},note],tasks:[session],work:{tasks:[]}}
  const before=orderedTasks(sample,new Map(),300)
  assert.equal(before.rows[0].title,note.text)
  session.line='Checking menus'
  session.updatedAt=400
  const during=orderedTasks(sample,before.stamps,500)
  assert.equal(during.rows[1].progress,'Checking menus')
  assert.equal(during.rows[1].changed,100)
  assert.deepEqual(during.rows[1].messages,[])
  session.state='idle'
  session.activity.push({kind:'agent',text:'The room is available.'})
  const after=orderedTasks(sample,during.stamps,600)
  assert.equal(after.rows[0].label,'Ready for review')
  assert.equal(after.rows[0].done,false)
  assert.deepEqual(after.rows[0].messages.map(m=>m.text),['The room is available.'])
  assert.equal(orderedTasks(sample,after.stamps,700).rows[0].changed,600)
  sample.todos[0].done=true
  assert.equal(orderedTasks(sample,after.stamps,800).rows[0].kind,'resolved')
  assert.equal(session.state,'idle')
})

const accounts={Work:'Codex',Personal:'Codex'}
const state={accountCase:'multiple-accounts',accounts}

test('the four places reference the same task and each source keeps its profile',()=>{
  for (const task of initialWork.tasks) for (const id of [task.source,...task.related]) {
    assert.ok(profiles[sources[id].profile])
    assert.equal(linkedTask(initialWork,id),task)
  }
  assert.equal(new Set(Object.values(profiles).map(targetOf)).size,Object.keys(profiles).length)
  for (const profile of Object.values(profiles)) assert.equal(profileFor(targetOf(profile)),profile)
  assert.equal(linkedTask(initialWork,'session/work/claude:storefront').id,'export')
  assert.equal(sources['jira/storefront/721'].profile,'team')
  assert.equal(sources['session/work/claude:storefront'].profile,'build')
})

test('repeated follow-ups use the source including its provider and tenant',()=>{
  const id='mail/volunteers/18'
  const created=changeWork(initialWork,{type:'make',id})
  const task=linkedTask(created,id)
  assert.equal(created.tasks.length,3)
  assert.notEqual(task,linkedTask(created,'github/volunteer-site/18'))
  assert.equal(changeWork(created,{type:'make',id}),created)
  assert.equal(changeWork(created,{type:'make',id:'slack/storefront/947'}),created)
  assert.throws(()=>changeWork(created,{type:'make',id:'mail/other/18'}))
  const done=changeWork(created,{type:'done',id:task.id,value:true})
  assert.equal(linkedTask(changeWork(done,{type:'make',id}),id).done,true)
  assert.equal(initialWork.tasks.length,2)
})

test('completion, message handling and the remote issue status are independent',()=>{
  const id='slack/storefront/947'
  const done=changeWork(initialWork,{type:'done',id:'export',value:true})
  assert.deepEqual(done.handled,[])
  const handled=changeWork(done,{type:'handled',id,value:true})
  assert.equal(linkedTask(handled,id).done,true)
  assert.deepEqual(changeWork(handled,{type:'done',id:'export',value:false}).handled,[id])
  assert.equal(sources['jira/storefront/721'].status,'In progress')
  assert.deepEqual(initialWork.handled,[])
})

test('only the authorized profile provides a result, with no implicit fallback',()=>{
  const chat=(question,last)=>accountReply(question,last,accounts,false)
  const prompt=chat('Check my email')
  assert.deepEqual(prompt.choices,['Work','Personal','Both'])
  assert.doesNotMatch(prompt.response,/Sam|Maya/)
  const personal=chat('Personal',prompt)
  assert.match(personal.response,/Sam/)
  assert.doesNotMatch(personal.response,/Maya/)
  assert.match(chat('Next meeting',personal).response,/volunteer/)
  assert.doesNotMatch(chat('Check personal Jira',personal).response,/EXP-42/)
  assert.match(chat('Check Jira').response,/Work · Codex/)
  const bothServices=chat('Check both Jira and Slack on Personal')
  assert.match(bothServices.response,/Jira isn’t connected here/)
  assert.match(bothServices.response,/Slack isn’t connected here/)
  assert.doesNotMatch(bothServices.response,/Work|EXP-42|Maya/)
  assert.doesNotMatch(chat('Check work email and personal Jira').response,/EXP-42|Maya|Sam/)
  assert.equal(chat('Schedule a meeting every weekday at 10 AM'),undefined)
  assert.deepEqual(chat('Check my email',personal).choices,prompt.choices)
  assert.equal(chat('Both',prompt).response,['Work','Personal'].map(name=>chat(name,prompt).response).join('\n\n'))
})

test('uncertain usage stays optional and never changes the available profiles',()=>{
  const entries=profileEntries(state)
  const question=profileReply('Do my Work Codex profiles share a subscription?',null,state)
  assert.equal(question.shared,undefined)
  assert.equal(profileReply('I’m not sure',question,state).shared,undefined)
  assert.equal(profileReply('Yes, shared',null,state),undefined)
  for (const [choice,shared] of [['Yes, shared',true],['No, separate',false]]) {
    const reply=profileReply(choice,question,state)
    assert.equal(reply.shared,shared)
    assert.deepEqual(profileEntries({...state,sharedLimit:shared}),entries)
  }
  assert.equal(profileReply('Yes, shared',question,{accountCase:'one-account',accounts:{Work:'Codex'}}).shared,undefined)
})

test('each report leads to its own message, CLI profile, schedule and private Inbox chat',()=>{
  assert.equal(new Set(reviews.map(row=>row.key)).size,reviews.length)
  assert.equal(new Set(backgroundAgents.map(row=>row.agentKey)).size,backgroundAgents.length)
  assert.equal(reviewJobs().length,4)
  assert.equal(backgroundAgents.filter(row=>row.onDemand).length,2)
  const friday=new Date(2026,11,18,18,0).getTime()
  for (const job of reviewJobs(friday)) {
    const report=reviewForJob(job)
    assert.equal(reviewForMessage(report.source),report)
    assert.equal(targetOf(report.profile),job.call.target)
    assert.equal(new Date(job.due).getDay(),1)
    assert.ok(job.runs.every(at=>at<=friday && ![0,6].includes(new Date(at).getDay())))
    for (const [source,at] of Object.entries(job.reports)) {
      assert.ok(job.runs.includes(at))
      assert.equal(reportAt(job,initialWork,at),reviewForMessage(source))
    }
    assert.equal(reportAt(job,initialWork,job.runs.at(-1)),undefined)
    assert.equal(canDiscuss(report,state),true)
    assert.equal(canDiscuss(report,{...state,connection:'offline'}),false)
    assert.equal(canDiscuss(report,{...state,accounts:{Work:'Claude Code'}}),false)
    assert.equal(reviewForJob({...job,call:{...job.call,target:'mac/codex'}}),undefined)
  }
})

test('one email agent owns two distinct threads and can be reached after both are handled',()=>{
  const maya=reviewForMessage('mail/storefront/193')
  const leo=reviewForMessage('mail/storefront/188')
  const sam=reviewForMessage('mail/volunteers/18')
  assert.equal(maya.agentKey,leo.agentKey)
  assert.notEqual(maya.agentKey,sam.agentKey)
  assert.notEqual(maya.key,leo.key)
  assert.deepEqual(openReports(maya),[maya,leo])
  let work=discuss(state,maya,true,'What needs my attention?')
  assert.deepEqual(conversation(work,maya,true).at(-1).links,[maya.source,leo.source])
  work=discuss({...state,work},leo,false,'Draft a reply')
  assert.match(conversation(work,leo).at(-1).text,/Hi Leo/)
  assert.deepEqual(conversation(work,maya),[])
  assert.deepEqual(conversation(work,sam,true),[])
  for (const row of [maya,leo]) work=changeWork(work,{type:'handled',id:row.source,value:true})
  assert.deepEqual(openReports(maya,work),[])
  work=discuss({...state,work},maya,true,'What is left?')
  assert.match(conversation(work,maya,true).at(-1).text,/handled everything/)
  work=discuss({...state,work},maya,true,'What did Leo ask for?')
  assert.deepEqual(conversation(work,maya,true).at(-1).links,[leo.source])
  assert.equal(work.tasks,initialWork.tasks)
  assert.throws(()=>discuss({...state,work,accounts:{Personal:'Codex'}},maya,true,'Anything new?'),/Reconnect/)
})

test('a scheduled follow-up preserves both previous drafts and changes only the matching report',()=>{
  const job=reviewJobs().find(row=>row.id==='work-mail')
  const maya=reviewForJob(job)
  const leo=reviewForMessage('mail/storefront/188')
  let work=discuss(state,maya,false,'Draft reply',123)
  work=discuss({...state,work},leo,false,'Draft reply',125)
  const prior=work.conversations
  work=checkedWork(job,{...state,work},200)
  assert.equal(work.conversations,prior)
  assert.match(reportAt(job,work,200).headline,/4 PM/)
  assert.match(reportAt(job,work,job.runs[0]).headline,/3 PM/)
  assert.equal(reportAt(job,work,job.runs[1]),leo)
  work=discuss({...state,work},maya,false,'Make it shorter',230)
  assert.match(conversation(work,maya).at(-1).text,/4 PM/)
  assert.equal(conversation(work,leo),prior[leo.key])
  assert.deepEqual(conversation(work,maya).slice(0,2),prior[maya.key])
})

test('a Jira update shares the underlying task but cannot close it or its coding session',()=>{
  const ticket=reviewForMessage('jira/storefront/721')
  const work=changeWork(initialWork,{type:'handled',id:ticket.source,value:true})
  assert.equal(linkedTask(work,ticket.source),initialWork.tasks[0])
  assert.equal(sources[ticket.source].status,'In progress')
  assert.deepEqual(requestedChats('Talk to my Jira agent',null,state),[ticket])
  assert.match(reviewReply(ticket,'Draft update').text,/UTC/)
  assert.match(reviewReply(ticket,'Show me the original').text,/^EXP-42 says/)
  assert.deepEqual(openReports(ticket,work),[])
})

test('only the first simulated follow-up reopens an already handled thread',()=>{
  const job=reviewJobs().find(row=>row.id==='work-mail')
  const alert=reviewForJob(job)
  const closed=changeWork(initialWork,{type:'handled',id:alert.source,value:true})
  const work=checkedWork(job,{...state,work:closed},567)
  assert.deepEqual(work.handled,[])
  assert.equal(work.tasks,closed.tasks)
  assert.equal(latestReview(alert,work).received,567)
  assert.match(latestReview(alert,work).headline,/4 PM/)
  const handled=changeWork(work,{type:'handled',id:alert.source,value:true})
  assert.equal(checkedWork(job,{...state,work:handled},789),handled)
  assert.equal(checkedWork(reviewJobs().find(row=>row.id==='personal-mail'),{...state,work:handled},789),handled)
  assert.throws(()=>checkedWork(job,{...state,connection:'offline'},789))
  assert.match(accountReply('Check my Work email',null,accounts,false,work).response,/4 PM/)
  assert.doesNotMatch(accountReply('Check my Personal email',null,accounts,false,work).response,/Maya|4 PM/)
})

test('follow-ups stay private and drafts use the new information',()=>{
  const report=reviewForMessage('mail/storefront/193')
  assert.match(reviewReply(report,'What did Maya say?').text,/3 PM/)
  assert.equal(reviewReply(report,'Draft a reply').draft,true)
  const update=latestReview(report,{received:{[report.source]:12}})
  assert.match(reviewReply(update,'Make it shorter',true).text,/4 PM/)
  assert.match(reviewReply(update,'Send it',true).text,/Nothing was sent/)
  assert.doesNotMatch(reviewReply(reviewForMessage('mail/volunteers/18'),'Draft a reply').text,/Maya/)
})

test('Geni offers both inboxes only when the intended conversation is unclear',()=>{
  const previous={service:'email',scope:'Work',agent:'Codex'}
  const ids=(words,prior,status=state)=>requestedChats(words,prior,status).map(row=>row.id)
  assert.deepEqual(ids('Talk to my email agent'),['work-mail','personal-mail'])
  assert.deepEqual(ids('Talk directly to my email agent',previous),['work-mail'])
  assert.deepEqual(ids('Open personal email agent',previous),['personal-mail'])
  assert.deepEqual(ids('Talk to the Slack agent',previous),['work-slack'])
  assert.deepEqual(ids('Talk to the email agent',previous,{...state,accounts:{Personal:'Codex'}}),[])
  assert.deepEqual(ids('Chat with my personal email agent',previous,{...state,accounts:{Work:'Codex'}}),[])
  assert.equal(requestedChats('Help me set up an email agent',previous,state),undefined)
})

test('Geni opens the appropriate source filter only for a request to manage the selection',()=>{
  assert.equal(sourcePickerIntent('Add sources'), 'All')
  assert.equal(sourcePickerIntent('Please add my email agents to this meeting.'),'Email')
  assert.equal(sourcePickerIntent('Choose CLI agents'),'Coding')
  assert.equal(sourcePickerIntent('Edit Jira sources'),'Other')
  assert.equal(sourcePickerIntent('What do my email agents say?'),undefined)
  assert.equal(sourcePickerIntent('Show what my email agents found'),undefined)
})

test('the meeting directory finds shared sessions by project and profile, independent of names and folders',()=>{
  const base={runner:'codex',mine:true,folder:'~/code/export',title:'Same title',line:'Reviewed the export.'}
  const tasks=Array.from({length:50},(_,i)=>({...base,key:'codex:export-'+i}))
  tasks.push(
    {...base,key:'codex:unshared',mine:false},
    {...base,key:'codex:blocked',read:false},
    {...base,key:'codex:switched',accountChanged:true},
    {...base,key:'codex:other-laptop',device:'mac'},
    {...base,key:'claude:mismatch'},
    {...base,key:profiles.own.runner+':export-0',runner:profiles.own.runner},
    {...base,key:'claude:export-0',runner:'claude'}
  )
  const work={...initialWork,sharedSessions:sessionIndex(tasks)}
  const directory=sourceDirectory(reviewId,{tasks,work})
  const coding=matchSources(directory,'Coding','  codex   EXPORT ')
  assert.equal(coding.length,50)
  assert.equal(new Set(coding.map(item=>item.key)).size,50)
  assert.equal(new Set(coding.map(item=>item.detail)).size,50)
  assert.equal(matchSources(directory,'Coding','codex export-37')[0].sessionId,'codex:export-37')
  assert.ok(coding.every(item=>item.available && item.profile===profiles.team))
  assert.equal(matchSources(directory,'Coding','claude').length,1)
  assert.equal(matchSources(directory,'All','personal').length,0)
  assert.equal(matchSources(sourceDirectory(planningId,{tasks,work}),'Coding','').length,1)
  assert.equal(matchSources(directory,'Coding','support@').length,0)
  assert.ok(sourceDirectory(reviewId,{tasks,work,connection:'offline'}).every(item=>!item.available))
})

test('mailbox agents have separate identities and excerpts even when they share a CLI or a project',()=>{
  const directory=sourceDirectory(reviewId,{work:initialWork})
  const emails=matchSources(directory,'Email','')
  assert.deepEqual(emails.map(agent=>agent.name),['Work email','Support email','Releases email'])
  assert.equal(new Set(emails.map(agent=>agent.agentId)).size,3)
  assert.equal(new Set(emails.map(agent=>agent.profile.runner)).size,3)
  assert.ok(emails.every(agent=>!agent.sessionId && agent.available))
  assert.deepEqual(matchSources(directory,'Email','claude releases@'),[emails[2]])
  assert.deepEqual(matchSources(directory,'All','support@storefront.example'),[emails[1]])
  assert.equal(matchSources(directory,'Email','alex@example.test').length,0)
  assert.deepEqual(matchSources(sourceDirectory(planningId,{}),'Email','').map(a=>a.name),['Personal email'])
  assert.deepEqual(requestedChats('Open Support email agent',null,{}).map(a=>a.agentKey),[emails[1].agentId])
  assert.deepEqual(requestedChats('Open Releases email agent',null,{}).map(a=>a.agentKey),[emails[2].agentId])
  const calendars=calendarGrants.map(({id,account})=>({id,account,connected:true}))
  const event={id:reviewId,version:1,calendar:'outlook',sources:[]}
  const reportLinks={[reviewId]:emails.map(agent=>reviewForMessage(agent.key).key)}
  const work={...initialWork,calendar:{events:[event],calendars,reportLinks}}
  const prepared=meetingChange({work},reviewId,{type:'prepare'})
  assert.deepEqual(preparation(reviewId,prepared).keys,emails.map(agent=>agent.key))
  const chosen=approvedReferences(reviewId,{work:prepared},[emails[1].key,emails[2].key])
  const transcript=sampleTranscript(reviewId,0)
  const both=liveAnswer('What do my email agents say?',transcript,chosen)
  assert.match(both,/Two customers/)
  assert.match(both,/Nina/)
  assert.match(liveAnswer('What did Work email say?',transcript,chosen),/isn’t included/)
  assert.match(liveAnswer('What did Support say?',transcript,chosen),/Two customers/)
  assert.doesNotMatch(liveAnswer('Do we support CSV exports?',transcript,chosen),/Two customers/)
  assert.doesNotMatch(liveAnswer('Check support@storefront.example',transcript,chosen),/Nina/)
  assert.match(combinedBrief(reviewId,preparation(reviewId,prepared).briefs,prepared).summary,/3 PM.*Support.*Nina/)
  assert.doesNotMatch(both,/Maya|Sam/)
  assert.doesNotMatch(liveAnswer('What does Support email say?',transcript,chosen),/Nina/)
  assert.deepEqual(approvedReferences(reviewId,{work:prepared,...state},chosen.map(a=>a.key)),[])
})

test('one meeting combines authorized sources without a new CLI profile',()=>{
  const [store,mail]=preparation(reviewId).keys
  const local={connection:'missing'}
  assert.equal(availableHelper(store,local),true)
  assert.equal(availableHelper(store,{...local,tasks:[]}),false)
  assert.equal(availableHelper(store,state),false)
  assert.throws(()=>meetingChange(state,reviewId,{type:'prepare'}),/available/)
  assert.throws(()=>meetingChange({...local,connection:'offline'},reviewId,{type:'prepare'}),/available/)
  assert.throws(()=>meetingChange(local,reviewId,{type:'ask',question:'Test status?'}),/Connect AI/)
  const work=meetingChange(local,reviewId,{type:'prepare'})
  const prep=preparation(reviewId,work)
  assert.equal(prep.briefs[0].profile,profiles.build)
  assert.equal(prep.briefs[1].profile,profiles.team)
  assert.equal(prep.briefs.length,2)
  assert.match(combinedBrief(reviewId,prep.briefs,work).summary,/UTC.*3 PM/)
  assert.equal(eligibleSources(planningId,work).includes(mail),false)
  assert.equal(eligibleSources(planningId,work).includes(store),false)
  assert.equal(meetingForReport(accountReply('Next meeting',null,accounts,false).report),undefined)
  assert.equal(meetingForReport(accountReply('Prepare me for my personal meeting',null,accounts,false).report),planningId)
  assert.equal(meetingForReport(accountReply('Next work meeting',null,accounts,false).report),reviewId)
  assert.equal(meetingForReport({scope:'Personal',agent:'Claude Code',service:'meeting'}),undefined)
})

test('Geni live uses only approved summaries from this meeting plus its transcript',()=>{
  const [store]=preparation(reviewId).keys
  const mail=meetings[reviewId].message
  const transcript=sampleTranscript(reviewId,100)
  const say=refs=>liveAnswer('What should I say?',transcript,refs)
  let work=meetingChange({connection:'api'},reviewId,{type:'ask',question:'Private draft for Leo'})
  work=meetingChange({work},reviewId,{type:'prepare'})
  work=meetingChange({work},planningId,{type:'prepare'})
  const refs=(...keys)=>approvedReferences(reviewId,{work},keys)
  assert.deepEqual(refs(),[])
  assert.deepEqual(refs(meetings[planningId].message),[])
  assert.deepEqual(approvedReferences(reviewId,{...state,work},[store]),[])
  assert.equal(refs(store,mail).length,2)
  assert.deepEqual(Object.keys(refs(store)[0]),['key','name','text'])
  assert.doesNotMatch(JSON.stringify(refs(store,mail)),/Private draft|dinner|Sam/)
  assert.doesNotMatch(say([]),/UTC|3 PM/)
  assert.match(say(refs(store)),/UTC/)
  assert.doesNotMatch(say(refs(store)),/3 PM/)
  assert.match(say(refs(mail)),/3 PM/)
  assert.doesNotMatch(say(refs(mail)),/UTC/)
  assert.match(say(refs(store,mail)),/UTC.*3 PM/)
  assert.match(liveAnswer('What did we decide?',transcript),/on hold/)
  assert.match(liveCue(transcript.slice(0,4)),/Check whether/)
  assert.match(liveCue(transcript),/Keep Friday tentative/)
  assert.match(liveCue(sampleTranscript(planningId,100)),/availability/)
  assert.match(liveAnswer('Send it',transcript),/private/)
  assert.match(liveAnswer('What should I say?',[]),/waiting/)
  const job=reviewJobs().find(row=>row.id==='work-mail')
  const approved=refs(mail)
  work=checkedWork(job,{...state,work},123)
  assert.deepEqual(preparation(reviewId,work).stale.map(source=>source.key),[mail])
  assert.deepEqual(refs(mail),[])
  assert.doesNotMatch(say(refs(store,mail)),/3 PM|4 PM/)
  work=meetingChange({connection:'api',work},reviewId,{type:'ask',question:'What is Maya’s deadline?'})
  assert.match(preparation(reviewId,work).log.at(-1).answer,/4 PM/)
  work=meetingChange({work},reviewId,{type:'prepare'})
  assert.deepEqual(preparation(reviewId,work).stale,[])
  assert.match(say(refs(mail)),/4 PM/)
  assert.match(say(approved),/3 PM/)
})

test('the call, recap and accepted follow-up have separate lifetimes',()=>{
  const ask={type:'ask',question:'Status?'}
  const start={type:'start'},end={type:'end'}
  const before=meetingChange({connection:'chatgpt'},reviewId,ask)
  assert.equal(preparation(reviewId,before).log.length,1)
  assert.equal(stageOf(reviewId,before),'upcoming')
  assert.throws(()=>meetingChange({work:before},reviewId,end))
  assert.throws(()=>meetingChange({},syncId,start))
  const live=meetingChange({work:before},reviewId,start)
  assert.equal(stageOf(reviewId,live),'live')
  assert.throws(()=>meetingChange({work:live},reviewId,ask),/closed/)
  assert.throws(()=>meetingChange({work:live},planningId,start))
  const done=meetingChange({work:live},reviewId,end)
  assert.equal(stageOf(reviewId,done),'ended')
  assert.throws(()=>meetingChange({work:done},reviewId,start))
  assert.doesNotMatch(JSON.stringify(done.meetings),/Can we tell the customer/)
  assert.deepEqual(preparation(reviewId,done).log,preparation(reviewId,before).log)
  assert.throws(()=>meetingChange({work:done},reviewId,ask),/closed/)
  assert.match(accountReply('Next work meeting',null,accounts,false,done).response,/meeting ended/)
  assert.equal(linkedTask(done,reviewId),undefined)
  const accept={type:'make',id:reviewId,followUp:meetings[reviewId].followUp}
  const accepted=changeWork(done,accept)
  assert.equal(linkedTask(accepted,reviewId).followUp,'Send Maya the release decision')
  assert.equal(changeWork(accepted,accept),accepted)
})

test('Geni recalls only earlier turns in the supplied occurrence and excludes private agent checks',()=>{
  const prep=[{question:'Has the UTC fallback passed?',answer:'Still running.'}]
  const live=[{question:'What should I say?',answer:'“I’ll update you by 3 PM.”'},
    {question:'Did it pass?',agent:'Storefront',answer:'Private result.'}]
  const asked='What did I ask before the call?'
  const suggested='What did Geni suggest during the call?'
  assert.match(recallMeeting(asked,prep),/UTC fallback/)
  assert.match(recallMeeting(suggested,prep,live),/3 PM/)
  assert.match(recallMeeting('What did you answer during this meeting?',prep,live),/3 PM/)
  assert.doesNotMatch(recallMeeting(asked,[],live),/UTC|3 PM|Private/)
  assert.doesNotMatch(recallMeeting(suggested,prep),/UTC|3 PM|Private/)
  assert.equal(recallMeeting('What did Maya ask during the call?',prep,live),undefined)
})

test('calendar events retain separate Geni threads through changes to time and sources',()=>{
  const [store,mail]=preparation(reviewId).keys
  const first={id:reviewId,version:1,calendar:'outlook',title:'Review',start:1000,sources:[sources[store].key]}
  const next={...first,id:'another-occurrence',start:2000,sources:[]}
  const calendars=calendarGrants.map(({id,account})=>({id,account,connected:true}))
  const home={...initialWork,calendar:{calendars,events:[first,next],reportLinks:{[reviewId]:[reviewForMessage(mail).key]}}}
  const changedAccount={...home,calendar:{...home.calendar,calendars:[{...calendars[0],account:'someone@else.test'}]}}
  assert.deepEqual(eligibleSources(reviewId,changedAccount),[])
  assert.equal(meetingForReport({agent:'Codex',scope:'Work',service:'meeting'},changedAccount),undefined)
  const ask={type:'ask',question:'When does Maya need this?',version:1}
  const saved=meetingChange({connection:'chatgpt',work:home},reviewId,ask)
  assert.match(preparation(reviewId,saved).log[0].answer,/3 PM/)
  assert.deepEqual(preparation(next.id,saved).log,[])
  const updated={...saved,calendar:{calendars,events:[{...first,start:3000,version:2},next]}}
  assert.equal(meetingForReport({service:'meeting',agent:'Codex',scope:'Work'},updated),next.id)
  assert.throws(()=>meetingChange({work:updated,connection:'api'},reviewId,ask),/changed/)
  const now=meetingChange({work:updated,connection:'api'},reviewId,{...ask,version:2})
  const log=preparation(reviewId,now).log
  assert.equal(log.length,2)
  assert.match(log[0].answer,/3 PM/)
  assert.doesNotMatch(log[1].answer,/3 PM/)
  assert.deepEqual(log[1].sources,[store])
  assert.deepEqual(preparation(next.id,now).log,[])
  assert.deepEqual(approvedReferences(reviewId,{work:now},[mail]),[])
  assert.throws(()=>meetingChange({work:now},'wrong-id',{type:'start'}),/unavailable/)
})
