import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,setPhoneGrant} from './model.js'
import {openProject,sessionProjects,sessionTitle} from './projects.js'
import {sessionById,sessionVisible,archivedOn} from './session-state.js'
import {fixtures} from './case-seeds.js'
import {roomChoices} from './team-chat.js'

test('the owning computer separates four current sessions from eight archived records on every viewer',()=>{
 const s=seed()
 fixtures.sharedTerminal(s)
 const current=()=>s.sessions.filter(x=>x.host==='vps'&&sessionVisible(s,'desk',x))
 const first=archivedOn(s,'desk','vps')[0]
 first.title=current()[0].title
 assert.equal(current().length,4)
 for(const device of ['desk','phone']){
  assert.equal(archivedOn(s,device,'vps').length,8)
  assert.equal(archivedOn(s,device,'pc').length,0)
  assert.ok(!sessionProjects(s,device).sessions.some(x=>x.archived))
  assert.ok(!roomChoices(s,device).some(x=>x.archived))
 }
 s.live.vps=false
 assert.equal(archivedOn(s,'desk','vps').length,8)
 s.live.vps=true
 first.archived=false
 assert.equal(current().length,5)
 assert.equal(archivedOn(s,'desk','vps').length,7)
 assert.ok(setPhoneGrant(s,'desk','vps','tasks',false))
 assert.equal(archivedOn(s,'phone','vps').length,0)
 assert.equal(archivedOn(s,'desk','vps').length,7)
})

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
 const phone=sessionProjects(s,'phone')
 assert.ok(!phone.sessions.some(item=>item.id===x.id))
 assert.ok(!phone.folders.some(p=>p.folder===x.project))
 assert.equal(sessionTitle(phone,'pc','storefront'),'storefront')
 assert.ok(sessionProjects(s,'desk').folders.some(p=>p.folder===x.project))
 assert.ok(setPhoneGrant(s,'desk','vps','tasks',false))
 assert.ok(!sessionProjects(s,'phone').folders.some(p=>p.host==='vps'))
})

test('launching an agent or terminal creates one session and no teams',()=>{
 const s=seed('local')
 const {folders}=sessionProjects(s,'desk')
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
