import assert from 'node:assert/strict'
import { test } from 'node:test'
import { workDir } from './helpers.mjs'
workDir('task-list')
const {taskList,taskTarget,scheduleInfo} = await import('./.build/togle.mjs')
const {taskSections,taskListState,taskListReducer,taskAge} = taskList
const rows = ['scheduled','resolved','note','paused','recent','waiting','followup','result','open']
  .map(kind => ({id:kind,kind,text:'API '+kind,content:{key:kind}}))
const group = (state,list=rows) => taskSections(list,state).sections.map(section =>
  [section.name,section.closed,section.items.map(r=>r.id)])

test('All groups actual rows, gives pending work priority and keeps suggestions and schedules compact', () => {
  const all = taskListState()
  assert.deepEqual(group(all),[
    ['Important',false,['waiting','result','open']],['Suggested',true,['note','followup']],
    ['Resolved',false,['resolved']],['Scheduled',true,['scheduled','paused']],['Recent runs',true,['recent']]
  ])
  assert.deepEqual(group(all,[]),[])
  const expanded = taskListReducer(all,{type:'fold',group:'Scheduled',closed:false})
  assert.equal(group(expanded)[3][1],false)
  assert.equal(group(all)[3][1],true)
  const filtered = taskListReducer(expanded,{type:'status',status:'Needs input'})
  const searched = taskListReducer(filtered,{type:'query',text:'API'})
  const closed = taskListReducer(searched,{type:'search',open:false})
  assert.deepEqual(group(taskListReducer(closed,{type:'status'})),group(expanded))
  assert.equal(taskSections(rows,all).sections[0].items[0].content,rows[5].content)
})

test('Search opens matching groups, intersects the filter and resets on another tab', () => {
  let state = taskListReducer(taskListState(),{type:'search',open:true})
  state = taskListReducer(state,{type:'query',text:'  API PAUSEd '})
  assert.deepEqual(group(state),[['Scheduled',false,['paused']]])
  state = taskListReducer(state,{type:'status',status:'Needs input'})
  assert.equal(taskSections(rows,state).emptyText,'No matching tasks.')
  state = taskListReducer(state,{type:'search',open:false})
  assert.deepEqual(group(state),[['Important',false,['waiting']]])
  state = taskListReducer(state,{type:'tab',tab:'Suggested'})
  assert.deepEqual(group(state),[['Suggested',false,['note','followup']]])
  assert.equal(state.searching,false)
  assert.deepEqual(group({...state,status:'Follow-ups'}),[['Suggested',false,['followup']]])
  state = taskListReducer(state,{type:'tab',tab:'Scheduled'})
  assert.deepEqual(group({...state,status:'Paused'}),[['Scheduled',false,['paused']]])
  assert.deepEqual(group({...state,status:'Active'}),[['Scheduled',false,['scheduled']]])
  assert.equal(taskSections([],{...state,status:'Active'}).emptyText,'No matching schedules.')
  assert.match(taskSections([],state).emptyText,/No schedules yet/)
})

test('Age uses the recorded time and omits it for plain tasks with no timestamp', () => {
  const now = 2000000000000
  assert.deepEqual([undefined,0,NaN,-4].map(at=>taskAge(at,now)),['','','',''])
  assert.deepEqual([-1,0,1,59,60,1440,10080,20160].map(m=>taskAge(now-m*60000,now)),
    ['now','now','1m','59m','1h','1d','1w','2w'])
})

test('A schedule names the right CLI profile and device even in a shared folder', () => {
  const work={name:'Codex',id:'pc/a',host:'PC',profile:'Work',folder:'/same'}
  const own={...work,id:'pc/b',name:'Codex · Personal',profile:'Personal'}
  const more={...work,id:'pc/c'}
  const workers=[work,own,more]
  assert.deepEqual(workers.map(w=>taskTarget(w,workers)),['Codex · Work · PC · 1','Codex · Personal · PC','Codex · Work · PC · 2'])
  const info=scheduleInfo({workers,runs:[],zone:'UTC',now:Date.now()},
    {id:'j',paused:false,due:Date.now()+600000,call:{target:own.id,kind:'custom',instructions:'Review CI',timing:'once'}})
  assert.equal(info.target,'Codex · Personal · PC')
  assert.match(info.search,/personal/)
})
