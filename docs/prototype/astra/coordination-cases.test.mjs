import assert from 'node:assert/strict'
import test from 'node:test'
import {agentPane,seed,setPhoneGrant,startTaskTurn,taskGroup,unlinkTask,updateTask} from './model.js'
import {changeTask,taskControl} from './goals.js'
import {finishRelease,resumeRelease} from './attention.js'
import {sessionCases} from './cases-sessions.js'
import {caseView,sampleState} from './case-seeds.js'
import {
 canMessage,commandOffer,coordinatorTitle,currentCommand,decideCommand,deliverMessages,deliveryProblem,dismissReceipt,linkedAgents,manageTeam,memberView,previewMessages,
 readTeam,reviewLifetime,sameResult,saveTeam,sessionById,sessionStatus,settleMessages,setupProblem,teamAccess,visibleTurns
} from './coordination.js'

const terminal=(s,id)=>agentPane(sessionById(s,id)).log
const current=(s,id)=>s.tasks.find(t=>t.id===id)
const receipts=s=>sessionById(s,'friday').geni.turns.at(-1).items.map(i=>i.receipt)
const review=(s,ids=['store','api'],device='desk')=>previewMessages(s,device,'friday',ids,'Check your part','r1')
const promotion=(s,id,members=[])=>{
 const x=sessionById(s,id)
 return {id,existing:true,title:x.title,account:x.account,host:x.host,profile:agentPane(x)?.profile,
  project:x.project,members,revision:x.geni?.revision||0}
}

const sessionTrial=(area,slug)=>{
 const trial=sessionCases.find(group=>group.key===area).items.find(item=>item[0]===slug)[2]
 return sampleState('daily',trial.entry,trial.layout,trial)
}

const draftChild=(patch={})=>({id:'check',title:'Verify staging',host:'vps',project:'api-server',account:'work',profile:'work-claude',...patch})
const newLead=(patch={})=>({id:'launch',title:'Launch',host:'pc',project:'storefront',account:'work',profile:'work-codex',members:[],...patch})

test('Geni always requires a child, including on conversion and editing',()=>{
 const s=seed()
 const before=structuredClone(s)
 for(const plan of [newLead(),promotion(s,'store'),promotion(s,'friday')]){
  assert.match(setupProblem(s,'desk',plan),/at least one/)
  assert.equal(saveTeam(s,'desk',plan),false)
  assert.deepEqual(s,before)
 }
})

test('one save can reuse an existing agent and create ordinary children on two computers',()=>{
 const s=seed(),store=sessionById(s,'store')
 const initial=structuredClone(store)
 const web=draftChild({id:'build-web',title:'Build web',host:'pc',project:'web',profile:'work-codex'})
 const plan=newLead({members:['store'],newChildren:[draftChild(),web],readOnly:['check']})
 const total=s.sessions.length
 assert.equal(setupProblem(s,'desk',plan),'')
 assert.equal(s.sessions.length,total)
 assert.ok(saveTeam(s,'desk',plan))
 const lead=sessionById(s,plan.id)
 assert.equal(s.sessions.length,total+3)
 assert.deepEqual(lead.geni.members,['store','check','build-web'])
 assert.deepEqual(store,initial)
 assert.equal(sessionById(s,'store'),store)
 const remote=sessionById(s,'check')
 assert.equal(remote.geni,undefined)
 assert.equal(agentPane(remote).profile,'work-claude')
 assert.equal(remote.host,'vps')
 assert.equal(remote.project,'api-server')
 assert.equal(canMessage(s,'desk',lead,remote),false)
 assert.equal(canMessage(s,'desk',lead,sessionById(s,'build-web')),true)
 assert.equal(saveTeam(s,'desk',plan),false)
 assert.equal(s.sessions.length,total+3)
})

test('failed child creation is atomic across new sessions, conversions and edits',()=>{
 const s=seed()
 const before=structuredClone(s)
 for(const base of [newLead(),promotion(s,'store'),promotion(s,'friday')]){
  for(const patch of [{id:base.id},{id:'check'},{id:'web'},{account:'personal'},{title:'  '},{project:' '},{host:'pc'},{profile:'personal-codex-remote'},{profile:''}]){
   const plan={...base,newChildren:[draftChild(),draftChild({id:'second',...patch})]}
   assert.equal(saveTeam(s,'desk',plan),false)
   assert.deepEqual(s,before)
  }
 }
 const plan={...promotion(s,'store'),newChildren:[draftChild()]}
 assert.equal(setupProblem(s,'phone',plan),'')
 setPhoneGrant(s,'desk','vps','terminal',false)
 assert.equal(saveTeam(s,'phone',plan),false)
 s.live.vps=false
 assert.equal(saveTeam(s,'desk',plan),false)
 assert.deepEqual(s.sessions,before.sessions)
})

test('converting the only child is blocked until the parent has a replacement',()=>{
 const s=seed(),friday=sessionById(s,'friday'),store=sessionById(s,'store')
 assert.ok(saveTeam(s,'desk',promotion(s,'friday',['store'])))
 const plan={...promotion(s,'store'),newChildren:[draftChild()]}
 assert.match(setupProblem(s,'desk',plan),/only child of Friday release/)
 assert.equal(saveTeam(s,'desk',plan),false)
 assert.equal(sessionById(s,'check'),undefined)
 assert.deepEqual(friday.geni.members,['store'])
 assert.ok(saveTeam(s,'desk',{...promotion(s,'friday',['store']),newChildren:[draftChild({id:'backup'})]}))
 assert.ok(saveTeam(s,'desk',plan))
 assert.deepEqual(friday.geni.members,['backup'])
 assert.deepEqual(store.geni.members,['check'])
 assert.equal(taskGroup(s,current(s,'export')),store)
 assert.ok(manageTeam(s,'desk','store','convert'))
 assert.ok(sessionById(s,'check'))
})

test('a read-only policy also applies to newly created children',()=>{
 const s=seed()
 s.prefs.shared.worker='Read only'
 const plan=newLead({newChildren:[draftChild()]})
 assert.equal(saveTeam(s,'desk',plan),false)
 assert.ok(saveTeam(s,'desk',{...plan,readOnly:['check']}))
 assert.equal(canMessage(s,'desk',sessionById(s,'launch'),sessionById(s,'check')),false)
})

test('editing a partial team on the phone leaves a hidden read-only worker untouched',()=>{
 const s=sessionTrial('geni','restricted')
 const lead=sessionById(s,'friday')
 assert.deepEqual(linkedAgents(s,'phone',lead).map(x=>x.id),['store'])
 assert.ok(saveTeam(s,'phone',promotion(s,'friday',['store','web'])))
 assert.deepEqual(new Set(lead.geni.members),new Set(['store','api','web']))
 assert.deepEqual(lead.geni.readOnly,['api'])
 assert.equal(canMessage(s,'desk',lead,sessionById(s,'api')),false)
 assert.equal(readTeam(s,'phone','friday','Read Remote PC','api'),false)
 assert.ok(saveTeam(s,'phone',promotion(s,'friday',[])))
 assert.deepEqual(lead.geni.members,['api'])
 assert.deepEqual(lead.geni.readOnly,['api'])
 assert.deepEqual(linkedAgents(s,'phone',lead),[])
 assert.equal(saveTeam(s,'desk',promotion(s,'friday',[])),false)
})

test('restoring the original CLI resumes the same named session and never chooses a fallback',()=>{
 const s=sessionTrial('geni','missing-cli')
 const lead=sessionById(s,'friday')
 assert.equal(teamAccess(s,'desk',lead),'missing')
 assert.equal(sessionStatus(s,'desk',lead),'paused')
 assert.equal(readTeam(s,'desk','friday','Read progress'),false)
 assert.equal(deliverMessages(s,'desk',review(s)),false)
 assert.equal(agentPane(lead).profile,'local-claude')
 s.profiles.find(p=>p.id==='local-claude').hidden=false
 assert.equal(teamAccess(s,'desk',lead),'online')
 assert.ok(readTeam(s,'desk','friday','Read progress'))
 assert.deepEqual(lead.geni.turns[0].items.map(x=>x.id),['store','api'])
})

test('an outdated confirmation cannot convert or rename after pause and resume on another device',()=>{
 const s=sessionTrial('geni','revision')
 const original=promotion(s,'friday',['store','api'])
 assert.ok(manageTeam(s,'desk','friday','pause'))
 assert.ok(manageTeam(s,'desk','friday','resume'))
 assert.equal(manageTeam(s,'phone','friday','convert',original.revision),false)
 assert.equal(saveTeam(s,'phone',{...original,title:'Stale'}),false)
 assert.equal(coordinatorTitle(sessionById(s,'friday')),'Friday release')
})

test('the expiry case starts with a stale desktop review and refreshes with a new ticket',()=>{
 const trial=sessionCases.find(group=>group.key==='messages').items.find(item=>item[0]==='expiry')[2]
 const s=sessionTrial('messages','expiry')
 const {dialog}=caseView(trial,'desk')
 assert.equal(caseView(trial,'phone').dialog,undefined)
 assert.equal(dialog.name,'teamMessage')
 assert.equal(dialog.reviewAge,reviewLifetime)
 const {id,only,request}=dialog
 const plan=previewMessages(s,'desk',id,[only],request,'expired',undefined,Date.now()-dialog.reviewAge)
 assert.equal(deliverMessages(s,'desk',plan),false)
 assert.equal(terminal(s,only).length,0)
 const fresh=previewMessages(s,'desk',id,[only],request,'fresh')
 assert.equal(deliverMessages(s,'desk',fresh),true)
 assert.equal(deliverMessages(s,'desk',fresh),false)
 assert.equal(terminal(s,only).length,1)
})

test('command reviews are live, device bound, single use and never run or replay command text',()=>{
 for(const [action,device] of [['approve','desk'],['deny','phone']]){
  const s=sessionTrial('commands','approve')
  const task=current(s,'notes'),session=taskGroup(s,task)
  const drafts=structuredClone(s.drafts)
  const peer=device==='phone'?'desk':'phone'
  const offer=commandOffer(s,device,'notes'),other=commandOffer(s,peer,'notes')
  assert.ok(offer&&other)
  assert.notEqual(offer.token,other.token)
  assert.equal(currentCommand(s,device,offer),session)
  assert.equal(decideCommand(s,peer,offer,action),false)
  assert.equal(decideCommand(s,peer,{...offer,device:peer},action),false)
  assert.equal(decideCommand(s,device,{...offer,command:'git status'},action),false)
  assert.equal(decideCommand(s,device,{...offer,request:'older'},action),false)
  assert.equal(decideCommand(s,device,offer,'always'),false)
  assert.equal(terminal(s,'release').length,0)
  assert.ok(decideCommand(s,device,offer,action))
  settleMessages(s)
  assert.equal(task.status,'ready')
  assert.equal(task.commandReview.state,action==='approve'?'approved':'denied')
  assert.equal(terminal(s,'release').length,1)
  assert.deepEqual(agentPane(session).history,[])
  assert.deepEqual(s.drafts,drafts)
  assert.ok(!JSON.stringify(terminal(s,'release')).includes(offer.command))
  assert.match(task.answer,/No command ran/)
  assert.equal(commandOffer(s,peer,'notes'),null)
  assert.equal(decideCommand(s,device,offer,action),false)
  assert.equal(decideCommand(s,peer,other,action==='approve'?'deny':'approve'),false)
  assert.equal(terminal(s,'release').length,1)
 }
})

test('a pending request protects the master runner, task, role, draft and link until a live decision',()=>{
 const s=sessionTrial('commands','approve'),task=current(s,'notes')
 const before=structuredClone(s)
 assert.equal(sessionStatus(s,'desk',taskGroup(s,task)),'waiting')
 for(const action of ['stop','reply','mark'])assert.equal(taskControl(s,'desk',task,action),false)
 assert.equal(startTaskTurn(s,'phone','notes','release','yes','bad-job'),false)
 assert.equal(unlinkTask(s,'desk','release','notes'),false)
 assert.equal(saveTeam(s,'desk',promotion(s,'release')),false)
 assert.deepEqual(s,before)
 assert.ok(decideCommand(s,'phone',commandOffer(s,'phone','notes'),'deny'))
 assert.equal(startTaskTurn(s,'desk','notes','release','Revise the summary','first-job'),true)
 assert.equal(commandOffer(s,'desk','notes'),null)
})

test('revocation and reconnection discard the old offer without answering or replaying it',()=>{
 for(const [drop,restore] of [
  [s=>setPhoneGrant(s,'desk','vps','terminal',false),s=>setPhoneGrant(s,'desk','vps','terminal',true)],
  [s=>{s.live.vps=false},s=>{s.live.vps=true}],
  [s=>{s.live.phone=false},s=>{s.live.phone=true}],
  [s=>{s.membership.paired=false},s=>{s.membership.paired=true}],
  [s=>{s.prefs.shared.signedIn=false},s=>{s.prefs.shared.signedIn=true}],
  [s=>{agentPane(sessionById(s,'release')).cwd='outside'},s=>{agentPane(sessionById(s,'release')).cwd='storefront'}],
  [s=>{agentPane(sessionById(s,'release')).id='other'},s=>{agentPane(sessionById(s,'release')).id='root'}]
 ]){
  const s=sessionTrial('commands','revoke')
  const previous=commandOffer(s,'phone','notes')
  drop(s)
  assert.equal(decideCommand(s,'phone',previous,'approve'),false)
  settleMessages(s)
  assert.equal(commandOffer(s,'phone','notes'),null)
  restore(s)
  settleMessages(s)
  assert.equal(decideCommand(s,'phone',previous,'approve'),false)
  assert.equal(current(s,'notes').commandReview.state,'pending')
  assert.equal(terminal(s,'release').length,0)
  const fresh=commandOffer(s,'phone','notes')
  assert.notEqual(fresh.token,previous.token)
  assert.ok(decideCommand(s,'phone',fresh,'deny'))
 }
})

test('no remote command is exposed from an unsupported, incomplete, read-only or transcript-only request',()=>{
 const locked=sessionTrial('commands','view')
 assert.equal(commandOffer(locked,'phone','notes'),null)
 assert.ok(commandOffer(locked,'desk','notes'))
 const local=sessionTrial('commands','local')
 for(const device of ['desk','phone'])assert.equal(commandOffer(local,device,'notes'),null)
 const s=sessionTrial('commands','race')
 const before=commandOffer(s,'desk','notes')
 const request=current(s,'notes').commandReview
 request.command+='\u200b'
 assert.equal(decideCommand(s,'desk',before,'approve'),false)
 assert.equal(commandOffer(s,'desk','notes'),null)
 terminal(s,'release').push({cmd:before.command,lines:['Approve once']})
 delete current(s,'notes').commandReview
 settleMessages(s)
 assert.equal(commandOffer(s,'desk','notes'),null)
 assert.equal(decideCommand(s,'desk',before,'approve'),false)
})

test('stopped staging stays on its owning CLI until resumed from the task',()=>{
 const s=seed(),task=current(s,'api')
 assert.ok(deliverMessages(s,'desk',review(s,['api'])))
 assert.ok(changeTask(s,'desk',task,'stop'))
 settleMessages(s)
 assert.match(memberView(s,sessionById(s,'api')).summary,/checks stopped/)
 assert.deepEqual(receipts(s),['queued'])
 assert.equal(startTaskTurn(s,'desk','api','api','test','bad-job'),false)
 assert.equal(unlinkTask(s,'desk','api','api'),false)
 assert.equal(finishRelease(s,'desk'),false)
 assert.ok(resumeRelease(s,'desk',s.release.version))
 assert.ok(finishRelease(s,'desk'))
 settleMessages(s)
 assert.deepEqual(receipts(s),['received'])
})

test('a message review has one device and a fixed fifteen-minute window',()=>{
 const s=seed(),plan=review(s)
 assert.equal(reviewLifetime,15*60*1000)
 assert.equal(deliveryProblem(s,'desk',plan,plan.openedAt+reviewLifetime-1),'')
 assert.match(deliveryProblem(s,'desk',plan,plan.openedAt+reviewLifetime),/expired/)
 assert.match(deliveryProblem(s,'desk',plan,plan.openedAt-1),/expired/)
 assert.equal(deliverMessages(s,'phone',plan),false)
 assert.equal(deliverMessages(s,'desk',{...plan,openedAt:Date.now()-reviewLifetime}),false)
 assert.equal(deliverMessages(s,'desk',{...plan,openedAt:undefined}),false)
 assert.deepEqual(terminal(s,'store'),[])
 assert.deepEqual(terminal(s,'api'),[])
 assert.equal(deliverMessages(s,'desk',review(s)),true)
 assert.equal(deliverMessages(s,'desk',plan),false)
})

test('invalid or oversized reviews cannot deliver even the valid recipients',()=>{
 const s=seed()
 for(const ids of [[],null,['store','store'],['friday'],['shell'],['absent']])
  assert.equal(previewMessages(s,'desk','friday',ids),null)
 for(const items of [[],null,'store',[null],[{}]])
  assert.equal(deliverMessages(s,'desk',{...review(s),items}),false)
 for(const text of [undefined,null,1,'  ','x'.repeat(1001)]){
  const plan=review(s)
  plan.items[1].text=text
  assert.equal(deliverMessages(s,'desk',plan),false)
  assert.equal(terminal(s,'store').length,0)
  assert.equal(terminal(s,'api').length,0)
 }
 const ok=review(s)
 ok.items[1].text='x'.repeat(1000)
 assert.equal(deliverMessages(s,'desk',ok),true)
})

test('a review cannot target a replaced pane, even if the task and profile names match',()=>{
 const s=seed(),plan=review(s)
 agentPane(sessionById(s,'api')).id='replacement'
 assert.match(deliveryProblem(s,'desk',plan),/changed/)
 assert.equal(deliverMessages(s,'desk',plan),false)
 assert.equal(terminal(s,'store').length,0)
})

test('one approval gives each agent its own receipt and leaves the active turn intact',()=>{
 const s=seed(),original=structuredClone(s.tasks)
 const plan=review(s)
 assert.ok(deliverMessages(s,'desk',plan))
 settleMessages(s)
 assert.deepEqual(receipts(s),['received','queued'])
 assert.deepEqual(s.tasks,original)
 assert.equal(terminal(s,'api')[0].receipt,'queued')
 assert.equal(terminal(s,'store')[0].receipt,'received')
 assert.equal(terminal(s,'api')[0].ticket,plan.id)
 assert.equal(memberView(s,sessionById(s,'api')).summary,current(s,'api').progress)
 assert.equal(deliverMessages(s,'desk',plan),false)
 updateTask(s,'api',{status:'ready',progress:null})
 settleMessages(s)
 settleMessages(s)
 assert.deepEqual(receipts(s),['received','received'])
 assert.equal(terminal(s,'api')[0].receipt,'received')
 assert.equal(terminal(s,'api').length,1)
 assert.equal(current(s,'api').status,'ready')
})

test('a pending decision is not answered by a coordination message',()=>{
 const s=seed()
 assert.ok(saveTeam(s,'desk',promotion(s,'friday',['web'])))
 const task=current(s,'review')
 const options=structuredClone(task.choices)
 const plan=review(s,['web'])
 assert.ok(deliverMessages(s,'desk',plan))
 settleMessages(s)
 assert.deepEqual(receipts(s),['queued'])
 assert.deepEqual(task.choices,options)
 assert.equal(taskGroup(s,task).id,'web')
 updateTask(s,'review',{status:'working',choices:null})
 settleMessages(s)
 assert.deepEqual(receipts(s),['queued'])
 updateTask(s,'review',{status:'ready'})
 settleMessages(s)
 assert.deepEqual(receipts(s),['received'])
})

test('loss of access, a missing record or a different identity cannot replay queued text',()=>{
 for(const [revoke,restore] of [
  [s=>{s.live.vps=false},s=>{s.live.vps=true}],
  [s=>{s.live.phone=false},s=>{s.live.phone=true}],
  [s=>{s.grants.vps.tasks=false},s=>{s.grants.vps.tasks=true}],
  [s=>{s.grants.vps.terminal=false},s=>{s.grants.vps.terminal=true}],
  [s=>{s.assistants.pc.phoneAccess=false},s=>{s.assistants.pc.phoneAccess=true}],
  [s=>{s.assistants.pc.enabled=false},s=>{s.assistants.pc.enabled=true}],
  [s=>{s.prefs.shared.worker='Read only'},s=>{s.prefs.shared.worker='Ask first'}],
  [s=>{s.prefs.shared.signedIn=false},s=>{s.prefs.shared.signedIn=true}],
  [s=>{sessionById(s,'api').project='other'},s=>{sessionById(s,'api').project='api-server'}],
  [s=>{agentPane(sessionById(s,'api')).id='replacement'},s=>{agentPane(sessionById(s,'api')).id='root'}],
  [s=>{terminal(s,'api').pop()},()=>{}],
  [s=>{manageTeam(s,'desk','friday','pause')},s=>{manageTeam(s,'desk','friday','resume')}],
  [s=>{saveTeam(s,'desk',promotion(s,'friday',['store']))},s=>{saveTeam(s,'desk',promotion(s,'friday',['store','api']))}]
 ]){
  const s=seed()
  assert.ok(deliverMessages(s,'phone',review(s,['store','api'],'phone')))
  revoke(s)
  settleMessages(s)
  assert.deepEqual(receipts(s),['received','unconfirmed'],String(revoke))
  restore(s)
  updateTask(s,'api',{status:'ready'})
  settleMessages(s)
  assert.deepEqual(receipts(s),['received','unconfirmed'],String(restore))
  assert.ok(terminal(s,'api').length<=1)
  assert.ok(terminal(s,'api').every(row=>row.receipt==='unconfirmed'))
 }
})

test('dismissing uncertainty is local, sends nothing and requires a visible turn',()=>{
 const s=seed(),lead=sessionById(s,'friday')
 assert.ok(deliverMessages(s,'desk',review(s)))
 assert.equal(dismissReceipt(s,'desk','friday','r1','api'),false)
 s.live.vps=false
 settleMessages(s)
 const count=terminal(s,'api').length
 assert.equal(dismissReceipt(s,'desk','friday','r1','store'),false)
 s.grants.vps.tasks=false
 assert.deepEqual(visibleTurns(s,'phone',lead),[])
 assert.equal(dismissReceipt(s,'phone','friday','r1','api'),false)
 assert.equal(dismissReceipt(s,'desk','friday','r1','api'),true)
 assert.equal(dismissReceipt(s,'desk','friday','r1','api'),false)
 s.grants.vps.tasks=true
 assert.deepEqual(visibleTurns(s,'phone',lead)[0].items[1].dismissed,{desk:true})
 assert.equal(terminal(s,'api').length,count)
})

test('a handoff cannot settle against a different source result',()=>{
 const s=seed(),before=structuredClone(s)
 const plan=previewMessages(s,'desk','friday',['api'],'','handoff','store')
 assert.ok(deliverMessages(s,'desk',plan))
 assert.deepEqual(receipts(s),['queued'])
 assert.ok(sameResult(before,s,'store'))
 current(s,'export').result=['A different outcome']
 assert.equal(sameResult(before,s,'store'),false)
 updateTask(s,'api',{status:'ready'})
 settleMessages(s)
 assert.deepEqual(receipts(s),['unconfirmed'])
 assert.equal(terminal(s,'api').length,1)
 assert.equal(terminal(s,'store').length,0)
})

test('a promoted worker leaves parent memberships and read-only lists without changing its task',()=>{
 const s=seed(),lead=sessionById(s,'friday'),worker=sessionById(s,'store')
 lead.geni.readOnly=['store']
 const job=current(s,'export')
 const version=lead.geni.revision
 assert.ok(saveTeam(s,'desk',promotion(s,'store',['web'])))
 assert.deepEqual(lead.geni.members,['api'])
 assert.deepEqual(lead.geni.readOnly,[])
 assert.equal(taskGroup(s,job),worker)
 assert.equal(manageTeam(s,'phone','friday','convert',version),false)
 assert.ok(lead.geni)
 assert.ok(manageTeam(s,'phone','friday','convert',lead.geni.revision))
 assert.ok(lead.pastGeni)
})

test('CLI and host restrictions disable assignments without silently changing the project',()=>{
 const s=seed(),lead=sessionById(s,'friday')
 const options=promotion(s,'web',['api'])
 const profile=s.profiles.find(p=>p.id===agentPane(sessionById(s,'api')).profile)
 profile.hidden=true
 assert.match(setupProblem(s,'desk',options),/read-only/)
 assert.equal(canMessage(s,'desk',lead,sessionById(s,'api')),false)
 assert.ok(saveTeam(s,'desk',{...options,readOnly:['api']}))
 assert.equal(canMessage(s,'desk',sessionById(s,'web'),sessionById(s,'api')),false)
 assert.equal(sessionStatus(s,'desk',lead),'working')
 s.live.vps=false
 assert.equal(sessionStatus(s,'desk',sessionById(s,'api')),'offline')
 assert.equal(sessionStatus(s,'desk',lead),'idle')
 s.assistants.pc.enabled=false
 assert.equal(sessionStatus(s,'desk',lead),'paused')
 assert.equal(readTeam(s,'desk','friday','Are we done?'),false)
 assert.ok(manageTeam(s,'desk','friday','pause'))
 assert.equal(manageTeam(s,'desk','friday','resume'),false)
 s.live.pc=false
 assert.equal(sessionStatus(s,'desk',lead),'offline')
})
