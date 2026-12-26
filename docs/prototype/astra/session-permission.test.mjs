import test from 'node:test'
import assert from 'node:assert/strict'
import {agentPane,seed,setPhoneGrant} from './model.js'
import {commandOffer,decideCommand,sampleCommand,sessionById,settleMessages} from './coordination.js'
import {
 beginSessionPermission,cancelSessionPermission,currentSessionPermission,disableSessionPermission,
 enableSessionPermission,leavePermissionWindow,sessionPermissionReview,settleSessionPermissions,supportsSessionPermission
} from './session-permission.js'

const settle=s=>{settleMessages(s);settleSessionPermissions(s)}
const grant=(s,host,value=true,key='yolo')=>assert.equal(setPhoneGrant(s,'desk',host,key,value),true)
const notes=s=>s.tasks.find(t=>t.id==='notes')
function review(s,device='desk',id='release',windowId='terminal'){
 const r=sessionPermissionReview(s,device,id,windowId)
 assert.ok(r)
 assert.equal(beginSessionPermission(s,device,r),true)
 assert.equal(currentSessionPermission(s,device,r),sessionById(s,id))
 return r
}
function enable(s,device='desk',id='release',windowId='terminal'){
 const r=review(s,device,id,windowId)
 assert.equal(enableSessionPermission(s,device,r),true)
 return sessionById(s,id)
}

test('the switch requires a supported master CLI and specific phone rights on the session host',()=>{
 const s=seed(),ask=id=>sessionPermissionReview(s,'phone',id,'terminal')
 assert.equal(supportsSessionPermission(sessionById(s,'shell')),false)
 assert.equal(sessionPermissionReview(s,'desk','shell','terminal'),null)
 assert.equal(ask('store'),null)
 assert.equal(setPhoneGrant(s,'phone','pc','yolo',true),false)
 grant(s,'pc')
 assert.ok(ask('store'))
 assert.equal(ask('release'),null)
 grant(s,'pc',false,'terminal')
 assert.equal(s.grants.pc.yolo,false)
 assert.equal(setPhoneGrant(s,'desk','pc','yolo',true),false)
 grant(s,'pc',true,'terminal')
 assert.equal(ask('store'),null)
 grant(s,'pc')
 assert.ok(ask('friday'))
 grant(s,'pc',false,'geni')
 assert.equal(ask('friday'),null)
 assert.ok(ask('store'))
 sessionById(s,'store').tabs.unshift(sessionById(s,'shell').tabs[0])
 assert.equal(ask('store'),null)
})

test('a review is bound to the original window, device, session and confirmation',()=>{
 const s=seed(),r=review(s)
 for(const change of [{source:'other'},{id:'api'},{label:'Other'},{profile:'Other'},{version:2},{token:'old'},{windowId:'other'},{pending:'old'}]){
  assert.equal(enableSessionPermission(s,'desk',{...r,...change}),false)
 }
 assert.equal(enableSessionPermission(s,'phone',r),false)
 assert.equal(cancelSessionPermission(s,'desk',r),true)
 assert.equal(enableSessionPermission(s,'desk',r),false)
 const next=review(s)
 assert.equal(cancelSessionPermission(s,'desk',r),false)
 assert.equal(enableSessionPermission(s,'desk',next),true)
 assert.equal(enableSessionPermission(s,'desk',next),false)
 const x=sessionById(s,'release'),prior=x.yolo.version
 assert.equal(disableSessionPermission(s,'desk',x.id,next.windowId,prior),true)
 enable(s)
 assert.equal(disableSessionPermission(s,'desk',x.id,next.windowId,prior),false)
 assert.equal(x.yolo.enabled,true)
})

test('one reviewed sample approval consumes the live request, never the transcript or CLI history',()=>{
 for(const waiting of [true,false]){
  const s=seed(),x=sessionById(s,'release'),pane=agentPane(x)
  pane.log.push({cmd:'git diff -- docs/release-notes.md',lines:['Earlier command']})
  const history=structuredClone(pane.history)
  if(waiting)assert.equal(sampleCommand(s),true)
  const r=review(s)
  assert.equal(Boolean(r.pending),waiting)
  assert.equal(enableSessionPermission(s,'desk',r),true)
  if(!waiting){
   assert.equal(pane.log.length,1)
   assert.equal(sampleCommand(s),true)
  }
  settle(s)
  settle(s)
  assert.equal(notes(s).commandReview.state,'approved')
  assert.equal(notes(s).commandReview.automatic,true)
  assert.equal(commandOffer(s,'phone','notes'),null)
  assert.deepEqual(pane.history,history)
  assert.equal(pane.log.length,2)
  assert.match(pane.log.at(-1).lines[0],/Approved by YOLO.+No command ran/)
  assert.equal(sessionById(s,'api').yolo,undefined)
 }
})

test('a new or already answered request invalidates an earlier YOLO warning',()=>{
 const s=seed(),r=review(s)
 assert.equal(sampleCommand(s),true)
 assert.equal(enableSessionPermission(s,'desk',r),false)
 const current=review(s)
 assert.equal(decideCommand(s,'phone',commandOffer(s,'phone','notes'),'deny'),true)
 assert.equal(enableSessionPermission(s,'desk',current),false)
 settle(s)
 assert.equal(notes(s).commandReview.state,'denied')
 assert.equal(sessionById(s,'release').yolo,undefined)
})

test('a renamed profile must be reviewed again and stopped staging cannot keep auto-approval',()=>{
 const s=seed(),x=sessionById(s,'api'),r=review(s,'desk','api')
 s.profiles.find(p=>p.id===agentPane(x).profile).label='Different display name'
 assert.equal(enableSessionPermission(s,'desk',r),false)
 enable(s,'desk',x.id)
 s.release.stopped={session:x.id}
 settle(s)
 assert.equal(x.yolo.enabled,false)
 assert.equal(sessionPermissionReview(s,'desk',x.id,'terminal'),null)
 s.release.stopped=null
 settle(s)
 assert.equal(x.yolo.enabled,false)
 assert.ok(sessionPermissionReview(s,'desk',x.id,'terminal'))
})

test('a local-only command, a question or a command in another terminal cannot be answered by YOLO',()=>{
 const s=seed()
 sampleCommand(s,true)
 enable(s)
 const q=s.tasks.find(t=>t.id==='review'),before=structuredClone(q)
 enable(s,'desk','web')
 settle(s)
 assert.equal(notes(s).commandReview.state,'pending')
 assert.deepEqual(q,before)
 const other=seed()
 enable(other,'desk','api')
 sampleCommand(other)
 settle(other)
 assert.equal(notes(other).commandReview.state,'pending')
 assert.ok(commandOffer(other,'desk','notes'))
})

test('paired control belongs to one visible window and may be ended by the execution host',()=>{
 const s=seed()
 grant(s,'vps')
 const desktop=review(s),x=enable(s,'phone')
 assert.equal(enableSessionPermission(s,'desk',desktop),false)
 assert.equal(disableSessionPermission(s,'desk',x.id,'terminal',x.yolo.version),false)
 assert.equal(disableSessionPermission(s,'phone',x.id,'other',x.yolo.version),false)
 leavePermissionWindow(s,'desk',x.id,'terminal')
 leavePermissionWindow(s,'phone',x.id,'other')
 assert.equal(x.yolo.enabled,true)
 leavePermissionWindow(s,'phone',x.id,'terminal')
 assert.equal(x.yolo.enabled,false)
 grant(s,'pc')
 const local=enable(s,'phone','store')
 assert.equal(disableSessionPermission(s,'desk','store','pc-window',local.yolo.version),true)
 enable(s,'desk','store')
 leavePermissionWindow(s,'desk','store','terminal')
 assert.equal(local.yolo.enabled,true)
 const pending=review(s)
 leavePermissionWindow(s,'desk',x.id,pending.windowId)
 assert.equal(enableSessionPermission(s,'desk',pending),false)
})

test('changed identity, membership, permission or connectivity clears the review and active mode before another command',()=>{
 for(const mutate of [
  s=>{s.live.vps=false},s=>{s.live.phone=false},s=>{s.membership.version++},
  s=>grant(s,'vps',false),s=>grant(s,'vps',false,'terminal'),s=>grant(s,'vps',false,'tasks'),
  s=>{grant(s,'vps',false);grant(s,'vps')},
  (s,x)=>{agentPane(x).id='new'},(s,x)=>{agentPane(x).profile='removed'},
  (s,x)=>{agentPane(x).cwd='docs'},(s,x)=>{x.taskId='other'},(s,x)=>{x.account='personal'},
  (s,x)=>{x.project='other'},(s,x)=>{x.host='pc'}
 ]){
  for(const active of [false,true]){
   const s=seed(),x=sessionById(s,'release')
   grant(s,'vps')
   const r=review(s,'phone')
   if(active){
    assert.equal(enableSessionPermission(s,'phone',r),true)
    sampleCommand(s)
   }
   mutate(s,x)
   settle(s)
   assert.equal(currentSessionPermission(s,'phone',r),null)
   assert.equal(!!x.yolo?.enabled,false)
   if(active)assert.equal(notes(s).commandReview.state,'pending')
   s.live.vps=true
   s.live.phone=true
   settle(s)
   assert.equal(enableSessionPermission(s,'phone',r),false)
  }
 }
})
