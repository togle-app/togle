import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,addComputer,computers,deviceList,renameDevice,profilesFor,canWrite,visible,setPhoneGrant,taskGroup} from './model.js'
import {sampleState} from './case-seeds.js'
import {scheduleIntent} from './scheduled-job.js'
import {releaseSource} from './goal-access.js'
import {openProject} from './projects.js'
import {saveTeam,sessionById} from './coordination.js'
import {changeMembership} from './access.js'
import {applyChecks,checkCandidates,checkContext,checkReference,checkSettings,checksProblem,queuePosition} from './task-checks.js'

test('first launch and solo previews have one computer and no phone access',()=>{
 for(const mode of ['setup','local']){
  const s=sampleState(mode,'today','desk')
  assert.deepEqual(deviceList(s),['pc'])
  assert.equal(visible(s,'desk','vps'),false)
  assert.equal(visible(s,'phone','pc'),false)
  for(const collection of [s.tasks,s.sessions,s.agents,s.profiles,s.routines]){
   assert.ok(collection.every(item=>item.host==='pc'))
  }
  assert.equal(releaseSource(s,'desk').session.host,'pc')
  assert.equal(scheduleIntent(s,'desk','Check builds daily at 9 AM on Remote PC').host,'')
 }
})

test('user named computers retain sessions, Geni links and job routing after a rename',()=>{
 const s=seed('local')
 assert.equal(addComputer(s,'desk','  '),null)
 assert.equal(addComputer(s,'phone','Server'),null)
 const host=addComputer(s,'desk',' Build server ')
 const second=addComputer(s,'desk','Laptop')
 assert.ok(host&&second&&host!==second)
 assert.deepEqual(computers(s),['pc',host,second])
 assert.equal(addComputer(s,'desk','build SERVER'),null)
 assert.equal(renameDevice(s,'desk',host,'Laptop'),false)
 assert.equal(renameDevice(s,'phone',host,'Changed'),false)
 const profile=profilesFor(host,'work',s)[0].id
 const session=openProject(s,{host,folder:'workspace',account:'work'},{profile,title:'Inspect build'},'desk')
 assert.ok(session)
 assert.ok(saveTeam(s,'desk',{id:'test-team',title:'Review',host:'pc',account:'work',project:'storefront',profile:'work-codex',members:[session.id]}))
 const target=suffix=>scheduleIntent(s,'desk','Review builds every weekday at 9 AM'+suffix).host
 assert.equal(target(''),'pc')
 assert.equal(target(' on Build server'),host)
 assert.ok(renameDevice(s,'desk',host,'CI machine'))
 assert.equal(target(' on Build server'),'')
 assert.equal(target(' on CI machine'),host)
 assert.equal(scheduleIntent(s,'desk','Every weekday at 9 AM, review builds on CI machine').host,host)
 assert.equal(scheduleIntent(s,'desk','Check builds',host).host,host)
 assert.ok(renameDevice(s,'desk',second,'PC'))
 assert.equal(target(' on PC'),second)
 assert.equal(scheduleIntent(s,'desk','Check builds','pc').host,'pc')
 assert.equal(sessionById(s,sessionById(s,'test-team').geni.members[0]).host,host)
 assert.equal(profilesFor(host,'work',s)[0].id,profile)
 assert.deepEqual(deviceList(seed('local')),['pc'])
})

test('one phone gets separate access to each computer and loses every grant when removed',()=>{
 const s=seed('local')
 const change=action=>changeMembership(s,'desk',action,s.membership.version)
 const first=addComputer(s,'desk','Office')
 assert.ok(renameDevice(s,'desk','phone','Pocket device'))
 assert.ok(change('invite')&&change('approve'))
 const second=addComputer(s,'desk','Laptop')
 assert.deepEqual(deviceList(s),['pc',first,second,'phone'])
 assert.ok(computers(s).every(h=>!visible(s,'phone',h)&&!canWrite(s,h,'phone')))
 assert.ok(setPhoneGrant(s,'desk',first,'tasks',true))
 assert.ok(setPhoneGrant(s,'desk',first,'terminal',true))
 assert.ok(renameDevice(s,'desk',first,'Home office'))
 assert.ok(canWrite(s,first,'phone'))
 assert.equal(canWrite(s,second,'phone'),false)
 assert.ok(change('remove')&&change('invite')&&change('approve'))
 assert.ok(computers(s).every(h=>!visible(s,'phone',h)&&!canWrite(s,h,'phone')))
})

test('a local task queue belongs to its original computer after renaming and adding devices',()=>{
 const s=sampleState('local','checks','desk',{tier:'pro'})
 const items=checkCandidates(s,'desk','pc','work').map(checkReference)
 assert.equal(items.length,2)
 const plan={...checkContext(s,'desk','pc'),cadence:'daily',account:'work',profile:'work-codex',tool:'Codex',project:'storefront',items}
 assert.ok(renameDevice(s,'desk','pc','Desk'))
 const other=addComputer(s,'desk','Laptop')
 assert.equal(checksProblem(s,'desk',plan,'start'),'')
 assert.ok(applyChecks(s,'desk',plan,'start','run-one'))
 assert.equal(taskGroup(s,s.tasks.find(t=>t.id===items[0].id)).host,'pc')
 assert.equal(checkSettings(s,'pc').queue.items[0].id,items[1].id)
 assert.equal(checkSettings(s,other).queue,null)
})

test('queue position follows the selected order and the phone queue permission',()=>{
 const s=sampleState('daily','checks','desk')
 const [first,second]=checkCandidates(s,'desk','pc','work')
 const third={...first,id:'third',title:'Prepare a summary'}
 s.tasks.push(third)
 const plan={...checkContext(s,'desk','pc'),cadence:'hourly',account:'work',profile:'work-codex',tool:'Codex',project:'storefront',items:[first,third,second].map(checkReference)}
 assert.ok(applyChecks(s,'desk',plan,'start','check'))
 assert.equal(queuePosition(s,'desk',first),0)
 assert.equal(queuePosition(s,'desk',second),2)
 assert.equal(queuePosition(s,'desk',third),1)
 assert.equal(queuePosition(s,'phone',third),0)
 assert.ok(setPhoneGrant(s,'desk','pc','checks',true))
 assert.equal(queuePosition(s,'phone',third),1)
 assert.ok(setPhoneGrant(s,'desk','pc','checks',false))
 assert.equal(queuePosition(s,'phone',third),0)
 third.status='done'
 assert.equal(queuePosition(s,'desk',third),0)
 assert.ok(applyChecks(s,'desk',{...plan,...checkContext(s,'desk','pc')},'clear'))
 assert.equal(queuePosition(s,'desk',second),0)
})
