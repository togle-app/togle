import {sampleMeetingAI} from './live.js'
import {assistants} from './host-geni.js'
import {preferences} from './preferences.js'
import {sampleAgents,readFeed,conflict} from './mcp.js'
import {changeMembership,membership,reachesHost} from './access.js'
import {newPlan,serviceReady} from './plans.js'
import {validTaskQuote,taskTextLimit} from './task-chat.js'
export const pages=[['today','Today','sun'],['tasks','Tasks','tasks'],['agents','Sessions','terminal'],['inbox','Inbox','inbox'],['meetings','Calendar','calendar2'],['devices','Devices','both'],['rooms','Teams','hash']]
// Sessions keep their keyboard shortcut and deep links, but live in the device tree.
export function primaryPages(narrow){
 return pages.filter(([id])=>id!=='agents'&&(!narrow||id!=='devices'))
}
export const accounts={
 work:{id:'work',name:'Work',owner:'Alex Morgan',address:'alex@northstar.example',provider:'Microsoft 365',color:'indigo'},
 personal:{id:'personal',name:'Personal',owner:'Alex Morgan',address:'alex.m@example.net',provider:'Google',color:'peach'}
}
export const hosts={
 pc:{name:'My computer',icon:'monitor',os:'Managing computer',path:'D:\\Projects\\',shell:'PowerShell'},
 vps:{name:'Remote PC',icon:'monitor',os:'Linked computer',path:'~/projects/',shell:'zsh'},
 phone:{name:'My phone',icon:'phone',os:'Phone',path:''}
}
// Display names are editable. Only the stable IDs are used to route work.
export const computers=s=>Object.keys(s.devices).filter(id=>s.devices[id].shell)
export const deviceList=s=>[...computers(s),...(s.membership.paired||s.membership.pending?['phone']:[])]
export function deviceNameProblem(s,id,name){
 const value=name.trim()
 if(!value||value.length>36)return 'Enter a device name up to 36 characters.'
 if(deviceList(s).some(key=>key!==id&&s.devices[key].name.toLowerCase()===value.toLowerCase()))return 'Choose a different name so you can tell these devices apart.'
 return ''
}
export function renameDevice(s,device,id,name){
 if(device!=='desk'||!s.devices[id]||deviceNameProblem(s,id,name))return false
 s.devices[id].name=name.trim()
 return true
}
export const people={
 maya:{name:'Maya Chen',email:'maya@northstar.example',tone:'#97e1ce',initial:'MC'},
 leo:{name:'Leo Santos',email:'leo@northstar.example',tone:'#ffbd8c',initial:'LS'},
 sofia:{name:'Sofia Reed',email:'sofia@northstar.example',tone:'#d2b3ff',initial:'SR'},
 avery:{name:'Avery Lin',email:'avery@studio.example',tone:'#f7bbca',initial:'AL'},
 jo:{name:'Jordan Ellis',email:'jo@northstar.example',tone:'#8dcefa',initial:'JE'},
 mina:{name:'Mina Patel',email:'mina@northstar.example',tone:'#e7cf91',initial:'MP'},
 alex:{name:'Alex Morgan',email:'alex@northstar.example',tone:'#a8b5fd',initial:'AM'}
}
export const mail=[
 {id:'ship',who:'maya',account:'work',time:'9:14 AM',subject:'Can we ship on Friday?',preview:'I’m speaking to the customer at 3. How did the release checks go?',body:['Hi Alex,','I’m speaking to the customer at 3 PM. Is the Storefront export ready for Friday, or should I hold off on confirming a date?','Maya'],priority:true,unread:true,taskId:'api',draft:'Hi Maya, I’m checking the release results now. I’ll follow up before your call.',summary:'Maya needs a release update before her 3 PM customer call.'},
 {id:'launch',who:'maya',account:'work',time:'9:12 AM',subject:'Storefront launch review',preview:'Could we get 30 minutes on the calendar tomorrow afternoon?',body:['Hey Alex,','Could we get 30 minutes on the calendar tomorrow afternoon to review the Storefront launch? I’d like to check the CSV fix and agree on a release date.','Can you include Leo from Product, too?','Thanks,','Maya'],priority:true,unread:true,guests:['maya','leo'],draft:'Hi Maya,\n\nTomorrow afternoon works for me. I’ll include Leo and bring the latest CSV test results.\n\nAlex',summary:'Maya needs 30 minutes tomorrow afternoon with you and Leo to check the CSV fix and decide on the launch date.'},
 {id:'csv',who:'leo',account:'work',time:'8:47 AM',subject:'CSV export is off by one day',preview:'The Tokyo report still shows the previous date. Can we fix it before launch?',body:['Hi Alex,','The Tokyo report still shows the previous date when I export to CSV. Berlin and New York look right.','Can we fix it before launch? I can recheck the three reports this afternoon.','Leo'],priority:true,unread:true,taskId:'export',draft:'Thanks for catching this, Leo. I’m checking the Tokyo example against the other two reports and will send the results before launch.',summary:'Leo found the wrong date on the Tokyo report. The linked task has a fix ready for review.'},
 {id:'dinner',who:'avery',account:'personal',time:'8:19 AM',subject:'Dinner on Friday?',preview:'Juniper has a table free at seven. Should I reserve it?',body:['Morning Alex,','Juniper has a table free at seven on Friday. Should I reserve it for the four of us? They have a new vegetarian menu.','Avery'],priority:true,unread:true,draft:'Hi Avery, Friday at seven sounds great. Please count me in!',summary:'Avery is asking whether to reserve a table at Juniper at 7 PM on Friday.'},
 {id:'copy',who:'sofia',account:'work',time:'Yesterday',subject:'Updated onboarding copy',preview:'The new welcome screen is ready for a final look.',body:['Hey Alex,','The new welcome screen is ready for a final look. I kept the first step short and moved the optional setup behind a link.','Let me know if the headline feels right.','Sofia'],draft:'Thanks, Sofia. I’ll check the headline in the latest build and follow up.',summary:'Sofia would like feedback on the new welcome screen headline.'},
 {id:'access',who:'jo',account:'work',time:'Yesterday',subject:'Staging access is ready',preview:'The test team can now reach the staging environment.',body:['Hello Alex,','The test team can now reach the staging environment. The sample storefront is ready for your next review.','Jordan'],draft:'Thanks for getting the team set up, Jordan.',summary:'Jordan has enabled access to staging for the test team.'},
 {id:'metrics',who:'mina',account:'work',time:'Mon',subject:'Weekly product numbers',preview:'Mobile checkout completion improved this week.',body:['Morning,','Mobile checkout completion improved by three points this week. I’ll walk through the report at our check-in.','Mina'],draft:'Thanks, Mina. Could you include the mobile breakdown at our check-in?',summary:'Mina will share the mobile checkout numbers at the next check-in.'}
]
export const defaultTasks=[
 {id:'export',title:'Fix dates in CSV exports',account:'work',host:'pc',agent:'store',status:'ready',time:'2m',link:'csv',prompt:'Use the customer’s local date in exported reports. Check Tokyo, Berlin and New York.',answer:'The fix is ready for review. I changed the export to use the report’s time zone and added a test for each city.',result:['Tokyo, Berlin and New York now match the report.','18 tests passed. No files were published.']},
 {id:'notes',title:'Write the release notes',account:'work',host:'vps',agent:'release',status:'working',time:'6m',prompt:'Turn the Storefront changes into a short customer update.',progress:'Checking the changes in the latest release…'},
 {id:'review',title:'Review the welcome screen',account:'work',host:'pc',agent:'web',status:'waiting',time:'14m',prompt:'Review Sofia’s onboarding changes and suggest a clearer headline.',answer:'Should I focus on first-time visitors or people coming back to the app?',choices:['First-time visitors','Returning users']},
 {id:'checkout',title:'Check the checkout form',account:'work',host:'pc',status:'todo',time:'32m',prompt:'Review the checkout form on a small screen and report any clipped labels.'},
 {id:'plan',title:'Plan the weekend trip',account:'personal',host:'pc',status:'todo',time:'1h',prompt:'Compare train times, then check with Avery.'},
 {id:'api',title:'Verify the Friday release',link:'ship',account:'work',host:'vps',agent:'api',status:'working',time:'1h',prompt:'Run the Storefront release suite and check the CSV export on staging.',progress:'47 of 48 checks passed. Testing the final export…'},
 {id:'archive',title:'Update launch checklist',account:'work',host:'pc',status:'done',time:'1d',prompt:'Update the checklist based on the team review.',answer:'The checklist includes the release review and customer email.'}
]
export const defaultEvents=[
 {id:'standup',title:'Team standup',day:0,at:570,duration:15,account:'work',guests:['maya','leo','jo'],note:'Share one win and call out launch blockers.',tag:'indigo'},
 {id:'design',title:'Storefront design review',day:0,at:660,duration:45,account:'work',guests:['sofia','maya'],note:'Review the new welcome screen and decide on a headline.',source:'copy',tag:'teal'},
 {id:'lunch',title:'Lunch with Avery',day:0,at:750,duration:60,account:'personal',guests:['avery'],note:'Meet at the bookshop café.',tag:'peach'},
 {id:'sync',title:'Engineering sync',day:0,at:900,duration:30,account:'work',guests:['leo','mina'],note:'Check the status of the CSV export fix.',source:'csv',tag:'indigo'},
 {id:'planning',title:'Product planning',day:1,at:600,duration:45,account:'work',guests:['leo'],note:'Map out next week’s work.',tag:'teal'},
 {id:'dentist',title:'Dentist appointment',day:1,at:900,duration:60,account:'personal',guests:[],note:'Bring the insurance card.',tag:'peach'},
 {id:'metrics',title:'Metrics check-in',day:2,at:660,duration:30,account:'work',guests:['mina'],note:'Review checkout completion.',source:'metrics',tag:'indigo'},
 {id:'weekly',title:'Release retrospective',day:3,at:870,duration:45,account:'work',guests:['maya','leo'],note:'Agree on one improvement for next week.',tag:'indigo'}
]
// These are CLI profiles installed on the sample computers. Starting a CLI never
// grants it access to Inbox or Calendar. Those assignments live in mcp.js.

const profileList=[
 ['pc','work','Codex','work-codex'],
 ['pc','work','Claude Code','local-claude'],
 ['pc','work','Antigravity','local-antigravity'],
 ['pc','personal','Claude Code','personal-claude'],
 ['pc','personal','Codex','personal-codex'],
 ['vps','work','Claude Code','work-claude'],
 ['vps','work','Codex','work-codex-remote'],
 ['vps','work','Antigravity','remote-antigravity'],
 ['vps','personal','Codex','personal-codex-remote']
].map(([host,account,tool,id])=>({host,account,tool,id,
 // These fixture launches completed a session-specific tool handshake.
 mail:['work-codex','local-claude','personal-claude','personal-codex','work-claude','work-codex-remote','personal-codex-remote'].includes(id)?'connected':'unsupported'}))
// A thread can carry another request without answering the original issue.
// Older sample replies are strings. A separate follow-up carries its purpose.
export const threadAnswered=(s,id)=>!!s.replies[id]?.slice(s.replyStart?.[id]||0).some(r=>typeof r==='string'||r.purpose==='answer')
export const sentWords=r=>typeof r==='string'?r:r.text
export function profilesFor(host,account,s){
 const first=s?.prefs.shared.preferred[host+':'+account]
 return (s?.profiles||profileList).filter(p=>p.host===host&&!p.hidden&&(!account||p.account===account))
  .sort((a,b)=>Number(b.id===first)-Number(a.id===first))
}
export const canWrite=(s,host,device)=>!!(s.live[host]&&s.devices[host]?.shell&&reachesHost(s,device,host)&&(
 device==='desk'||s.live.phone&&s.grants[host]?.tasks&&s.grants[host].terminal
))
export const newPane=(id,type,cwd,profile)=>({id,type,log:[],history:[],cwd,profile})
export const agentPane=x=>x?.tabs.find(t=>isAI(t.type))
export function newSession(id,title,host,tool,account,project,taskId,profile,s){
 const agent=profilesFor(host,account,s).find(p=>p.tool===tool&&(!profile||p.id===profile))
 const machine=(s?.devices||hosts)[host]
 if(!machine?.shell||!agent&&(taskId||profile||tool!==machine.shell))return null
 const x={id,title,host,tool,account,project,taskId,tabs:[newPane('root',tool,project,agent?.id)],split:false}
 if(agent)openMailbox(x,agent.mail)
 return x
}
// Only the host can complete setup for this process. Never trust a
// product name, matching address, paired display name or nested CLI.
export const mailboxAddress=x=>JSON.stringify([x.id,x.host,x.account,x.project,agentPane(x)?.id,agentPane(x)?.profile,agentPane(x)?.type])
export function openMailbox(x,status='unsupported'){
 const run=uid()
 x.mail={run,address:mailboxAddress(x),status}
 return run
}
export function connectMailbox(x,run,address){
 if(!x.mail||x.closed||x.archived||run!==x.mail.run||address!==x.mail.address||
  address!==mailboxAddress(x)||x.mail.status!=='connecting')return false
 x.mail.status='connected'
 return true
}
export function tabName(x,t){
 if(isAI(t.type))return t.type
 const i=x.tabs.filter(other=>other.type===t.type).indexOf(t)
 return t.type+(i>0?' '+(i+1):'')
}
// A group has a master only while linked. The task points to the group and
// its first pane is the one CLI that receives the conversation.
export function taskGroup(s,t){
 if(!t?.agent)return null
 return s.sessions.find(x=>x.id===t.agent&&x.taskId===t.id&&x.host===t.host&&x.account===t.account&&isAI(x.tabs[0]?.type))||null
}
function controlGroup(s,device,x){
 return !!x&&!x.frozen&&canWrite(s,x.host,device)
}
export function canControlTask(s,device,t){
 if(!t)return false
 if(t.agent)return controlGroup(s,device,taskGroup(s,t))
 if(t.host==='phone')return device==='phone'&&s.live.phone
 return canWrite(s,t.host,device)
}
// A turn that started before an invitation still owns the original terminal.
export function roomInFlight(s,id){
 return s.rooms?.some(room=>[room,...room.prior||[]].some(r=>r.pending?.jobs?.some(j=>j.to===id&&j.state==='running')||r.pending?.stage==='running'&&
  r.posts.some(p=>p.id===r.pending.id&&p.to===id)))
}
// A check occupies exactly one agent. Its prompt may collect a later draft.
export function checkTurn(s,id){
 if(!id)return null
 return Object.values(s.checkRuns||{}).find(r=>r.session===id&&['running','question'].includes(r.phase))||
  s.sharedCheckTurns?.[id]||null
}
// A human turn resumes messages held by a manual interruption.
export function humanTurn(s,id){
 if(s.talkHold)delete s.talkHold[id]
}
// The initiating viewer and the original session are both checked on the
// current state. A second answer cannot displace an already running turn.
export function startTaskTurn(s,device,id,expectedGroup,text,job,quote){
 const t=s.tasks.find(t=>t.id===id)
 if(!job||typeof text!=='string'||!text.trim()||text.length>taskTextLimit||!expectedGroup||expectedGroup!==t?.agent||
    t.status==='working'||t.commandReview?.state==='pending'||id==='api'&&s.release.stopped||!canControlTask(s,device,t)||
    quote!=null&&!validTaskQuote(t,quote))return false
 if(s.talkLog?.some(q=>q.to===expectedGroup&&['running','check'].includes(q.state))||
    roomInFlight(s,expectedGroup)||checkTurn(s,expectedGroup))return false
 humanTurn(s,expectedGroup)
 const root=agentPane(taskGroup(s,t))
 const key=device+':task:'+id
 const stored=s.taskQuotes?.[key]
 const matching=quote===null?!stored:quote&&stored&&stored.source===quote.source&&validTaskQuote(t,stored)
 if(s.drafts[key]===text&&matching){
  delete s.drafts[key]
  if(stored)delete s.taskQuotes[key]
 }
 const excerpt=quote?{quote:structuredClone(quote)}:{}
 root.log=[...root.log.slice(-99),{cmd:text,lines:[],job,...excerpt}]
 updateTask(s,id,{log:[...(t.log||[]),{by:'me',text,...structuredClone(excerpt)}],status:'working',choices:null,progress:'Checking the details…',job})
 return true
}
export function compatible(t,x){
 return !!(t&&x&&!t.agent&&!x.taskId&&t.host===x.host&&t.account===x.account&&!['working','done'].includes(t.status))
}
export function linkTask(s,device,{taskId,groupId,createTask,createGroup,profile}){
 const savedTask=s.tasks.find(t=>t.id===taskId)
 const savedGroup=s.sessions.find(x=>x.id===groupId)
 if((createTask&&savedTask)||(createGroup&&savedGroup))return false
 const t=savedTask||(createTask&&{...createTask}),x=savedGroup||structuredClone(createGroup)
 if(!compatible(t,x)||!taskId||!groupId||t.id!==taskId||x.id!==groupId||!controlGroup(s,device,x)||checkTurn(s,groupId))return false
 const agent=agentPane(x)
 const chosen=s.profiles.find(p=>p.host===x.host&&p.account===x.account&&p.id===(agent?.profile||profile)&&(!p.hidden||agent&&!createGroup))
 if(!chosen||agent&&(agent!==x.tabs[0]||agent.type!==chosen.tool||profile&&profile!==agent.profile))return false
 if(!agent){
  // Prepend a new CLI without reusing any shell identity or losing its history.
  x.tabs.unshift(newPane('master',chosen.tool,x.project,chosen.id))
  x.side=x.side||x.tabs[1].id
 }
 x.tool=chosen.tool
 x.taskId=t.id
 t.agent=x.id
 if(createGroup)s.sessions.unshift(x)
 if(createTask)s.tasks.unshift(t)
 return true
}
export function unlinkTask(s,device,groupId,taskId){
 const t=s.tasks.find(t=>t.id===taskId)
 const x=taskGroup(s,t)
 if(!x||x.id!==groupId||checkTurn(s,groupId)||t.status==='working'||t.commandReview?.state==='pending'||t.id==='api'&&s.release.stopped||!controlGroup(s,device,x))return false
 delete t.agent
 delete x.taskId
 if(t.id==='api')s.release.version++
 if(s.release.watch?.session===groupId)s.release.watch=null
 return true
}
export function addComputer(s,device,name){
 if(device!=='desk'||!s.live.pc||!serviceReady(s)||deviceNameProblem(s,null,name))return null
 const id='computer-'+uid()
 if(s.devices[id])return null
 s.devices[id]={...hosts.vps,name:name.trim()}
 s.live[id]=true
 s.grants[id]=Object.fromEntries(Object.entries(s.grants.pc).filter(([,v])=>typeof v==='boolean').map(([key])=>[key,false]))
 // A simulated computer starts with independent sample CLI profiles and
 // no shared permissions, inbox connections, project history or tasks.
 const profiles=profileList.filter(p=>p.host==='vps').map(p=>({...p,host:id,id:id+'-'+p.account+'-'+p.tool.toLowerCase().replaceAll(' ','-'),label:accounts[p.account].name}))
 s.profiles.push(...profiles)
 s.assistants[id]={...assistants().pc,profile:profiles[0].id,phoneAccess:false}
 return id
}

function singleComputer(s){
 changeMembership(s,'desk','remove',s.membership.version)
 for(const source of [s.devices,s.live,s.assistants,s.grants])delete source.vps
 s.agents=s.agents.filter(a=>a.host==='pc')
 s.profiles=s.profiles.filter(p=>p.host==='pc')
 s.profiles.push({host:'pc',account:'work',tool:'Codex',id:'local-staging',label:'Staging',mail:'connected'})
 s.sessions=s.sessions.filter(x=>x.id!=='release')
 s.tasks=s.tasks.filter(t=>t.id!=='notes')
 s.tasks.find(t=>t.id==='api').host='pc'
 s.sessions[s.sessions.findIndex(x=>x.id==='api')]=newSession('api','Release checks','pc','Codex','work','api-server','api','local-staging',s)
 s.release.host='pc'
 for(const r of s.routines)r.host='pc'
 return s
}

export function seed(mode='daily'){
 const local=mode==='local'||mode==='first'
 if(mode==='first')mode='setup'
 const sessions=[
  newSession('store','Storefront', 'pc','Codex','work','storefront','export'),
  newSession('web','Welcome screen', 'pc','Claude Code','work','web','review'),
  newSession('release','Release notes','vps','Claude Code','work','storefront','notes'),
  newSession('api','Release checks','vps','Codex','work','api-server','api'),
  newSession('shell','Local shell','pc','PowerShell','personal','experiments')
 ]
 const state={
  ...sampleAgents(mode,mail,defaultEvents),prefs:preferences(),assistants:assistants(),profiles:profileList,
  live:{pc:true,vps:mode!=='offline',phone:true},
  devices:hosts,preferredJobHost:local?'pc':'vps',membership:membership(),plan:newPlan('pro'),studioReady:true,
  grants:Object.fromEntries(['pc','vps'].map(host=>[host,{tasks:true,terminal:true,inbox:true,inboxChat:true,calendar:true,brief:true,checks:false,schedule:true,setupChecks:false,usage:true,history:true,yolo:false}])),
  projectOrigins:[
   {host:'pc',account:'work',folder:'storefront',origin:'northstar/storefront',verified:'northstar/storefront'},
   ...local?[]:[{host:'vps',account:'work',folder:'storefront',origin:'northstar/storefront',verified:'northstar/storefront'}]
  ],
  tasks:defaultTasks,sessions,rooms:[],goals:[],threads:[],meetingHistory:[],
  liveAI:mode==='setup'?null:sampleMeetingAI(),
  routines:[{id:'weekly',account:'work',host:'vps',title:'Summarize release changes',at:'16:30',when:'Fridays',active:true}],
  suggestions:[{id:'welcome',title:'Follow up with Sofia on the new copy',detail:'From Sofia’s email',account:'work',source:'copy'},{id:'numbers',title:'Review mobile checkout numbers',detail:'Before the metrics check-in',account:'work',source:'metrics',meeting:'metrics',prep:true}],
  release:{host:'vps',passed:47,total:48,watch:null,version:1,failed:mode==='failed',branch:'release/friday',revision:'3bf18a2',checkedAt:'9:14 AM',meetings:[]},
  replies:{},drafts:{},recaps:{},briefs:{},sources:{},localNotes:{},sent:[],snoozed:{},handled:{},seen:{},applied:{},slots:{},call:null
 }
 const sample=structuredClone(state)
 if(sample.release.failed)updateTask(sample,'api',{status:'waiting',progress:null,answer:'The New York CSV export failed on staging. Review the failure before promising Friday.'})
 return local?singleComputer(sample):sample
}
export const offsetDate=day=>new Date(Date.UTC(2026,8,15+Number(day)))
export const niceDate=(day,full=false)=>offsetDate(day).toLocaleDateString('en-US',{timeZone:'UTC',weekday:full?'long':'short',month:full?'long':'short',day:'numeric'})
export const relative=d=>d===0?'Today':d===1?'Tomorrow':niceDate(d)
export const time=t=>((Math.floor(t/60)+11)%12+1)+':'+String(t%60).padStart(2,'0')+(t<720?' AM':' PM')
export const range=(t,d)=>time(t).replace(t<720&&t+d>=720?'':' '+(t<720?'AM':'PM'),'')+' – '+time(t+d)
export const uid=()=>Math.random().toString(36).slice(2,11)
// A browser timer can fire before the model's wall-clock deadline. React
// won't re-arm an effect for an unchanged deadline, so keep the timer here.
export function scheduleSample(due,advance,clock=globalThis){
 if(!Number.isFinite(due))return
 let timer
 const arm=()=>{timer=clock.setTimeout(tick,Math.min(2147483647,Math.max(5,due-clock.Date.now())))}
 function tick(){
  if(clock.Date.now()<due)arm()
  else advance()
 }
 arm()
 return ()=>clock.clearTimeout(timer)
}
export const states={todo:'To do',working:'Working',waiting:'Needs input',ready:'Ready for review',done:'Done',idle:'Idle',paused:'Paused',stopped:'Stopped',offline:'Offline'}
export const agentTools=['Claude Code','Codex','Antigravity','Grok Build','Hermes','OpenCode','Custom CLI']
export const isAI=name=>agentTools.includes(name)
export const visible=(s,device,h)=>h==='phone'?device==='phone':!!s.devices[h]?.shell&&reachesHost(s,device,h)&&(device==='desk'||!!s.grants[h]?.tasks)
export function setPhoneGrant(s,device,host,key,value){
 const grants=s.grants[host]
 // The owner can revoke sharing after Pro ends or during an outage.
 if(device!=='desk'||!s.membership?.paired||!s.prefs.shared.signedIn||value&&!serviceReady(s))return false
 if(!grants||!['tasks','terminal','checks','schedule','yolo','inbox','inboxChat','calendar','brief','geni','history','setupChecks','usage'].includes(key)||typeof value!=='boolean')return false
 if(value&&(key==='terminal'&&!grants.tasks||['checks','schedule','yolo'].includes(key)&&!grants.terminal||key==='setupChecks'&&!grants.inbox&&!grants.calendar||key==='inboxChat'&&!grants.inbox||key==='brief'&&!grants.calendar||key==='history'&&!s.assistants[host].phoneAccess))return false
 if((key==='geni'?s.assistants[host].phoneAccess:grants[key])===value)return true
 if((key==='history'&&grants.history!==value)||(key==='geni'&&!value))delete s.assistants[host].transient
 if(key==='geni')s.assistants[host].phoneAccess=value
 else grants[key]=value
 if(!s.assistants[host].phoneAccess)grants.history=false
 if(!grants.tasks)grants.terminal=false
 if(!grants.terminal){grants.checks=false;grants.schedule=false;grants.yolo=false}
 if(!grants.calendar)grants.brief=false
 if(!grants.inbox)grants.inboxChat=false
 if(['calendar','inbox'].includes(key)&&!value)grants.setupChecks=false
 if(['calendar','inbox','setupChecks'].includes(key))grants.setupVersion=(grants.setupVersion||0)+1
 if(key==='calendar')grants.calendarVersion=(grants.calendarVersion||0)+1
 if(key==='inbox'||key==='inboxChat')grants.inboxVersion=(grants.inboxVersion||0)+1
 if(['terminal','tasks'].includes(key))grants.projectVersion=(grants.projectVersion||0)+1
 if(key==='geni')grants.geniVersion=(grants.geniVersion||0)+1
 if(key==='history')grants.historyVersion=(grants.historyVersion||0)+1
 if(key==='yolo')grants.yoloVersion=(grants.yoloVersion||0)+1
 if(!value){
  const source=['inbox','inboxChat'].includes(key)&&s.bindings.work.mail?.host===host
  const project=['tasks','terminal'].includes(key)
  const watch=s.release.watch
  if(watch?.device==='phone'&&(source||key==='geni'&&watch.owner===host||project&&host===s.release.host))s.release.watch=null
  for(const g of s.goals)if(g.device==='phone'&&['implement','review'].includes(g.phase)&&(
   key==='geni'&&g.owner===host||project&&g.host===host||g.release&&(source||project&&host===s.release.host)
  ))g.paused=true
 }
 if(['tasks','terminal','checks','geni'].includes(key))grants.checksVersion=(grants.checksVersion||0)+1
 if(['tasks','terminal','schedule','geni'].includes(key))grants.scheduleVersion=(grants.scheduleVersion||0)+1
 return true
}
export const availableMail=s=>s.mail??readFeed(s,'mail')
export const isNew=(s,m)=>m.unread&&!s.seen[m.id]&&!s.handled[m.id]&&!s.snoozed[m.id]
export function appointments(s){return [...(s.events??readFeed(s,'cal'))].sort((a,b)=>a.day-b.day||a.at-b.at)}
export {conflict}
export function times(s,d,duration=30,except,guests=['maya','leo']){
 return Array.from({length:19},(_,i)=>510+i*30).filter(t=>t+duration<=1080).map(t=>({at:t,reason:conflict(s,d,t,duration,except,guests)}))
}
export function scheduleDefaults(m){
 return {id:null,source:m?.id,title:m?.subject||'New meeting',account:m?.account||'work',day:1,at:840,duration:30,guests:m?.guests||[m?.who||'maya'],note:m?.id==='launch'?'Review the CSV date fix and agree on a launch date.':'',tag:m?.account==='personal'?'peach':'indigo'}
}
export function updateTask(s,id,update) {
 const idx=s.tasks.findIndex(t=>t.id===id)
 if(idx<0)return
 const [t]=s.tasks.splice(idx,1)
 Object.assign(t,update,{time:'now'})
 s.tasks.unshift(t)
}
// The user can review the last command and its output in the master prompt before submitting.
export function prepareOutput(s,id,paneId,device){
 const x=s.sessions.find(row=>row.id===id)
 if(!x||!agentPane(x)||!controlGroup(s,device,x))return false
 const shell=x.tabs.find(t=>t.id===paneId&&!isAI(t.type))
 const last=shell?.log.at(-1)
 if(!last)return false
 const target=[device,id,x.tabs[0].id].join(':')
 const draft=s.drafts[target]?.trimEnd()
 s.drafts[target]=[draft||'Help me understand this output.',tabName(x,shell)+' > '+last.cmd,...last.lines].join('  ')
 return true
}
