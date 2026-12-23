// Synthetic fixtures only. Neither Electron nor a provider is involved.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import test from 'node:test'
import legacy from '../tools/legacy-geni.cjs'

const source = 'chatgpt-default'
const digest = (...args) => createHash('sha256').update(JSON.stringify(args)).digest('hex').slice(0, 32)
const owner = digest(digest([source, JSON.stringify(['user-demo', 'person@example.invalid'])]))
const review = 'a'.repeat(64)
function data() {
  return {
    format:1, jobs:[{write:'never'}], receipts:[{secret:'never'}],
    chats:{
      [owner + '/agents']:[
        {id:'1', role:'user', at:42, text:'First\nquestion', sources:['never']},
        {id:'2', role:'assistant', at:43, text:'First answer', work:{model:'Model-X', connection:'never'},
          quickReplies:['never'], proposals:[{write:'never'}], ui:{action:'never'}, confirmSchedule:'Schedule'},
        {id:'3', role:'user', at:44, text:'Second question'},
        {id:'4', role:'assistant', at:45, text:'Second answer', author:'Assistant'}
      ],
      [owner + '/meeting']:[{text:'never'}],
      ['b'.repeat(32) + '/agents']:[{text:'never'}]
    }
  }
}

test('exact Electron owner and ordinary chat only, preserving historical model labels', () => {
  assert.equal(owner, '31680a35edfa7ed2e7eb6e8fe528db31')
  const result = legacy.project(data(), owner)
  assert.deepEqual(result.turns.map(({question, answer, model, at})=>[question,answer,model,at]),[
    ['First\nquestion','First answer','Model-X',42],
    ['Second question','Second answer',null,44]
  ])
  assert.notEqual(result.turns[0].id, result.turns[1].id)
  assert.doesNotMatch(JSON.stringify(result), /never|Schedule|quickReplies|author|work|ui|sources/)
  assert.throws(() => legacy.project(data(), 'c'.repeat(32)))
})

test('skips one orphaned first answer and rejects partial, scoped or malformed pairs', () => {
  const saved = data()
  const rows = saved.chats[owner + '/agents']
  rows.unshift({role:'assistant', text:'never'})
  assert.equal(legacy.project(saved, owner).turns.length, 2)
  rows[2].meetingScope = 'private'
  assert.throws(() => legacy.project(saved, owner))
  delete rows[2].meetingScope
  rows.pop()
  assert.throws(() => legacy.project(saved, owner))
})

test('preview and explicit confirmation print only counts and an opaque review code', async () => {
  for (const confirmed of [undefined,review]) {
    const events = []
    const result = await legacy.transfer({
      source,review:confirmed,read:()=>{ events.push('read'); return data() },
      request:command=>{
        if (!command.copy) {
          events.push('match')
          return {status:'match',owner}
        }
        events.push('transfer')
        assert.equal(command.review,confirmed)
        assert.equal(command.source,source)
        assert.deepEqual(command.copy,legacy.project(data(),owner))
        return confirmed ? {status:'imported',added:2,secret:'never'} :
          {status:'preview',add:2,keep:1,omitted:0,review,secret:'never'}
      }
    })
    assert.deepEqual(events,['match','read','transfer'])
    assert.deepEqual(result,confirmed ? {status:'imported',added:2} : {status:'preview',add:2,keep:1,omitted:0,review})
  }
})

test('an unverified or already copied source never opens the old store', async () => {
  const read = () => assert.fail('must not read')
  const request = () => ({status:'already_imported'})
  assert.deepEqual(await legacy.transfer({source,read,request}),{status:'already_imported'})
  await assert.rejects(legacy.transfer({source:'api:other',read,request}),/original ChatGPT/)
  await assert.rejects(legacy.transfer({source,read,request,review:'short'}), /review code/)
  await assert.rejects(legacy.transfer({source,read,request:()=>({status:'unknown'})}), /verify/)
})

function archiveData() {
  const saved = data()
  delete saved.chats['b'.repeat(32) + '/agents']
  saved.chats[owner + '/agents'][1].ui = {action:'open',screen:'inbox'}
  return saved
}

test('a separate Windows copy requires exactly one ordinary conversation and no account metadata', async () => {
  for (const chats of [{}, data().chats, {'invalid/agents':[]}]) {
    await assert.rejects(legacy.archive({
      read:()=>({format:1,chats}),
      request:()=>assert.fail('must not attempt a copy'),
    }), /exactly one/)
  }
  const saved = archiveData()
  for (const confirmed of [undefined,review]) {
    const result = await legacy.archive({
      read:()=>saved, review:confirmed, request:command=>{
        assert.equal(command.review,confirmed)
        assert.match(command.source,/^[a-f0-9]{64}$/)
        assert.deepEqual(command.turns.map(([,link])=>link), ['inbox',null])
        assert.equal(command.turns[0][0].model,'Model-X')
        assert.equal(command.turns[0][0].answer,'First answer')
        assert.doesNotMatch(JSON.stringify(command), /never|Schedule|quickReplies|author|work|ui|sources|agents|chatgpt/)
        return {status:confirmed ? 'archived' : 'preview',count:2,links:1,review,private:'never'}
      }
    })
    assert.deepEqual(result,confirmed ? {status:'archived',count:2,links:1} : {status:'preview',count:2,links:1,review})
  }
  await assert.rejects(legacy.archive({
    read:()=>saved,request:()=>({status:'preview',count:1,links:1,review}),
  }), /did not match/)
})

test('the local reader retains only plain page links and detects changes to the source', async () => {
  const saved = archiveData()
  const rows = saved.chats[owner + '/agents']
  rows.unshift({role:'assistant',text:'old orphan',ui:{action:'open',screen:'agents'}})
  const sources = new Set()
  for (const ui of [
    ...['inbox','meetings','agents','tasks'].map(screen=>({action:'open',screen})),
    {action:'open',screen:'inbox',draft:'never'},
    {action:'open',screen:'tasks',payload:{}},
    {action:'open',screen:'profiles'},
    {action:'send',screen:'inbox'},
  ]) {
    rows[2].ui = ui
    const accepted = Object.keys(ui).length === 2 && ui.action === 'open' && ui.screen !== 'profiles'
    await legacy.archive({read:()=>saved,request:command=>{
      assert.deepEqual(command.turns.map(([,page])=>page), [accepted ? ui.screen : null,null])
      assert.equal(sources.has(command.source),false)
      sources.add(command.source)
      return {status:'preview',count:2,links:accepted ? 1 : 0,review}
    }})
  }
})
