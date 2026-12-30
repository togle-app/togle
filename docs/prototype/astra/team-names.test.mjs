import {test} from 'node:test'
import assert from 'node:assert/strict'
import {fixtures} from './case-seeds.js'
import {seed} from './model.js'
import {proposeRoster,createTeam} from './team-entry.js'
import {matchRole,otherFolders} from './team-policy.js'

const example=(fixture='teamDirectory')=>{
 const s=seed('local')
 assert.notEqual(fixtures[fixture](s),false)
 return s
}
const get=(s,id)=>s.sessions.find(x=>x.id===id)
const plan=(words,fixture)=>proposeRoster(example(fixture),'desk','Create a team to improve Togle. '+words)
const rows=p=>(p.unresolved||[]).map(x=>x.name)

test('A name that gets work needs a choice, whatever the verb or word order',()=>{
 for(const words of ['Nora fixes the backend.','Nora does the backend.','Nora writes the backend.','Nora handles the app.','Nora takes the backend.',
  'Nora will join later.','Use Opensource for the app and Nora for the backend.','The backend is for Nora.','Backend work goes to Nora.','Backend: Nora.',
  'Nora: backend.','Nora’s job is the backend.','Nora, please do the backend.','Let Nora handle the backend.','Give Nora the backend.','Assign the backend to Nora.',
  'Implemented by Nora.','Opensource and Nora implement.','Nora and Stu build it.','Work with Opensource, Nora and Stu.','Ask @Nora to test.','nora fixes the backend.']){
  const p=plan('Market & Design leads. '+words)
  assert.deepEqual(rows(p).map(x=>x.toLowerCase()),['nora'],words)
  assert.equal(p.reply,'lead',words)
  const s=example(),before=structuredClone(s)
  assert.equal(createTeam(s,'desk',p,'x',null),false,words)
  assert.deepEqual(s,before)
 }
})
test('Any other unknown name is listed and does not block the team',()=>{
 for(const words of ['Stu pairs with someone like Nora on the backend.','Copy the approach that Nora prefers.']){
  const p=plan('Market & Design leads. '+words)
  assert.deepEqual(rows(p),[],words)
  assert.deepEqual(p.unused,['Nora'],words)
  assert.ok(!p.error,words)
 }
 assert.deepEqual(plan('Market & Design leads. Talk to people like Nora Lane.').unused,['Nora Lane'])
})
test('Headings, sentence breaks and product words are not agents',()=>{
 for(const words of ['Market & Design leads. Backend: Stu. App: Togle Opensource.','Lead: Market & Design. Implementers: Togle Opensource and Stu.',
  'Market & Design leads. App work goes to Opensource, backend work goes to Stu.','Market & Design leads. Opensource/Stu implement.',
  'Market & Design leads and Stu’s job is the backend. Search takes too long. Opensource fixes it before Friday on Windows and Safari.',
  'Market & Design leads. Opensource and Stu implement. Inbox and Calendar work offline. Users should see one CSV button.']){
  const p=plan(words)
  assert.deepEqual([rows(p),p.unused],[[],[]],words)
  assert.ok(p.members.includes('lead')&&p.members.includes('stu')&&p.members.includes('open'),words)
 }
})
test('A person who is ruled out is never added, also not as the default backend engineer',()=>{
 for(const words of ['implement it with Opensource, not Stu.','implement it with Opensource without Stu.','Opensource implements the app and backend. Leave out Stu.','Leave Stu out. Opensource implements.',
  'Opensource implements. Don’t use Stu.','Opensource implements instead of Stu.']){
  const p=plan('Market & Design leads, '+words)
  assert.ok(p.members.includes('open'),words)
  assert.ok(!p.members.includes('stu'),words)
  assert.deepEqual(rows(p),[],words)
 }
 assert.ok(!plan('Build the app and the backend without Stu.').members?.includes('stu'))
 assert.ok(plan('Market & Design leads. Stu handles the backend. Don’t ask Stu to test it.').members.includes('stu'))
 assert.ok(plan('Market & Design leads. Not only Stu but also Opensource implement it.').members.includes('stu'))
})
test('The named lead leads, wherever the sentence puts it',()=>{
 for(const [words,lead] of [['Opensource and Stu implement. Market & Design should lead.','lead'],['Opensource and Stu implement, led by Market & Design.','lead'],
  ['Market & Design helps, with Design Reviewer in charge.','review'],['Opensource implements. Stu is the team lead.','stu'],['I want Opensource and Stu to implement and Design Reviewer to lead.','review']]){
  const p=plan(words)
  assert.equal(p.reply,lead,words)
  assert.equal(p.roles[lead],'Lead',words)
  assert.equal(p.levels[lead],0,words)
 }
})
test('A session that shares its project’s name stays in the team',()=>{
 const s=example()
 for(const words of ['Create a team to ship the release with Storefront and Release checks.','Create a team to ship the release. Use Release checks and Storefront.','Ship the release. Have Storefront lead and ask Release checks to verify the build.'])
  assert.deepEqual([...proposeRoster(s,'desk',words).members].sort(),['api','store'],words)
 assert.ok(!proposeRoster(s,'desk','Create a team to improve Storefront. Release checks leads.').members.includes('store'))
})
test('The words around a name suggest the role of the session chosen for it',()=>{
 const role=words=>matchRole(plan('Market & Design leads. '+words).unresolved[0])
 assert.equal(role('Nora handles the app.'),'App engineer')
 assert.equal(role('Nora fixes the backend.'),'Backend engineer')
 assert.equal(role('The backend is for Nora.'),'Backend engineer')
 assert.equal(role('Nora reviews the backend.'),'Reviewer')
 assert.equal(role('Nora does the testing.'),'Tester')
 assert.equal(role('Work with Nora.'),'Member')
})
test('A second folder needs one answer for this session and this lead',()=>{
 const s=example('teamChoices'),people=['lead','open','stu2'].map(k=>get(s,k))
 const [row,...rest]=otherFolders(people,get(s,'lead'))
 assert.equal(rest.length,0)
 assert.deepEqual([row.x.id,row.folder],['stu2','experiments'])
 assert.notEqual(otherFolders(people,get(s,'open'))[0].key,row.key)
 assert.notEqual(otherFolders([{...get(s,'stu2'),account:'work'}],get(s,'lead'))[0].key,row.key)
 assert.deepEqual(otherFolders(['lead','open','stu'].map(k=>get(s,k)),get(s,'lead')),[])
 assert.deepEqual(otherFolders(people,undefined),[])
})
