import assert from 'node:assert/strict'
import { test } from 'node:test'
import { workDir } from './helpers.mjs'
workDir('task-list')
const {taskList,taskTarget,scheduleInfo,combinedUsage,usageByAgent} = await import('./.build/togle.mjs')
const {taskSections,taskListState,taskListReducer,taskAge} = taskList
const rows = ['scheduled','resolved','note','paused','recent','waiting','followup','result','open']
  .map(kind => ({id:kind,kind,text:'API '+kind,content:{key:kind}}))
const group = (state,list=rows) => taskSections(list,state).sections.map(section =>
  [section.name,section.closed,section.items.map(r=>r.id)])

test('All contains only saved tasks, and completed work starts folded', () => {
  const all=taskListState()
  assert.deepEqual(group(all),[
    ['Important',false,['waiting','result','open']],['Resolved',true,['resolved']]
  ])
  assert.deepEqual(group(all,[]),[])
  const expanded=taskListReducer(all,{type:'fold',group:'Resolved',closed:false})
  assert.equal(group(expanded)[1][1],false)
  assert.equal(group(all)[1][1],true)
  const filtered=taskListReducer(expanded,{type:'status',status:'Needs input'})
  const searched=taskListReducer(filtered,{type:'query',text:'API'})
  const closed=taskListReducer(searched,{type:'search',open:false})
  assert.deepEqual(group(taskListReducer(closed,{type:'status'})),group(expanded))
  assert.equal(taskSections(rows,all).sections[0].items[0].content,rows[5].content)
  assert.deepEqual(group(taskListState('Scheduled')),[['Scheduled',false,['scheduled','paused']],['Recent runs',false,['recent']]])
})

test('Search opens matching groups, intersects the filter and resets on another tab', () => {
  let state = taskListReducer(taskListState(),{type:'search',open:true})
  state = taskListReducer(state,{type:'query',text:'  API REsoLved '})
  assert.deepEqual(group(state),[['Resolved',false,['resolved']]])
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

const {taskRecords,taskBadges,taskAssignment,taskTags} = taskList
const source = (device,state,updatedAt,pending=[],project='website')=>({
  key:device+'/thread',device,host:device==='a'?'Laptop':'Build',project,online:true,account:'Codex · Personal',
  task:{title:'A different title',line:'Short update',state,updatedAt,pending},
})
const assigned = [
  {line:0,text:'Check invoice',done:false,task:'a/thread'},
  {line:1,text:'Check car',done:false,workId:'car'},
]
const links = [{kind:'session',workId:'car',id:'b/thread'}]
test('Only status changes and new requests reorder saved tasks, including across reconnects', () => {
  let previous=new Map()
  function show(entries,at,items=assigned) {
    const {rows,stamps}=taskRecords(previous,items,links,entries,at)
    previous=stamps
    return rows.map(row=>[row.item.text,row.label,row.changed])
  }
  const a=source('a','working',10), b=source('b','working',20)
  const first=show([a,b],30)
  assert.deepEqual(first,[['Check car','Working',20],['Check invoice','Working',10]])
  a.task.updatedAt=70
  a.task.line='More progress'
  assert.deepEqual(show([a,b],80),first)
  const ask=source('a','waiting',65,[{kind:'question',id:'one'}])
  assert.deepEqual(show([ask,b],80)[0],['Check invoice','Needs input',80])
  const ready=source('b','idle',73)
  assert.deepEqual(show([ask,ready],80)[0],['Check car','Ready for review',81])
  ready.task.fresh=false
  assert.deepEqual(show([ask,ready],82)[0],['Check car','Ready for review',81])
  const next=source('a','waiting',83,[{kind:'command',id:'two'}])
  assert.deepEqual(show([next,ready],84)[0],['Check invoice','Needs input',84])
  assert.deepEqual(show([next,{...ready,online:false}],88)[1],['Check car','Offline',81])
  assert.deepEqual(show([next,ready],90)[1],['Check car','Ready for review',81])
  assert.deepEqual(show([source('a','working',103),source('b','working',102)],104)[0],['Check invoice','Working',105])
  const saved = [{...assigned[0],done:true},assigned[1]]
  assert.deepEqual(show([a,b],111,saved)[0],['Check invoice','Done',111])
  assert.deepEqual(show([ask,b],115,saved)[0],['Check invoice','Done',111])
  assert.deepEqual(show([ask,b],116)[0],['Check invoice','Needs input',116])
})

test('Only a saved assignment produces a row, even with unlinked decisions, working agents and unread results',()=>{
  const extra=[source('other','waiting',100),source('new','working',200),source('old','idle',300)]
  assert.deepEqual(taskRecords(new Map(),[],links,extra,400).rows,[])
  const plain={text:'Unassigned',line:3,done:false}
  const list=taskRecords(new Map(),[...assigned,plain],links,[source('a','working',10),...extra],400)
  assert.equal(list.rows.length,3)
  assert.equal(list.rows[0].item.text,'Check invoice')
  assert.equal(list.rows[1].summary,'Session unavailable')
  assert.equal(list.rows[2].label,'To do')
  assert.deepEqual(taskTags(list.rows).devices,[{id:'a',name:'Laptop'}])
  assert.equal(taskRecords(list.stamps,[{...plain,line:0}],links,[],500).rows[0].id,list.rows[2].id)
})

test('Phone resolves local IDs on the owning device and keeps an already qualified key intact',()=>{
  const items = [{text:'Laptop',line:2,done:false,task:'codex:one'},
    {text:'Server',line:3,done:false,workId:'server'}]
  const refs = [{kind:'session',id:'remote:srv:codex:one',workId:'server'}]
  const keys = ['remote:pc:codex:one','remote:srv:codex:one']
  const sessions=keys.map((key,i)=>({...source(i?'srv':'pc',i?'working':'idle',10+i),key}))
  assert.deepEqual(items.map(item=>taskAssignment(item,refs,'pc')),keys)
  assert.deepEqual(taskRecords(new Map(),items,refs,sessions,100,'pc').rows.map(row=>[row.item.text,row.label,row.session.device]),
    [['Server','Working','srv'],['Laptop','Ready for review','pc']])
  assert.deepEqual(taskBadges([...keys,'other',keys[0]],items,refs,'pc'),{waiting:2,agentWaiting:1})
  assert.deepEqual(taskBadges(keys,[{...items[0],done:true},items[1]],refs,'pc'),{waiting:1,agentWaiting:1})
})

test('Device and project filters match saved tasks across hosts, including links added later', () => {
  const entries = taskRecords(new Map(),assigned,links,[
    source('a','working',10,[],'C:\\dev\\Website\\'),
    source('b','waiting',20,[],'/srv/website'),
  ],30).rows
  const tags=taskTags(entries)
  assert.deepEqual(tags.projects.map(({id})=>id),['website'])
  assert.equal(tags.devices.length,2)
  const folded=taskListReducer(taskListState(),{type:'fold',group:'Important',closed:true})
  const project=taskListReducer(folded,{type:'tag',tag:'project',value:'website'})
  assert.deepEqual(group(project,entries),[['Important',false,['work/car','assigned/a/thread']]])
  const one=taskListReducer(project,{type:'tag',tag:'device',value:'a'})
  assert.deepEqual(group(one,entries),[['Important',false,['assigned/a/thread']]])
  assert.deepEqual(group({...one,query:'invoice'},entries),group(one,entries))
  assert.deepEqual(group({...one,status:'Needs input'},entries),[])
  const clear=taskListReducer(taskListReducer(one,{type:'tag',tag:'project'}),{type:'tag',tag:'device'})
  assert.deepEqual(group(clear,entries),group(folded,entries),'clearing the last tag restores folds')
})

test('Device totals deduplicate host and profile, keep periods and currencies apart and never add limits', () => {
  const full = (device,runner,measured)=>({device,runner,measured})
  const weekly = total=>({kind:'tokens',period:'7d',total})
  const reading = amount=>({kind:'cost',scope:'api-tasks',amounts:[{currency:'USD',amount}]})
  const sources = [
    full('a','codex',weekly(123)),
    full('a','codex',{...weekly(400),trackedApi:reading(1.25)}),
    full('b','codex',weekly(300)),
    full('a','codex-p-01234567890123456789',weekly(100)),
    {device:'c',runner:'codex',readings:['200 tokens · Last 7 days']},
    {device:'legacy',runner:'codex',readings:['3M tokens · All time']},
    full('a','claude',{kind:'tokens',period:'all',total:20}),
    full('b','claude',{kind:'providers',period:'all',sources:[{tokens:45,provider:'My plan',billing:'subscription'}]}),
    full('a','other',{kind:'tokens',period:'session',total:10000}),
    full('b','other',{...reading(.75),partial:true}),
    full('a','other-2',{...reading(7),scope:'session'}),
    full('c','other',{...reading(4),amounts:[{currency:'EUR',amount:4}]}),
    full('c','estimate',{...reading(3),estimated:true}),
    {device:'d',runner:'agent',readings:['Weekly 90%','1,000 tokens · Last 7 days']},
  ]
  const results = combinedUsage(sources)
  const programs = usageByAgent(sources)
  const codex = programs.find(item=>item.runner==='codex')
  assert.equal(codex.name,'Codex')
  assert.equal(codex.devices,3)
  assert.deepEqual(codex.totals[0],results[0])
  assert.equal(programs.find(item=>item.runner==='claude').totals[0].value,'65 tokens')
  assert.deepEqual(results.slice(0,2),[{label:'Last 7 days',value:(1000).toLocaleString()+' tokens'},{label:'All time',value:'65 tokens'}])
  assert.equal(results.length,5)
  assert.match(results[2].label,/USD/)
  assert.match(results[2].value,/2[.,]00/)
  assert.equal(results[2].partial,true)
  assert.match(results[3].label,/EUR/)
  assert.match(results[3].value,/4[.,]00/)
  assert.match(results[4].value,/≈ .*3[.,]00/)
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
