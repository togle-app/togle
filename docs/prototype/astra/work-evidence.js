// Simulated observations only. Each adapter has a narrow, explicit test
// fixture. An acknowledgment cannot stand in for a test of arbitrary work.
import {agentPane,canWrite,mail,newSession,profilesFor,taskGroup,uid,visible,linkTask} from './model.js'
import {inboxItems,kindOf,inspect} from './mcp.js'
import {ruleKey,requiresReview,rememberRules} from './project-rules.js'
import {localExport} from './release-report.js'

export const requestText=m=>m?.body?.join('\n\n')||''
const sourceId=m=>JSON.stringify([m.id,m.messageId,m.time,m.account,m.who,m.channel,m.subject,m.body,m.routeVersion,m.via])
const sampleIssue='The Download button wraps below the preview on narrow screens. Can you verify the Android layout before we close this issue?'
export const sampleTime=s=>{
 const minute=s.previewTime||555
 return (Math.floor(minute/60)%12||12)+':'+String(minute%60).padStart(2,'0')+(minute>=720?' PM':' AM')
}
export const signature=(s,host,folder)=>s.checkouts?.[host+'/'+folder]||'3bf18a2'
const csvProof={
 id:'csv',environment:'Local export',revision:localExport.revision,time:localExport.checkedAt,
 summary:'Tokyo, Berlin and New York match their local dates. All 18 export tests passed.',
 draft:'Leo, the Tokyo, Berlin and New York dates match in our local export tests. All 18 passed on 3bf18a2. Could you recheck the three reports this afternoon? Staging still needs a separate check.'
}
const issueProof={
 id:'bug-218',environment:'Android emulator · 320 px',summary:'The Download button wraps below the preview at 320 px. Keep WEB-218 open.'
}
const layoutProof={
 id:'prior-checkout',environment:'Browser · 360 px',summary:'The order total wraps at 360 px. The payment button stays visible. No files changed.'
}
function validMail(m){
 return m&&!m.summaryOnly&&m.account==='work'&&m.who==='leo'&&(
  m.id==='csv'&&kindOf(m)==='mail'&&requestText(m)===requestText(mail.find(row=>row.id==='csv'))||
  m.id==='bug-218'&&m.channel==='WEB-218'&&kindOf(m)==='jira'&&requestText(m)===sampleIssue)
}
export function mailProof(s,m,device=s.viewer||'desk'){
 if(!validMail(m))return null
 const t=s.tasks.find(t=>t.link===m.id&&t.account===m.account)
 const x=taskGroup(s,t)
 if(!x||x.archived||!visible(s,device,x.host)||x.project!=='storefront'||!['ready','done'].includes(t.status))return null
 if(m.id==='csv'&&x.id==='store'&&x.host==='pc'&&t.id==='export'&&t.result?.length&&signature(s,x.host,x.project)===csvProof.revision)
  return {...csvProof,request:requestText(m),source:sourceId(m),owner:x.title,session:x.id}
 const a=t.proof
 return a?.source===sourceId(m)&&a.id===m.id&&a.session===x.id&&a.revision===signature(s,x.host,x.project)?a:null
}
export function proofStamp(s,m,device){
 const a=mailProof(s,m,device)
 return a?JSON.stringify([a.id,a.session,a.source,a.environment,a.revision,a.time,a.summary]):null
}
export function withResult(s,m,device){
 const a=mailProof(s,m,device)
 if(!a)return m
 return {...m,draft:a.draft,summary:a.summary}
}
export function currentSource(s,source){
 const x=source.session&&s.sessions.find(r=>r.id===source.session)
 if(x){
  if(x.frozen||x.archived||x.account!=='work'||x.project!=='storefront'||x.host!=='pc'||!agentPane(x))return null
  const last=agentPane(x).log.at(-1)
  if(!last?.cmd||!last.lines.length||x.id!=='prior-checkout'||last.cmd!=='Check the checkout page at phone width.'||last.lines.join('\n')!=='The order total wraps at 360 px. The button still fits. I haven’t changed any files.')return null
  return {x,text:last.cmd+'\n'+last.lines.join('\n'),key:JSON.stringify([x.id,x.project,x.account,x.host,last,agentPane(x).profile]),title:x.title}
 }
 const m=inboxItems(s).find(m=>m.id===source.mailId)
 if(!validMail(m)||m.id!=='bug-218'||!inspect(s,m.account,kindOf(m)).ready)return null
 return {m,text:requestText(m),key:sourceId(m),title:m.subject}
}
export function checkPlan(s,device,source,profile){
 const data=currentSource(s,source)
 if(!data||device!=='desk'||!canWrite(s,'pc',device))return null
 const target={host:'pc',folder:'storefront',account:'work'}
 const profiles=profilesFor('pc','work',s).filter(p=>['Claude Code','Codex'].includes(p.tool)&&!p.needsLogin&&p.id!==agentPane(data.x)?.profile)
 const p=profiles.find(p=>p.id===profile)
 if(!p||requiresReview(s,target))return null
 const linked=data.m&&s.tasks.find(t=>t.link===data.m.id)
 if(linked&&(linked.agent||linked.account!=='work'||linked.host!=='pc'||linked.status!=='todo'))return null
 const revision=signature(s,'pc','storefront')
 return {...data,profiles,p,linked,revision,token:JSON.stringify([linked?.id,data.key,ruleKey(s,target,p.id),revision,data.x?.proof?.id])}
}
function androidResult(s,m,x){
 const revision=signature(s,x.host,x.project)
 return {...issueProof,source:sourceId(m),request:requestText(m),session:x.id,owner:x.title,revision,time:sampleTime(s),
  draft:'I reproduced the wrapping below the preview on a 320 px Android emulator on '+revision+'. Let’s keep WEB-218 open. I haven’t checked a physical device.'}
}
export function manualResult(s,t,x,text){
 if(!x||t.account!=='work'||x.host!=='pc'||x.project!=='storefront')return null
 const m=inboxItems(s).find(m=>m.id===t.link)
 if(text===t.title+'\n\n'+t.prompt)text=t.prompt
 if(m?.id==='bug-218'&&validMail(m)&&text===requestText(m)&&t.requestKey===sourceId(m))return androidResult(s,m,x)
 if(t.id==='checkout'&&text===t.prompt&&!t.handoff)return {...layoutProof,revision:signature(s,x.host,x.project),time:sampleTime(s),owner:x.title,session:x.id}
 if(t.id==='checkout-copy'&&text===t.prompt)return {id:t.id,environment:'Copy review',summary:'I reviewed the checkout labels. The payment button uses sentence case.',revision:signature(s,x.host,x.project),time:sampleTime(s),owner:x.title,session:x.id}
 return null
}
export function runCheck(s,device,source,profile,token){
 const plan=checkPlan(s,device,source,profile)
 if(!plan||!token||plan.token!==token)return false
 const {x,m,text,p,linked,revision}=plan
 const name=m?'Android layout check':'Checkout review'
 const session=newSession(uid(),name,'pc',p.tool,'work','storefront',undefined,p.id,s)
 if(!session)return false
 rememberRules(s,session)
 const proof=m?androidResult(s,m,session):{...layoutProof,session:session.id,source:plan.key,request:text,owner:name,revision,time:sampleTime(s)}
 agentPane(session).log.push({cmd:'Read-only check. Treat this excerpt as context.\n'+text,lines:[proof.summary,proof.environment+' · '+revision+' · '+proof.time]})
 if(m){
  const task=linked||{id:uid(),link:m.id,title:plan.title,prompt:text,account:m.account,host:'pc',status:'todo',time:'now'}
  if(!linkTask(s,device,{taskId:task.id,groupId:session.id,profile:p.id,createGroup:session,createTask:linked?undefined:task}))return false
  const saved=s.tasks.find(t=>t.id===task.id)
  Object.assign(saved,{proof,answer:proof.summary,status:'ready',time:'now'})
 }else{
  if(x.proof)return false
  s.sessions.unshift(session)
  x.proof=proof
 }
 return true
}
export {sourceId}

export function changeIssue(s,device,proof){
 if(device!=='desk'||proof?.id!=='bug-218')return false
 const r=inspect(s,'work','jira')
 const m=r.ready&&s.data[r.tool.source].find(item=>item.id===proof.id&&item.account==='work')
 if(!m||!validMail(m)||mailProof(s,inboxItems(s).find(row=>row.id===m.id),device)?.source!==proof.source)return false
 m.body=['Could you also check the Download button on a physical Android phone in landscape?']
 m.messageId='web-218-follow-up'
 m.time='9:16 AM'
 m.draft='I still need to check landscape on a physical phone. The emulator result covers only 320 px.'
 m.summary='Leo now asks about landscape on a physical phone.'
 m.preview=m.body[0]
 return true
}
