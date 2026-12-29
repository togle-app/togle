import {test} from 'node:test'
import assert from 'node:assert/strict'
import {existsSync} from 'node:fs'
import {areas,cases,caseRoute} from './cases.js'
import {decisionBases,decisionTopics,decisionRecords,searchDecisions,decisionsFor,decisionOrigin,decisionText,decisionHTML,decisionLinks,pending} from './design-decisions.js'

const list=decisionRecords(cases)
const by=basis=>list.filter(d=>d.basis===basis)

test('every decision has an address, a topic, a basis and a reason',()=>{
 assert.equal(new Set(list.map(d=>d.id)).size,list.length)
 for(const d of list){
  assert.match(d.id,/^[a-z][a-z-]*$/,d.id)
  assert.equal(caseRoute('#cases/rules/'+d.id).id,'rules/'+d.id)
  assert.ok(decisionTopics.some(([key])=>key===d.topic),d.id)
  assert.ok(decisionBases.some(([name])=>name===d.basis),d.id)
  assert.ok(d.rule.length>10&&d.rule.length<95,d.id)
  assert.ok(d.reason.length>10,d.id)
 }
 for(const [name] of decisionBases)assert.ok(areas.some(a=>a.basis===name),name+' is also a basis of the area rules')
})
test('a decision links to real cases and each case leads back to it',()=>{
 const source=decisionRecords([])
 assert.ok(source.every(d=>!d.cases.length),'missing cases drop out of the record')
 for(const d of list){
  assert.ok(d.cases.length>0&&d.cases.length<4,d.id)
  assert.equal(new Set(d.cases).size,d.cases.length,d.id)
  for(const c of d.cases)if(c.id!==d.id)assert.ok(decisionsFor(list,c.id).includes(d),d.id+' from '+c.id)
 }
 assert.deepEqual(decisionsFor(list,'decisions-pricing').map(d=>d.id),['pro-waitlist','pro-price'])
})
test('no link in the record is misspelled',()=>{
 // A missing case drops out of the page without a word, so look at the list itself.
 const ids=new Set(cases.map(c=>c.id))
 assert.deepEqual(decisionLinks.filter(id=>!ids.has(id)),[])
})
test('open questions come from the catalog with a rule for the meantime',()=>{
 const open=cases.filter(c=>c.type==='open')
 assert.deepEqual(by(pending).map(d=>d.id),open.map(c=>c.id))
 for(const [i,d] of by(pending).entries()){
  assert.equal(d.rule,open[i].title)
  assert.equal(d.reason,open[i].outcome)
  assert.equal(d.cases[0],open[i])
 }
})
test('a proposal reads as one and direction never does',()=>{
 for(const d of by('Astra proposal')){
  assert.match(d.rule,/\bwould\b/,d.id)
  assert.equal(d.source,'',d.id)
 }
 for(const d of [...by('Product direction'),...by('Build rule')])assert.doesNotMatch(d.rule+' '+d.reason,/\bwould\b/,d.id)
 for(const d of by('Product direction'))assert.match(decisionOrigin(d),/^(Decided \d+ \w+ 20\d\d|docs\/)/,d.id)
})
test('the price stays a proposal while its question is open',()=>{
 const question=cases.find(c=>c.id==='decisions-pricing')
 const amount=question.title.match(/\$\d+/)[0]
 const priced=list.filter(d=>d.basis!==pending&&/\$\d/.test(d.rule+d.reason))
 assert.deepEqual(priced.map(d=>[d.id,d.basis]),[['pro-price','Astra proposal']])
 assert.ok(priced[0].rule.includes(amount))
})
test('a build rule names a guide that exists',()=>{
 for(const d of by('Build rule'))for(const path of d.source.split(' · '))
  assert.ok(existsSync(new URL('../../../'+path,import.meta.url)),d.id+' cites '+path)
})
test('search and filter use the same words as the area rules',()=>{
 assert.equal(searchDecisions(list).length,list.length)
 for(const [name] of decisionBases)assert.deepEqual(searchDecisions(list,'',name),by(name))
 assert.deepEqual(searchDecisions(list,'  HOSTED   github ').map(d=>d.id),['repository-checks'])
 assert.ok(list.filter(d=>d.topic==='plans').every(d=>searchDecisions(list,'free and pro').includes(d)),'a topic name finds its decisions')
 assert.equal(searchDecisions(list,'','Build reference').length,0)
 assert.equal(searchDecisions(list,'nothing like this').length,0)
})
test('both exports hold every decision once',()=>{
 const text=decisionText(cases),html=decisionHTML(cases)
 for(const d of list){
  assert.equal(text.split('**'+d.rule+'**').length,2,d.id)
  assert.equal(html.split('id="decision-'+d.id+'"').length,2,d.id)
 }
 assert.doesNotMatch(html,/<details/,'the reader without scripts counts its details as cases')
 assert.ok(decisionHTML([{id:'x',type:'open',title:'A <b> & c',outcome:'<i>'}]).includes('A &lt;b&gt; &amp; c'))
})
