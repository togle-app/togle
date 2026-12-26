import test from 'node:test'
import assert from 'node:assert/strict'
import {seed,setPhoneGrant} from './model.js'
import {defaults,sessionProjects,sessionTitle} from './projects.js'
import {saveTeam,sessionById} from './coordination.js'

test('Geni suggests a distinct project name using visible titles, never the private goal text',()=>{
 const s=seed()
 const lead=sessionById(s,'friday')
 lead.geni.name='Storefront team'
 lead.geni.purpose='Inspect a private release issue'
 assert.equal(sessionTitle(s,'pc','D:\\projects\\storefront',true),'Storefront team 2')
 assert.equal(sessionTitle(s,'vps','~/projects/storefront',true),'Storefront team')
 assert.equal(sessionTitle(s,'pc','storefront'),'storefront 2')
 assert.ok(sessionTitle(s,'pc','a'.repeat(150),true).length<=80)
 assert.ok(sessionTitle(s,'pc','a'.repeat(150)).length<=80)
})

test('unshared sessions cannot introduce folders or suggested name collisions in the phone editor',()=>{
 const s=seed()
 const lead=sessionById(s,'friday')
 lead.project='unshared-folder'
 lead.geni.name='Storefront team'
 assert.ok(setPhoneGrant(s,'desk','pc','geni',false))
 const phone=sessionProjects(s,'phone',defaults)
 assert.ok(!phone.sessions.some(x=>x.id===lead.id))
 assert.ok(!phone.folders.some(p=>p.folder===lead.project))
 assert.equal(sessionTitle(phone,'pc','storefront',true),'Storefront team')
 assert.ok(sessionProjects(s,'desk',defaults).folders.some(p=>p.folder===lead.project))
 assert.ok(setPhoneGrant(s,'desk','vps','tasks',false))
 assert.ok(!sessionProjects(s,'phone',defaults).folders.some(p=>p.host==='vps'))
})

test('using suggested setup still needs an explicit child and adds only the chosen sessions',()=>{
 const s=seed('local')
 const count=s.sessions.length
 const {sessions,folders}=sessionProjects(s,'desk',defaults)
 const {host,folder,account}=folders[0]
 const plan={id:'lead',host,account,title:sessionTitle({sessions},host,folder,true),project:folder,profile:'work-codex',members:[]}
 assert.equal(saveTeam(s,'desk',plan),false)
 assert.equal(s.sessions.length,count)
 plan.members=['web']
 assert.ok(saveTeam(s,'desk',plan))
 assert.equal(s.sessions.length,count+1)
 assert.deepEqual(sessionById(s,'lead').geni.members,['web'])
})
