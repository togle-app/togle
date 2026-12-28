// A scheduled check can run without a terminal. Open a fresh interactive
// profile only on explicit request, never a terminal chosen by display name.
import {inspect,roles,sources,connectionIssues} from './mcp.js'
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
export function recoveryTarget(s,device,account,kind){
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
 if(!r.issue&&!row.latest?.failed)return null
 return {account,kind,host:b.host,profile:b.profile,project:b.project,id:b.id,source:b.source,
  binding:b.version,cli:r.name,tool:r.tool.name,issue:r.issue||'check',appOnly:r.tool.appOnly===true}
}
export function currentRecovery(s,device,target){
 if(!target)return false
 const now=recoveryTarget(s,device,target.account,target.kind)
 return !!now&&Object.keys(now).every(k=>now[k]===target[k])
}
export const changedConnection='This connection changed. Check the current account and computer before trying again.'
// Remember a simulated setup across Back and Retry. The owner must still
// check the same source successfully before its contents are visible.
export function previewSetup(s,device,target){
 if(!currentRecovery(s,device,target)||target.host!=='pc'||!setupIssue(target.issue))return false
 const key=target.account+':'+target.kind
 s.pendingSourceSetup={...s.pendingSourceSetup,[key]:target}
 return true
}
export function setupPending(s,device,target){
 const pending=s.pendingSourceSetup?.[target.account+':'+target.kind]
 return currentRecovery(s,device,target)&&currentRecovery(s,device,pending)
}
export function retrySource(s,device,target){
 if(!currentRecovery(s,device,target))return {error:changedConnection}
 const {account,kind,issue}=target
 const setup=setupPending(s,device,target)
 if(target.host!=='pc')return {error:'Run the check on the computer that owns this connection.'}
 if(target.appOnly&&!setup)return {error:'The background check still has no mail MCP. Check the profile in the terminal.'}
 if(setupIssue(issue)&&!setup)return {error:issue==='expired'?
  'Access still needs attention. Check the sign-in in the terminal.':'The tool is still unavailable. Check this profile in the terminal.'}
 // The preview sign-in is a sample condition, never proof of a valid read.
 // Validate using the normal one-time check. Keep the previous report on failure.
 const trial=structuredClone(s)
 const tool=inspect(trial,account,kind).tool
 if(setupIssue(issue))tool.issue=null
 const review=reviewSourceCheck(trial,device,account,kind)
 if(!review)return {error:sourceStatus(trial,device,account,kind)?.reason||changedConnection}
 if(review.problem)return {error:review.problem}
 if(!applySourceCheck(trial,device,review,'once'))return {error:changedConnection}
 const row=sourceStatus(trial,device,account,kind)
 s.sourceChecks=trial.sourceChecks
 if(s.failedSourceCheck===account+':'+kind)delete s.failedSourceCheck
 if(row.latest?.failed)return {error:'The check failed again. No new results were published.'}
 if(setupIssue(issue)){
  const original=inspect(s,account,kind).tool
  original.issue=null
  delete original.appOnly
  delete s.pendingSourceSetup[account+':'+kind]
 }
 return {ok:true}
}
