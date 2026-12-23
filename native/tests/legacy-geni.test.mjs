// Synthetic fixtures only. No provider is involved.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createCipheriv, createHash, pbkdf2Sync, randomBytes } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import copies from '../tools/legacy-copy.cjs'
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

test('exact original owner and ordinary chat only, preserving historical model labels', () => {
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

// A made-up installation of the earlier desktop.
const note = { format: 1, note: 'Made-up 個人 note' }
const refused = /original OS user and app name/

function windowsFile(key) {
  const nonce = randomBytes(12)
  const cipher = createCipheriv('aes-256-gcm', key, nonce)
  return Buffer.concat([Buffer.from('v10'), nonce, cipher.update(JSON.stringify(note)), cipher.final(), cipher.getAuthTag()])
}

function unixFile(format, password, rounds) {
  const key = pbkdf2Sync(password, 'saltysalt', rounds, 16, 'sha1')
  const cipher = createCipheriv('aes-128-cbc', key, Buffer.alloc(16, ' '))
  return Buffer.concat([Buffer.from(format), cipher.update(JSON.stringify(note)), cipher.final()])
}

// Windows guards the key for the current user, as it did for the earlier desktop.
function localState(key) {
  const protect = `$null = [Reflection.Assembly]::LoadWithPartialName('System.Security')
    $key = [Convert]::FromBase64String([Console]::In.ReadToEnd())
    [Convert]::ToBase64String([Security.Cryptography.ProtectedData]::Protect($key, $null, 'CurrentUser'))`
  const powershell = path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe')
  const guarded = execFileSync(powershell, ['-NoProfile', '-NonInteractive', '-Command', protect],
    { input: key.toString('base64'), encoding: 'utf8', windowsHide: true })
  const bytes = Buffer.concat([Buffer.from('DPAPI'), Buffer.from(guarded, 'base64')])
  return JSON.stringify({ os_crypt: { encrypted_key: bytes.toString('base64') } })
}

async function folder(t) {
  const directory = await mkdtemp(path.join(tmpdir(), 'togle-legacy-copy-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  return directory
}

test('a Windows copy opens with its own Local State and with no other', { skip: process.platform !== 'win32' }, async t => {
  const directory = await folder(t)
  const copy = path.join(directory, 'geni.bin')
  const key = randomBytes(32)
  await writeFile(copy, windowsFile(key))
  await assert.rejects(copies.decryptCopy(copy, 'geni.bin', 'Togle Dev'), refused)
  await writeFile(path.join(directory, 'Local State'), localState(key))
  assert.deepEqual(await copies.decryptCopy(copy, 'geni.bin', 'Togle Dev'), note)
  await writeFile(path.join(directory, 'Local State'), localState(randomBytes(32)))
  await assert.rejects(copies.decryptCopy(copy, 'geni.bin', 'Togle Dev'), refused)
})

test('a Linux copy opens without a keyring', { skip: process.platform !== 'linux' }, async t => {
  const copy = path.join(await folder(t), 'geni.bin')
  await writeFile(copy, unixFile('v10', 'peanuts', 1))
  assert.deepEqual(await copies.decryptCopy(copy, 'geni.bin', 'Togle Dev'), note)
})

test('each system has its own format', () => {
  const key = randomBytes(32)
  const cases = [
    ['win32', windowsFile(key), key],
    ['darwin', unixFile('v10', 'made-up password', 1003), 'made-up password'],
    ['linux', unixFile('v11', 'made-up password', 1), 'made-up password'],
    ['linux', unixFile('v10', 'peanuts', 1), 'peanuts']
  ]
  for (const [platform, file, secret] of cases) {
    assert.deepEqual(JSON.parse(copies.open(file, secret, platform)), note)
    assert.throws(() => copies.open(file.subarray(0, 20), secret, platform))
  }
  assert.throws(() => copies.open(unixFile('v11', 'made-up password', 1003), 'made-up password', 'darwin'))
  assert.throws(() => copies.open(Buffer.from('v20 is another format'), key, 'win32'))
})

test('the tools take only a copy with its original name and app', async t => {
  const copy = path.join(await folder(t), 'other.bin')
  await writeFile(copy, windowsFile(randomBytes(32)))
  await assert.rejects(copies.decryptCopy(copy, 'geni.bin', 'Togle Dev'), /copied Togle data file/)
  await assert.rejects(copies.decryptCopy(copy, 'other.bin', 'Another app'), /copied Togle data file/)
  await assert.rejects(copies.readCopy(copy, 'other.bin', 'relative.json', 'Togle', []), /new absolute JSON path/)
})
