// Offline simulation. The profile owns its MCP tools and the source identity.
// A binding is a specific device, CLI profile and verified resource, never a display name.
const sources={
 work:{mail:'northstar/mail/a17',slack:'northstar/slack/a17',jira:'northstar/jira/a17',cal:'northstar/calendar/a17'},
 personal:{mail:'personal/mail/42',cal:'personal/calendar/42'}
}
export const roles={mail:'Email',slack:'Slack',jira:'Jira',cal:'Calendar'}
export const kindsFor=account=>Object.keys(sources[account])
export const inboxKinds=['mail','slack','jira']
export const kindOf=m=>m?.kind||'mail'
export const iconFor=kind=>kind==='cal'?'calendar2':kind
export const replyAction={mail:'send',slack:'post',jira:'comment'}
const team=[
 {id:'chat-launch',kind:'slack',channel:'#launch',who:'sofia',account:'work',time:'9:10 AM',subject:'Which screen goes in the demo?',preview:'Can you confirm the welcome screen for the Friday demo?',body:['I’m recording the Friday walkthrough at noon. Should I show the new welcome screen or the current one?'],priority:true,unread:true,draft:'Please use the current screen for now. I’ll share the new version once we finish the review.',summary:'Sofia needs a decision about the welcome screen before noon.'},
 {id:'bug-218',kind:'jira',channel:'WEB-218',who:'leo',account:'work',time:'8:55 AM',subject:'Check the mobile export layout',preview:'Can you verify the download button on the smallest screen?',body:['The Download button wraps below the preview on narrow screens. Can you verify the Android layout before we close this issue?'],priority:true,unread:true,draft:'I’ll check the download button on a narrow Android screen and add the result here.',summary:'Leo wants the Android download button checked before closing WEB-218.'}
]
export function sampleAgents(mode,mail,events){
 const tool=(account,kind,name,actions,issue=null)=>({source:sources[account][kind],name,actions:['read',...actions],issue})
 const workTools=issue=>({
  mail:tool('work','mail','Outlook Mail',['send']),
  slack:tool('work','slack','Slack',['post']),
  jira:tool('work','jira','Jira',['comment']),
  cal:tool('work','cal','Outlook Calendar',['create','update'],issue)
 })
 const agents=[
  {id:'office',profile:'work-codex',host:'pc',name:'Codex',tools:workTools()},
  {id:'planner',profile:'work-claude',host:'vps',name:'Claude Code',tools:workTools(['expired','missing'].includes(mode)?mode:null)},
  {id:'home',profile:'personal-claude',host:'pc',name:'Claude Code',tools:{
   mail:tool('personal','mail','Gmail',['send']),
   cal:tool('personal','cal','Google Calendar',['create','update'])}},
  {id:'reader',profile:'work-codex-remote',host:'vps',name:'Codex',tools:{
   mail:tool('work','mail','Outlook Mail',[])}}
 ]
 const bindings={work:{},personal:{}}
 const data={}
 for(const [account,keys] of Object.entries(sources)){
  for(const kind of inboxKinds)if(keys[kind]){
   data[keys[kind]]=[...mail,...team].filter(m=>m.account===account&&kindOf(m)===kind)
  }
  data[keys.cal]=events.filter(e=>e.account===account)
 }
 const state={agents,bindings,data,agentRuns:[],revision:0}
 if(mode!=='setup'){
  for(const account of Object.keys(sources))for(const kind of kindsFor(account)){
   const split=kind==='cal'&&['offline','split','missing','expired'].includes(mode)
   const id=account==='personal'?'home':split?'planner':'office'
   const a=agents.find(x=>x.id===id)
   bindings[account][kind]=identity(a,kind,++state.revision)
  }
 }
 return state
}
function identity(a,kind,version){
 return {id:a.id,profile:a.profile,host:a.host,source:a.tools[kind].source,version}
}
export function inspect(s,account,kind,id=s.bindings[account]?.[kind]?.id){
 const a=s.agents.find(a=>a.id===id)
 const tool=a?.tools[kind]
 const saved=s.bindings[account]?.[kind]
 const selected=!!id&&saved?.id===id
 let issue=null
 if(!a||!tool)issue=id?'missing':'unassigned'
 else if(!s.live[a.host])issue='offline'
 else if(tool.issue)issue=tool.issue
 else if(tool.source!==sources[account]?.[kind]||selected&&(saved.profile!==a.profile||saved.host!==a.host||saved.source!==tool.source))issue='identity'
 else if(!tool.actions.includes('read'))issue='missing'
 return {id,account,kind,name:a?.name,host:a?.host,profile:a?.profile,tool,selected,issue,
  ready:!issue&&selected,version:selected?saved.version:null}
}
export function candidates(s,account,kind){
 return s.agents.filter(a=>a.tools[kind]&&a.tools[kind].source===sources[account]?.[kind]).map(a=>inspect(s,account,kind,a.id))
}
export function accountAgents(s,account){
 return s.agents.filter(a=>kindsFor(account).every(k=>a.tools[k]?.source===sources[account][k]))
}
export function bind(s,account,selection){
 const choices=Object.entries(selection)
 if(!sources[account]||!choices.length||choices.some(([kind,id])=>!sources[account][kind]||!id||inspect(s,account,kind,id).issue))return false
 for(const [kind,id] of choices){
  if(s.bindings[account][kind]?.id===id)continue
  const a=s.agents.find(a=>a.id===id)
  if(account==='work'&&kind==='mail'&&s.release)s.release.watch=null
  s.bindings[account][kind]=identity(a,kind,++s.revision)
  if(kind==='mail'||kind==='cal')pauseBrief(s,account)
 }
 return true
}
function pauseBrief(s,account){
 for(const r of s.routines)if(!r.host&&r.account===account)r.active=false
}
export function unbind(s,account,kind){
 delete s.bindings[account][kind]
 if(kind==='mail'&&account==='work'&&s.release)s.release.watch=null
 if(kind==='mail'||kind==='cal')pauseBrief(s,account)
 if(kind==='cal'&&s.call&&s.data[sources[account].cal].some(e=>e.id===s.call.id))s.call=null
}
export function repair(s,account,kind,id){
 const r=inspect(s,account,kind,id)
 if(!['expired','missing'].includes(r.issue)||!r.tool||r.tool.source!==sources[account][kind])return false
 r.tool.issue=null
 return !inspect(s,account,kind,id).issue
}
export function readFeed(s,kind){
 const out=[]
 for(const account of Object.keys(s.bindings)){
  const r=inspect(s,account,kind)
  if(!r.ready)continue
  for(const row of s.data[r.tool.source]){
   if(row.account===account)out.push({...row,via:r.id})
  }
 }
 return out
}
// Report a single disconnected profile even when many tools depend on it.
export function connectionIssues(s,kinds=Object.keys(roles),scope='all'){
 const rows=[]
 for(const account of Object.keys(s.bindings)){
  if(scope!=='all'&&scope!==account)continue
  for(const kind of kinds){
   const route=inspect(s,account,kind)
   if(!route.id||!route.issue)continue
   const same=route.issue==='offline'&&rows.find(r=>r.issue==='offline'&&r.account===account&&r.id===route.id)
   if(same)same.kinds.push(kind)
   else rows.push({...route,kinds:[kind]})
  }
 }
 return rows
}
function inboxTime(m){
 const match=m.time.match(/^(\d+):(\d+) (AM|PM)$/)
 return match?((+match[1]%12)+(match[3]==='PM'?12:0))*60+Number(match[2]):m.time==='Yesterday'?-1:-2
}
export function inboxItems(s){
 if(s.inbox)return s.inbox
 return inboxKinds.flatMap(k=>readFeed(s,k)).sort((a,b)=>inboxTime(b)-inboxTime(a))
}
export function agentView(s){
 const access={}
 for(const account of Object.keys(s.bindings)){
  access[account]={}
  for(const kind of Object.keys(roles)){
   const route=inspect(s,account,kind)
   access[account][kind]=route.ready?route:null
  }
 }
 const inbox=inboxItems(s)
 return {...s,access,inbox,mail:inbox.filter(m=>kindOf(m)==='mail'),events:readFeed(s,'cal')}
}
export function canAct(s,account,kind,action,version){
 if(s.prefs?.shared.worker==='Read only'&&action!=='read')return false
 const r=inspect(s,account,kind)
 return !!(r.ready&&r.version===version&&r.tool.actions.includes(action))
}
// Only the final review buttons dispatch writes. Re-resolve the saved binding at execution time.
export function execute(s,request){
 const {account,kind,action,version,item,mailId}=request
 if(!item||item.account!==account||!canAct(s,account,kind,action,version))return false
 const r=inspect(s,account,kind)
 const rows=s.data[r.tool.source]
 const record={agent:r.id,host:r.host,profile:r.profile,account,kind,tool:r.tool.name,action,id:item.id}
 if(kind==='mail'&&action==='send'){
  if(mailId&&!rows.some(m=>m.id===mailId))return false
  s.sent.unshift({...item,via:r.id})
  if(mailId){
   if(mailId==='ship'&&s.release)s.release.watch=null
   s.replies[mailId]=[...(s.replies[mailId]||[]),item.text]
   delete s.drafts[mailId]
   s.seen[mailId]=true
  }
 }else if(['slack','jira'].includes(kind)&&action===replyAction[kind]){
  const source=rows.find(m=>m.id===mailId&&m.account===account&&m.kind===kind)
  if(!source||source.channel!==item.channel||!item.text?.trim())return false
  record.thread=mailId
  s.replies[mailId]=[...(s.replies[mailId]||[]),item.text]
  delete s.drafts[mailId]
  s.seen[mailId]=true
 }else if(kind==='cal'&&['create','update'].includes(action)){
  const i=rows.findIndex(e=>e.id===item.id)
  if((i===-1)!==(action==='create'))return false
  if(i===-1)rows.push({...item,via:r.id})
  else rows[i]={...item,via:r.id}
  if(item.source)s.seen[item.source]=true
 }else return false
 s.agentRuns.unshift(record)
 return true
}
export function briefReady(s,account,versions){
 return ['mail','cal'].every(kind=>{
  const r=inspect(s,account,kind)
  return r.ready&&(!versions||r.version===versions[kind])
 })
}
