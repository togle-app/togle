import {reachesHost} from './access.js'

// One coordinator per area. An account is one participant even when several
// services contribute. Each service still needs its own verified assignment.
export const areaNames={inbox:'Inbox',meetings:'Calendar'}
export const inboxKinds=['mail','slack','jira']
export function serviceAllowed(s,device,host,permission){
 if(!['inbox','inboxChat','calendar','brief'].includes(permission))return false
 if(!reachesHost(s,device,host))return false
 if(device==='desk')return true
 if(!s.live.phone)return false
 const grants=s.grants[host]
 return grants?.[permission]===true&&(permission!=='brief'||grants.calendar===true)&&(permission!=='inboxChat'||grants.inbox===true)
}

// The coordinator sees the chosen sources, never a pane's current selection.
// Binding versions keep a replacement account out of the previous history.
export function areaContext(s,device,page,account='all',source='all'){
 if(!Object.hasOwn(areaNames,page)||account!=='all'&&!Object.hasOwn(s.bindings,account))return null
 const calendar=page==='meetings'
 const kinds=calendar?['cal']:inboxKinds
 if(source!=='all'&&!kinds.includes(source))return null
 const agents=[]
 for(const [id,tools] of Object.entries(s.bindings)){
  if(account!=='all'&&id!==account)continue
  const inputs=[]
  for(const kind of kinds){
   const b=tools[kind]
   if(source!=='all'&&source!==kind||!b||!serviceAllowed(s,device,b.host,calendar?'calendar':'inbox'))continue
   const summaryOnly=!calendar&&!serviceAllowed(s,device,b.host,'inboxChat')
   inputs.push({kind,version:b.version,summaryOnly})
  }
  if(inputs.length)agents.push({account:id,inputs})
 }
 return {page,account,source,agents,key:JSON.stringify([page,account,source,agents])}
}
export function currentArea(s,device,area){
 const live=area&&areaContext(s,device,area.page,area.account,area.source)
 return !!live&&live.key===area.key&&JSON.stringify(area.agents)===JSON.stringify(live.agents)
}
export function areaParticipants(area,account,source){
 if(!area)return []
 return area.agents.flatMap(agent=>{
  if(account&&agent.account!==account)return []
  const inputs=agent.inputs.filter(row=>!source||row.kind===source)
  return inputs.length?[{account:agent.account,inputs}]:[]
 })
}

// Keep the original list order. A failed input is a gap in coverage, never
// evidence that the user has no mail or no events.
export function areaReport(view,area,account,source){
 const agents=areaParticipants(area,account,source)
 const notices=[]
 const available=new Set()
 for(const agent of agents){
  for(const {kind,version} of agent.inputs){
   const route=view.access[agent.account]?.[kind]
   const status=view.sourceChecks?.[agent.account+':'+kind]
   const stale=status?.binding===version&&status?.last?.failed
   if(route?.version===version)available.add(agent.account+':'+kind)
   if(route?.version!==version||stale)notices.push({account:agent.account,kind,stale:!!route&&!!stale})
  }
 }
 const allows=(id,kind)=>available.has(id+':'+kind)
 return {agents,notices,allows,
  messages:view.inbox.filter(m=>allows(m.account,m.kind||'mail')),
  events:view.events.filter(e=>allows(e.account,'cal'))}
}
