import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,setPhoneGrant} from './model.js'
import {accountRecipients,accountRecipient,postAccountQuestion,agentView,bind,clearTemporaryAccounts} from './mcp.js'
import {conversation} from './host-geni.js'
import {accountReply} from './account-replies.js'

const select=(s,account='work',page='inbox',device='desk')=>accountRecipients(s,device,page).find(r=>r.account===account)

test('opening an account agent is quiet and direct chat never enters project, item or coordinator histories',()=>{
 const s=seed()
 const recipients=accountRecipients(s,'desk','inbox')
 assert.deepEqual(recipients.map(r=>[r.account,r.inputs.map(i=>i.kind)]),[['work',['mail','slack','jira']],['personal',['mail']]])
 assert.equal(accountRecipients(s,'desk','tasks').length,0)
 assert.deepEqual(s.accountChats,{})
 const [work,personal]=recipients
 const calendar=select(s,'work','meetings')
 const all=[work,personal,calendar]
 assert.equal(new Set(all.map(r=>r.chatKey)).size,3)
 for(const [i,r] of all.entries()){
  assert.ok(postAccountQuestion(s,'desk',r,'a','Question '+i))
  assert.equal(postAccountQuestion(s,'desk',r,'a','Duplicate'),false)
  assert.deepEqual(s.accountChats[r.chatKey].turns.map(t=>t.text),['Question '+i])
 }
 assert.deepEqual(conversation(s,'desk'),[])
 assert.deepEqual(s.threads,[])
 assert.equal(s.sessions.length,5)
 assert.equal(s.agentRuns.length,0)
})

test('a direct request uses its authorized account only, even after an explicit split by service',()=>{
 const s=seed()
 const prior=select(s)
 assert.ok(postAccountQuestion(s,'desk',prior,'one','Draft a reply'))
 assert.ok(bind(s,'work',{mail:'planner'}))
 assert.equal(accountRecipient(s,'desk',prior),undefined)
 assert.equal(postAccountQuestion(s,'desk',prior,'late','Review old checks'),false)
 const view=agentView(s)
 assert.deepEqual(view.accountChats,{})
 const [email,others]=accountRecipients(view,'desk','inbox').filter(r=>r.account==='work')
 assert.equal(email.host,'vps')
 assert.ok(email.split&&others.split)
 const messages=accountReply(view,'desk',email,'Show all messages')
 assert.ok(messages.items.length>0&&messages.items.every(m=>m.account==='work'&&!m.kind))
 assert.equal(accountReply(view,'desk',others,'Draft an email').kind,'scope')
 assert.equal(accountReply(view,'desk',email,'Read my personal email').kind,'scope')
 assert.equal(accountReply(view,'desk',email,'Summarize both accounts').kind,'scope')
 assert.equal(accountReply(view,'desk',email,'What is on my calendar?').kind,'scope')
 assert.equal(accountReply(view,'desk',email,'/updates').kind,'scope')
 assert.deepEqual(accountReply(view,'desk',others,'Pause Slack checks'),{kind:'controls',kinds:['slack']})
 assert.equal(s.sourceChecks,undefined)
})

test('account permission and profile identity are verified before reading or sending',()=>{
 const s=seed(),work=select(s),phone=select(s,'work','inbox','phone')
 assert.ok(postAccountQuestion(s,'desk',work,'a','What needs a reply?'))
 assert.equal(agentView(s,'phone').accountChats[phone.chatKey].turns.length,1)
 assert.ok(setPhoneGrant(s,'desk','pc','inboxChat',false))
 assert.deepEqual(accountRecipients(s,'phone','inbox'),[])
 assert.deepEqual(agentView(s,'phone').accountChats,{})
 assert.equal(postAccountQuestion(s,'phone',phone,'b','stale'),false)
 assert.ok(setPhoneGrant(s,'desk','pc','inboxChat',true))
 assert.equal(postAccountQuestion(s,'phone',phone,'c','stale'),false)
 assert.ok(select(s,'work','inbox','phone').ready)
 s.agents.find(a=>a.id==='office').tools.mail.source='other'
 assert.deepEqual(agentView(s).accountChats,{})
 assert.equal(postAccountQuestion(s,'desk',work,'d','Changed identity'),false)
 assert.equal(accountReply(agentView(s),'desk',work,'Show all messages').kind,'unavailable')
})

test('a disconnected account cannot silently use another computer or leak unrelated calendar details',()=>{
 const s=seed('offline'),work=select(s,'work','meetings'),personal=select(s,'personal','meetings')
 assert.equal(work.host,'vps')
 assert.equal(work.ready,false)
 assert.equal(postAccountQuestion(s,'desk',work,'a','What is on my calendar?'),false)
 const answer=accountReply(agentView(s),'desk',personal,'Show my calendar')
 assert.deepEqual(answer.items.map(e=>e.id),['lunch'])
 assert.equal(accountReply(agentView(s),'desk',personal,'Find 30 free minutes').kind,'free')
 s.sourceChecks={'personal:cal':{binding:personal.inputs[0].version,last:{failed:true}}}
 assert.equal(accountReply(agentView(s),'desk',personal,'Find 30 free minutes').kind,'stale')
 s.live.vps=true
 assert.ok(postAccountQuestion(s,'desk',work,'b','Plan my day'))
 assert.deepEqual(accountReply(agentView(s),'desk',work,'Plan my day').items.map(e=>e.id),['standup','design','sync'])
})

test('temporary direct chat has a six-turn window and is isolated from saved history',()=>{
 const s=seed(),now=Date.now()
 const work=select(s)
 assert.ok(postAccountQuestion(s,'desk',work,'desktop','Saved',now))
 assert.ok(setPhoneGrant(s,'desk','pc','history',false))
 const phone=select(s,'work','inbox','phone')
 assert.ok(phone.temporary)
 assert.deepEqual(agentView(s,'phone').accountChats,{})
 for(let i=0;i<7;i++)assert.ok(postAccountQuestion(s,'phone',phone,'turn'+i,'Temporary '+i,now))
 const projected=agentView(s,'phone')
 assert.deepEqual(Object.keys(projected.accountChats),[phone.chatKey])
 assert.deepEqual(Object.keys(agentView(s).accountChats),[work.chatKey])
 assert.equal(projected.accountChats[phone.chatKey].turns.length,6)
 clearTemporaryAccounts(s,now+20*60*1000)
 assert.deepEqual(agentView(s,'phone').accountChats,{})
 assert.deepEqual(Object.keys(s.accountChats),[work.chatKey])
 assert.ok(postAccountQuestion(s,'phone',phone,'new','A fresh question',now))
 assert.ok(setPhoneGrant(s,'desk','pc','history',true))
 clearTemporaryAccounts(s,now)
 assert.deepEqual(Object.keys(s.accountChats),[work.chatKey])
 assert.equal(postAccountQuestion(s,'phone',phone,'late','Stale after sharing'),false)
})

test('a tool split retains local questions without leaking them to the replacement helper',()=>{
 const s=seed(),before=select(s)
 assert.ok(postAccountQuestion(s,'desk',before,'ask1','Check the release email'))
 assert.ok(bind(s,'work',{slack:'planner'}))
 const view=agentView(s)
 const work=accountRecipients(view,'desk','inbox').filter(r=>r.account==='work')
 const original=work.find(r=>r.id==='office'),moved=work.find(r=>r.id==='planner')
 assert.equal(view.earlierQuestions[original.key][0].text,'Check the release email')
 assert.equal(view.earlierQuestions[moved.key],undefined)
 assert.deepEqual(view.accountChats,{})
 assert.equal(agentView(s,'phone').earlierQuestions,undefined)
 assert.equal(accountRecipient(s,'desk',before),undefined)
})
