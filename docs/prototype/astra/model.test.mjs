import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,agentPane,convertSession,prepareOutput,primaryPages,appointments,availableMail,conflict,times,visible,stopSession,updateTask,startTask,scheduleDefaults} from './model.js'
import {accountAgents,agentView,bind,briefReady,candidates,canAct,execute,inspect,repair,unbind} from './mcp.js'
import {attention,dependencies,releaseState,watchRelease,finishRelease,mailGroup} from './attention.js'
import {canLaunch,calendarPreference,defaults,folderKey,fullPath,loadPins,openProject,projectTree,savePreference} from './projects.js'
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
 assert.deepEqual(candidates(s,'work','mail').map(a=>a.id),['office','planner','reader'])
 assert.equal(bind(s,'work',{mail:'home'}),false)
 assert.equal(bind(s,'work',{mail:'office',cal:'reader'}),false)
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
 const s=seed('split')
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

test('Today resolves a question on both devices and keeps read mail actionable',()=>{
 const s=seed()
 const list=device=>attention(agentView(s),device).map(i=>i.key)
 assert.equal(list('desk')[0],'task-review')
 assert.deepEqual(list('desk'),list('phone'))
 const count=list('desk').length
 updateTask(s,'review',{status:'working',choices:null})
 s.seen.ship=true
 assert.equal(list('phone').length,count-1)
 assert.ok(list('desk').includes('mail-ship'))
 assert.ok(!list('desk').includes('task-review'))
 s.snoozed.ship='Tomorrow'
 assert.ok(!list('phone').includes('mail-ship'))
 delete s.snoozed.ship
 s.handled.ship=true
 assert.ok(!list('desk').includes('mail-ship'))
 assert.equal(s.tasks.find(t=>t.id==='api').status,'working')
})

test('a release check prepares an updated draft without sending or duplicating the request',()=>{
 const s=seed()
 const m=availableMail(s).find(m=>m.id==='ship')
 const check=()=>releaseState(agentView(s),'desk')
 const keys=()=>attention(s,'phone').map(r=>r.key)
 const original=keys()
 assert.match(check().reply,/47 of 48/)
 watchRelease(s,'phone')
 assert.equal(mailGroup(s,m,'desk'),'Geni is watching')
 assert.ok(!keys().includes('mail-ship'))
 assert.ok(finishRelease(s))
 assert.ok(!finishRelease(s))
 assert.equal(mailGroup(s,m,'desk'),'Your turn')
 assert.match(check().reply,/All 48/)
 assert.deepEqual(keys().sort(),original.sort())
 assert.equal(check().task.status,'ready')
 assert.deepEqual(s.sent,[])
 assert.deepEqual(s.agentRuns,[])
 assert.equal(s.drafts.ship,undefined)
 const req={kind:'mail',action:'send',account:'work',mailId:m.id,version:inspect(s,'work','mail').version,item:{id:'reply',account:'work',text:check().reply}}
 assert.ok(execute(s,req))
 assert.equal(mailGroup(s,m,'desk'),'Waiting on others')
 assert.ok(!keys().includes('mail-ship'))
 assert.equal(s.agentRuns[0].agent,'office')
 assert.equal(keys().length,original.length-1)
})

test('a release watch respects device access, reassignment, stopped checks and outages',()=>{
 const s=seed('split')
 watchRelease(s,'phone')
 s.live.vps=false
 assert.equal(releaseState(s,'phone').watching,false)
 assert.equal(finishRelease(s),false)
 assert.ok(attention(s,'desk').some(r=>r.route?.kind==='cal'))
 s.live.vps=true
 assert.equal(releaseState(s,'phone').watching,true)
 s.grants.vps.tasks=false
 assert.equal(releaseState(s,'phone'),null)
 assert.equal(releaseState(s,'desk').watching,false)
 assert.ok(!attention(s,'phone').some(i=>i.task?.host==='vps'))
 assert.ok(availableMail(s).some(m=>m.id==='ship'))
 s.grants.vps.tasks=true
 bind(s,'work',{mail:'reader'})
 assert.equal(releaseState(s,'desk').watching,false)
 watchRelease(s,'desk')
 unbind(s,'work','mail')
 assert.equal(s.release.watch,null)
 updateTask(s,'api',{status:'waiting'})
 assert.equal(finishRelease(s),false)
 assert.deepEqual(s.sent,[])
})

test('device impact tracks the chosen MCP hosts, visible sessions and scheduled briefs',()=>{
 const s=seed('split')
 const info=()=>dependencies(s,'vps','phone')
 assert.deepEqual(info().feeds.map(f=>f.kind),['cal'])
 assert.equal(info().active.length,2)
 assert.equal(info().routines.length,1)
 bind(s,'work',{mail:'reader'})
 assert.equal(info().feeds.length,2)
 s.grants.vps.tasks=false
 assert.equal(info().sessions.length,0)
 assert.equal(info().routines.length,0)
 assert.equal(info().feeds.length,2)
 assert.equal(routeText('What pauses if TSOL goes offline?').intent,'impact')
 assert.equal(routeText('Can we ship on Friday?').intent,'release')
})

test('a reviewed calendar invitation resolves the matching inbox request exactly once',()=>{
 const s=seed()
 const m=availableMail(s).find(m=>m.id==='launch')
 const item={...scheduleDefaults(m),id:'invite',invited:true}
 const request={account:'work',kind:'cal',action:'create',version:inspect(s,'work','cal').version,item}
 assert.equal(mailGroup(s,m,'desk'),'Your turn')
 assert.ok(execute(s,request))
 assert.ok(!execute(s,request))
 assert.equal(mailGroup(s,m,'phone'),'Waiting on others')
 assert.ok(!attention(s,'desk').some(r=>r.mail?.id==='launch'))
 assert.equal(s.agentRuns[0].agent,'office')
})

test('the sidebar and phone bar avoid duplicate terminal destinations',()=>{
 assert.deepEqual(primaryPages(false).map(([id])=>id),['today','tasks','inbox','meetings','devices'])
 assert.deepEqual(primaryPages(true).map(([id])=>id),['today','tasks','inbox','meetings'])
})

test('one verified profile can run four tools without touching terminal sessions',()=>{
 for(const id of ['office','planner']){
  const s=seed('setup')
  const sessions=structuredClone(s.sessions)
  assert.deepEqual(accountAgents(s,'work').map(a=>a.id),['office','planner'])
  assert.deepEqual(agentView(s).inbox,[])
  assert.equal(bind(s,'work',{mail:id,slack:id,jira:id,cal:id}),true)
  const view=agentView(s)
  assert.ok(view.events.length&&view.events.every(e=>e.via===id))
  assert.deepEqual([...new Set(view.inbox.map(m=>m.kind||'mail'))],['mail','slack','jira'])
  assert.deepEqual(view.inbox.slice(0,4).map(m=>m.id),['ship','launch','chat-launch','bug-218'])
  assert.ok(view.inbox.every(m=>m.account==='work'&&m.via===id))
  for(const [kind,action] of [['slack','post'],['jira','comment']]){
   const m=view.inbox.find(m=>m.kind===kind)
   const item={account:'work',id:'update',text:'Thanks',channel:m.channel}
   const request={account:'work',kind,version:inspect(s,'work',kind).version,action,item,mailId:m.id}
   assert.equal(execute(s,{...request,mailId:'ship'}),false)
   assert.equal(execute(s,{...request,item:{...item,channel:'elsewhere'}}),false)
   assert.equal(execute(s,{...request,action:'send'}),false)
   assert.equal(execute(s,request),true)
   assert.equal(s.agentRuns[0].agent,id)
   assert.equal(s.agentRuns[0].thread,m.id)
   assert.equal(mailGroup(s,m,'phone'),'Waiting on others')
   unbind(s,'work',kind)
   assert.equal(execute(s,request),false)
   assert.ok(!agentView(s).inbox.some(t=>t.id===m.id))
  }
  assert.deepEqual(s.sessions,sessions)
  assert.equal(s.sent.length,0)
  assert.ok(briefReady(s,'work'))
 }
 assert.equal(routeText('Show my Slack messages').source,'slack')
 assert.equal(routeText('What needs attention in Jira?').source,'jira')
 assert.equal(routeText('Use one agent for email, Slack, Jira and calendar').feature,'both')
})

test('partial assignment, an offline host or a review for another profile never reroutes writes',()=>{
 const s=seed()
 const versions=structuredClone(s.bindings.work)
 assert.equal(bind(s,'personal',{slack:'office'}),false)
 assert.equal(bind(s,'work',{cal:'planner',jira:'reader'}),false)
 assert.deepEqual(s.bindings.work,versions)
 assert.ok(bind(s,'work',{jira:'planner'}))
 assert.equal(canAct(s,'work','jira','comment',versions.jira.version),false)
 s.live.pc=false
 assert.deepEqual(agentView(s).inbox.map(m=>m.kind),['jira'])
 assert.equal(appointments(s).length,0)
})

test('a pinned folder starts the requested local or remote session and honors phone control',()=>{
 const s=seed()
 assert.equal(folderKey(defaults[0]),folderKey({host:'pc',folder:'D:/Projects/STOREFRONT/'}))
 assert.equal(fullPath('vps','/srv/billing'),'/srv/billing')
 const pc=openProject(s,defaults[0],'shell','desk','one')
 assert.deepEqual([pc.mode,pc.tabs[0].type,pc.tabs[0].cwd],['group','PowerShell','storefront'])
 const vps=openProject(s,defaults[1],'Claude Code','phone','two')
 assert.deepEqual(vps.tabs.map(p=>p.type),['Claude Code','zsh'])
 assert.equal(vps.owner,'phone')
 const tree=projectTree(defaults,s.sessions,'vps')
 assert.deepEqual(tree[0].sessions.map(x=>x.id),['two','api'])
 assert.equal(tree[0].pinned,true)
 assert.ok(tree.every(g=>g.host==='vps'))
 s.grants.vps.terminal=false
 assert.equal(openProject(s,defaults[1],'shell','phone'),null)
 s.live.vps=false
 assert.equal(canLaunch(s,'vps','desk'),false)
 assert.equal(openProject(s,defaults[1],'Codex','desk'),null)
})

test('conversion preserves all tabs, drafts, ports, split and task link, including after a handoff',()=>{
 const s=seed()
 const x=s.sessions.find(y=>y.id==='store')
 const [cli,shell]=x.tabs
 shell.log.push({cmd:'pwd',lines:['storefront']})
 shell.port=3000
 x.split='right'
 x.side=shell.id
 s.drafts['desk:store:root']='unfinished'
 assert.equal(convertSession(s,x.id,'phone','group'),false)
 assert.ok(convertSession(s,x.id,'desk','group'))
 assert.deepEqual(x.tabs,[shell,cli])
 assert.equal(agentPane(x),cli)
 assert.equal(x.taskId,'export')
 assert.equal(x.split,'right')
 assert.equal(x.side,cli.id)
 x.owner='phone'
 assert.ok(convertSession(s,x.id,'phone','agent'))
 assert.deepEqual(x.tabs,[cli,shell])
 assert.equal(x.side,shell.id)
 assert.equal(x.owner,'phone')
 assert.equal(x.tabs[1].port,3000)
 assert.equal(s.drafts['desk:store:root'],'unfinished')
 const local=s.sessions.find(y=>y.id==='shell')
 const root=local.tabs[0]
 assert.ok(convertSession(s,'shell','desk','agent','Claude Code'))
 assert.equal(local.tabs[1],root)
 assert.equal(agentPane(local).type,'Claude Code')
 assert.ok(convertSession(s,'shell','desk','group'))
 assert.ok(convertSession(s,'shell','desk','agent'))
 assert.equal(local.tabs.length,2)
 assert.equal(local.tabs[1],root)
})

test('calendar choices are independent and pinned folders survive reopening the preview',()=>{
 const old=Object.getOwnPropertyDescriptor(globalThis,'localStorage')
 const prefs=new Map()
 Object.defineProperty(globalThis,'localStorage',{configurable:true,value:{getItem:k=>prefs.get(k),setItem:(k,v)=>prefs.set(k,v)}})
 try{
  assert.equal(calendarPreference('desk'),'week')
  assert.equal(calendarPreference('phone'),'agenda')
  savePreference('calendar.desk','agenda')
  savePreference('calendar.phone','week')
  assert.equal(calendarPreference('desk'),'agenda')
  assert.equal(calendarPreference('phone'),'week')
  savePreference('projects',[defaults[1]])
  assert.deepEqual(loadPins(),[defaults[1]])
  savePreference('projects',[{}])
  assert.deepEqual(loadPins(),defaults)
 }finally{
  if(old)Object.defineProperty(globalThis,'localStorage',old)
  else delete globalThis.localStorage
 }
})

test('only the input owner can add output to the master prompt and it stays a draft',()=>{
 const s=seed()
 const x=s.sessions.find(y=>y.id==='store')
 x.tabs[1].log.push({cmd:'cargo test',lines:['18 passed']})
 s.drafts['desk:store:root']='Please check this.'
 assert.equal(prepareOutput(s,'store','shell','phone'),false)
 assert.ok(prepareOutput(s,'store','shell','desk'))
 assert.match(s.drafts['desk:store:root'],/^Please check this.*cargo test.*18 passed/)
 assert.deepEqual(agentPane(x).log,[])
 assert.ok(convertSession(s,'store','desk','group'))
 assert.equal(prepareOutput(s,'store','shell','desk'),false)
})

test('one disconnected Work profile creates one warning for all its tools',()=>{
 const s=seed()
 s.live.pc=false
 const work=attention(s,'desk').filter(row=>row.route?.account==='work')
 assert.equal(work.length,1)
 assert.deepEqual(work[0].route.kinds,['mail','slack','jira','cal'])
 assert.deepEqual(agentView(s).inbox,[])
})
