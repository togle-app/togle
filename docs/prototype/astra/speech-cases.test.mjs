import test from 'node:test'
import assert from 'node:assert/strict'
import {preferences,findSections} from './preferences.js'
import {sampleDictation,vocabularyEdit} from './speech.js'
import {seed} from './model.js'
import {agentView} from './mcp.js'

function add(local,group,...args){
 const edit=vocabularyEdit(local,group,...args)
 assert.ok(edit.items,edit.error)
 local[group]=edit.items
}
test('voice preferences and local vocabulary belong to a single device',()=>{
 const {desk,phone,shared}=preferences()
 assert.equal(desk.keepRecent,false)
 assert.equal(desk.remember,false)
 assert.equal(desk.polish,true)
 add(desk,'names','Togle','toggle')
 add(desk,'snippets','my work email','alex@northstar.example')
 assert.deepEqual(phone.names,[])
 assert.deepEqual(phone.snippets,[])
 assert.equal(shared.snippets,undefined)
 assert.equal(desk.models,undefined)
 assert.equal(findSections('heard as snippets')[0].id,'voice')
})
test('the phone receives local and shared settings without desktop vocabulary or speaker data',()=>{
 const s=seed('daily')
 const {desk,phone,shared}=s.prefs
 desk.microphone='Private mic'
 desk.speakers=['Private speaker']
 add(desk,'names','Private spelling','alternate')
 add(desk,'snippets','my signature','Private signature')
 add(phone,'snippets','my signature','Phone signature')
 const view=agentView(s,'phone')
 assert.deepEqual(view.prefs,{phone,shared})
 assert.doesNotMatch(JSON.stringify(view),/Private (mic|speaker|spelling|signature)/)
 assert.equal(view.prefs.phone.snippets[0].text,'Phone signature')
 assert.deepEqual(agentView(s).prefs.desk,desk)
})
test('terms, aliases and snippets share a normalized vocabulary with native limits',()=>{
 const local=preferences().desk
 add(local,'names','Ana  Kovač','ana kovac')
 assert.deepEqual(local.names[0],{word:'Ana Kovač',heardAs:'ana kovac'})
 for(const duplicate of ['ANA  KOVAC','ana kovac\u030c']){
  assert.match(vocabularyEdit(local,'snippets',duplicate,'x').error,/already exists/)
 }
 for(const bad of ['  ','--','too\nlong','a'.repeat(81)]){
  assert.ok(vocabularyEdit(local,'names',bad,'').error)
  assert.ok(vocabularyEdit(local,'names','Togle',bad.trim()?bad:'.').error)
 }
 for(const bad of [' ','x\u0000','a'.repeat(4001)]){
  assert.ok(vocabularyEdit(local,'snippets','my signature',bad).error)
 }
 add(local,'snippets','a'.repeat(80),'🌍'.repeat(4000))
 assert.ok(vocabularyEdit(local,'names','a'.repeat(80),'').error)
 assert.ok(vocabularyEdit(local,'names','another','',1).error)
})
test('100 names and 50 snippets can be edited in place or removed without consuming another slot',()=>{
 const local=preferences().desk
 for(const [group,limit] of [['names',100],['snippets',50]]){
  for(let i=0;i<limit;i++)add(local,group,group+i,'v'+i)
  assert.match(vocabularyEdit(local,group,'overflow','sample').error,new RegExp(String(limit)))
  add(local,group,group+'0','updated',0)
  assert.equal(local[group].length,limit)
  local[group].pop()
  add(local,group,group+'extra','extra')
 }
})
test('whole phrases match longest first, preserve literal snippets and handle Unicode and punctuation',()=>{
 const local=preferences().desk
 add(local,'names','Debezium','the bees iam')
 add(local,'names','Ana Kovač','')
 add(local,'names','C++','c plus plus')
 add(local,'snippets','my work','HQ')
 add(local,'snippets','my work email','the bees iam\n$&\t$1')
 const sample=text=>sampleDictation(local,text,'field').text
 assert.equal(sample('Ask ana   kovac\u030c about THE BEES IAM, not the bees iams.'),'Ask Ana Kovač about Debezium, not the bees iams.')
 assert.equal(sample('my_work email or my work email?'),'my_work email or the bees iam\n$&\t$1?')
 assert.equal(sample(' My Work  Email. '),'the bees iam\n$&\t$1')
 assert.equal(sample('C PLUS PLUS, c++ and c++x.'),'C++, C++ and c++x.')
 assert.equal(sample('MY WORK, my work email.'),'HQ, the bees iam\n$&\t$1.')
})
test('sample recovery preserves text on a changed field, refuses protected targets and never retries',()=>{
 const local=preferences().desk
 add(local,'snippets','my signature','Alex\nMy\tcomputer')
 const before=structuredClone(local)
 const sample=target=>sampleDictation(local,'my signature',target)
 for(const target of ['changed','outside','admin','clipboard','uncertain']){
  assert.equal(sample(target).recover,true)
  assert.equal(sample(target).text,'Alex\nMy\tcomputer')
 }
 assert.match(sample('uncertain').note,/never retries/)
 assert.equal(sample('terminal').text,'Alex My computer')
 assert.match(sample('terminal').note,/never presses Enter/)
 assert.equal(sampleDictation(local,'one line','clipboard').recover,undefined)
 for(const target of ['locked','wrong','toString'])assert.equal(sample(target).text,undefined)
 assert.deepEqual(local,before)
})
test('a sample never truncates the raw or expanded dictation past 16,000 characters',()=>{
 const local=preferences().desk
 add(local,'snippets','x','a'.repeat(4000))
 const sample=raw=>sampleDictation(local,raw,'field')
 assert.equal(sample('🌍'.repeat(16000)).text.length,32000)
 for(const raw of ['x x x x','a'.repeat(16001),'x '.repeat(8000)]){
  assert.match(sample(raw).error,/16,000/)
  assert.equal(sample(raw).text,undefined)
 }
})
