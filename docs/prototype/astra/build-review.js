import {sampleTime,signature} from './work-evidence.js'
import {canWrite,profilesFor,taskGroup} from './model.js'
import {localExport} from './release-report.js'
import {ruleKey} from './project-rules.js'

// Independent checks for the two local working trees. Deployment is a
// different observation. A check here cannot change the release watch.
export function builds(s){
 const rows=[['export','storefront',localExport.revision,18],['api','api-server','ec4301b',12]]
 return rows.map(([id,project,rev,count])=>{
  const agent=taskGroup(s,s.tasks.find(t=>t.id===id)),result=s.releaseReviews?.[id]
  const host=agent?.host,live=!!agent&&agent.project===project&&!agent.archived&&canWrite(s,host,'desk')
  const target=id==='export'?signature(s,host,project):s.apiUpdated?'c93d7c2':rev
  const seen=result?.seen||(id==='export'?rev:'9a30112')
  const reviewed=result?.reviewed===target
  const reviewer=live&&profilesFor(host,agent.account,s).find(p=>p.tool==='Claude Code'&&p.id!==agent.tabs[0].profile)
  return {id,project,count,seen,host,live,target,reviewed,reviewer,owner:agent?.title,time:result?.time||(id==='export'?localExport.checkedAt:'8:53 AM'),
   branch:id==='export'?localExport.branch:'build',current:live&&seen===target,
   key:JSON.stringify([id,agent?.id,live,seen,target,reviewed,agent&&ruleKey(s,agent,reviewer?.id)])}
 })
}
export function checkBuild(s,device,key,action){
 const row=builds(s).find(r=>r.key===key)
 if(device!=='desk'||!row?.live)return false
 const data=s.releaseReviews??={}
 if(action==='check'&&!row.current)data[row.id]={seen:row.target,time:sampleTime(s)}
 else if(action==='review'&&row.current&&row.reviewer&&!row.reviewed)data[row.id]={seen:row.seen,time:row.time,reviewed:row.target}
 else return false
 return true
}
export const pairKey=rows=>JSON.stringify(rows.map(r=>[r.project,r.host,r.target,r.seen]))
export function testTogether(s,device,key){
 const rows=builds(s)
 if(device!=='desk'||!rows.every(r=>r.current)||key!==pairKey(rows)||s.integration?.key===key)return false
 s.integration={key,time:sampleTime(s),refs:rows.map(r=>r.project+' '+r.target)}
 return true
}
export function recommendation(rows,integration){
 const pending=rows.filter(r=>!r.current)
 if(pending.length)return 'Hold the update. Current checks are missing for '+pending.map(p=>p.project).join(' and ')+'.'
 return 'Both components passed their local checks. '+(integration?.key===pairKey(rows)?'Tested together at '+integration.time+' · '+integration.refs.join(' + ')+'.':'Not tested together.')+' We still need deployment confirmation before promising a release.'
}
