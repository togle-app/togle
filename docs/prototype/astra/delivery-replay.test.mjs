import {test} from 'node:test'
import {seed,agentPane} from './model.js'
import {fixtures} from './case-seeds.js'
import {recordTalk,settleTalk,userFirst,stopMessage,deliverNow,resolveMessage,interruptMessages,continueMessages,reloadTalk,writePrompt} from './terminal-talk.js'
import assert from 'node:assert/strict'

// Seeded contention in the offline design only. Count by original message ID,
// including stops and cancellations, independently of visible terminal text.
test('50,000 events retain all accepted messages and serialize each destination',()=>{
 let random=5192026,accepted=0,retries=0,checks=0
 const chance=n=>((random=(1664525*random+1013904223)>>>0)>>>10)%n
 let counts={}
 for(let trial=0;trial<1000;trial++){
  const s=seed();fixtures.terminalRace(s)
  const host=agentPane(s.sessions.find(x=>x.id==='store'))
  const ids=new Map(s.talkLog.map(m=>[m.id,m.request]))
  let now=Date.now()+100
  const write=(view,text)=>writePrompt(s,view+':store:root',text)
  for(let step=0;step<50;step++){
   const mode=chance(14),view=chance(2)?'desk':'phone',key=view+':store:root'
   const choice=s.talkLog[chance(s.talkLog.length)]
   if(mode<4){
    const item={id:'request'+trial+'-'+step,from:chance(2)?'release':'reviewer',to:'store',request:'check '+trial+' '+step,reply:'Result '+step}
    const q=recordTalk(s,item,now)
    if(q)ids.set(q.id,item.request)
   }else if(mode===4)s.live.vps=!s.live.vps
   else if(mode===5){reloadTalk(s)}
   else if(mode===6){write(view,'draft '+trial+' '+step)}
   else if(mode===7){if(s.drafts[key]){
    if(userFirst(s,view,'store',s.drafts[key])){const q=s.talkLog.at(-1);ids.set(q.id,q.request)}
    else write(view,'')
   }}
   else if(mode===8){recordTalk(s,choice,now);retries++}
   else if(mode===9)deliverNow(s,view,'store')
   else if(mode===10)stopMessage(s,'desk',choice.id)
   else if(mode===11)interruptMessages(s,'desk','store')
   else if(mode===12)continueMessages(s,'desk','store')
   else if(mode===13)resolveMessage(s,'desk',choice.id,'arrived')
   now+=chance(1500)
   const drafts=JSON.stringify(s.drafts)
   settleTalk(s,now)
   assert.equal(JSON.stringify(s.drafts),drafts)
   assert.ok(s.talkLog.filter(q=>q.state==='running').length<=1)
   assert.equal(ids.size,s.talkLog.length)
   const entries=[...host.log.map(row=>row.delivery),...(s.channelReads||[]).map(row=>row.id)]
   assert.ok(host.log.every(row=>row.authority==='user'))
   assert.equal(entries.length,new Set(entries).size)
   checks++
  }
  s.live.vps=true
  for(const view of ['desk','phone'])write(view,'')
  for(let i=0;i<55;i++){
   for(const q of s.talkLog)if(q.state==='check')resolveMessage(s,'desk',q.id,'arrived')
   continueMessages(s,'desk','store')
   settleTalk(s,now+=1200)
  }
  for(const m of s.talkLog){
   assert.equal(ids.get(m.id),m.request)
   assert.ok(!['queued','offline','check','running'].includes(m.state))
   counts[m.state]=(counts[m.state]||0)+1
  }
  accepted+=ids.size
 }
 assert.equal(checks,50000)
 assert.ok(accepted>10000)
 assert.ok(retries>3000)
 assert.equal(Object.values(counts).reduce((a,b)=>a+b,0),accepted)
})
