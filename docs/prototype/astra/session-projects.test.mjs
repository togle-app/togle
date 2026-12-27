import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,setPhoneGrant} from './model.js'
import {defaults,openProject,sessionProjects,sessionTitle} from './projects.js'
import {sessionById} from './session-state.js'

test('an agent uses a unique name on the selected computer',()=>{
 const s=seed()
 assert.equal(sessionTitle(s,'pc','D:\\projects\\storefront'),'storefront 2')
 assert.equal(sessionTitle(s,'vps','~/projects/storefront'),'storefront')
 assert.equal(sessionTitle(s,'pc','storefront'),'storefront 2')
 assert.ok(sessionTitle(s,'pc','a'.repeat(150)).length<=80)
})

test('unshared sessions cannot introduce folders or suggested name collisions in the phone editor',()=>{
 const s=seed()
 const x=sessionById(s,'store')
 x.project='unshared-folder'
 assert.ok(setPhoneGrant(s,'desk','pc','tasks',false))
 const phone=sessionProjects(s,'phone',defaults)
 assert.ok(!phone.sessions.some(item=>item.id===x.id))
 assert.ok(!phone.folders.some(p=>p.folder===x.project))
 assert.equal(sessionTitle(phone,'pc','storefront'),'storefront')
 assert.ok(sessionProjects(s,'desk',defaults).folders.some(p=>p.folder===x.project))
 assert.ok(setPhoneGrant(s,'desk','vps','tasks',false))
 assert.ok(!sessionProjects(s,'phone',defaults).folders.some(p=>p.host==='vps'))
})

test('launching an agent or terminal creates one session and no rooms',()=>{
 const s=seed('local')
 const {folders}=sessionProjects(s,'desk',defaults)
 const target=folders.find(p=>p.host==='pc'&&p.account==='work')
 for(const profile of ['work-codex',undefined]){
  const count=s.sessions.length
  const title=sessionTitle(s,target.host,target.folder)
  const x=openProject(s,target,{title,profile},'desk')
  assert.ok(x)
  assert.equal(x.title,title)
  assert.equal(s.sessions.length,count+1)
  assert.deepEqual(s.rooms,[])
  assert.equal('geni' in x,false)
 }
})
