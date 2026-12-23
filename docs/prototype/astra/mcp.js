// Offline simulation. The profile owns its MCP tools and the source identity.
// A binding is a specific device, CLI profile and verified resource, never a display name.
const sources={
 work:{mail:'northstar/mail/a17',cal:'northstar/calendar/a17'},
 personal:{mail:'personal/mail/42',cal:'personal/calendar/42'}
}
export const roles={mail:'Inbox',cal:'Calendar'}
export function sampleAgents(mode,mail,events){
 const tool=(account,kind,name,actions,issue=null)=>({source:sources[account][kind],name,actions:['read',...actions],issue})
 const agents=[
  {id:'office',profile:'work-codex',host:'pc',name:'Codex',tools:{
   mail:tool('work','mail','Outlook Mail',['send'])}},
  {id:'planner',profile:'work-claude',host:'vps',name:'Claude Code',tools:{
   cal:tool('work','cal','Outlook Calendar',['create','update'],mode==='expired'?'expired':mode==='missing'?'missing':null)}},
  {id:'home',profile:'personal-claude',host:'pc',name:'Claude Code',tools:{
   mail:tool('personal','mail','Gmail',['send']),
   cal:tool('personal','cal','Google Calendar',['create','update'])}},
  {id:'reader',profile:'work-codex-remote',host:'vps',name:'Codex',tools:{
   mail:tool('work','mail','Outlook Mail',[])}}
 ]
 const bindings={work:{},personal:{}}
 const data={}
 for(const [account,keys] of Object.entries(sources)){
  data[keys.mail]=mail.filter(m=>m.account===account)
  data[keys.cal]=events.filter(e=>e.account===account)
 }
 const state={agents,bindings,data,agentRuns:[],revision:0}
 if(mode!=='setup'){
  for(const [account,id,kind] of [['work','office','mail'],['work','planner','cal'],['personal','home','mail'],['personal','home','cal']]){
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
 return s.agents.filter(a=>a.tools[kind]?.source===sources[account][kind]).map(a=>inspect(s,account,kind,a.id))
}
export function bind(s,account,selection){
 const choices=Object.entries(selection)
 if(!choices.length||choices.some(([kind,id])=>!id||inspect(s,account,kind,id).issue))return false
 for(const [kind,id] of choices){
  if(s.bindings[account][kind]?.id===id)continue
  const a=s.agents.find(a=>a.id===id)
  if(account==='work'&&kind==='mail'&&s.release)s.release.watch=null
  s.bindings[account][kind]=identity(a,kind,++s.revision)
  pauseBrief(s,account)
 }
 return true
}
function pauseBrief(s,account){
 for(const r of s.routines)if(!r.host&&r.account===account)r.active=false
}
export function unbind(s,account,kind){
 delete s.bindings[account][kind]
 if(kind==='mail'&&account==='work'&&s.release)s.release.watch=null
 pauseBrief(s,account)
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
export function agentView(s){
 const access={}
 for(const account of Object.keys(s.bindings)){
  access[account]={}
  for(const kind of Object.keys(roles)){
   const route=inspect(s,account,kind)
   access[account][kind]=route.ready?route:null
  }
 }
 return {...s,access,mail:readFeed(s,'mail'),events:readFeed(s,'cal')}
}
export function canAct(s,account,kind,action,version){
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
