import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,appointments,availableMail,conflict,times,visible,stopSession,updateTask,startTask,scheduleDefaults} from './model.js'
import {agentView,bind,briefReady,candidates,canAct,execute,inspect,repair,unbind} from './mcp.js'
import {routeText} from './intents.js'

test('first setup starts without email or calendar and leaves the shells usable',()=>{
 const s=seed('setup')
 assert.deepEqual(availableMail(s),[])
 assert.deepEqual(appointments(s),[])
 assert.ok(s.sessions.some(x=>x.tool==='PowerShell'))
 assert.equal(bind(s,'work',{mail:'office'}),true)
 assert.ok(availableMail(s).length)
 assert.ok(availableMail(s).every(m=>m.account==='work'))
 assert.deepEqual(appointments(s),[])
 assert.equal(agentView(seed('setup')).access.work.mail,null)
})

test('the calendar can expire without affecting mail or the other provider',()=>{
 const s=seed('expired')
 assert.ok(availableMail(s).some(m=>m.account==='work'))
 assert.ok(appointments(s).some(e=>e.account==='personal'))
 assert.ok(!appointments(s).some(e=>e.account==='work'))
 assert.equal(repair(s,'work','cal','planner'),true)
 assert.ok(appointments(s).some(e=>e.account==='work'))
})

test('suggestions respect all connected calendars and guest conflicts',()=>{
 const s=seed('daily')
 const draft=scheduleDefaults(availableMail(s).find(m=>m.id==='launch'))
 assert.deepEqual(draft.guests,['maya','leo'])
 const slots=times(s,1,30,null,draft.guests)
 const reason=at=>slots.find(t=>t.at===at)?.reason
 assert.equal(reason(780),'Leo is busy')
 assert.equal(reason(840),'')
 assert.equal(reason(870),'Maya is busy')
 assert.equal(reason(900),'Busy · Personal')
 assert.equal(reason(930),'Busy · Personal')
 assert.equal(reason(960),'')
 assert.equal(conflict(s,1,840,60,null,draft.guests),'Maya is busy')
 assert.equal(conflict(s,1,900,30,'dentist'),'')
 assert.equal(conflict(s,0,540,15),'In the past')
 assert.equal(conflict(s,-1,900,30),'In the past')
 assert.equal(execute(s,{account:'work',kind:'cal',version:inspect(s,'work','cal').version,action:'create',item:{...draft,id:'new'}}),true)
 assert.equal(conflict(s,1,840,30),'Busy · Work')
 assert.equal(conflict(s,1,840,30,'new'),'')
})

test('device visibility and input ownership are independent of inbox access',()=>{
 const s=seed('daily')
 const original=availableMail(s).map(m=>m.id)
 const store=s.sessions.find(x=>x.id==='store')
 const remote=s.sessions.find(x=>x.id==='release')
 store.owner=remote.owner='phone'
 store.tabs[0].log.push({cmd:'pwd',lines:['storefront']})
 s.grants.pc.tasks=false
 stopSession(s,'pc')
 assert.equal(store.owner,'desk')
 assert.equal(remote.owner,'phone')
 assert.equal(store.tabs[0].log.length,1)
 assert.equal(visible(s,'phone','pc'),false)
 assert.equal(visible(s,'phone','vps'),true)
 assert.equal(visible(s,'desk','pc'),true)
 assert.deepEqual(availableMail(s).map(m=>m.id),original)
})

test('task updates retain the exact host session and surface fresh activity',()=>{
 const s=seed('daily')
 const count=s.sessions.length
 const task={id:'a',host:'vps',account:'work',title:'Prepare review',tool:'Codex',agent:'session-a'}
 startTask(s,task)
 const x=s.sessions.find(x=>x.id===task.agent)
 assert.equal(x.host,task.host)
 assert.equal(x.taskId,task.id)
 assert.equal(x.tabs[0].id,'root')
 assert.equal(x.tabs[0].type,'Codex')
 updateTask(s,'review',{status:'done'})
 assert.equal(s.tasks[0].id,'review')
 updateTask(s,task.id,{status:'ready'})
 assert.equal(s.tasks[0].agent,x.id)
 assert.equal(s.sessions.length,count+1)
})

test('setup and scheduling requests carry their scope through a review',()=>{
 const mail=routeText('Connect my Work inbox')
 assert.equal(mail.account,'work')
 assert.equal(mail.feature,'mail')
 assert.equal(routeText('Connect my personal calendar').feature,'cal')
 assert.equal(routeText('What’s on my calendar today?').intent,'agenda')
 assert.equal(routeText('Am I free tomorrow at 3 PM?').hint.at,900)
 const request=routeText('Schedule a 45 minute release review with Maya and Leo tomorrow at 2 PM')
 assert.equal(request.intent,'schedule')
 assert.equal(request.hint.title,'Release review')
 assert.equal(request.hint.at,840)
 assert.equal(request.hint.day,1)
 assert.equal(request.hint.duration,45)
 assert.deepEqual(request.hint.guests,['maya','leo'])
 assert.equal(routeText('Give me a morning briefing at 8:15 am').at,'08:15')
 assert.equal(routeText('Open a terminal').intent,'terminal')
 assert.equal(routeText('Create a task from this email').intent,'newTask')
})

test('Geni keeps mail and calendar assignments on the selected agents and hosts',()=>{
 const s=seed('setup')
 const sessions=structuredClone(s.sessions)
 assert.deepEqual(candidates(s,'work','mail').map(a=>a.id),['office','reader'])
 assert.equal(bind(s,'work',{mail:'home'}),false)
 assert.equal(bind(s,'work',{mail:'office',cal:'office'}),false)
 assert.deepEqual(availableMail(s),[])
 assert.equal(bind(s,'work',{mail:'office',cal:'planner'}),true)
 const view=agentView(s)
 assert.ok(view.mail.length&&view.mail.every(m=>m.via==='office'))
 assert.ok(view.events.length&&view.events.every(e=>e.via==='planner'))
 assert.equal(view.access.work.mail.host,'pc')
 assert.equal(view.access.work.cal.host,'vps')
 assert.deepEqual(s.sessions,sessions)
 assert.equal(routeText('Which agents handle my inbox and calendar?').intent,'routes')
})

test('MCP actions require a live agent with the reviewed binding and the correct tool',()=>{
 const s=seed()
 const req={account:'work',kind:'mail',action:'send',version:inspect(s,'work','mail').version,mailId:'launch',item:{id:'reply',account:'work',text:'Yes'}}
 assert.equal(execute(s,{...req,mailId:'dinner'}),false)
 assert.equal(execute(s,{...req,action:'create'}),false)
 assert.equal(execute(s,req),true)
 assert.equal(s.agentRuns[0].agent,'office')
 assert.equal(s.sent[0].via,'office')
 bind(s,'work',{mail:'reader'})
 assert.ok(availableMail(s).some(m=>m.via==='reader'))
 assert.equal(execute(s,req),false)
 assert.equal(execute(s,{...req,version:inspect(s,'work','mail').version}),false)
 bind(s,'work',{mail:'office'})
 assert.equal(execute(s,req),false)
 assert.equal(s.sent.length,1)
})

test('a host outage or a changed profile never moves a request to a different agent',()=>{
 const s=seed()
 const r=inspect(s,'work','cal')
 assert.equal(canAct(s,'work','cal','update',r.version),true)
 s.live.vps=false
 assert.equal(canAct(s,'work','cal','update',r.version),false)
 assert.ok(appointments(s).every(e=>e.account==='personal'))
 assert.ok(availableMail(s).some(m=>m.account==='work'))
 s.live.vps=true
 const a=s.agents.find(x=>x.id==='planner')
 a.profile='other'
 assert.equal(inspect(s,'work','cal').issue,'identity')
 a.profile=r.profile
 a.tools.cal.source='other mailbox'
 assert.equal(inspect(s,'work','cal').issue,'identity')
 assert.equal(briefReady(s,'work'),false)
 assert.equal(briefReady(s,'personal'),true)
})

test('an absent tool, an unassigned inbox and a changed assignment pause only affected work',()=>{
 const s=seed('missing')
 const versions={mail:inspect(s,'work','mail').version,cal:inspect(s,'work','cal').version}
 assert.equal(briefReady(s,'work',versions),false)
 assert.equal(repair(s,'work','cal','planner'),true)
 assert.equal(briefReady(s,'work',versions),true)
 s.routines.push({id:'brief-work',account:'work',active:true,versions})
 unbind(s,'work','mail')
 assert.equal(availableMail(s).some(x=>x.account==='work'),false)
 assert.equal(s.routines.at(-1).active,false)
 assert.ok(s.routines[0].active)
 bind(s,'work',{mail:'office'})
 assert.equal(briefReady(s,'work',versions),false)
 assert.equal(briefReady(s,'work'),true)
})
