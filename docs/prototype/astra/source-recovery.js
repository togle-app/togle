// One account agent owns the work. Opening and closing its terminal only
// changes the view. Never infer ownership from a profile or session title.
import {accountRecipients,inspect,roles,sources,connectionIssues,connectionOwner,identityMatches} from './mcp.js'
import {sourceStatus,reviewSourceCheck,applySourceCheck} from './check-status.js'

export function failedSources(s,kinds,scope){
 const rows=connectionIssues(s,kinds,scope)
 for(const account of Object.keys(s.bindings)){
  if(scope!=='all'&&scope!==account)continue
  for(const kind of kinds){
   const saved=s.sourceChecks?.[account+':'+kind]
   if(!saved?.last?.failed)continue
   const route=inspect(s,account,kind)
   if(route.ready&&saved.binding===route.version)rows.push({...route,stale:true,kinds:[kind]})
  }
 }
 return rows
}
const setupIssue=issue=>issue==='missing'||issue==='expired'
export function accountTerminal(s,device,account,kind){
 if(device!=='desk'||s.viewer&&s.viewer!==device||!Object.hasOwn(roles,kind))return null
 const b=s.bindings[account]?.[kind]
 if(!b||!s.live[b.host]||!s.devices[b.host])return null
 const r=inspect(s,account,kind)
 const row=sourceStatus(s,device,account,kind)
 // A tool may report a sign-in problem and a changed identity together.
 // Independently validate the saved route before offering a terminal.
 if(!row||!r.tool||!r.selected||r.issue&&!setupIssue(r.issue)||
  b.host!==r.host||b.profile!==r.profile||b.project!==r.project||!r.project?.trim()||
  b.source!==sources[account]?.[kind]||b.source!==r.tool.source||
  !s.profiles.some(p=>p.host===b.host&&p.id===b.profile&&p.account===account&&p.tool===r.name&&!p.hidden))return null
 const page=kind==='cal'?'meetings':'inbox'
 if(r.name==='Hermes')return null
 const agent=accountRecipients(s,device,page).find(a=>a.account===account&&a.id===b.id&&a.host===b.host&&
  a.profile===b.profile&&a.project===b.project&&a.access==='online'&&a.inputs.some(i=>i.kind===kind&&i.version===b.version))
 if(!agent||agent.inputs.some(i=>i.issue==='identity'))return null
 const issue=r.issue||(row.latest?.failed?'check':null)
 return {account,kind,host:b.host,profile:b.profile,project:b.project,id:b.id,source:b.source,
  binding:b.version,cli:r.name,tool:r.tool.name,issue,appOnly:r.tool.appOnly===true,route:connectionOwner(s,r)?.route,
  key:agent.key,chatKey:agent.chatKey,page,link:r.tool.link||null,links:JSON.stringify((r.tool.links||[]).map(l=>[l.id,l.source,l.address]))}
}
export function recoveryTarget(s,device,account,kind){
 const t=accountTerminal(s,device,account,kind)
 return t?.issue?t:null
}
export function sameTerminal(s,device,t){
 const live=t&&accountTerminal(s,device,t.account,t.kind)
 return live?.host==='pc'&&live.key===t.key&&live.source===t.source&&live.binding===t.binding&&live.cli===t.cli&&live.tool===t.tool
}
// This history is local to the owner. Only known preview events go into it.
// A new tool assignment has a different identity even on the same computer.
export function terminalEvents(s,device,t){
 if(!sameTerminal(s,device,t))return []
 return s.accountTerminals?.[t.key]||[]
}
function append(s,t,line){
 const sessions=s.accountTerminals??={}
 sessions[t.key]=[...(sessions[t.key]||[]).slice(-49),{kind:t.kind,...line}]
}
export function inspectTerminal(s,device,t,command){
 if(!sameTerminal(s,device,t))return false
 const now=accountTerminal(s,device,t.account,t.kind)
 if(!['status','mcp','/mcp','/mcp verbose','clear'].includes(command))return false
 if(command==='clear'){
  if(s.accountTerminals)delete s.accountTerminals[now.key]
  return true
 }
 if((now.appOnly||now.link)&&command!=='status'){
  append(s,now,{command,status:'No direct mail tools. Use Check connection to inspect Gmail in Togle.'})
  return true
 }
 const pending=setupPending(s,device,now)
 const status=pending||!setupIssue(now.issue)?'Read access available':now.appOnly?'Choose a mailbox':now.issue==='expired'?'Sign-in required':'Tool unavailable'
 append(s,now,{command,status,tool:now.appOnly||now.link?now.tool+' through Togle':now.tool+' MCP'})
 return true
}
export function linkedMailbox(s,device,t){
 if(!sameTerminal(s,device,t))return null
 const tool=inspect(s,t.account,t.kind).tool
 const id=tool.link||(setupPending(s,device,t)&&s.pendingSourceSetup[t.account+':'+t.kind].choice)
 return id?tool.links?.find(l=>l.id===id&&l.source===t.source)?.address:null
}
export function mailboxChoices(s,device,t){
 if(!currentRecovery(s,device,t)||t.host!=='pc'||!t.appOnly)return []
 return (inspect(s,t.account,t.kind).tool.links||[]).map(({id,address})=>({id,address}))
}
export function chooseMailbox(s,device,t,id){
 if(!mailboxChoices(s,device,t).length)return {error:changedConnection}
 const links=inspect(s,t.account,t.kind).tool.links.filter(l=>l.id===id)
 if(!id||links.length!==1||links[0].source!==t.source)return {error:'That mailbox belongs to a different account. Choose the original mailbox or change the connection.'}
 s.pendingSourceSetup={...s.pendingSourceSetup,[t.account+':'+t.kind]:{...t,choice:id}}
 append(s,t,{status:'Selected '+links[0].address+' for reading'})
 return {ok:true}
}
export function currentRecovery(s,device,target){
 if(!target)return false
 const now=recoveryTarget(s,device,target.account,target.kind)
 return !!now&&Object.keys(now).every(k=>now[k]===target[k])
}
export const changedConnection='This connection changed. Check the current account and computer before trying again.'
// Remember a simulated setup across Back and Retry. The owner must still
// check the same source successfully before its contents are visible.
export function previewSetup(s,device,target,callback){
 if(target?.appOnly||!currentRecovery(s,device,target)||target.host!=='pc'||!setupIssue(target.issue))return false
 if(!identityMatches(s,inspect(s,target.account,target.kind),callback))return false
 const key=target.account+':'+target.kind
 s.pendingSourceSetup={...s.pendingSourceSetup,[key]:{...target,callback:{providerId:callback.providerId,route:callback.route}}}
 return true
}
export function sourceOwner(s,device,t){
 if(!t||!sameTerminal(s,device,t))return null
 const owner=connectionOwner(s,inspect(s,t.account,t.kind))
 return owner?.route===t.route?owner:null
}
export function signInSource(s,device,target,callback){
 const owner=sourceOwner(s,device,target)
 if(!owner||!currentRecovery(s,device,target)||!setupIssue(target.issue))return {error:changedConnection}
 if(!previewSetup(s,device,target,callback))return {error:'Sign in with '+owner.address+'. No '+(target.kind==='cal'?'events':'messages')+' were read.'}
 return retrySource(s,device,target)
}
export function setupPending(s,device,target){
 const pending=s.pendingSourceSetup?.[target.account+':'+target.kind]
 if(!currentRecovery(s,device,target)||!currentRecovery(s,device,pending))return false
 if(!target.appOnly)return identityMatches(s,inspect(s,target.account,target.kind),pending.callback)
 const links=inspect(s,target.account,target.kind).tool.links||[]
 return !!pending.choice&&links.filter(l=>l.id===pending.choice&&l.source===target.source).length===1
}
export function retrySource(s,device,target){
 if(!currentRecovery(s,device,target))return {error:changedConnection}
 const {account,kind,issue}=target
 const setup=setupPending(s,device,target)
 if(target.host!=='pc')return {error:'Run the check on the computer that owns this connection.'}
 if(target.appOnly&&!setup)return {error:'Choose the Gmail mailbox for this account first.'}
 if(setupIssue(issue)&&!setup)return {error:issue==='expired'?
  'Access still needs attention. Check the sign-in in the terminal.':'The tool is still unavailable. Check this profile in the terminal.'}
 // The preview sign-in is a sample condition, never proof of a valid read.
 // Validate using the normal one-time check. Keep the previous report on failure.
 const trial=structuredClone(s)
 const tool=inspect(trial,account,kind).tool
 if(setupIssue(issue))tool.issue=null
 if(target.appOnly){
  tool.link=s.pendingSourceSetup[account+':'+kind].choice
  const selected=tool.links.find(l=>l.id===tool.link)
  if(selected.items)trial.data[target.source]=structuredClone(selected.items)
 }
 const review=reviewSourceCheck(trial,device,account,kind)
 if(!review)return {error:sourceStatus(trial,device,account,kind)?.reason||changedConnection}
 if(review.problem)return {error:review.problem}
 if(!applySourceCheck(trial,device,review,'once'))return {error:changedConnection}
 const row=sourceStatus(trial,device,account,kind)
 s.sourceChecks=trial.sourceChecks
 if(s.failedSourceCheck===account+':'+kind)delete s.failedSourceCheck
 append(s,target,{status:row.latest?.failed?'Check failed':'Check complete · Read only'})
 if(row.latest?.failed)return {error:'The check failed again. No new results were published.'}
 if(setupIssue(issue)){
  const original=inspect(s,account,kind).tool
  original.issue=null
  if(target.appOnly){
   original.link=tool.link
   s.data[target.source]=trial.data[target.source]
  }
  delete original.appOnly
  delete s.pendingSourceSetup[account+':'+kind]
 }
 return {ok:true}
}

// Replacing a healthy mailbox is an explicit read-only check. Retain the current
// feed on any failure. Never reuse the old mailbox's grants, approvals or jobs.
export function replacementChoices(s,device,target){
 if(!target?.link||target.kind!=='mail'||target.issue||!sameTerminal(s,device,target))return []
 const now=accountTerminal(s,device,target.account,'mail')
 if(now.issue||now.link!==target.link||now.links!==target.links)return []
 const links=inspect(s,target.account,'mail').tool.links||[]
 return links.filter(l=>l.id&&l.source===target.source&&links.filter(v=>v.id===l.id).length===1).map(({id,address})=>({id,address}))
}
export function replaceMailbox(s,device,target,id){
 const selected=replacementChoices(s,device,target).find(l=>l.id===id)
 if(!selected||id===target.link)return {error:changedConnection}
 const {account,kind,source}=target
 const trial=structuredClone(s)
 const tool=inspect(trial,account,kind).tool
 const next=tool.links.find(l=>l.id===id)
 if(!Array.isArray(next?.items))return {error:changedConnection}
 tool.link=id
 trial.bindings[account][kind].version=++trial.revision
 trial.data[source]=structuredClone(next.items)
 const review=reviewSourceCheck(trial,device,account,kind)
 if(!review||review.problem||!applySourceCheck(trial,device,review,'once'))return {error:review?.problem||changedConnection}
 if(s.failedSourceCheck===account+':'+kind)delete s.failedSourceCheck
 if(sourceStatus(trial,device,account,kind)?.latest?.failed)return {error:'The new mailbox could not be read. Your current inbox is unchanged.'}
 // Retire prior confirmations. Previous drafts stay attached to their own threads.
 inspect(s,account,kind).tool.link=id
 s.revision=trial.revision
 s.bindings[account][kind]=trial.bindings[account][kind]
 s.data[source]=trial.data[source]
 s.sourceChecks=trial.sourceChecks
 for(const r of s.routines)if(!r.host&&r.account===account)r.active=false
 if(account==='work')s.release.watch=null
 const current=accountTerminal(s,device,account,kind)
 if(current)append(s,current,{status:'Check complete · Read only · '+selected.address})
 return {ok:true}
}
