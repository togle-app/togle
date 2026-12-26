import {conversation,geniAccess,postToGeni,selectAssistant} from './host-geni.js'
import {canMessage,deliverMessages,deliveryProblem,eligible,leaders,linkedAgents,manageTeam,previewMessages,readTeam,saveTeam,sessionById,sessionView,taskTarget,updateSessionView,visibleTurns} from './coordination.js'
import {threadRef,validThread,findThread,postThread,prepareBrief} from './mcp.js'
import {setMeetingAI} from './live.js'
import {sections,findSections} from './preferences.js'
import {startMeeting,elapsed,pauseMeeting,finishMeeting} from './live.js'
import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,agentPane,profilesFor,newPane,newSession,taskGroup,canWrite,linkTask,unlinkTask,prepareOutput,primaryPages,appointments,availableMail,conflict,times,visible,updateTask,scheduleDefaults} from './model.js'
import {accountAgents,agentView,bind,briefReady,candidates,canAct,execute,inspect,repair,unbind} from './mcp.js'
import {attention,dependencies,releaseState,watchRelease,finishRelease,mailGroup} from './attention.js'
import {calendarPreference,defaults,folderKey,fullPath,loadPins,openProject,projectTree,savePreference,sidebar,sidebarPreference,sidebarWidth} from './projects.js'
import {routeText} from './intents.js'
import {advanceGoal,canLinkRecap,controlGoal,goalProblem,goalProfiles,goalTask,goalVisible,isReleaseRequest,linkRecap,releasePrompt,startGoal,stepAvailable} from './goals.js'
import {outdatedDraft,refreshReply,replyGate,setReplyDraft} from './release-drafts.js'
import {taskStatus} from './goal-access.js'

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

test('terminal permissions apply immediately to each host and leave inbox and history intact',()=>{
 const s=seed()
 const original=availableMail(s).map(m=>m.id)
 const store=s.sessions.find(x=>x.id==='store')
 store.tabs[0].log.push({cmd:'pwd',lines:['storefront']})
 for(const device of ['desk','phone'])assert.ok(canWrite(s,'pc',device))
 s.grants.pc.terminal=false
 assert.ok(visible(s,'phone','pc'))
 assert.equal(canWrite(s,'pc','phone'),false)
 assert.ok(canWrite(s,'pc','desk'))
 assert.ok(canWrite(s,'vps','phone'))
 s.grants.pc.terminal=true
 s.grants.pc.tasks=false
 assert.equal(visible(s,'phone','pc'),false)
 assert.equal(canWrite(s,'pc','phone'),false)
 assert.ok(visible(s,'desk','pc'))
 s.live.phone=false
 assert.equal(canWrite(s,'vps','phone'),false)
 s.live.phone=true
 s.live.vps=false
 for(const device of ['desk','phone'])assert.equal(canWrite(s,'vps',device),false)
 assert.equal(store.tabs[0].log.length,1)
 assert.deepEqual(availableMail(s).map(m=>m.id),original)
})

test('task updates retain the exact host session and surface fresh activity',()=>{
 const s=seed('daily')
 const count=s.sessions.length
 const task={id:'a',host:'vps',account:'work',title:'Prepare review',status:'todo'}
 const group=newSession('session-a',task.title,'vps','Codex','work','storefront')
 assert.ok(linkTask(s,'desk',{taskId:task.id,groupId:group.id,createTask:task,createGroup:group,profile:'work-codex-remote'}))
 const x=taskGroup(s,s.tasks[0])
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
 assert.equal(routeText('What pauses if Remote PC goes offline?').intent,'impact')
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

test('a folder starts a single shell or agent on its host without creating a task',()=>{
 const s=seed()
 const count=s.tasks.length
 assert.equal(folderKey(defaults[0]),folderKey({host:'pc',folder:'D:/Projects/STOREFRONT/'}))
 assert.equal(fullPath('vps','/srv/billing'),'/srv/billing')
 const pc=openProject(s,defaults[0],{title:' Local test '},'desk','one')
 assert.deepEqual([pc.title,pc.tabs[0].cwd,pc.taskId],['Local test','storefront',undefined])
 assert.deepEqual(pc.tabs.map(p=>p.type),['PowerShell'])
 const request={title:'Review checklist',profile:'work-claude'}
 const vps=openProject(s,defaults[1],request,'phone','two')
 assert.deepEqual(vps.tabs.map(p=>p.type),['Claude Code'])
 assert.equal(agentPane(vps).profile,request.profile)
 assert.equal(vps.taskId,undefined)
 assert.equal(s.tasks.length,count)
 const tree=projectTree(defaults,s.sessions,'vps')
 assert.deepEqual(tree[0].sessions.map(x=>x.id),['two','api'])
 assert.equal(tree[0].pinned,true)
 assert.ok(tree.every(g=>g.host==='vps'))
 assert.equal(openProject(s,defaults[0],request,'desk'),null)
 assert.equal(openProject(s,defaults[1],{title:' '},'desk'),null)
 assert.equal(openProject(s,defaults[1],request,'desk','one'),null)
 s.grants.vps.terminal=false
 assert.equal(openProject(s,defaults[1],request,'phone'),null)
 s.live.vps=false
 assert.equal(openProject(s,defaults[1],request,'desk'),null)
})

test('linking a shell needs a master and preserves all existing tabs, state and drafts',()=>{
 const s=seed()
 const x=s.sessions.find(y=>y.id==='shell')
 const task=s.tasks.find(t=>t.id==='plan')
 const root=x.tabs[0]
 root.log.push({cmd:'pwd',lines:['experiments']})
 root.history.push('pwd')
 root.port=3000
 x.tabs.push(newPane('extra','PowerShell','experiments'))
 x.split='right'
 x.side='extra'
 s.drafts['desk:shell:root']='unfinished'
 const tabs=structuredClone(x.tabs)
 const bind={taskId:task.id,groupId:x.id}
 for(const profile of [undefined,'work-codex','personal-codex-remote'])assert.equal(linkTask(s,'phone',{...bind,profile}),false)
 bind.profile='personal-claude'
 s.grants.pc.terminal=false
 assert.equal(linkTask(s,'phone',bind),false)
 s.grants.pc.terminal=true
 assert.deepEqual(x.tabs,tabs)
 assert.ok(linkTask(s,'phone',bind))
 assert.equal(taskGroup(s,task),x)
 assert.equal(x.tabs[0].profile,bind.profile)
 assert.equal(x.tabs[1],root)
 assert.deepEqual(x.tabs.slice(1),tabs)
 assert.equal(x.split,'right')
 assert.equal(s.drafts['desk:shell:root'],'unfinished')
 assert.equal(unlinkTask(s,'desk',x.id,'review'),false)
 task.status='working'
 assert.equal(unlinkTask(s,'desk',x.id,task.id),false)
 task.status='ready'
 assert.ok(unlinkTask(s,'desk',x.id,task.id))
 assert.equal(taskGroup(s,task),null)
 assert.equal(x.taskId,undefined)
 assert.ok(linkTask(s,'phone',bind))
 assert.equal(x.tabs.length,3)
})

test('the existing agent alone becomes the master of a compatible task',()=>{
 const s=seed()
 for(const t of s.tasks.filter(t=>t.agent)){
  const x=taskGroup(s,t)
  assert.equal(agentPane(x),x.tabs[0])
  assert.ok(x.tabs[0].profile)
 }
 const x=openProject(s,defaults[0],{title:'Review',profile:'local-claude'},'desk','new')
 const cli=agentPane(x)
 const request={groupId:x.id,taskId:'checkout'}
 for(const taskId of ['review','plan','archive','notes'])assert.equal(linkTask(s,'desk',{...request,taskId}),false)
 assert.equal(linkTask(s,'desk',{...request,profile:'work-codex'}),false)
 s.live.pc=false
 assert.equal(linkTask(s,'desk',request),false)
 s.live.pc=true
 assert.ok(linkTask(s,'desk',request))
 assert.equal(x.tabs.length,1)
 assert.equal(x.tabs[0],cli)
 assert.equal(linkTask(s,'desk',request),false)
 assert.equal(unlinkTask(s,'desk',x.id,'export'),false)
 s.grants.pc.terminal=false
 assert.equal(unlinkTask(s,'phone',x.id,'checkout'),false)
 assert.ok(unlinkTask(s,'desk',x.id,'checkout'))
 assert.equal(agentPane(x),cli)
 assert.equal(x.taskId,undefined)
})

test('the sidebar snaps to icons and leaves room for the workspace',()=>{
 assert.equal(sidebarWidth(100),sidebar.icons)
 assert.equal(sidebarWidth(160),sidebar.min)
 assert.equal(sidebarWidth(312.3),312)
 assert.equal(sidebarWidth(312,245),245)
 assert.equal(sidebarWidth(312,180),sidebar.icons)
 assert.equal(sidebarWidth(1000),sidebar.max)
})

test('the sidebar width, independent calendar choices and pinned folders survive reopening the preview',()=>{
 const old=Object.getOwnPropertyDescriptor(globalThis,'localStorage')
 const prefs=new Map()
 Object.defineProperty(globalThis,'localStorage',{configurable:true,value:{getItem:k=>prefs.get(k),setItem:(k,v)=>prefs.set(k,v)}})
 try{
  assert.equal(sidebarPreference(),null)
  savePreference('sidebar',319)
  assert.equal(sidebarPreference(),319)
  savePreference('sidebar',sidebar.icons)
  assert.equal(sidebarPreference(),sidebar.icons)
  savePreference('sidebar',-1)
  assert.equal(sidebarPreference(),null)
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

test('each permitted device can put output in its own unsent agent draft',()=>{
 const s=seed()
 const x=s.sessions.find(y=>y.id==='store')
 x.tabs.push(newPane('shell','PowerShell',x.project))
 x.tabs[1].log.push({cmd:'cargo test',lines:['18 passed']})
 s.drafts['desk:store:root']='Please check this.'
 s.grants.pc.terminal=false
 assert.equal(prepareOutput(s,'store','shell','phone'),false)
 assert.ok(prepareOutput(s,'store','shell','desk'))
 assert.match(s.drafts['desk:store:root'],/^Please check this.*cargo test.*18 passed/)
 s.grants.pc.terminal=true
 assert.ok(prepareOutput(s,'store','shell','phone'))
 assert.doesNotMatch(s.drafts['phone:store:root'],/Please check this/)
 assert.deepEqual(agentPane(x).log,[])
})

test('one disconnected Work profile creates one warning for all its tools',()=>{
 const s=seed()
 s.live.pc=false
 const work=attention(s,'desk').filter(row=>row.route?.account==='work')
 assert.equal(work.length,1)
 assert.deepEqual(work[0].route.kinds,['mail','slack','jira','cal'])
 assert.deepEqual(agentView(s).inbox,[])
})

test('settings search resolves each control to one section',()=>{
 assert.equal(new Set(sections.map(s=>s.id)).size,sections.length)
 for(const [q,id] of [['Microphone','voice'],['terminal input','devices'],['agent profile','profiles'],['Slack','accounts'],['text size','terminal'],['hotkey','keys']]){
  assert.deepEqual(findSections(q).map(s=>s.id),[id])
 }
 assert.equal(findSections('no such setting').length,0)
})

test('a default profile is scoped to its account and computer and only affects new launches',()=>{
 const s=seed()
 s.prefs.shared.preferred['pc:work']='local-claude'
 assert.equal(profilesFor('pc','work',s)[0].id,'local-claude')
 assert.equal(profilesFor('pc','personal',s)[0].id,'personal-claude')
 assert.equal(profilesFor('vps','work',s)[0].id,'work-claude')
 const group=openProject(s,defaults[0],{title:'Design',profile:'local-claude'},'desk','design')
 s.profiles.find(p=>p.id==='local-claude').hidden=true
 assert.equal(profilesFor('pc','work',s)[0].id,'work-codex')
 assert.equal(openProject(s,defaults[0],{title:'Another',profile:'local-claude'},'desk'),null)
 assert.ok(linkTask(s,'desk',{taskId:'checkout',groupId:group.id}))
 assert.equal(agentPane(group).profile,'local-claude')
 assert.equal(agentPane(taskGroup(s,s.tasks.find(t=>t.id==='export'))).profile,'work-codex')
})

test('a phone can use the same computer conversation, never a separate phone assistant',()=>{
 const s=seed()
 assert.deepEqual(Object.keys(s.assistants),['pc','vps'])
 const message={id:'one',text:'Show my day'}
 assert.ok(postToGeni(s,'desk','pc',message))
 assert.deepEqual(conversation(s,'phone'),[message])
 const answer={id:'two',text:'What needs my attention?'}
 assert.ok(postToGeni(s,'phone','pc',answer))
 assert.deepEqual(conversation(s,'desk'),[message,answer])
 assert.equal(postToGeni(s,'phone','pc',answer),false)
 s.prefs.phone.geniHost='vps'
 assert.deepEqual(conversation(s,'phone'),[])
 assert.equal(postToGeni(s,'phone','pc',{id:'three',text:'Old request'}),false)
 assert.ok(postToGeni(s,'phone','vps',answer))
 s.live.vps=false
 assert.equal(geniAccess(s,'phone'),'offline')
 assert.equal(postToGeni(s,'phone','vps',message),false)
 assert.deepEqual(conversation(s,'phone'),[])
 s.live.vps=true
 assert.deepEqual(conversation(s,'phone'),[answer])
 s.assistants.vps.phoneAccess=false
 assert.equal(geniAccess(s,'phone'),'denied')
 assert.deepEqual(conversation(s,'phone'),[])
 assert.deepEqual(conversation(s,'desk'),[message,answer])
})

test('Geni on the phone respects revoked project access and shared read-only policy',()=>{
 const s=seed()
 assert.ok(postToGeni(s,'desk','pc',{id:'one',text:'Explain my output',agentId:'api'}))
 assert.equal(conversation(s,'phone').length,1)
 s.grants.vps.tasks=false
 assert.equal(conversation(s,'phone').length,0)
 assert.equal(conversation(s,'desk').length,1)
 const version=inspect(s,'work','mail').version
 assert.ok(canAct(s,'work','mail','send',version))
 s.prefs.shared.worker='Read only'
 assert.equal(canAct(s,'work','mail','send',version),false)
 assert.ok(canAct(s,'work','mail','read',version))
})

test('desktop alone can start, pause and finish live support. Only one recap and follow-up are shared',()=>{
 const s=seed()
 const e=appointments(s)[0]
 assert.equal(startMeeting(s,e,'phone',0),false)
 assert.ok(startMeeting(s,e,'desk',0))
 assert.equal(startMeeting(s,e,'desk',10),false)
 assert.equal(pauseMeeting(s,'phone',2000),false)
 assert.ok(pauseMeeting(s,'desk',5000))
 assert.equal(elapsed(s.call,9000),5)
 assert.ok(pauseMeeting(s,'desk',10000))
 assert.equal(elapsed(s.call,30000),25)
 s.call.questions.push({text:'Private question'})
 s.localNotes['desk-'+e.id]='Private notes'
 s.call.draft='Private draft'
 assert.equal(finishMeeting(s,'phone',30000),false)
 assert.ok(finishMeeting(s,'desk',30000))
 assert.equal(finishMeeting(s,'desk',31000),false)
 assert.equal(s.recaps[e.id].seconds,25)
 assert.doesNotMatch(JSON.stringify(s.recaps[e.id]),/Private/)
 assert.equal(s.suggestions.filter(t=>t.meeting===e.id).length,1)
 assert.deepEqual(conversation(s,'phone'),[])
 assert.equal(startMeeting(s,e,'desk',32000),false)
})

function proposedGoal(s,release=true){
 const check=releaseState(s,'desk')
 return {id:'preview',title:release?releasePrompt:'Improve checkout search',release,owner:'pc',
  host:'pc',account:'work',project:'storefront',writer:'local-claude',reviewer:'work-codex',
  session:check.session.id,version:check.version,route:inspect(s,'work','mail').version}
}

test('Geni routes explicit handoffs without attaching unrelated work to Maya',()=>{
 const request='Have Claude Code fix the CSV export, have Codex review it, then draft Maya an update.'
 assert.equal(routeText(request).intent,'goal')
 assert.equal(routeText('Plan the Friday release').intent,'goal')
 assert.equal(routeText('Is Codex working on the review?').intent,'work')
 assert.equal(routeText('/goal improve store search').intent,'goal')
 assert.equal(isReleaseRequest(request),true)
 assert.equal(isReleaseRequest('Build a CSV export for the admin panel'),false)
 assert.equal(isReleaseRequest('Fix the blank welcome page by Friday'),false)
 assert.equal(isReleaseRequest('Add Maya to the schedule'),false)
 const options=profilesFor('pc','work',seed())
 assert.deepEqual(goalProfiles(options,request),{writer:'local-claude',reviewer:'work-codex'})
 assert.deepEqual(goalProfiles(options,'Let Codex build search then Antigravity review it'),{writer:'work-codex',reviewer:'local-antigravity'})
 assert.deepEqual(goalProfiles(options,'Fix the login and have Claude review'),{writer:'work-codex',reviewer:'local-claude'})
})

test('repair runs one implementation, one review and one staging check before human approval',()=>{
 const s=seed('failed'),p=proposedGoal(s)
 const requests=()=>attention(s,'desk').map(r=>r.key).filter(k=>['task-api','mail-ship'].includes(k))
 assert.deepEqual(requests(),['mail-ship'])
 assert.equal(watchRelease(s,'desk'),false)
 assert.ok(startGoal(s,p,'desk'))
 const g=s.goals[0]
 assert.equal(startGoal(s,{...p,id:'another'},'phone'),false)
 assert.deepEqual(requests(),[])
 const first=goalTask(s,g)
 assert.equal(agentPane(taskGroup(s,first)).profile,p.writer)
 assert.equal(advanceGoal(s,g.id,'review'),false)
 assert.ok(advanceGoal(s,g.id,'implement'))
 assert.equal(advanceGoal(s,g.id,'implement'),false)
 assert.equal(first.status,'done')
 assert.match(agentPane(taskGroup(s,first)).log[0].lines.at(-1),/18 local export tests passed/)
 assert.equal(agentPane(taskGroup(s,goalTask(s,g))).profile,p.reviewer)
 assert.equal(s.release.watch,null)
 assert.ok(advanceGoal(s,g.id,'review'))
 assert.equal(s.tasks.filter(t=>t.goalId===g.id).length,2)
 assert.equal(releaseState(s,'phone').watching,true)
 assert.notEqual(s.release.version,p.version)
 assert.notEqual(s.release.revision,'3bf18a2')
 assert.ok(finishRelease(s))
 assert.deepEqual(requests(),['mail-ship'])
 assert.equal(advanceGoal(s,g.id,'review'),false)
 assert.match(releaseState(s,'desk').reply,/All 48/)
 assert.deepEqual(s.sent,[])
 assert.deepEqual(s.agentRuns,[])
})

test('unlinked goals work without email and end with just one review on either device',()=>{
 const s=seed('setup'),p=proposedGoal(s,false)
 assert.ok(startGoal(s,p,'phone'))
 const g=s.goals[0]
 assert.ok(advanceGoal(s,p.id,'implement'))
 assert.equal(controlGoal(s,p.id,'phone','finish'),false)
 assert.ok(advanceGoal(s,p.id,'review'))
 const result=goalTask(s,g,'review')
 assert.equal(g.phase,'ready')
 for(const screen of ['phone','desk'])assert.equal(attention(s,screen).filter(r=>r.task?.goalId===g.id).length,1)
 assert.ok(controlGoal(s,p.id,'desk','finish'))
 assert.equal(result.status,'done')
 assert.equal(g.phase,'done')
 assert.equal(controlGoal(s,p.id,'phone','finish'),false)
 assert.equal(s.release.watch,null)
})

test('each agent receives only its own approved instructions even if the editor changes later',()=>{
 const s=seed(),p=proposedGoal(s,false)
 p.instructions={implement:'Prepare a change.',review:'  '}
 assert.equal(startGoal(s,p,'desk'),false)
 p.instructions.review='Inspect the local change.'
 assert.ok(startGoal(s,p,'desk'))
 p.instructions.review='A later edit'
 const g=s.goals[0]
 assert.equal(goalTask(s,g).prompt,'Prepare a change.')
 assert.ok(advanceGoal(s,p.id,'implement'))
 assert.equal(goalTask(s,g).prompt,'Inspect the local change.')
 assert.equal(agentPane(taskGroup(s,goalTask(s,g))).log[0].cmd,'Inspect the local change.')
})

test('invalid plans never create a task, session or outbound action',()=>{
 const s=seed('failed'),p=proposedGoal(s),before=structuredClone(s)
 for(const edit of [{reviewer:p.writer},{title:' '},{project:'other'},{account:'personal'},{route:'old'},{version:-1},{writer:'absent'},{host:'vps'},{owner:'vps'}]){
  assert.ok(goalProblem(s,{...p,...edit},'phone'))
  assert.equal(startGoal(s,{...p,...edit},'phone'),false)
 }
 assert.deepEqual(s,before)
 s.prefs.shared.worker='Read only'
 assert.equal(startGoal(s,p,'desk'),false)
})

test('a paused or stopped goal ignores pending handoffs and leaves unrelated terminal output intact',()=>{
 const s=seed(),p=proposedGoal(s,false)
 assert.ok(startGoal(s,p,'desk'))
 const g=s.goals[0],task=goalTask(s,g)
 const pane=agentPane(taskGroup(s,task))
 pane.log=[{cmd:'status',lines:['other output']}]
 assert.ok(controlGoal(s,p.id,'phone','pause'))
 assert.equal(taskStatus(s,task),'paused')
 assert.equal(advanceGoal(s,p.id,'implement'),false)
 assert.ok(controlGoal(s,p.id,'desk','resume'))
 assert.equal(taskStatus(s,task),'working')
 s.live.pc=false
 assert.equal(taskStatus(s,task),'offline')
 s.live.pc=true
 assert.ok(advanceGoal(s,p.id,'implement'))
 assert.deepEqual(pane.log[0].lines,['other output'])
 assert.ok(controlGoal(s,p.id,'phone','stop'))
 assert.equal(advanceGoal(s,p.id,'review'),false)
 assert.equal(controlGoal(s,p.id,'desk','resume'),false)
 assert.equal(goalTask(s,g,'review').status,'todo')
 assert.equal(s.release.watch,null)
})

test('handoffs stop when the phone loses access, a session changes or a tool is reassigned',()=>{
 const s=seed('failed'),p=proposedGoal(s)
 assert.ok(startGoal(s,p,'phone'))
 const g=s.goals[0]
 s.grants.pc.tasks=false
 assert.equal(goalVisible(s,g,'phone'),false)
 assert.equal(stepAvailable(s,g),false)
 s.grants.pc.tasks=true
 s.live.vps=false
 assert.equal(advanceGoal(s,p.id,'implement'),false)
 s.live.vps=true
 assert.ok(advanceGoal(s,p.id,'implement'))
 for(const change of [
  d=>{d.grants.vps.terminal=false},
  d=>{d.assistants.pc.phoneAccess=false},
  d=>{d.prefs.shared.worker='Read only'},
  d=>{d.profiles.find(p=>p.id===g.reviewer).hidden=true},
  d=>{taskGroup(d,goalTask(d,g,'implement')).project='other'},
  d=>{bind(d,'work',{mail:'reader'})},
  d=>{updateTask(d,'api',{job:'manual'})}
 ]){
  const changed=structuredClone(s)
  change(changed)
  assert.equal(advanceGoal(changed,p.id,'review'),false)
  assert.equal(releaseState(changed,'desk').coordinating,false)
  assert.equal(changed.release.failed,true)
  assert.equal(changed.release.watch,null)
 }
})

test('manual staging checks need terminal access and can finish independently of Geni',()=>{
 const s=seed()
 s.grants.vps.terminal=false
 assert.equal(finishRelease(s,'phone'),false)
 assert.ok(finishRelease(s,'desk'))
 assert.equal(releaseState(s,'phone').complete,true)
 assert.equal(finishRelease(seed('failed'),'desk'),false)
})

test('a background check needs a live watch on the approved Geni computer',()=>{
 const s=seed()
 assert.equal(finishRelease(s),false)
 assert.ok(watchRelease(s,'phone'))
 s.assistants.pc.phoneAccess=false
 assert.equal(finishRelease(s),false)
 s.assistants.pc.phoneAccess=true
 s.prefs.phone.geniHost='vps'
 assert.equal(finishRelease(s),false)
 s.prefs.phone.geniHost='pc'
 assert.ok(finishRelease(s))
})

test('a reopened draft retains its evidence and refresh preserves the salutation and postscript',()=>{
 const s=seed(),old=releaseState(s,'desk')
 setReplyDraft(s,'ship',old.reply,old.version)
 const edited=old.reply.replace('Hi Maya','Hello Maya')+'\n\nSee you at 3!'
 setReplyDraft(s,'ship',edited)
 assert.ok(watchRelease(s,'desk'))
 s.live.vps=false
 assert.ok(replyGate(s,releaseState(s,'desk'),edited,old.version,false).blocked)
 s.live.vps=true
 assert.ok(finishRelease(s))
 const latest=releaseState(s,'phone')
 assert.ok(replyGate(s,latest,edited,old.version,true).blocked)
 assert.ok(replyGate(s,latest,edited,latest.version,false).blocked)
 assert.equal(replyGate(s,latest,edited,latest.version,true).blocked,false)
 const preview=refreshReply(s,latest,edited)
 assert.ok(preview.exact)
 assert.equal(preview.text,latest.reply.replace('Hi Maya','Hello Maya')+'\n\nSee you at 3!')
 assert.equal(s.drafts.ship,edited)
 assert.ok(outdatedDraft(s,latest,edited))
 assert.equal(refreshReply(s,latest,'Completely rewritten').exact,false)
 setReplyDraft(s,'ship',preview.text,latest.version)
 assert.equal(outdatedDraft(s,latest,s.drafts.ship),false)
 setReplyDraft(s,'ship','')
 assert.equal(s.release.draftVersion,undefined)
 assert.equal(s.release.draftBase,undefined)
})

test('a meeting follow-up links once to the current release task and shares no private notes',()=>{
 const s=seed(),e=appointments(s).find(e=>e.id==='standup')
 const count=s.tasks.length
 assert.ok(startMeeting(s,e,'desk',0))
 s.localNotes['desk-'+e.id]='Private'
 assert.ok(finishMeeting(s,'desk',26000))
 s.grants.vps.terminal=false
 assert.equal(canLinkRecap(s,'phone',e.id),false)
 assert.ok(linkRecap(s,'desk',e.id))
 assert.equal(linkRecap(s,'desk',e.id),false)
 assert.deepEqual(s.release.meetings,[e.id])
 assert.equal(s.applied['recap-'+e.id],'api')
 assert.equal(s.tasks.length,count)
 assert.doesNotMatch(JSON.stringify(s.release),/Private/)
})

const teamPlan=(s,id,options={})=>{
 const current=sessionById(s,id)
 return {id,title:current?.title||'Review release',purpose:'Compare the results.',
  host:current?.host||'pc',project:current?.project||'storefront',account:current?.account||'work',
  profile:agentPane(current)?.profile||'work-codex',existing:!!current,revision:current?.geni?.revision||0,members:['store','api'],...options}
}

test('Geni views keep their tabs and recipients without changing the workspace or the other device',()=>{
 const desk={page:'inbox',mailId:'ship',scope:'work',mailQuery:'Friday',agentQuery:'review',agentId:'store',paneId:'ordinary',detail:false}
 const phone=structuredClone(desk)
 const update=(id,patch)=>Object.assign(desk,updateSessionView(desk,id,patch))
 update('friday',{terminalOnly:true,coTargets:{friday:'api'}})
 update('friday',view=>({paneId:'shell',lastPane:{[view.agentId]:'shell'}}))
 assert.equal(sessionView(desk,'second').terminalOnly,undefined)
 update('second',{terminalOnly:false,paneId:'root',coTargets:{second:'web'}})
 assert.equal(sessionView(desk,'friday').terminalOnly,true)
 assert.equal(sessionView(desk,'friday').paneId,'shell')
 assert.deepEqual(sessionView(desk,'friday').coTargets,{friday:'api'})
 assert.equal(sessionView(phone,'friday').paneId,undefined)
 assert.equal(sessionView(phone,'friday').coTargets,undefined)
 const {sessionViews,...workspace}=desk
 assert.deepEqual(workspace,phone)
})

test('task navigation follows the visible Geni sessions coordinating each agent',()=>{
 const s=seed()
 const target=(id,device='desk')=>taskTarget(s,device,s.tasks.find(t=>t.id===id))
 assert.equal(target('checkout').action,'add')
 assert.equal(target('notes').action,'agent')
 assert.equal(target('review').action,'agent')
 assert.equal(target('export').action,'geni')
 assert.equal(target('export').session.id,'store')
 assert.deepEqual(target('api').teams.map(x=>x.id),['friday'])
 assert.ok(saveTeam(s,'desk',teamPlan(s,'other',{members:['store']})))
 assert.deepEqual(target('export').teams.map(x=>x.id).sort(),['friday','other'])
 s.assistants.pc.phoneAccess=false
 assert.deepEqual(target('export','phone').teams,[])
 assert.equal(target('export','phone').action,'agent')
 assert.equal(target('api','phone').action,'agent')
 s.grants.vps.tasks=false
 assert.equal(target('api','phone').action,'hidden')
})

test('a Geni session has its own task link independent of the tasks of its linked agents',()=>{
 const s=seed(),lead=sessionById(s,'friday')
 const task=s.tasks.find(t=>t.id==='checkout')
 const memberTasks=()=>linkedAgents(s,'desk',lead).map(x=>x.taskId)
 assert.deepEqual(memberTasks(),['export','api'])
 assert.ok(linkTask(s,'desk',{groupId:lead.id,taskId:task.id,profile:agentPane(lead).profile}))
 assert.equal(taskGroup(s,task),lead)
 assert.deepEqual(taskTarget(s,'phone',task).teams,[lead])
 assert.equal(taskTarget(s,'desk',task).action,'geni')
 s.assistants.pc.phoneAccess=false
 assert.equal(taskTarget(s,'phone',task).action,'hidden')
 assert.ok(unlinkTask(s,'desk',lead.id,task.id))
 assert.equal(taskTarget(s,'desk',task).action,'add')
 assert.equal(lead.taskId,undefined)
 assert.deepEqual(memberTasks(),['export','api'])
})

test('task navigation keeps a converted agent’s task through both role changes',()=>{
 const s=seed(),task=s.tasks.find(t=>t.id==='export')
 assert.ok(saveTeam(s,'desk',teamPlan(s,'store',{members:['web']})))
 assert.deepEqual(taskTarget(s,'desk',task).teams.map(x=>x.id),['store'])
 assert.ok(manageTeam(s,'desk','store','convert'))
 assert.equal(taskTarget(s,'desk',task).action,'agent')
 assert.equal(taskTarget(s,'desk',task).session.id,'store')
})

test('a task started from Today opens the owning plan until it is stopped',()=>{
 const s=seed('setup'),p=proposedGoal(s,false)
 assert.ok(startGoal(s,p,'desk'))
 const goal=s.goals[0],task=goalTask(s,goal)
 assert.equal(taskTarget(s,'desk',task).goal,goal)
 assert.equal(taskTarget(s,'desk',task).action,'plan')
 assert.ok(controlGoal(s,p.id,'desk','pause'))
 assert.equal(taskTarget(s,'phone',task).action,'plan')
 assert.ok(controlGoal(s,p.id,'desk','stop'))
 assert.equal(taskTarget(s,'desk',task).action,'agent')
})

test('a new Geni session has its own CLI, purpose and conversation on the chosen computer',()=>{
 const s=seed()
 const plan=teamPlan(s,'second',{host:'vps',project:'api-server',profile:'work-claude'})
 assert.ok(saveTeam(s,'phone',plan))
 const x=sessionById(s,'second')
 assert.equal(agentPane(x).profile,'work-claude')
 assert.equal(x.geni.purpose,plan.purpose)
 assert.ok(readTeam(s,'desk',x.id,'Check Remote PC','api'))
 assert.deepEqual(visibleTurns(s,'phone',x)[0].items.map(i=>i.id),['api'])
 assert.equal(sessionById(s,'friday').geni.turns.length,0)
 assert.equal(conversation(s,'desk').length,0)
 assert.equal(saveTeam(s,'phone',plan),false)
})

test('converting an agent preserves the session, panes, task and history through both role changes',()=>{
 const s=seed()
 const store=sessionById(s,'store')
 store.tabs.push(newPane('qa','PowerShell','storefront'))
 agentPane(store).log.push({cmd:'pnpm test',lines:['18 passed']})
 const original=structuredClone(store)
 const plan=teamPlan(s,'store',{title:'Export owner',members:['web']})
 assert.ok(saveTeam(s,'desk',plan))
 assert.equal(store.geni.name,'Export owner')
 assert.deepEqual(sessionById(s,'friday').geni.members,['api'])
 assert.equal(taskGroup(s,s.tasks.find(t=>t.id===store.taskId)),store)
 assert.ok(readTeam(s,'phone',store.id,'Status?'))
 assert.ok(manageTeam(s,'phone','store','convert'))
 const {pastGeni,...rest}=store
 assert.deepEqual(rest,original)
 assert.equal(pastGeni.turns.length,1)
 assert.ok(saveTeam(s,'desk',plan))
 assert.equal(store.geni.turns.length,1)
 assert.equal(visibleTurns(s,'desk',store).length,1)
})

test('linked sessions are explicit and restricted to regular agent sessions in the same account',()=>{
 const s=seed()
 s.sessions.push(newSession('private','Private agent','pc','Codex','personal','experiments'))
 const main=sessionById(s,'friday')
 for(const members of [['private'],['friday'],['shell'],['store','store'],['unknown']]){
  assert.equal(saveTeam(s,'desk',teamPlan(s,'friday',{members})),false)
 }
 assert.equal(saveTeam(s,'desk',teamPlan(s,'other',{members:['friday']})),false)
 assert.equal(saveTeam(s,'desk',teamPlan(s,'second',{profile:'personal-codex'})),false)
 assert.equal(saveTeam(s,'desk',teamPlan(s,'shell')),false)
 assert.deepEqual(eligible(s,'desk',main).map(x=>x.id).sort(),['api','release','store','web'])
 assert.deepEqual(main.geni.members,['store','api'])
 assert.equal(leaders(s,'desk').length,1)
})

test('the phone sees only authorized sessions and cannot erase hidden memberships by saving its visible ones',()=>{
 const s=seed()
 const main=sessionById(s,'friday')
 assert.ok(readTeam(s,'desk',main.id,'Check every computer'))
 assert.ok(readTeam(s,'desk',main.id,'Local result only','store'))
 s.grants.vps.tasks=false
 assert.deepEqual(linkedAgents(s,'phone',main).map(x=>x.id),['store'])
 assert.deepEqual(visibleTurns(s,'phone',main).map(t=>t.text),['Local result only'])
 assert.equal(readTeam(s,'phone',main.id,'Hidden','api'),false)
 assert.ok(saveTeam(s,'phone',teamPlan(s,main.id,{members:['web']})))
 assert.deepEqual(main.geni.members,['web','api'])
 s.assistants.pc.phoneAccess=false
 assert.deepEqual(leaders(s,'phone'),[])
 assert.deepEqual(visibleTurns(s,'phone',main),[])
 assert.equal(saveTeam(s,'phone',teamPlan(s,main.id,{members:['web']})),false)
 assert.equal(previewMessages(s,'phone',main.id,['web']),null)
})

test('each linked agent receives only its reviewed message, once, and keeps the running job',()=>{
 const s=seed()
 const tasks=structuredClone(s.tasks)
 const before=previewMessages(s,'desk','friday',['store','api'])
 assert.notEqual(before.items[0].text,before.items[1].text)
 before.items[0].text='Local comparison'
 before.items[1].text='Check Remote PC exports'
 assert.equal(deliveryProblem(s,'desk',before),'')
 assert.ok(deliverMessages(s,'desk',before))
 assert.equal(deliverMessages(s,'desk',before),false)
 assert.deepEqual(s.tasks,tasks)
 const local=agentPane(sessionById(s,'store')).log
 const remote=agentPane(sessionById(s,'api')).log
 assert.equal(local.length,1)
 assert.equal(remote.length,1)
 assert.match(local[0].cmd,/Local comparison/)
 assert.doesNotMatch(local[0].cmd,/Check Remote PC/)
 assert.match(remote[0].cmd,/Check Remote PC/)
 assert.doesNotMatch(remote[0].cmd,/Local comparison/)
 assert.equal(visibleTurns(s,'phone',sessionById(s,'friday'))[0].items.length,2)
 assert.equal(s.sent.length,0)
})

test('a handoff reviews one result and delivers only the edited text to the chosen session',()=>{
 const s=seed()
 const build=()=>previewMessages(s,'desk','friday',['api'],'','h1','store')
 assert.equal(previewMessages(s,'desk','friday',['api'],'','h0','api'),null)
 assert.equal(previewMessages(s,'desk','friday',['api'],'','h0','web'),null)
 const before=build()
 assert.match(before.items[0].text,/My computer.*18 tests passed/)
 s.tasks.find(t=>t.id==='export').result=['A new result']
 assert.match(deliveryProblem(s,'desk',before),/result changed/)
 assert.equal(deliverMessages(s,'desk',before),false)
 const updated=build()
 updated.items[0].text='Only the approved text'
 assert.ok(deliverMessages(s,'desk',updated))
 const row=agentPane(sessionById(s,'api')).log.at(-1)
 assert.match(row.cmd,/Only the approved text/)
 assert.doesNotMatch(row.cmd,/A new result/)
 assert.equal(agentPane(sessionById(s,'store')).log.length,0)
 const lead=sessionById(s,'friday')
 assert.equal(visibleTurns(s,'desk',lead)[0].from,'store')
 assert.ok(saveTeam(s,'desk',teamPlan(s,'friday',{members:['api']})))
 assert.equal(visibleTurns(s,'desk',lead).length,0)
})

test('source access is checked again for a cross-device handoff',()=>{
 const s=seed()
 const plan=previewMessages(s,'phone','friday',['store'],'','h2','api')
 s.grants.vps.tasks=false
 assert.equal(deliverMessages(s,'phone',plan),false)
 assert.equal(agentPane(sessionById(s,'store')).log.length,0)
})

test('a read-only link can report progress but cannot receive an assignment even in a batch',()=>{
 const s=seed()
 assert.ok(saveTeam(s,'desk',teamPlan(s,'friday',{readOnly:['api']})))
 const lead=sessionById(s,'friday')
 assert.equal(canMessage(s,'desk',lead,sessionById(s,'api')),false)
 assert.equal(canMessage(s,'desk',lead,sessionById(s,'store')),true)
 assert.ok(readTeam(s,'phone','friday','Compare results'))
 assert.equal(lead.geni.turns[0].items.length,2)
 const plan=previewMessages(s,'desk','friday',['store','api'])
 assert.match(deliveryProblem(s,'desk',plan),/reading only/)
 assert.equal(deliverMessages(s,'desk',plan),false)
 assert.equal(agentPane(sessionById(s,'store')).log.length,0)
 assert.ok(deliverMessages(s,'desk',previewMessages(s,'desk','friday',['store'])))
 assert.ok(manageTeam(s,'phone','friday','pause'))
 assert.equal(readTeam(s,'desk','friday','Check'),false)
 assert.ok(manageTeam(s,'desk','friday','resume'))
})

test('a stale review never partially delivers when devices, results or permissions change',()=>{
 for(const mutate of [
  s=>{s.live.vps=false},
  s=>{s.grants.vps.terminal=false},
  s=>{s.grants.vps.tasks=false},
  s=>{s.prefs.shared.signedIn=false},
  s=>{s.assistants.pc.phoneAccess=false},
  s=>{s.prefs.shared.worker='Read only'},
  s=>{s.profiles.find(p=>p.id==='work-codex-remote').hidden=true},
  s=>{sessionById(s,'api').project='elsewhere'},
  s=>{s.tasks.find(t=>t.id==='api').progress='A different result'},
  s=>{manageTeam(s,'desk','friday','pause');manageTeam(s,'desk','friday','resume')},
  s=>{saveTeam(s,'desk',teamPlan(s,'friday',{members:['store']}))},
  s=>{manageTeam(s,'desk','friday','convert')}
 ]){
  const s=seed()
  const plan=previewMessages(s,'phone','friday',['store','api'])
  assert.equal(deliveryProblem(s,'phone',plan),'')
  assert.equal(deliverMessages(s,'desk',plan),false)
  mutate(s)
  assert.equal(deliverMessages(s,'phone',plan),false,String(mutate))
  assert.deepEqual(agentPane(sessionById(s,'store')).log,[])
  assert.deepEqual(agentPane(sessionById(s,'api')).log,[])
 }
})

test('normal chat follows a CLI profile with separate histories and works without a live account',()=>{
 const s=seed()
 assert.ok(setMeetingAI(s,'desk',false))
 assert.ok(postToGeni(s,'desk','pc',{id:'one',text:'Work question'}))
 assert.equal(selectAssistant(s,'pc','work-claude'),false)
 assert.ok(selectAssistant(s,'pc','personal-codex'))
 assert.deepEqual(conversation(s,'desk'),[])
 assert.ok(postToGeni(s,'desk','pc',{id:'two',text:'Private question'}))
 assert.ok(selectAssistant(s,'pc','work-codex'))
 assert.deepEqual(conversation(s,'desk').map(t=>t.text),['Work question'])
 s.profiles.find(p=>p.id==='work-codex').hidden=true
 assert.equal(geniAccess(s,'desk'),'missing')
 assert.deepEqual(conversation(s,'desk'),[])
})

test('reading and manual drafts are quiet, asking or preparing creates a single independent conversation',()=>{
 const s=seed()
 const count=s.sessions.length
 const mail=threadRef(s,'inbox','launch')
 const standup=threadRef(s,'meetings','standup')
 assert.ok(mail&&standup)
 assert.equal(threadRef(s,'agents','launch'),null)
 assert.equal(s.threads.length,0)
 setReplyDraft(s,'launch','I can join.')
 setReplyDraft(s,'launch','I can join at three.')
 assert.equal(s.threads.length,0)
 assert.ok(postThread(s,'phone',mail,{id:'q1',mailId:'launch',account:'work',text:'Ask about the launch'}))
 assert.equal(s.threads.length,1)
 assert.equal(findThread(s,mail).events.length,0)
 assert.ok(prepareBrief(s,'desk','standup'))
 assert.ok(prepareBrief(s,'phone','standup'))
 assert.equal(s.threads.length,2)
 assert.equal(s.briefs.standup,standup.key)
 assert.ok(postThread(s,'desk',standup,{id:'q2',eventId:'standup',account:'work',text:'What is on the agenda?'}))
 assert.deepEqual(findThread(s,mail).turns.map(t=>t.id),['q1'])
 assert.deepEqual(findThread(s,standup).turns.map(t=>t.id),['q2'])
 assert.equal(s.sessions.length,count)
 assert.deepEqual(conversation(s,'desk'),[])
 assert.ok(execute(s,{account:'work',kind:'mail',action:'send',version:inspect(s,'work','mail').version,mailId:'launch',item:{id:'msg',account:'work',text:'Reviewed'}}))
 assert.equal(findThread(s,mail).events.at(-1).action,'sent')
 assert.equal(findThread(s,standup).events.at(-1).action,'prepared')
})

test('source identity, device, CLI and account changes cannot inherit an earlier conversation',()=>{
 const s=seed()
 const ref=threadRef(s,'inbox','ship')
 const entry={id:'one',mailId:'ship',text:'Draft a reply',account:'work'}
 for(const overrides of [{account:'personal'},{mailId:'launch'},{agentId:'store'},{eventId:'standup'}]){
  assert.equal(postThread(s,'desk',ref,{...entry,...overrides}),false)
 }
 assert.equal(s.threads.length,0)
 assert.ok(postThread(s,'desk',ref,entry))
 assert.equal(postThread(s,'desk',ref,entry),false)
 findThread(s,ref).pinned=true
 s.assistants.pc.phoneAccess=false
 assert.equal(validThread(s,'phone',ref),false)
 assert.equal(validThread(s,'desk',ref),true)
 assert.equal(validThread(s,'phone',{...ref,host:'vps'}),false)
 assert.ok(bind(s,'work',{mail:'planner'}))
 assert.equal(validThread(s,'desk',ref),false)
 const second=threadRef(s,'inbox','ship')
 assert.notEqual(ref.key,second.key)
 assert.equal(findThread(s,second),undefined)
 assert.equal(postThread(s,'desk',ref,{...entry,id:'two'}),false)
 assert.ok(postThread(s,'desk',second,{...entry,id:'two'}))
 assert.equal(findThread(s,second).pinned,false)
 s.live.vps=false
 assert.equal(validThread(s,'desk',second),false)
})

test('only live support requires a meeting AI account and its private session survives calendar disconnection',()=>{
 const s=seed()
 const meeting=appointments(s).find(x=>x.id==='standup')
 assert.ok(setMeetingAI(s,'desk',false))
 assert.equal(setMeetingAI(s,'phone',true),false)
 assert.equal(startMeeting(s,meeting,'desk',0),false)
 assert.ok(prepareBrief(s,'desk',meeting.id))
 assert.ok(setMeetingAI(s,'desk',true))
 assert.ok(startMeeting(s,meeting,'desk',100))
 assert.equal(setMeetingAI(s,'desk',false),false)
 s.call.questions.push({text:'Only desktop',reply:'Personal details'})
 s.localNotes['desk-standup']='A private note'
 unbind(s,'work','cal')
 assert.ok(finishMeeting(s,'desk',23000))
 assert.equal(s.meetingHistory.length,1)
 assert.equal(s.meetingHistory[0].questions[0].text,'Only desktop')
 assert.equal(s.meetingHistory[0].provider.name,'OpenAI')
 assert.doesNotMatch(JSON.stringify([s.recaps,s.suggestions,s.threads]),/Only desktop|Personal details|A private note/)
 assert.ok(setMeetingAI(s,'desk',false))
})
