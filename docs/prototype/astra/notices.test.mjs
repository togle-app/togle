import assert from 'node:assert/strict'
import test from 'node:test'
import {agentView,prepareBrief} from './mcp.js'
import {seed,setPhoneGrant} from './model.js'
import {assistantOverview,markNotices,workCounts} from './geni-notices.js'
import {normalCommand} from './assistant-commands.js'
import {checkReading,checkReserve} from './task-checks.js'
import {fixtures} from './case-seeds.js'
import {sourceStatus,applySourceCheck,reviewSourceCheck} from './check-status.js'
import {signIn} from './access.js'

const items=(s,device='desk')=>assistantOverview(s,device).decisions
const activity=(s,device='desk')=>assistantOverview(s,device).activity
test('a service question preserves the named host, and disconnected work drops out of live totals',()=>{
 assert.deepEqual(normalCommand('Review Work Email checks on Remote PC','desk'),{kind:'sourceChecks',service:'mail',account:'work',computer:'Remote PC'})
 assert.equal(normalCommand('Review Personal Calendar checks on My computer?','phone').computer,'My computer')
 const s=seed()
 assert.deepEqual(workCounts(s,s.tasks),{working:2,waiting:1,offline:0})
 s.live.vps=false
 assert.deepEqual(workCounts(s,s.tasks),{working:0,waiting:1,offline:2})
 assert.ok(activity(s).some(r=>r.title==='Write the release notes'&&r.detail.includes('Offline')))
})
test('read markers are local to the viewer and independent of action state and source read receipts',()=>{
 const s=seed()
 const before=items(s)
 const q=before.find(row=>row.target.id==='review')
 const mail=before.find(row=>row.target.id==='ship')
 const request=structuredClone(s.tasks.find(t=>t.id==='review'))
 assert.equal(q.action,'Answer')
 assert.equal(markNotices(s,'desk',[mail.key,q.key,'never-present']),true)
 assert.equal(items(s).length,before.length)
 assert.equal(assistantOverview(s,'desk').unread,before.length-2)
 assert.equal(items(s,'phone').filter(row=>row.read).length,0)
 assert.equal(s.seen.ship,undefined)
 const task=s.tasks.find(t=>t.id==='review')
 assert.deepEqual(task,request)
 assert.doesNotMatch(JSON.stringify(s.readNotices),/never-present|welcome screen|Friday/)
 task.status='working'
 assert.ok(!items(s).some(row=>row.key===q.key))
 assert.ok(activity(s).some(row=>row.target.id==='review'))
 task.status='ready'
 assert.equal(items(s).find(row=>row.target.id==='review').read,false)
})
test('same question and shared project notices keep each recipient distinct and obey project visibility',()=>{
 const s=seed()
 fixtures.overlapping(s)
 const duplicate=items(s,'phone').filter(row=>row.detail.includes('same question'))
 assert.deepEqual(duplicate.map(row=>row.target.id).sort(),['review','review-mobile'])
 assert.match(items(s).find(row=>row.target.id==='cleanup').detail,/Check overlap/)
 assert.equal(setPhoneGrant(s,'desk','pc','tasks',false),true)
 assert.doesNotMatch(JSON.stringify(assistantOverview(s,'phone')),/Check overlap|same question|welcome screen|web project/)
 assert.ok(items(s,'phone').some(row=>row.target.id==='ship'))
 assert.equal(items(s).filter(row=>row.detail.includes('same question')).length,2)
 assert.deepEqual(items(agentView(s,'desk'),'phone'),[])
})
test('active command notices open a terminal without creating approvals, and an outcome moves to activity',()=>{
 const s=seed()
 fixtures.commandPending(s)
 const t=s.tasks.find(row=>row.id==='notes')
 const pending=structuredClone(t.commandReview)
 const notice=items(s,'phone').find(row=>row.action==='Review command')
 assert.deepEqual(notice.target,{page:'agents',id:'release',extra:{terminalOnly:true}})
 assert.ok(markNotices(s,'phone',[notice.key]))
 assert.deepEqual(t.commandReview,pending)
 t.commandReview={id:pending.id,state:'denied',device:'desk'}
 t.status='working'
 assert.ok(!items(s,'phone').some(row=>row.key===notice.key))
 assert.ok(activity(s,'phone').some(row=>row.detail.includes('Command denied')))
})
test('optional meeting prep stays in activity until preparation or loss of consent',()=>{
 const s=seed()
 const event=activity(s).find(row=>row.target.id==='standup')
 assert.ok(event.title.includes('standup'))
 assert.ok(!items(s).some(row=>row.target.page==='meetings'))
 assert.ok(!activity(s).some(row=>row.target.id==='planning'))
 assert.ok(prepareBrief(s,'desk','standup'))
 assert.ok(!activity(s).some(row=>row.key===event.key))
 assert.ok(!activity(s,'phone').some(row=>row.key===event.key))
 setPhoneGrant(s,'desk','pc','brief',false)
 assert.ok(!activity(s,'phone').some(row=>row.target.page==='meetings'))
 assert.ok(activity(s).some(row=>row.target.page==='meetings'))
})
test('a scheduled report is quiet until a run is skipped, and a successful retry clears it',()=>{
 const s=seed()
 fixtures.buildSchedule(s)
 const job=s.routines[0]
 const report={when:'2026-09-17 09:00',state:'Ready'}
 job.history=[report]
 const decisions=()=>items(s).filter(r=>r.target.extra?.routineId===job.id)
 assert.equal(decisions().length,0)
 assert.ok(activity(s).some(r=>r.detail.includes('Ready · '+report.when)))
 job.history.unshift({...report,state:'Skipped'})
 assert.equal(decisions().length,1)
 job.history.unshift({...report,id:'retry'})
 assert.equal(decisions().length,0)
})
test('usage presentation cannot disclose withheld allowance or relax the original reserve',()=>{
 const s=seed()
 fixtures.lowReserve(s)
 const profile=s.profiles.find(p=>p.id==='work-codex')
 assert.match(checkReading(s,'phone','pc',profile),/9% remaining/)
 assert.ok(items(s,'phone').some(row=>row.key.startsWith('low-')))
 assert.ok(setPhoneGrant(s,'desk','pc','usage',false))
 assert.equal(checkReading(s,'phone','pc',profile),'Usage private')
 assert.doesNotMatch(JSON.stringify(assistantOverview(s,'phone')),/9%|allowance is low/)
 assert.match(checkReading(s,'desk','pc',profile),/9% remaining/)
 assert.ok(s.checkAllowance.pc.remaining<checkReserve(s))
 assert.match(reviewSourceCheck(s,'desk','work','mail').problem,/reserve/)
})
test('failed checks retain last data and prompt for action only until the next valid check',()=>{
 const s=seed()
 assert.ok(fixtures.statusFailed(s))
 const prior=sourceStatus(s,'desk','work','mail')
 assert.ok(prior.latest.failed)
 assert.ok(items(s,'phone').some(row=>row.key.startsWith('retry-work:mail')))
 assert.ok(applySourceCheck(s,'desk',reviewSourceCheck(s,'desk','work','mail'),'once'))
 assert.ok(!items(s,'phone').some(row=>row.key.startsWith('retry-work:mail')))
 assert.equal(sourceStatus(s,'desk','work','mail').schedule,'off')
 assert.ok(activity(s,'phone').some(row=>row.key==='source-work:mail'))
 setPhoneGrant(s,'desk','pc','inbox',false)
 assert.ok(!activity(s,'phone').some(row=>row.key==='source-work:mail'))
})
test('activities omit job instructions, unrelated drafts and private phone checklists',()=>{
 const s=seed()
 fixtures.buildSchedule(s)
 fixtures.privateTask(s)
 s.taskQuotes={'desk:task:export':{text:'desktop quote'},'phone:task:export':{text:'phone quote'}}
 for(const device of ['desk','phone']){
  const view=agentView(s,device)
  const list=JSON.stringify(assistantOverview(view,device))
  assert.match(list,/Review builds/)
  assert.doesNotMatch(list,/flag test regressions|Check the launch copy|phone quote|desktop quote/)
  assert.deepEqual(Object.keys(view.taskQuotes),[device+':task:export'])
 }
 setPhoneGrant(s,'desk','pc','tasks',false)
 assert.deepEqual(agentView(s,'phone').taskQuotes,{})
 setPhoneGrant(s,'desk','vps','schedule',false)
 assert.ok(!activity(s,'phone').some(row=>row.title==='Review builds'))
 assert.ok(activity(s).some(row=>row.title==='Review builds'))
 signIn(s,'desk',false)
 assert.deepEqual(assistantOverview(s,'phone'),{decisions:[],activity:[],unread:0})
})
