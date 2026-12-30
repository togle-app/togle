import test from 'node:test'
import assert from 'node:assert/strict'
import {cases,findCases} from './cases.js'
import {sampleState} from './case-seeds.js'
import {agentPane,seed} from './model.js'
import {agentView} from './mcp.js'
import {sessionProjects} from './projects.js'
import {reviewLifetime,sessionById,taskTarget,sessionVisible} from './session-state.js'
import {askPeer,cancelRoom,copyRoomDraft,deleteRoom,nextRoom,pauseRoom,reviewRoomPost,roomAsk,roomById,roomChoices,roomMembers,roomProblem,roomReply,roomTarget,roomText,saveRoom,settleRooms} from './team-chat.js'

const chat=s=>roomById(s,'release')
const log=(s,id='store')=>agentPane(sessionById(s,id)).log
const trial=name=>{
 const c=cases.find(c=>c.id==='room-'+name)
 return sampleState(c.mode,false,c.layout,c)
}
const base=()=>trial('handoff')
const task=(s,id)=>s.tasks.find(t=>t.id===sessionById(s,id).taskId)
const ask=(s,to='planner',text='Compare both CSV checks',time=0,r=chat(s),request)=>roomAsk(s,'desk',r.id,r.version,to,text,time,request)
const respond=(s,from,text='Matched result',time=0)=>roomReply(s,'desk','release',chat(s).pending.id,from,text,time)
const peer=(s,from,to,text='Check the CSV',time=0)=>askPeer(s,'desk','release',chat(s).pending.id,from,to,text,time)
const decide=(s,choice='once',now=0)=>reviewRoomPost(s,'desk','release',chat(s).pending.id,choice,now)
const save=(s,patch={},r=chat(s))=>saveRoom(s,'desk',{...r,...patch},r.id)
test('all team cases are playable and the local examples are Free',()=>{
 const all=cases.filter(c=>c.area==='room')
 assert.equal(all.length,35)
 assert.equal(findCases('TEAM-35')[0].id,'room-pickup')
 assert.equal(findCases('TEAM-34')[0].id,'room-continue')
 assert.equal(findCases('TEAM-33')[0].id,'room-discover')
 assert.equal(findCases('TEAM-27')[0].id,'room-choose')
 assert.equal(findCases('TEAM-29')[0].id,'room-negative')
 assert.equal(findCases('TEAM-01')[0].id,'room-shared')
 for(const c of all){
  assert.equal(c.tier,['room-phone','room-remote','room-inbox-remote'].includes(c.id)?'pro':'free')
  assert.ok(c.playable)
  assert.ok(trial(c.id.slice(5)).sessions.length)
 }
})
test('a team can exist, collect notes, and gain members without creating a session',()=>{
 const s=seed('first')
 const sessions=structuredClone(s.sessions)
 const id=saveRoom(s,'desk',{name:'notes',members:[]})
 const r=roomById(s,id)
 assert.ok(id)
 assert.ok(ask(s,'','A saved note',0,r))
 assert.equal(nextRoom(s),Infinity)
 assert.deepEqual(s.sessions,sessions)
 assert.equal(r.posts[0].kind,'note')
 assert.equal(ask(s,'store','Do work',0,r),false)
 assert.ok(save(s,{members:['store']},r))
 assert.equal(r.posts.length,0)
 assert.equal(r.prior[0].posts[0].text,'A saved note')
 assert.deepEqual(s.sessions,sessions)
})
test('roles, responders, messages and work stay scoped to each team',()=>{
 const s=base(),r=chat(s),web=roomById(s,'website'),sessions=structuredClone(s.sessions)
 assert.equal(web.reply,'')
 assert.equal(r.reply,'planner')
 assert.ok(ask(s,'','Check the headline',0,web))
 assert.ok(ask(s,'store','A question in website',1,web))
 assert.equal(web.pending.context.role,'Reviewer')
 assert.match(web.pending.context.posts,/headline/)
 assert.ok(ask(s,'store','Which dates?',2))
 assert.equal(r.pending.stage,'queued')
 settleRooms(s,1100)
 // A second team's waiting turn has supplied no context to the first.
 assert.equal(web.pending,undefined)
 assert.equal(web.posts.at(-1).kind,'answer')
 assert.equal(web.posts.at(-1).from,'store')
 settleRooms(s,1101)
 assert.equal(r.pending.context.role,'Engineer')
 assert.doesNotMatch(JSON.stringify(r.pending.context),/headline|website/)
 assert.ok(save(s,{roles:{store:'Editor'}},web))
 assert.equal(r.roles.store,'Engineer')
 assert.deepEqual(s.sessions,sessions)
})
test('joining multiple teams keeps task navigation and transcripts on the original agent',()=>{
 const s=base(),x=sessionById(s,'store'),t=task(s,'store')
 const before=structuredClone(x)
 assert.equal(s.rooms.filter(r=>r.members.includes(x.id)).length,2)
 assert.deepEqual(taskTarget(s,'desk',t),{session:x,action:'agent',goal:undefined})
 assert.ok(save(s,{roles:{store:'Team lead'}}))
 assert.ok(ask(s,'store'))
 assert.ok(respond(s,'store'))
 assert.deepEqual(x,before)
 assert.equal(taskTarget(s,'desk',t).action,'agent')
 assert.ok(save(s,{members:[],reply:''}))
 assert.equal(taskTarget(s,'desk',t).session,x)
 assert.deepEqual(x,before)
})
test('sessions and teams work with the assistant off, subject to project access',()=>{
 const s=trial('phone'),r=chat(s),x=sessionById(s,'store')
 s.assistants.pc.enabled=false
 s.assistants.pc.phoneAccess=false
 assert.ok(sessionVisible(s,'phone',x))
 assert.equal(agentView(s,'phone').rooms[0].id,r.id)
 assert.ok(roomAsk(s,'phone',r.id,r.version,'store','What changed?'))
 s.grants.pc.tasks=false
 assert.equal(sessionVisible(s,'phone',x),false)
 assert.equal(agentView(s,'phone').rooms.length,0)
 assert.equal(taskTarget(s,'phone',task(s,'store')).action,'hidden')
 assert.equal(taskTarget(s,'desk',task(s,'store')).action,'agent')
})
test('new sessions are committed with their selected role and folder only after validation',()=>{
 const s=base(),before=structuredClone(s)
 const p=sessionProjects(s,'desk').folders.find(p=>p.folder==='storefront')
 const draft={id:'new',title:'Proofreader',project:p.key,profile:'work-codex'}
 const spec={name:'Writing',members:['new'],roles:{new:'Copy editor'},fresh:[draft]}
 assert.equal(saveRoom(s,'desk',{...spec,reply:'not-a-member'}),false)
 assert.equal(saveRoom(s,'desk',{...spec,members:['new','shell']}),false)
 assert.equal(saveRoom(s,'desk',{...spec,fresh:[{...draft,profile:'missing'}]}),false)
 assert.equal(saveRoom(s,'phone',spec),false)
 assert.deepEqual(s,before)
 const r=roomById(s,saveRoom(s,'desk',spec))
 assert.equal(s.sessions.length,before.sessions.length+1)
 assert.equal(sessionById(s,'new').geni,undefined)
 assert.equal(sessionById(s,'new').project,'storefront')
 assert.equal(r.roles.new,'Copy editor')
 assert.equal(r.posts.length,0)
})
test('room configuration rejects duplicate names, hidden members, shells, extra seats and stale saves',()=>{
 const s=base(),r=chat(s),old=structuredClone(r)
 for(const patch of [{name:' '},{name:'Website'},{members:['store','store']},{members:['shell'],reply:''},
  {name:'A'.repeat(61)},{roles:{store:'a'.repeat(41)}},{topic:'a'.repeat(501)},{members:Array(roomMembers+1).fill('store')}]){
  assert.equal(save(s,patch),false)
 }
 assert.deepEqual(r,old)
 assert.ok(save(s,{name:'Shipping'}))
 assert.equal(r.id,old.id)
 assert.equal(save(s,old),false)
 assert.equal(roomChoices(seed(),'desk').some(a=>a.host!=='pc'),true)
 assert.equal(roomChoices(s,'desk').some(a=>a.host!=='pc'),false)
})
test('one mention overrides the responder. A note requests no turn. Ambiguous names fail closed',()=>{
 const s=base(),people=s.sessions.filter(x=>chat(s).members.includes(x.id))
 assert.deepEqual(roomTarget('@Release checks, which build?',people,'planner'),{id:'api',text:'which build?'})
 assert.deepEqual(roomTarget('Hi',people,''),{id:'',text:'Hi'})
 assert.ok(roomTarget('@everyone go',people,'planner').error)
 assert.ok(roomTarget('@storefront test',[...people,{...people[0]}]).error)
 assert.ok(ask(s,'store','Which CSV dates?'))
 settleRooms(s,1000)
 assert.deepEqual(chat(s).posts.map(p=>[p.from,p.to]),[[null,'store'],['store',null]])
 assert.equal(chat(s).posts.filter(p=>p.from&&p.to).length,0)
})
test('a question follows the named recipients and its replies resume each original request',()=>{
 const s=base(),r=chat(s)
 assert.ok(ask(s))
 assert.equal(peer(s,'planner','planner'),false)
 assert.ok(peer(s,'planner','store'))
 assert.equal(r.posts.length,2)
 assert.equal(peer(s,'store','outside-room'),false)
 assert.ok(peer(s,'store','api'))
 assert.equal(respond(s,'store'),false)
 assert.ok(respond(s,'api'))
 assert.ok(respond(s,'store'))
 assert.ok(respond(s,'planner'))
 assert.deepEqual(r.posts.map(p=>[p.from,p.to]),[[null,'planner'],['planner','store'],['store','api'],['api','store'],['store','planner'],['planner',null]])
 assert.equal(r.pending,undefined)
 assert.equal(r.posts.filter(p=>p.from&&p.to).length,4)
 assert.equal(nextRoom(s),Infinity)
})
test('automated handoffs finish with one answer. Changing a role, responder or topic preserves an answer in progress',()=>{
 for(const patch of [{topic:'New plan'},{roles:{api:'Writer'}},{reply:''}]){
  const s=trial('automatic'),r=chat(s)
  assert.ok(r.posts.filter(p=>p.from&&p.to).every(p=>p.authority==='talk'))
  assert.equal(r.posts.filter(p=>p.from&&p.to).length,4)
  assert.equal(r.posts.length,6)
  assert.equal(r.pending,undefined)
  const v=r.version
  assert.ok(ask(s));assert.ok(save(s,patch))
  assert.equal(r.pending.stage,'running')
  assert.ok(r.pending.original)
  settleRooms(s,1000)
  assert.equal(r.pending,undefined)
  assert.equal(r.posts.at(-1).kind,'answer')
  assert.equal(r.auto,undefined)
  assert.equal(roomAsk(s,'desk',r.id,v,'store','Earlier draft'),false)
 }
})
test('adding one member keeps pending work private and excludes all earlier posts from the new conversation',()=>{
 for(const held of [true,false]){
  const s=trial('automatic'),r=chat(s)
  assert.ok(ask(s,'store','PRIVATE TO OLD ROSTER'))
  if(held)assert.ok(peer(s,'store','api','SECRET QUESTION'))
  const old=r.pending.id
  assert.ok(save(s,{members:[...r.members,'web']}))
  assert.equal(r.prior.length,1)
  assert.equal(r.posts.length,0)
  assert.equal(r.auto,undefined)
  assert.equal(reviewRoomPost(s,'desk',r.id,old,'once',1),false)
  const original=r.prior[0].pending
  assert.equal(roomReply(s,'desk',r.id,old,'web','wrong member',1),false)
  if(original){
   const author=held?'api':'store'
   assert.equal(roomReply(s,'desk',r.id,old,author,'late',1),true)
   assert.equal(r.prior[0].posts.at(-1).text,'late')
   assert.equal(roomReply(s,'desk',r.id,old,author,'duplicate',1),false)
   assert.equal(r.posts.length,0)
  }
  task(s,'web').status='ready'
  assert.ok(ask(s,'web'))
  assert.doesNotMatch(JSON.stringify(r.pending.context),/PRIVATE|SECRET|Maya’s call\./)
 }
})
test('receipts, mixed turns, unsupported agents and missing data cannot publish a private answer',()=>{
 const mixed=trial('overlap')
 assert.equal(chat(mixed).pending.reason,'mixed')
 assert.equal(decide(mixed,'goal'),false)
 assert.ok(decide(mixed,'dismiss'))
 assert.equal(chat(mixed).posts.length,1)
 assert.doesNotMatch(JSON.stringify(chat(mixed)),/Private draft/)
 const s=trial('tools')
 assert.ok(ask(s,'store'))
 settleRooms(s,970)
 assert.equal(chat(s).pending.reason,'tool')
 assert.equal(chat(s).posts.length,1)
 assert.ok(decide(s))
 assert.equal(chat(s).posts.length,2)
})
test('pause saves a question until Resume. Stopped and expired requests never resume',()=>{
 const s=trial('pause'),r=chat(s)
 assert.ok(ask(s,'api'))
 assert.equal(r.pending.stage,'queued')
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,true))
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,false))
 assert.equal(r.posts[0].receipt,'queued')
 assert.ok(cancelRoom(s,'desk',r.id,r.pending.id))
 assert.equal(r.posts[0].receipt,'withdrawn')
 assert.ok(ask(s))
 sessionById(s,'planner').noRoomTool=true
 assert.ok(respond(s,'planner'))
 assert.equal(decide(s,'once',reviewLifetime+1),false)
 settleRooms(s,reviewLifetime+2)
 assert.equal(r.pending,undefined)
 assert.ok(ask(s));assert.ok(cancelRoom(s,'desk',r.id,r.pending.id))
 assert.equal(r.pending,undefined)
})
test('retries and malformed input are rejected while normal tools and long exchanges stay available',()=>{
 const s=trial('yolo'),r=chat(s)
 assert.equal(sessionById(s,'store').yolo.enabled,true)
 for(const t of [' ','a\u0000b','hidden\u202e','x'.repeat(roomText+1)])assert.equal(ask(s,'planner',t),false)
 assert.ok(ask(s,'planner','Do work',0,r,'same'))
 assert.ok(peer(s,'planner','store'))
 assert.equal(r.posts.at(-1).authority,'talk')
 assert.equal(r.pending.stage,'running')
 assert.ok(cancelRoom(s,'desk',r.id,r.pending.id))
 assert.equal(ask(s,'planner','Do work',1,r,'same'),false)
 assert.ok(ask(s))
 const members=['planner','store','planner','api']
 for(let i=0;i<12;i++)assert.ok(peer(s,members[i%members.length],members[(i+1)%members.length],'Check '+i))
 for(let i=12;i>=0;i--)assert.ok(respond(s,members[i%members.length],'Confirmed '+i))
 assert.equal(r.pending,undefined)
 assert.equal(sessionById(s,'store').yolo.enabled,true)

})
test('notes reach a member only when addressed, within the recent history limit',()=>{
 const s=base(),r=chat(s)
 assert.ok(ask(s,'','z'.repeat(3000)))
 assert.ok(ask(s,'','Visible info'))
 assert.equal(r.pending,undefined)
 assert.ok(ask(s,'store'))
 assert.equal([...r.pending.context.posts].length,roomText)
 assert.match(r.pending.context.posts,/Visible info/)
 assert.ok(respond(s,'store'))
 assert.ok(ask(s,'store','Second question'))
 assert.doesNotMatch(r.pending.context.posts,/Visible info/)
})
test('a phone gets only a complete authorized room and no private permissions or working context',()=>{
 const s=trial('phone'),r=chat(s),view=()=>roomById(agentView(s,'phone'),r.id)
 assert.equal(view().posts.length,2)
 assert.ok(roomAsk(s,'phone',r.id,r.version,'store','Question'))
 assert.equal(view().pending.context,undefined)
 assert.equal(roomReply(s,'phone',r.id,r.pending.id,'store','Spoof'),false)
 assert.equal(deleteRoom(s,'phone',r.id,r.revision),false)
 assert.equal(saveRoom(s,'phone',{...r},r.id),false)
 s.grants.pc.terminal=false
 assert.equal(view().pending.stage,'restricted')
 assert.equal(cancelRoom(s,'phone',r.id,r.pending.id),false)
 s.grants.pc.tasks=false
 assert.equal(view(),undefined)
})
test('deleting a team removes pending replies and all its drafts and keeps other teams and sessions',()=>{
 const s=base(),r=chat(s),sessions=structuredClone(s.sessions)
 assert.ok(ask(s))
 s.drafts['desk:room:release:some:recipient']='draft'
 s.drafts['phone:room:release:another:recipient']='private'
 s.drafts['desk:room:website:some:recipient']='kept'
 assert.equal(deleteRoom(s,'desk',r.id,99),false)
 assert.ok(deleteRoom(s,'desk',r.id,r.revision))
 assert.equal(chat(s),undefined)
 assert.deepEqual(s.sessions,sessions)
 assert.equal(roomById(s,'website').members[0],'store')
 assert.deepEqual(Object.values(s.drafts),['kept'])
 assert.equal(roomReply(s,'desk',r.id,r.pending.id,'planner','late'),false)
})
test('two teams queue one agent independently and never copy private terminal content',()=>{
 const s=base(),r=chat(s),web=roomById(s,'website')
 assert.ok(ask(s,'store','Check release dates',0,r))
 assert.ok(ask(s,'store','Check the website',10,web))
 assert.equal(web.pending.stage,'queued')
 log(s).push({cmd:'Private input',lines:['Private result']})
 settleRooms(s,950)
 assert.equal(r.pending.reason,'mixed')
 assert.equal(web.pending.stage,'running')
 assert.equal(web.pending.context.role,'Reviewer')
 assert.doesNotMatch(JSON.stringify(web.pending.context),/Private input|Private result|Check release dates/)
 assert.ok(decide(s,'dismiss',970))
 assert.ok(roomReply(s,'desk',web.id,web.pending.id,'store','Website checked',1050))
 assert.doesNotMatch(JSON.stringify(r.posts),/Website checked|Private result/)
 assert.doesNotMatch(JSON.stringify(web.posts),/Private result/)
})

test('mentions work inline and preserve their spelling, without routing ordinary email addresses',()=>{
 const s=base(),r=chat(s),people=s.sessions.filter(x=>r.members.includes(x.id))
 const message='Hi @Release checks, what passed?'
 assert.equal(roomTarget(message,people).id,'api')
 assert.ok(ask(s,'api',message))
 const post=r.posts[0]
 assert.equal(post.text,message)
 assert.equal(post.text.slice(post.tag.start,post.tag.end),'@Release checks')
 assert.equal(roomTarget('Write to me@example.org',people).id,'')
 assert.ok(roomTarget('Ask @Storefront and @Product',people).error)
 assert.equal(roomTarget('@Storefront',people).text,'')
 const duplicate=[...people,{...people.find(x=>x.id==='store'),id:'other'}]
 assert.ok(roomTarget('@Storefront hi',duplicate).error)
 assert.equal(roomTarget('@Storefront (2) hi',duplicate).id,'other')
})

test('a paired phone has to be able to access every computer in a team',()=>{
 const s=trial('remote'),room=chat(s)
 const view=()=>agentView(s,'phone').rooms.find(r=>r.id===room.id)
 assert.equal(roomProblem(s,'phone',room),'')
 assert.ok(ask(s,'store'))
 assert.ok(peer(s,'store','api'))
 const ticket=room.pending.id
 assert.equal(view().posts.at(-1).to,'api')
 assert.equal(view().pending.stage,'running')
 s.grants.vps.terminal=false
 assert.equal(view().pending.stage,'restricted')
 assert.equal(reviewRoomPost(s,'phone',room.id,ticket,'once',1000),false)
 s.grants.vps.tasks=false
 assert.equal(view(),undefined)
 s.live.vps=false
 settleRooms(s,1000)
 assert.equal(room.pending.id,ticket)
 assert.equal(nextRoom(s),Infinity)
 assert.equal(reviewRoomPost(s,'desk',room.id,ticket,'once',1001),false)
 s.live.vps=true
 assert.equal(reviewRoomPost(s,'desk',room.id,ticket,'once',1100),false)
 assert.equal(room.posts.length,2)
 assert.equal(room.posts[1].receipt,'received')
 settleRooms(s,2000)
 settleRooms(s,3100)
 assert.equal(room.pending,undefined)
 assert.equal(room.posts.filter(post=>post.id===ticket).length,1)
 assert.equal(room.posts.length,4)
})
test('a queued room request survives reconnect without overwriting an unsent terminal draft',()=>{
 const s=trial('remote'),r=chat(s)
 s.drafts['desk:api:root']='Keep this input'
 assert.ok(ask(s,'api','Which build passed?'))
 const ticket=r.pending.id
 assert.equal(r.pending.stage,'queued')
 s.live.vps=false
 settleRooms(s,2000)
 assert.equal(nextRoom(s),Infinity)
 assert.equal(r.pending.id,ticket)
 s.live.vps=true
 settleRooms(s,3000)
 assert.equal(s.drafts['desk:api:root'],'Keep this input')
 delete s.drafts['desk:api:root']
 settleRooms(s,4000)
 assert.equal(r.pending.stage,'running')
 settleRooms(s,5200)
 assert.equal(r.posts.length,2)
 assert.equal(r.posts[0].id,ticket)
 assert.equal(s.talkReceipts[ticket],'done')
})

test('a started reply after an invite returns once to the private earlier history',()=>{
 const s=trial('phone'),r=chat(s)
 assert.ok(ask(s,'store','Which CSV dates?'))
 const id=r.pending.id
 assert.ok(save(s,{members:[...r.members,'api']}))
 assert.equal(r.posts.length,0)
 assert.equal(r.prior.at(-1).pending.id,id)
 assert.equal(roomById(agentView(s,'phone'),r.id)?.prior,undefined)
 settleRooms(s,1000);settleRooms(s,4000)
 assert.equal(s.talkReceipts[id],'done')
 const old=r.prior.at(-1)
 assert.equal(old.pending,undefined)
 assert.equal(old.posts.filter(m=>m.replyTo===id).length,1)
 assert.equal(r.posts.length,0)
 assert.ok(ask(s,'store','New question',5000))
 assert.doesNotMatch(r.pending.context.posts,/Which CSV dates/)
})
test('a waiting question after a change of audience stays private and can be appended to a new draft',()=>{
 const s=trial('pause'),r=chat(s)
 assert.ok(ask(s,'api','Old question'))
 const id=r.pending.id
 assert.ok(save(s,{members:[...r.members,'web']}))
 assert.equal(r.prior.at(-1).posts.at(-1).receipt,'held')
 assert.equal(r.posts.length,0)
 const prefix='desk:room:'+r.id+':'+r.version+':'
 s.drafts[prefix+'message']='Unfinished'
 assert.equal(copyRoomDraft(s,'phone',r.id,r.version,id),false)
 assert.ok(copyRoomDraft(s,'desk',r.id,r.version,id))
 assert.equal(s.drafts[prefix+'review'],'Unfinished\nOld question')
 assert.equal(r.posts.length,0)
})
test('a topic change preserves the same device draft and original queued question until Resume',()=>{
 const s=trial('phone'),r=chat(s),oldTopic=r.topic
 s.drafts['phone:room:'+r.id+':'+r.version+':message']='My half sentence'
 s.drafts['desk:store:root']='Holding for user'
 assert.ok(ask(s,'store','Which changes?'))
 const id=r.pending.id
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,true))
 assert.ok(save(s,{topic:'Different topic'}))
 const key='phone:room:'+r.id+':'+r.version+':review'
 assert.equal(agentView(s,'phone').drafts[key],'My half sentence')
 delete s.drafts['desk:store:root']
 settleRooms(s,2000)
 assert.equal(r.pending.stage,'queued')
 assert.equal(nextRoom(s),Infinity)
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,false))
 settleRooms(s,3000)
 assert.equal(r.pending.id,id)
 assert.equal(r.pending.context.topic,oldTopic)
 settleRooms(s,4000)
 assert.equal(r.posts.at(-1).replyTo,id)
 assert.equal(s.drafts[key],'My half sentence')
})

test('pause keeps a completed reply private until Resume and a duplicate cannot replace it',()=>{
 const s=trial('phone'),r=chat(s)
 assert.ok(ask(s,'store','Question for the team'))
 const id=r.pending.id
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,true))
 assert.ok(roomReply(s,'desk',r.id,id,'store','Original response'))
 assert.equal(roomReply(s,'desk',r.id,id,'store','Changed'),false)
 assert.doesNotMatch(JSON.stringify(agentView(s,'phone').rooms),/Original response/)
 assert.ok(pauseRoom(s,'desk',r.id,r.revision,false))
 settleRooms(s,2000);settleRooms(s,3000)
 assert.equal(r.posts.at(-1).text,'Original response')
 assert.equal(r.posts.filter(p=>p.replyTo===id).length,1)
})
