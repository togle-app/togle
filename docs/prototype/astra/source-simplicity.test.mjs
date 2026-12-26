import test from 'node:test'
import assert from 'node:assert/strict'
import {seed} from './model.js'
import {accountRecipients,agentView} from './mcp.js'
import {accountReply} from './account-replies.js'
import {nextBrief,replyChoices} from './intents.js'

test('next meeting preparation skips past and unrelated events and never guesses across gaps or ties',()=>{
 const report={notices:[],allows:account=>account==='work'}
 const current={id:'current',day:0,at:570,account:'work'}
 const events=[{...current,id:'past',at:480},{...current,id:'personal',at:560,account:'personal'},current]
 const request='Prepare my next meeting'
 assert.equal(nextBrief(request,events,{},report),current)
 assert.equal(nextBrief(request,events,{current:true},report),null)
 assert.equal(nextBrief(request,events,{}, {...report,notices:['missing']}),null)
 assert.equal(nextBrief(request,[...events,{...current,id:'another'}],{},report),null)
 assert.equal(nextBrief('Prepare my next meeting with Maya',events,{},report),null)
})

test('a reply request isolates a person only inside the supplied messages',()=>{
 const inbox=agentView(seed(),'desk').inbox
 assert.equal(replyChoices('Draft a reply',inbox),null)
 assert.deepEqual(replyChoices('Reply to Mina Patel',inbox).map(m=>m.id),['metrics'])
 assert.equal(replyChoices('Reply to Maya',inbox).length,2)
 assert.deepEqual(replyChoices('Reply to Avery',inbox.filter(m=>m.account==='work')),[])
})

for(const device of ['desk','phone']){
 test('Direct Inbox chat respects handled, snoozed and read items on '+device,()=>{
  const s=seed()
  const work=accountRecipients(s,device,'inbox').find(r=>r.account==='work')
  const find=text=>accountReply(agentView(s,device),device,work,text).items.map(m=>m.id)
  const before=find('Show unread messages')
  const hidden=['ship','launch','csv']
  assert.ok(hidden.every(id=>before.includes(id)))
  s.handled.ship=true
  s.snoozed.launch='Tomorrow'
  s.seen.csv=true
  assert.deepEqual(find('Show unread messages'),before.filter(id=>!hidden.includes(id)))
  const all=find('Show all messages')
  assert.ok(hidden.every(id=>all.includes(id)))
  delete s.snoozed.launch
  assert.ok(find('Show unread messages').includes('launch'))
 })
}
