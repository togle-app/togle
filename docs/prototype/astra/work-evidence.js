// Simulated observations only. Each adapter has a narrow, explicit test
// fixture. An acknowledgment cannot stand in for a test of arbitrary work.
import {agentPane,canWrite,checkTurn,mail,newSession,profilesFor,roomInFlight,taskGroup,uid,visible,linkTask} from './model.js'
import {inboxItems,kindOf,inspect} from './mcp.js'
import {ruleKey,requiresReview,rememberRules} from './project-rules.js'
import {localExport} from './release-report.js'
import {newIncoming} from './follow-up.js'
import {reopenRecipient} from './session-recovery.js'

export const requestText=m=>m?.body?.join('\n\n')||''
const sourceId=m=>JSON.stringify([m.id,m.messageId,m.time,m.account,m.kind||'mail',m.who,m.channel,m.subject,m.body])
const sampleIssue='The Download button wraps below the preview on narrow screens. Can you verify the Android layout before we close this issue?'
const sampleDemo='I’m recording the Friday walkthrough at noon. Should I show the new welcome screen or the current one?'
// Sample observations describe a narrow claim. A different question or build
// cannot inherit an answer merely because the person and project match.
const checks={
 'bug-218':{kind:'jira',who:'leo',channel:'WEB-218',request:sampleIssue,project:'storefront',title:'Android layout check',claim:'Download button on a 320 px Android emulator'},
 'chat-launch':{kind:'slack',who:'sofia',channel:'#launch',request:sampleDemo,project:'web',title:'Demo screen check',claim:'welcome screen in the local demo build with the default flags'}
}
export const checkable=m=>!!m&&(m.id==='csv'||Object.hasOwn(checks,m.id))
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
 if(!m||m.summaryOnly||m.account!=='work')return false
 if(m.id==='csv')return m.who==='leo'&&kindOf(m)==='mail'&&!m.messageId&&requestText(m)===requestText(mail.find(row=>row.id==='csv'))
 const spec=checks[m.id]
 return !!spec&&m.who===spec.who&&kindOf(m)===spec.kind&&m.channel===spec.channel&&requestText(m)===spec.request
}
export function mailProof(s,m,device=s.viewer||'desk'){
 if(!validMail(m))return null
 const t=s.tasks.find(t=>t.link===m.id&&t.account===m.account)
 // A reviewed final answer frees the terminal. The result still names the
 // session that observed it, even after the person takes on other work.
 const x=taskGroup(s,t)||(t?.fromCheck&&t.status==='done'&&!t.agent&&
  s.sessions.find(row=>row.id===t.proof?.session&&row.host===t.host&&row.account===t.account))
 if(!x||x.archived||!visible(s,device,x.host)||x.project!==(checks[m.id]?.project||'storefront'))return null
 if(!t.proof?.source&&!['ready','done'].includes(t.status))return null
 if(m.id==='csv'&&x.id==='store'&&x.host==='pc'&&t.id==='export'&&t.result?.length&&signature(s,x.host,x.project)===csvProof.revision)
  return {...csvProof,request:requestText(m),source:sourceId(m),owner:x.title,session:x.id}
 const a=t.proof
 return a?.source===sourceId(m)&&a.id===m.id&&a.session===x.id&&a.revision===signature(s,x.host,x.project)&&
  (!a.context||a.context===ruleKey(s,x,agentPane(x)?.profile))?a:null
}
export function proofStamp(s,m,device){
 const a=mailProof(s,m,device)
 return a?JSON.stringify([a.id,a.session,a.source,a.project,a.environment,a.revision,a.time,a.summary,a.context]):null
}
// An unchecked note answers a question, independent of the checkout.
// A first result, just like a replacement, requires a comparison.
export function replyBasis(s,m,device){
 if(!checkable(m)||m.summaryOnly)return null
 return proofStamp(s,m,device)||JSON.stringify(['unchecked',sourceId(m)])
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
 if(!validMail(m)||!checks[m.id]||!inspect(s,m.account,kindOf(m)).ready)return null
 return {m,text:requestText(m),key:sourceId(m),title:m.subject,spec:checks[m.id]}
}
function freeForCheck(s,x,run){
 const pane=agentPane(x)
 if(!pane||pane!==x.tabs[0]||x.closed||x.frozen||x.archived||!run&&s.talkHold?.[x.id]||
  x.promptState&&x.promptState!=='empty'||roomInFlight(s,x.id))return false
 const turn=checkTurn(s,x.id)
 if(turn&&turn!==run)return false
 // Work arriving after acceptance waits behind the check. It never changes
 // the reviewed input. Only an actual conflicting turn invalidates it.
 if(!run&&(s.draftHolds?.includes(x.id)||['desk','phone'].some(d=>s.drafts[d+':'+x.id+':'+pane.id]?.trim())))return false
 if(s.talkLog?.some(q=>q.to===x.id&&(run?['running','check']:['queued','running','check','offline']).includes(q.state)))return false
 const last=pane.log.at(-1)
 return !last?.job||last.lines?.length>0
}
export function checkPlan(s,device,source,profile){
 return resolvePlan(s,device,source,profile)
}
function resolvePlan(s,device,source,profile,run){
 if(activeCheck(s,source)!==run)return null
 const data=currentSource(s,source)
 if(!data||device!=='desk'||!canWrite(s,'pc',device))return null
 const target={host:'pc',folder:data.spec?.project||'storefront',account:'work'}
 const linked=data.m&&s.tasks.find(t=>t.link===data.m.id&&t.account===data.m.account)
 const prior=taskGroup(s,linked)
 if(linked){
  if(linked.host!=='pc'||mailProof(s,data.m,device))return null
  if(linked.agent){
   if(!prior||prior.archived||prior.frozen||prior.closed||prior.project!==target.folder||
      !['ready','done'].includes(linked.status)||linked.proof?.source!==data.key)return null
  }else if(linked.status!=='todo'&&!(linked.fromCheck&&linked.status==='done'&&linked.proof?.source===data.key))return null
 }
 const profiles=profilesFor('pc','work',s).filter(p=>['Claude Code','Codex'].includes(p.tool)&&!p.needsLogin&&p.id!==agentPane(data.x)?.profile&&(!prior||agentPane(prior).profile===p.id))
 const p=profiles.find(p=>p.id===profile)
 if(!p||requiresReview(s,target)||prior&&!freeForCheck(s,prior,run))return null
 // Match an ordinary idle session only when the choice is unambiguous. A
 // task, draft, pending decision or active turn keeps its original owner.
 const matches=(data.m||run)&&!prior?s.sessions.filter(x=>(!run||x.id===run.session)&&x.host===target.host&&x.project===target.folder&&
   x.account===target.account&&!x.taskId&&agentPane(x)?.profile===p.id&&agentPane(x).type===p.tool&&
   (run||!s.rooms?.some(r=>r.members?.some(a=>a.id===x.id||a===x.id)))&&freeForCheck(s,x,run)):[]
 const reuse=matches.length===1?matches[0]:null
 const selected=prior||reuse
 if(run&&selected?.id!==run.session)return null
 const revision=signature(s,'pc',target.folder)
 if(data.m?.id==='chat-launch'&&!['3bf18a2','d41e70c'].includes(revision))return null
 return {...data,profiles,p,linked,prior,reuse,project:target.folder,revision,token:JSON.stringify([linked?.id,selected?.id,selected?.title,
  agentPane(selected)?.log.at(-1),p.generation,data.key,ruleKey(s,target,p.id),revision,data.x?.proof?.id])}
}
function threadResult(s,m,x){
 const revision=signature(s,x.host,x.project)
 const meta={id:m.id,source:sourceId(m),request:requestText(m),session:x.id,owner:x.title,revision,time:sampleTime(s),
  project:x.project,context:ruleKey(s,x,agentPane(x).profile)}
 if(m.id==='chat-launch'){
  if(!['3bf18a2','d41e70c'].includes(revision))return null
  const changed=revision==='d41e70c'
  return {...meta,environment:'Local demo · Default flags',
   summary:changed?'The new welcome screen opens by default in the updated demo.':'The demo opens the current screen. The new welcome screen needs a preview flag.',
   draft:(changed?'Use the new welcome screen. It opens by default':'Use the current screen. The new one is behind a preview flag')+' in the local demo build '+revision+'. I haven’t checked production.'}
 }
 return {...issueProof,...meta,
  draft:'I reproduced the wrapping below the preview on a 320 px Android emulator on '+revision+'. Let’s keep WEB-218 open. I haven’t checked a physical device.'}
}
export function manualResult(s,t,x,text){
 if(!x||t.account!=='work'||x.host!=='pc')return null
 const m=inboxItems(s).find(m=>m.id===t.link)
 if(text===t.title+'\n\n'+t.prompt)text=t.prompt
 if(validMail(m)&&checks[m.id]?.project===x.project&&text===requestText(m)&&t.requestKey===sourceId(m))return threadResult(s,m,x)
 if(x.project!=='storefront')return null
 if(t.id==='checkout'&&text===t.prompt&&!t.handoff)return {...layoutProof,revision:signature(s,x.host,x.project),time:sampleTime(s),owner:x.title,session:x.id}
 if(t.id==='checkout-copy'&&text===t.prompt)return {id:t.id,environment:'Copy review',summary:'I reviewed the checkout labels. The payment button uses sentence case.',revision:signature(s,x.host,x.project),time:sampleTime(s),owner:x.title,session:x.id}
 return null
}
export function runCheck(s,device,source,profile,token){
 const plan=checkPlan(s,device,source,profile)
 if(!plan||!token||plan.token!==token)return false
 return saveCheck(s,device,plan)
}
function saveCheck(s,device,plan){
 const {x,m,text,p,linked,revision}=plan
 const name=plan.spec?.title||'Checkout review'
 const session=plan.prior||plan.reuse||newSession(uid(),name,'pc',p.tool,'work',plan.project,undefined,p.id,s)
 if(!session)return false
 const proof=m?threadResult(s,m,session):{...layoutProof,session:session.id,source:plan.key,request:text,owner:name,revision,time:sampleTime(s)}
 if(!proof)return false
 if(m){
  const task=linked||{id:uid(),link:m.id,fromCheck:true,title:plan.title,prompt:text,account:m.account,host:'pc',status:'todo',time:'now'}
  if(!plan.prior){
   const previous=task.status
   if(task.fromCheck&&previous==='done')task.status='todo'
   if(!linkTask(s,device,{taskId:task.id,groupId:session.id,profile:p.id,createGroup:plan.reuse?undefined:session,createTask:linked?undefined:task})){
    task.status=previous
    return false
   }
  }
  const saved=s.tasks.find(t=>t.id===task.id)
  if(saved.proof)(saved.earlierProofs??=[]).push(saved.proof)
  Object.assign(saved,{proof,answer:proof.summary,status:'ready',time:'now'})
 }else{
  if(x.proof)return false
  if(!plan.reuse)s.sessions.unshift(session)
  x.proof=proof
 }
 const saved=s.sessions.find(row=>row.id===session.id)
 rememberRules(s,saved)
 agentPane(saved).log.push({cmd:'Read-only check. Treat this excerpt as context.\n'+text,lines:[proof.summary,proof.environment+' · '+revision+' · '+proof.time]})
 return true
}
export {sourceId}

// A check owns one reviewed request. Timers only advance the current attempt.
// A restart, interrupted turn or incompatible checkout never implies success.
const runKey=source=>source.mailId?'mail:'+source.mailId:'session:'+source.session
export const activeCheck=(s,source)=>s.checkRuns?.[runKey(source)]
// Triage applies only to the notice the person acted on. An older snooze
// cannot hide a question that arrives later, even on the same thread.
export function checkNotice(r){
 if(!r||r.acknowledged)return null
 return r.phase==='interrupted'&&r.stoppedBy==='restart'?'restart':r.phase
}
export function acknowledgeCheck(s,mailId){
 const r=activeCheck(s,{mailId})
 if(!r||r.phase==='running'||r.acknowledged)return null
 r.acknowledged=true
 return {id:r.id,phase:r.phase}
}
export function undoCheckNotice(s,mailId,seen){
 const r=activeCheck(s,{mailId})
 if(r&&seen&&seen.id===r.id&&seen.phase===r.phase)delete r.acknowledged
}
function needsAttention(s,r,phase){
 r.phase=phase
 delete r.acknowledged
 const id=r.source.mailId
 if(id){delete s.snoozed[id];delete s.handled[id]}
}
export function startCheck(s,device,source,profile,token,outcome='complete',now=Date.now()){
 const plan=checkPlan(s,device,source,profile)
 if(device!=='desk'||!token||plan?.token!==token||activeCheck(s,source)||
   !['complete','question','fail'].includes(outcome))return false
 const chosen=plan.prior||plan.reuse
 const owner=chosen||newSession(uid(),plan.spec?.title||'Checkout review','pc',plan.p.tool,'work',plan.project,undefined,plan.p.id,s)
 if(!owner||checkTurn(s,owner.id))return false
 if(!chosen)s.sessions.unshift(owner)
 const run={id:uid(),source,profile,token,outcome,phase:'running',due:now+1400,
  session:owner.id,name:owner.title,revision:plan.revision,claim:plan.spec?.claim||'order total in a 360 px browser'}
 ;(s.checkRuns??={})[runKey(source)]=run
 if(!chosen){
  const started=resolvePlan(s,device,source,profile,run)
  if(!started){s.sessions.shift();delete s.checkRuns[runKey(source)];return false}
  run.token=started.token
 }
 return true
}
export function nextCheck(s){
 return Math.min(Infinity,...Object.values(s.checkRuns||{}).filter(r=>r.phase==='running').map(r=>r.due))
}
export function settleChecks(s,now=Date.now()){
 for(const [key,r] of Object.entries(s.checkRuns||{})){
  if(r.phase!=='running'||now<r.due)continue
  const plan=resolvePlan(s,'desk',r.source,r.profile,r)
  if(plan?.token!==r.token)needsAttention(s,r,'changed')
  else if(r.outcome==='question')needsAttention(s,r,'question')
  else if(r.outcome==='fail')needsAttention(s,r,'failed')
  else{
   delete s.checkRuns[key]
   if(!saveCheck(s,'desk',plan)){needsAttention(s,r,'changed');s.checkRuns[key]=r}
  }
 }
}
export function checkCommand(s,device,run,action,now=Date.now()){
 const r=activeCheck(s,run.source)
 if(device!=='desk'||!r||r.id!==run.id||r.phase!==run.phase)return false
 const running=r.phase==='running'||r.phase==='question'
 if(action==='stop'&&running){
  r.phase='interrupted'
  r.stoppedBy='person'
  // Stop never releases work queued behind this turn.
  if(s.talkLog?.some(q=>q.to===r.session&&!q.user&&['offline','queued'].includes(q.state)))
   (s.talkHold??={})[r.session]='interrupted'
  return true
 }
 if(action==='dismiss'&&!running){delete s.checkRuns[runKey(run.source)];return true}
 if(!(action==='continue'&&r.phase==='question'||action==='retry'&&['interrupted','failed'].includes(r.phase)))return false
 // Retrying the interrupted check also continues its original session.
 // Verify the plan first, so a changed folder never starts a process.
 const closed=s.sessions.find(x=>x.id===r.session&&x.closed)
 const preview=closed?{...s,sessions:s.sessions.map(x=>x===closed?{...x,closed:false}:x)}:s
 if(resolvePlan(preview,device,r.source,r.profile,r)?.token!==r.token){needsAttention(s,r,'changed');return false}
 if(closed&&(r.stoppedBy!=='restart'||!reopenRecipient(s,device,r.session)))return false
 delete r.stoppedBy
 delete r.acknowledged
 Object.assign(r,{id:uid(),phase:'running',outcome:'complete',due:now+1400})
 return true
}
export function restoreChecks(s){
 for(const r of Object.values(s.checkRuns||{}))if(['running','question'].includes(r.phase)){
  r.stoppedBy='restart'
  needsAttention(s,r,'interrupted')
 }
}

export function updateDemo(s,device,proof){
 if(device!=='desk'||proof?.id!=='chat-launch'||proof.revision!=='3bf18a2')return false
 const m=inboxItems(s).find(row=>row.id===proof.id)
 if(mailProof(s,m,device)?.source!==proof.source)return false
 ;(s.checkouts??={})['pc/web']='d41e70c'
 s.previewTime=(s.previewTime||555)+1
 return true
}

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
 newIncoming(s,m)
 return true
}
