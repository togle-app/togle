import {test} from 'node:test'
import assert from 'node:assert/strict'
import {seed,agentPane,newSession,setPhoneGrant} from './model.js'
import {agentView} from './mcp.js'
import {fixtures} from './case-seeds.js'
import {answerUnconfirmed,previewEditor,waitReason,keepReplyAddress,sessionMessages,reopenRecipient,withdrawUnread} from './terminal-talk.js'
import {sessionById as get} from './session-state.js'
import {deliveryText,sampleAgentCheck,channelMode,nextTalk,resolveMessage,deliverNow,interruptMessages,continueMessages,copyMessage,userFirst,recordTalk,reloadTalk,stopMessage,adjustRefs,choicesFor,filterChoices,canMessage,sameProject,settleTalk,submitPrompt,writePrompt} from './terminal-talk.js'
const team=()=>{const s=seed();fixtures.terminalTeam(s);return s}
const log=(s,id)=>agentPane(get(s,id)).log
const reads=(s,id)=>(s.channelReads||[]).filter(r=>r.to===id)
const menu=(s,device='desk')=>choicesFor(s,device,get(s,'store'))
const row=(s,id,device)=>menu(s,device).find(r=>r.id===id)
const key='desk:store:root'
test('new questions wait for the correct closed session and survive reopening once',()=>{
 const s=seed();fixtures.terminalReopen(s)
 const [q]=s.talkLog
 settleTalk(s,5000)
 assert.equal(waitReason(s,q),'closed')
 assert.equal(nextTalk(s),Infinity)
 assert.equal(reopenRecipient(s,'phone',q.to),false)
 assert.equal(reopenRecipient(s,'desk',q.to),true)
 assert.equal(reopenRecipient(s,'desk',q.to),false)
 settleTalk(s,6000);settleTalk(s,7000)
 assert.equal(q.state,'done')
 assert.equal(reads(s,q.to).length,1)
 assert.equal(log(s,q.to).length,0)
})
test('reopening clears a prior process Stop only, never a fresh Stop or the stopped receipt',()=>{
 const s=seed();fixtures.terminalHumanResume(s)
 const [first,next]=s.talkLog, id=first.to, session=get(s,id)
 assert.ok(continueMessages(s,'desk',id))
 settleTalk(s,5000)
 assert.ok(interruptMessages(s,'desk',id))
 assert.equal(waitReason(s,next),'paused')
 assert.equal(reopenRecipient(s,'desk',id),false)
 assert.equal(waitReason(s,next),'paused')
 session.closed=true
 assert.equal(waitReason(s,next),'closed')
 assert.equal(reopenRecipient(s,'phone',id),false)
 assert.ok(reopenRecipient(s,'desk',id))
 settleTalk(s,6000)
 assert.deepEqual([first.state,next.state],['stopped','running'])
 assert.ok(interruptMessages(s,'desk',id))
 const later=recordTalk(s,{id:'later-stop',from:'store',to:id,request:'What remains?',reply:'One check.'},6100)
 assert.equal(reopenRecipient(s,'desk',id),false)
 settleTalk(s,7000)
 assert.equal(waitReason(s,later),'paused')
 assert.ok(continueMessages(s,'desk',id))
 settleTalk(s,8000);settleTalk(s,9000)
 assert.deepEqual([first.state,next.state,later.state],['stopped','stopped','done'])
 assert.deepEqual(reads(s,id).map(row=>row.id),[first.id,next.id,later.id])
 assert.equal(log(s,id).length,0)
})
test('a final unread receipt remains with its sender through restarts and a same-name replacement',()=>{
 const s=seed();fixtures.terminalWithdrawn(s)
 const [q]=s.talkLog
 assert.equal(deliveryText(q),'Not delivered')
 assert.equal(recordTalk(s,q),q)
 assert.equal(withdrawUnread(s,q.id,q.to),false)
 assert.equal(stopMessage(s,'desk',q.id),false)
 const original=get(s,q.to),replacement=get(s,'reviewer-new')
 assert.equal(original.title,replacement.title)
 original.archived=false
 assert.equal(reopenRecipient(s,'desk',original.id),true)
 reloadTalk(s)
 settleTalk(s,1e6)
 for(const agent of [original,replacement]){
  assert.deepEqual(sessionMessages(s,agent),[])
  assert.equal(copyMessage(s,'desk',q.id,agent.id),false)
  assert.equal(reads(s,agent.id).length,0)
 }
 assert.equal(s.talkLog[0].state,'withdrawn')
 assert.equal(s.talkLog[0].request,q.request)
 s.drafts[key]='Original draft'
 for(let n=0;n<2;n++)assert.equal(copyMessage(s,'desk',q.id,q.from),true)
 assert.equal(s.drafts[key],'Original draft\n'+q.request)
 assert.equal(s.promptRefs?.[key],undefined)
 assert.equal(s.talkLog.length,1)
 assert.equal(nextTalk(s),Infinity)
})
test('a mistaken withdrawal cannot hide a tool read, an uncertain outcome or a saved answer',()=>{
 const s=seed();fixtures.terminalPaused(s)
 const [q]=s.talkLog
 assert.equal(withdrawUnread(s,q.id,'wrong-recipient'),false)
 assert.ok(continueMessages(s,'desk',q.to))
 assert.ok(sampleAgentCheck(s,q.to))
 assert.equal(withdrawUnread(s,q.id,q.to),false)
 get(s,q.to).archived=true
 settleTalk(s,5000)
 assert.equal(q.state,'check')
 assert.equal(withdrawUnread(s,q.id,q.to),false)
 const t=seed();fixtures.terminalReopen(t)
 const [other]=t.talkLog
 assert.ok(reopenRecipient(t,'desk',other.to))
 settleTalk(t,5000);settleTalk(t,7000)
 assert.equal(withdrawUnread(t,other.id,other.to),false)
 assert.equal(other.state,'done')
})
test('an explicit Stop pauses pickup until Continue without replaying the stopped turn',()=>{
 const s=seed();fixtures.terminalPaused(s)
 const [q]=s.talkLog
 assert.equal(sampleAgentCheck(s,q.to),false)
 settleTalk(s,5000)
 assert.equal(waitReason(s,q),'paused')
 assert.equal(reads(s,q.to).length,0)
 assert.ok(continueMessages(s,'desk',q.to))
 assert.ok(sampleAgentCheck(s,q.to))
 assert.equal(sampleAgentCheck(s,q.to),false)
 assert.equal(stopMessage(s,'desk',q.id),false)
 settleTalk(s,6000);settleTalk(s,7000)
 assert.equal(q.state,'done')
 assert.equal(reads(s,q.to).length,1)
})
test('a phone can inspect the correct wait reason only while it retains access',()=>{
 for(const [name,reason] of [['terminalPaused','paused'],['terminalReopen','closed'],['terminalHumanResume','paused']]){
  const s=seed();fixtures[name](s)
  const phone=agentView(s,'phone')
  assert.ok(phone.talkLog.length)
  assert.ok(phone.talkLog.every(m=>waitReason(phone,m)===reason))
  assert.equal(reopenRecipient(s,'phone','reviewer'),false)
  setPhoneGrant(s,'desk','pc','terminal',false)
  const restricted=agentView(s,'phone')
  assert.equal(restricted.talkLog.length,0)
  assert.equal(restricted.talkHold?.reviewer,undefined)
  assert.equal(continueMessages(s,'phone','reviewer'),false)
  assert.equal(waitReason(s,s.talkLog[0]),reason)
 }
})
test('a changed receiving identity cannot pick up a saved question',()=>{
 const s=seed();fixtures.terminalPaused(s)
 const [q]=s.talkLog
 assert.ok(continueMessages(s,'desk',q.to))
 get(s,q.to).project='other'
 assert.equal(sampleAgentCheck(s,q.to),false)
 settleTalk(s,5000)
 assert.equal(q.state,'held')
})
test('only a read request can leave a reply address, without the original text or a second turn',()=>{
 const s=team(),id='delayed-check'
 const request='A private test request to trim'
 const q=recordTalk(s,{id,from:'store',to:'release',request,line:'Private input',reply:'Old preview'},0)
 assert.ok(q)
 assert.equal(keepReplyAddress(s,id),false)
 settleTalk(s,500)
 assert.equal(keepReplyAddress(s,id),true)
 const recipient=get(s,'release')
 for(let i=0;i<320;i++){
  assert.ok(recordTalk(s,{id:'other-'+i,from:'store',to:'reviewer',request:'Other work '+i,reply:'Done'},1500*i+1000))
  settleTalk(s,1500*i+1450)
  settleTalk(s,1500*i+2350)
 }
 reloadTalk(s)
 assert.equal(s.talkReceipts['other-319'],'done')
 assert.equal(sessionMessages(s,recipient).length,1)
 const route=sessionMessages(s,recipient)[0]
 assert.doesNotMatch(JSON.stringify(route),/private test request|Private input|Old preview|Other work/)
 assert.equal(deliveryText(route),'Waiting for reply')
 assert.equal(answerUnconfirmed(s,id,'reviewer','Wrong agent'),false)
 assert.equal(recordTalk(s,{id,from:'store',to:'release',request}),null)
 assert.equal(answerUnconfirmed(s,id,'release','Result'),true)
 assert.equal(answerUnconfirmed(s,id,'release','Repeated result'),false)
 assert.equal(route.reply,'Result')
 assert.equal(reads(s,'release').length,1)
 assert.equal(sessionMessages(s,get(s,'reviewer')).some(x=>x.id===id),false)
})
test('a name, a replacement profile or a new pairing cannot inherit a late reply',()=>{
 for(const change of ['archive','pair','profile']){
  const s=seed();fixtures.terminalLateReply(s)
  const agent=get(s,'release'),route=s.talkLog[0]
  if(change==='archive')agent.archived=true
  if(change==='pair')s.devices[agent.host].pairRevision='different'
  if(change==='profile')agentPane(agent).profile='different'
  settleTalk(s)
  agent.archived=false
  assert.equal(route.state,'held')
  assert.equal(copyMessage(s,'desk',route.id,'store'),false)
  assert.equal(answerUnconfirmed(s,route.id,'release','Wrong recipient'),false)
  assert.equal(route.reply,undefined)
 }
})
test('presence is not proof of a safe input line and three pending originals have a single ordered recovery',()=>{
 const s=seed();fixtures.terminalStalled(s)
 const x=get(s,'reviewer')
 const before=structuredClone(agentPane(x).log)
 assert.equal(s.talkLog.length,3)
 for(const state of ['approval','password','unknown']){
  assert.ok(previewEditor(s,x.id,'empty',100))
  settleTalk(s,1599)
  assert.equal(nextTalk(s),1600)
  assert.ok(previewEditor(s,x.id,state,1599))
  settleTalk(s,5000)
  assert.equal(nextTalk(s),Infinity)
  assert.ok(s.talkLog.every(q=>q.state==='queued'&&waitReason(s,q)==='editor'))
  assert.equal(reads(s,x.id).length,0)
 }
 previewEditor(s,x.id,'empty',5000)
 writePrompt(s,'desk:reviewer:root','Unsent')
 settleTalk(s,6700)
 assert.equal(waitReason(s,s.talkLog[0]),'draft')
 assert.equal(nextTalk(s),Infinity)
 writePrompt(s,'desk:reviewer:root','')
 for(let i=0;i<4;i++)settleTalk(s,7000+i*800)
 assert.deepEqual(reads(s,x.id).map(r=>r.id),['layout-0','layout-1','layout-2'])
 assert.ok(s.talkLog.every(m=>m.state==='done'))
 for(const m of s.talkLog)recordTalk(s,m)
 reloadTalk(s)
 assert.equal(reads(s,x.id).length,3)
 assert.deepEqual(agentPane(x).log,before)
 assert.deepEqual(agentPane(x).history,[])
})
test('an archived session cannot receive the held originals when the prompt clears later',()=>{
 const s=seed();fixtures.terminalStalled(s)
 previewEditor(s,'reviewer','empty',1000)
 get(s,'reviewer').archived=true
 settleTalk(s,10000)
 assert.equal(reads(s,'reviewer').length,0)
 assert.ok(s.talkLog.every(m=>m.state==='held'&&m.request))
})
test('simultaneous tool checks never claim two messages for the same empty input',()=>{
 const s=seed();fixtures.terminalIncoming(s)
 assert.equal(sampleAgentCheck(s,'store'),true)
 assert.equal(sampleAgentCheck(s,'store'),false)
 assert.equal(s.talkLog.filter(q=>q.checked).length,1)
})
function prepare(s,rows,device='desk'){
 let text='Please work with '
 const refs=rows.map(({token,identity})=>{
  const start=text.length
  text+=token+' '
  return {start,token,identity}
 })
 writePrompt(s,device+':store:root',text,refs)
 return ()=>submitPrompt(s,device,'store',text)
}
test('project identity helps search but never gates another workspace agent',()=>{
 const s=team(),a=get(s,'store'),b=get(s,'release'),c=get(s,'reviewer')
 assert.ok(sameProject(s,a,b));assert.equal(sameProject(s,a,c),false)
 s.projectOrigins[1].origin='different repo'
 assert.equal(sameProject(s,a,b),false)
 assert.ok(canMessage(s,'desk',a,b));assert.ok(canMessage(s,'desk',c,a))
 assert.equal(canMessage(s,'desk',a,a),false)
 s.live.vps=false
 assert.ok(row(s,'release').offline)
 assert.ok(canMessage(s,'desk',a,b))
 s.live.vps=true
 assert.ok(canMessage(s,'desk',a,b))
 b.archived=true
 assert.equal(canMessage(s,'desk',a,b),false)
 b.archived=false
 assert.ok(canMessage(s,'desk',b,a))
})
test('a unique agent accepts an ordinary work request without a grant, picker or transcript access',()=>{
 const s=team(),target=get(s,'reviewer'),before=structuredClone(agentPane(target))
 const text='Ask Reviewer to check the Android fix'
 writePrompt(s,key,text)
 assert.deepEqual(submitPrompt(s,'desk','store',text).contacts,['reviewer'])
 assert.equal(s.talkLog[0].request,'check the Android fix')
 assert.equal(s.talk,undefined)
 settleTalk(s,Date.now()+500)
 assert.equal(reads(s,target.id)[0].authority,'talk')
 assert.deepEqual(agentPane(target),before)
 assert.equal(recordTalk(s,s.talkLog[0]),s.talkLog[0])
 assert.equal(s.talkLog.length,1)
})
test('selected agents get separate requests and all other ordinary peers keep their own tools',()=>{
 const s=team(),a=get(s,'store'),b=get(s,'reviewer'),c=get(s,'api')
 const send=prepare(s,[row(s,b.id),row(s,c.id)])
 assert.ok(canMessage(s,'desk',b,c))
 assert.deepEqual(send().contacts,['reviewer','api'])
 assert.ok(canMessage(s,'desk',b,a));assert.equal(s.talk,undefined)
 settleTalk(s,Date.now()+500)
 assert.equal(reads(s,b.id).at(-1).authority,'talk')
 assert.ok(send().error)
 assert.equal(reads(s,b.id).length,1)
 assert.equal(log(s,b.id).length,0)
})
test('an ambiguous name leaves the text intact until the user picks a precise address',()=>{
 const s=team(),text='Ask Reviewer to test on the phone'
 s.sessions.push(newSession('other','Reviewer','vps','Claude Code','work','diff',undefined,'work-claude',s))
 writePrompt(s,key,text)
 assert.match(submitPrompt(s,'desk','store',text).error,/More than one/)
 assert.equal(s.drafts[key],text);assert.equal(s.talkLog?.length||0,0)
})
test('a stale destination, mismatched profile or unavailable folder starts nothing and keeps the draft',()=>{
 for(const change of ['offline','renamed','profile','removed','hidden','mismatch']){
  const s=team(),length=s.sessions.length
  const folder=menu(s).find(r=>r.kind==='folder'&&r.name==='togle')
  const send=prepare(s,[row(s,'reviewer'),folder,row(s,change==='mismatch'?'work-codex':'work-codex-remote')])
  if(change==='offline')s.live.vps=false
  if(change==='renamed')get(s,'reviewer').title='Changed'
  if(change==='profile')agentPane(get(s,'reviewer')).profile='other'
  if(change==='removed')get(s,'reviewer').project='elsewhere'
  if(change==='hidden')s.profiles.find(p=>p.id==='work-codex-remote').hidden=true
  assert.ok(send().error,change)
  assert.ok(s.drafts[key])
  assert.equal(s.sessions.length,length)
  assert.equal(s.talk,undefined)
 }
})
test('one request reuses an agent and creates exactly one new session on the chosen host',()=>{
 const s=team(),length=s.sessions.length
 const folder=menu(s).find(r=>r.kind==='folder'&&r.name==='togle')
 const profile=filterChoices(menu(s),'codexr','profile')[0]
 const send=prepare(s,[row(s,'reviewer'),folder,profile])
 assert.ok(send().contacts.includes('reviewer'))
 assert.equal(s.sessions.length,length+1)
 const n=s.sessions[0]
 assert.deepEqual([n.host,n.project,n.tool,agentPane(n).profile],['vps','togle','Codex','work-codex-remote'])
 assert.ok(sameProject(s,n,get(s,'reviewer')))
 assert.ok(canMessage(s,'desk',n,get(s,'store')))
 assert.ok(send().error)
 assert.equal(s.sessions.length,length+1)
})
test('one name can represent several agents safely, and only allowed accounts and projects appear',()=>{
 const s=team()
 s.sessions.push(newSession('other','Reviewer','vps','Claude Code','work','diff',undefined,'work-claude',s))
 const choices=filterChoices(menu(s),'reviewer','agent')
 assert.equal(new Set(choices.map(c=>c.token)).size,2)
 const send=prepare(s,[choices[0]])
 assert.equal(agentView(s,'phone').promptRefs[key],undefined)
 assert.equal(agentView(s,'phone').drafts[key],undefined)
 assert.ok(send().contacts.includes('reviewer'))
 assert.equal(log(s,'other').length,0)
 setPhoneGrant(s,'desk','vps','terminal',false)
 assert.ok(!menu(s,'phone').some(c=>c.host==='vps'))
})
test('editing or replacing a mention cannot retain its identity. Other editing moves the exact range',()=>{
 const s=team(),r=row(s,'reviewer')
 prepare(s,[r])
 const refs=s.promptRefs[key],text=s.drafts[key],start=refs[0].start
 assert.deepEqual(adjustRefs(text,'',refs),[])
 assert.deepEqual(adjustRefs(text,text.replace(r.token,'other'),refs),[])
 assert.deepEqual(adjustRefs(text,text.replace(r.token,r.token+'1'),refs),[])
 assert.deepEqual(adjustRefs(text,text,refs,[start,text.length]),[])
 assert.equal(adjustRefs(text,'yes '+text,refs)[0].start,start+4)
 assert.equal(adjustRefs(text,text+'on this',refs)[0].start,start)
 writePrompt(s,key,text)
 assert.equal(submitPrompt(s,'desk','store',text),null)
 assert.equal(s.talk,undefined)
})
test('a known offline agent accepts one saved request. A replacement device never inherits it',()=>{
 for(const replaced of [false,true]){
  const s=team();s.live.vps=false
  const text='Ask Reviewer to check the final layout'
  writePrompt(s,key,text)
  assert.deepEqual(submitPrompt(s,'desk','store',text).contacts,['reviewer'])
  const q=s.talkLog[0]
  assert.equal(q.state,'offline');assert.equal(q.request,'check the final layout')
  reloadTalk(s)
  if(replaced)s.devices.vps.pairRevision=441
  s.live.vps=true
  settleTalk(s,Date.now()+1000);settleTalk(s,Date.now()+2300)
  assert.equal(s.talkLog[0].state,replaced?'held':'done')
  assert.equal(reads(s,'reviewer').length,replaced?0:1)
 }
})
test('A stranded outbox never sends under a new sender membership. A fresh message can still arrive.',()=>{
 const s=team()
 s.devices.vps.pairRevision=5
 const body={from:'reviewer',to:'store',request:'Review this layout',reply:'I checked the label.'}
 const pending=recordTalk(s,{...body,id:'original'},0)
 s.live.vps=false
 settleTalk(s,500)
 assert.equal(pending.state,'offline')
 reloadTalk(s)
 s.devices.vps.pairRevision=6
 s.live.vps=true
 settleTalk(s,1000)
 const old=recordTalk(s,{...body,id:'original'},1010)
 assert.equal(old.state,'held')
 assert.equal(old.request,body.request)
 assert.equal(reads(s,'store').length,0)
 const fresh=recordTalk(s,{...body,id:'fresh'},1200)
 settleTalk(s,2000);settleTalk(s,4000)
 assert.equal(fresh.state,'done')
 assert.equal(old.state,'held')
 assert.deepEqual(reads(s,'store').map(x=>x.id),['fresh'])
})
test('an authenticated reply resolves unknown delivery without typing the request a second time',()=>{
 const s=seed();fixtures.terminalUnknown(s)
 assert.equal(answerUnconfirmed(s,'receipt','reviewer','Someone else'),false)
 assert.equal(answerUnconfirmed(s,'other','release','Guess'),false)
 assert.ok(answerUnconfirmed(s,'receipt','release','I checked the result.'))
 assert.equal(answerUnconfirmed(s,'receipt','release','Duplicate'),false)
 settleTalk(s,2000);settleTalk(s,3000)
 assert.equal(s.talkLog[0].reply,'I checked the result.')
 assert.deepEqual(s.talkLog.map(q=>q.state),['done','done'])
 assert.deepEqual(reads(s,'release').map(q=>q.id),['receipt','later'])
})
test('a busy peer keeps its own settings and never receives a withdrawn or repeated request',()=>{
 for(const action of ['finish','stop','offline','archive','revoke']){
  const s=team(),x=get(s,'api')
  x.yolo={enabled:true}
  const send=prepare(s,[row(s,'api','phone')],'phone')
  assert.ok(send().contacts.includes('api'))
  assert.equal(s.talkLog.length,1)
  assert.equal(agentView(s,'phone').talkReceipts,undefined)
  assert.equal(log(s,x.id).length,0)
  if(action==='stop')stopMessage(s,'desk',s.talkLog[0].id)
  if(action==='offline')s.live.vps=false
  if(action==='archive')x.archived=true
  if(action==='revoke'){setPhoneGrant(s,'desk','vps','terminal',false);setPhoneGrant(s,'desk','vps','terminal',true)}
  settleTalk(s)
  x.archived=false;s.live.vps=true
  s.tasks.find(t=>t.id==='api').status='ready'
  settleTalk(s,Date.now()+500);settleTalk(s,Date.now()+1600)
  const delivered=action==='finish'||action==='offline'
  assert.equal(s.talkLog[0].state,delivered?'done':action==='stop'?'cancelled':'held',action)
  assert.equal(reads(s,x.id).length,delivered?1:0,action)
  assert.equal(log(s,x.id).length,0)
  if(action==='finish')assert.equal(reads(s,x.id)[0].authority,'talk')
  assert.equal(x.yolo.enabled,true)
  if(action==='archive')assert.ok(canMessage(s,'desk',x,get(s,'store')))
 }
})
test('human first, ordered senders, one activity at a time and stable IDs per destination',()=>{
 const s=seed();fixtures.terminalRace(s)
 const [a,b]=s.talkLog
 settleTalk(s,1000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['queued','queued'])
 const text=s.drafts[key]
 assert.ok(userFirst(s,'desk','store',text))
 const now=Date.now()+10
 settleTalk(s,now)
 assert.deepEqual(s.talkLog.map(q=>q.state),['queued','queued','running'])
 settleTalk(s,now+820)
 assert.deepEqual(s.talkLog.map(q=>q.state),['running','queued','done'])
 const added=recordTalk(s,{id:'extra',from:'reviewer',to:'release',request:'Which date?',reply:'Friday'},0)
 settleTalk(s,now+900)
 assert.equal(added.state,'running')
 assert.equal(recordTalk(s,{...a}),a)
 assert.equal(recordTalk(s,{...a,request:'Changed text'}),null)
 assert.equal(s.talkLog.length,4)
 settleTalk(s,now+1800)
 assert.equal(b.state,'running')
 settleTalk(s,now+2700)
 assert.ok(s.talkLog.every(q=>q.state==='done'))
 const transcript=log(s,'store').map(m=>m.cmd)
 assert.deepEqual(transcript,[text])
 assert.deepEqual(reads(s,'store').map(m=>m.id),[a.id,b.id])
 assert.equal(recordTalk(s,a),a)
 assert.equal(deliveryText(a),'Already answered')
 settleTalk(s,now+4000)
 assert.equal(log(s,'store').length,1)
})
test('a lost answer and second offline message survive sender restart, clearing the screen and duplicate delivery',()=>{
 const s=seed();fixtures.terminalRecovery(s)
 assert.deepEqual(s.talkLog.map(q=>q.state),['check','offline'])
 reloadTalk(s)
 assert.equal(s.talkLog.length,2)
 assert.equal(reads(s,'release').length,1)
 agentPane(get(s,'store')).log=[]
 s.live.vps=true
 settleTalk(s,3000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['done','running'])
 settleTalk(s,4000)
 reloadTalk(s)
 for(const message of s.talkLog)assert.equal(recordTalk(s,message),message)
 assert.equal(reads(s,'release').length,2)
 assert.deepEqual(s.talkLog.map(q=>q.state),['done','done'])
 assert.equal(s.talkLog[0].request,'Which date should I use in the notes?')
})
test('a possible CLI write without proof of completion is held for reconciliation, never replayed',()=>{
 const s=team()
 const q=recordTalk(s,{id:'a',from:'release',to:'store',request:'Review',reply:'OK'},0)
 settleTalk(s,1000)
 assert.equal(q.state,'running')
 reloadTalk(s)
 assert.equal(s.talkLog[0].state,'check')
 const m=recordTalk(s,{id:'b',from:'release',to:'store',request:'Another review',reply:'OK'},0)
 settleTalk(s,50000)
 assert.equal(reads(s,'store').length,1)
 assert.equal(m.state,'queued')
 assert.equal(stopMessage(s,'desk','a'),false)
 s.talkReceipts.a='done'
 settleTalk(s,50001)
 assert.equal(m.state,'running')
 assert.equal(reads(s,'store').length,2)
})
test('cancellation keeps the saved body and no messages are dropped if scrollback rolls over',()=>{
 const s=team()
 const x=get(s,'release')
 const send=prepare(s,[row(s,x.id)])
 assert.ok(send().contacts.length)
 const q=s.talkLog[0]
 agentPane(get(s,'store')).log=[]
 s.live.vps=false
 settleTalk(s)
 assert.equal(q.state,'offline')
 assert.ok(stopMessage(s,'desk',q.id))
 s.live.vps=true
 settleTalk(s,Date.now()+2000)
 assert.equal(q.state,'cancelled')
 assert.ok(q.request)
 assert.equal(log(s,'release').length,0)
})
test('a short drop takes the recorded answer without blocking other messages',()=>{
 const s=team()
 const a=recordTalk(s,{from:'store',to:'release',request:'Inspect once',reply:'Done'},0)
 settleTalk(s,350)
 s.live.vps=false
 settleTalk(s,650)
 assert.equal(a.state,'running')
 settleTalk(s,1400)
 assert.equal(a.state,'check')
 assert.equal(s.talkReceipts[a.id],'done')
 s.live.vps=true
 settleTalk(s,1500)
 assert.equal(a.state,'done')
 assert.equal(reads(s,'release').length,1)
})
test('a restart mid-turn lets the person confirm or deliberately resend once, without skipping the next question',()=>{
 for(const action of ['arrived','again']){
  const s=seed();fixtures.terminalUnknown(s)
  assert.deepEqual(s.talkLog.map(q=>q.state),['check','queued'])
  assert.equal(resolveMessage(s,'desk','receipt',action),true)
  assert.equal(resolveMessage(s,'desk','receipt',action),false)
  for(let i=1;i<6;i++)settleTalk(s,i*1300)
  assert.deepEqual(s.talkLog.map(q=>q.state),[action==='arrived'?'acknowledged':'done','done'])
  assert.equal(reads(s,'release').length,action==='arrived'?2:3)
  assert.equal(log(s,'release').length,0)
 }
})
test('deliver now keeps a draft on another device, Ctrl+C holds the next message and stopped text can be restored',()=>{
 const s=seed();fixtures.terminalRace(s)
 const phone='phone:store:root'
 s.drafts[phone]='A private draft'
 delete s.drafts[key]
 settleTalk(s,1000)
 assert.equal(s.talkLog[0].state,'queued')
 assert.ok(agentView(s).draftHolds.includes('store'))
 assert.ok(deliverNow(s,'desk','store'))
 settleTalk(s,2000)
 assert.equal(s.talkLog[0].state,'running')
 assert.ok(interruptMessages(s,'desk','store'))
 settleTalk(s,4000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['stopped','queued'])
 assert.ok(copyMessage(s,'phone','csv-review','store'))
 assert.equal(s.drafts[phone],'A private draft\n'+s.talkLog[0].request)
 assert.ok(continueMessages(s,'desk','store'))
 settleTalk(s,5000);settleTalk(s,6000)
 assert.deepEqual(s.talkLog.map(q=>q.state),['stopped','done'])
})
test('more than eight messages arrive once in order without approval or a turn cap',()=>{
 const s=team()
 for(let i=0;i<24;i++)recordTalk(s,{from:'release',to:'store',request:'Check '+i,reply:'Done'},0)
 for(let i=1;i<27;i++)settleTalk(s,i*1000)
 assert.equal(s.talkLog.length,24)
 assert.ok(s.talkLog.every(q=>q.state==='done'))
 assert.deepEqual(reads(s,'store').map(q=>q.id),s.talkLog.map(q=>q.id))
 assert.equal(continueMessages(s,'desk','store'),false)
})
test('confirming a past delivery leaves another cancellation intact and accepts a late result',()=>{
 const s=seed();fixtures.terminalUnknown(s)
 assert.ok(stopMessage(s,'desk','later'))
 assert.ok(resolveMessage(s,'desk','receipt','arrived'))
 const later=recordTalk(s,{user:true,from:'release',to:'release',request:'My own question',reply:'Yes'},0)
 settleTalk(s,1500)
 assert.equal(later.state,'running')
 s.talkReceipts.receipt='done'
 settleTalk(s,2500)
 assert.deepEqual(s.talkLog.map(m=>m.state),['done','cancelled','done'])
 assert.equal(s.talkLog[0].reply,'The dates match.')
 assert.ok(canMessage(s,'desk',get(s,'store'),get(s,'release')))
 assert.equal(reads(s,'release').length,1)
 assert.deepEqual(log(s,'release').map(x=>x.cmd),['My own question'])
})
test('the phone can lock as soon as its message is accepted. The hosts keep priority and receipts',()=>{
 const s=seed();fixtures.terminalRace(s)
 delete s.drafts[key]
 const q=recordTalk(s,{device:'phone',from:'store',to:'store',user:true,request:'Mine',reply:'OK'},0)
 s.live.phone=false
 settleTalk(s,500)
 assert.equal(q.state,'running')
 settleTalk(s,1500)
 assert.equal(q.state,'done')
 assert.equal(s.talkLog[0].state,'running')
 s.live.phone=true
 const peer=recordTalk(s,{device:'phone',from:'store',to:'release',request:'Inspect once',reply:'Yes'},0)
 s.live.phone=false
 settleTalk(s,2000)
 assert.equal(peer.state,'running')
 reloadTalk(s)
 s.talkReceipts[peer.id]='done'
 settleTalk(s,3000)
 assert.equal(s.talkLog.at(-1).state,'done')
})
test('interrupt pauses agents only. A person can proceed before the next agent without Continue',()=>{
 const s=seed();fixtures.terminalRace(s)
 delete s.drafts[key]
 settleTalk(s,440)
 assert.ok(interruptMessages(s,'desk','store'))
 writePrompt(s,key,'Please wait')
 assert.ok(userFirst(s,'desk','store','Please wait'))
 settleTalk(s,Date.now()+10)
 assert.deepEqual(s.talkLog.map(m=>m.state),['stopped','queued','running'])
 settleTalk(s,Date.now()+950)
 assert.equal(s.talkLog[1].state,'running')
})
test('a new sender stays behind the ninth request while a human has priority for the next turn',()=>{
 const s=team()
 for(let n=0;n<9;n++){
  const from=n%2?'store':'release',to=n%2?'release':'store'
  const m=recordTalk(s,{from,to,request:'Check '+n,reply:'Done'},0)
  settleTalk(s,1000+n*1000);assert.equal(m.state,'running')
 }
 const third=recordTalk(s,{from:'reviewer',to:'store',request:'Independent',reply:'Done'},0)
 writePrompt(s,key,'My input')
 assert.ok(userFirst(s,'desk','store','My input'))
 settleTalk(s,Date.now()+10)
 assert.equal(third.state,'queued')
 assert.equal(s.talkLog.at(-1).state,'running')
 settleTalk(s,Date.now()+1100);assert.equal(third.state,'running')
})

test('an idle tool-only session keeps messages until it checks. Human input and private replies stay apart',()=>{
 const s=seed();fixtures.terminalIncoming(s)
 const host=get(s,'store')
 assert.equal(channelMode(host),'pull')
 settleTalk(s,1000000)
 assert.equal(nextTalk(s),Infinity)
 assert.equal(reads(s,'store').length,0)
 assert.equal(s.talkLog.length,2)
 assert.ok(s.talkLog.every(m=>m.channel==='agent'&&m.state==='queued'))
 const visible=agentView(s,'phone')
 assert.equal(visible.talkLog[0].reply,undefined)
 assert.equal(visible.channelReads,undefined)
 writePrompt(s,key,'Please check this')
 assert.equal(sampleAgentCheck(s,'store'),true)
 assert.equal(s.drafts[key],'Please check this')
 assert.ok(userFirst(s,'desk','store','Please check this'))
 settleTalk(s,Date.now()+10)
 assert.equal(sampleAgentCheck(s,'store'),false)
 settleTalk(s,Date.now()+1010)
 assert.equal(s.talkLog[0].state,'running')
 for(let n=0;n<2;n++){
  if(n)assert.ok(sampleAgentCheck(s,'store'))
  settleTalk(s,Date.now()+1050+n*1000)
  assert.equal(sampleAgentCheck(s,'store'),false)
  settleTalk(s,Date.now()+1890+n*1000)
  assert.equal(reads(s,'store').length,n+1)
 }
 assert.ok(s.talkLog.every(m=>m.state==='done'))
 assert.deepEqual(agentPane(host).history,['Please check this'])
 assert.deepEqual(log(s,'store').map(m=>m.cmd),['Please check this'])
 assert.ok(s.talkLog.slice(0,2).every(m=>!JSON.stringify(log(s,'store')).includes(m.request)))
 assert.equal(sampleAgentCheck(s,'store'),false)
})
test('stopped and unsupported peers can never fall back to simulated keystrokes',()=>{
 const s=seed();fixtures.terminalIncoming(s)
 assert.ok(stopMessage(s,'desk','csv-review'))
 get(s,'store').noRoomTool=true
 assert.equal(sampleAgentCheck(s,'store'),false)
 settleTalk(s,1000000)
 assert.deepEqual(s.talkLog.map(m=>m.state),['cancelled','held'])
 assert.equal(log(s,'store').length,0)
 assert.equal(reads(s,'store').length,0)
 assert.equal(recordTalk(s,{from:'release',to:'store',request:'Question'}),null)
})

test('equal nicknames and emails keep their own destinations. Profile details stay out of terminal input',()=>{
 const s=seed();fixtures.terminalProfiles(s)
 const on=(s,host)=>menu(s).find(r=>r.kind==='profile'&&r.host===host&&r.name==='Roman')
 const here=on(s,'pc'),there=on(s,'vps')
 assert.notEqual(here.token,there.token)
 assert.notEqual(here.identity,there.identity)
 assert.match(there.hint,/Same account on My computer/)
 const other=menu(s).find(r=>r.name==='Review')
 assert.match(other.hint,/alex@northstar/)
 assert.doesNotMatch(other.hint,/Same account/)
 const phone=agentView(s,'phone')
 assert.doesNotMatch(JSON.stringify(phone.profiles),/alex@|sample-plan/)
 const folder=menu(s).find(r=>r.kind==='folder'&&r.name==='togle'&&r.host==='vps')
 assert.ok(prepare(s,[folder,there])().contacts.length)
 assert.equal(s.sessions[0].host,'vps')
 assert.equal(agentPane(s.sessions[0]).profile,there.id)
 assert.doesNotMatch(JSON.stringify(log(s,'store')),/alex@|sample-plan/)
})
test('a different login in the same slot or a new pairing invalidates the selected offer even with the same email',()=>{
 for(const changed of ['login','pair','access']){
  const s=seed();fixtures.terminalProfiles(s)
  const rows=menu(s),profile=rows.find(r=>r.kind==='profile'&&r.host==='vps'&&r.name==='Roman')
  const folder=rows.find(r=>r.kind==='folder'&&r.name==='togle'&&r.host==='vps')
  const submit=prepare(s,[folder,profile]),draft=s.drafts[key],count=s.sessions.length
  if(changed==='login')s.profiles.find(p=>p.id===profile.id).generation++
  if(changed==='pair')s.devices.vps.pairRevision=2
  if(changed==='access')s.live.vps=false
  assert.ok(submit().error,changed)
  assert.equal(s.drafts[key],draft)
  assert.equal(s.sessions.length,count)
 }
})

test('a local profile ID cannot resolve to another provider, and identical addresses alone never group accounts',()=>{
 const s=seed();fixtures.terminalProfiles(s)
 const original=s.profiles.find(p=>p.id==='work-codex-remote')
 s.profiles.unshift({...original,tool:'Claude Code',label:'Other CLI'})
 original.signIn={...original.signIn,match:undefined}
 const rows=menu(s),profile=rows.find(r=>r.kind==='profile'&&r.host==='vps'&&r.name==='Roman')
 const folder=rows.find(r=>r.kind==='folder'&&r.name==='togle'&&r.host==='vps')
 assert.match(profile.hint,/alex@northstar/)
 assert.doesNotMatch(profile.hint,/Same account/)
 assert.ok(prepare(s,[folder,profile])().contacts.length)
 assert.equal(s.sessions[0].tool,'Codex')
})
