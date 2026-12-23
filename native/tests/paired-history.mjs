// Run only against the disposable computer, verified phone and fixture model.
import assert from 'node:assert/strict'
import {randomBytes} from 'node:crypto'
import {readFile,readdir} from 'node:fs/promises'
import path from 'node:path'

export async function checkHistory({client,phoneId,status,scope:before,root,until}) {
  const read = scope => ({operation:'history',scope,command:{action:'open'}})
  const desktop = async (command={action:'open'}) => {
    const view = await client.call('geni_history',{context:before.connection,command})
    assert.equal(view.result,'geni_history',view.data)
    return view.data
  }
  const grant = async enabled => {
    const change = await client.call('set_device_geni_history',{device:phoneId,enabled})
    assert.equal(change.result,'device_setup',JSON.stringify(change))
    assert.equal(change.data.phones.find(phone=>phone.device===phoneId)?.assistant_history,enabled)
    const ready = await status('turn')
    assert.equal(ready.result,'ready')
    assert.equal(ready.history,enabled)
    return ready.scope
  }
  const question = (scope,history) => ({operation:'ask',scope,history,messages:[{user:true,text:'Check pause'}]})
  const empty=await desktop()
  assert.deepEqual(empty.turns,[], 'Calls without the new revision must not save history')
  await status('unavailable',read(before))
  await status('unavailable',question(before,empty.at))
  const scope=await grant(true)
  assert.notEqual(scope.grant,before.grant)
  await status('unavailable',read(before))
  const phone = async (command={action:'open'}) => {
    const reply=await status('turn',{...read(scope),command})
    assert.equal(reply.result,'history',reply.message)
    return reply.data
  }
  assert.deepEqual(await phone(),empty)
  const ask=async history=>{
    const start=await status('turn',question(scope,history))
    assert.equal(start.result,'started',start.message)
    return start.ticket
  }
  const answer=ticket=>until(async()=>{
    const reply=await status('turn',{operation:'answer',scope,ticket})
    if(reply.result!=='pending')return reply
  },'the fixture model answering a history request')
  const saved=await answer(await ask(empty.at))
  assert.equal(saved.text,'Preference test passed.')
  const first=await desktop()
  assert.equal(first.at,saved.receipt.revision)
  assert.equal(first.turns.length,1)
  assert.equal(first.turns[0].id,saved.receipt.id)
  assert.equal(first.turns[0].question,'Check pause')
  assert.equal(first.turns[0].answer,saved.text)
  assert.deepEqual(await phone({action:'open',known:first.at}),{at:first.at})
  assert.deepEqual(await phone(),first)
  const file=(await readdir(root)).find(file=>/^geni-history-[a-f0-9]{64}\.sealed$/.test(file))
  assert(file)
  const sealed=await readFile(path.join(root,file))
  assert(!sealed.includes('Check pause') && !sealed.includes(saved.text))
  assert.match(await status('error',question(scope,empty.at)),/changed/i)
  const clear=at=>({...read(scope),command:{action:'clear',at}})
  assert.match(await status('error',clear(empty.at)),/changed/i)
  const started=await client.call('ask_geni',{context:scope.connection,history:first.at,messages:question(scope,first.at).messages})
  assert.equal(started.result,'geni_ticket',JSON.stringify(started))
  const response=await until(async ()=>{
    const answer=await client.call('geni_answer',{ticket:started.data})
    if(answer.result!=='geni_pending')return answer
  },'the desktop answer')
  assert.equal(response.result,'geni_saved',JSON.stringify(response))
  const both=await phone()
  assert.equal(both.turns.length,2)
  assert.equal(both.turns[1].id,response.data.receipt.id)
  assert.notEqual(both.turns[0].id,both.turns[1].id)
  const pending=await ask(both.at)
  const n=randomBytes(12).toString('hex')
  const cleared=await status('turn',clear(both.at),n)
  assert.equal(cleared.result,'history')
  assert.deepEqual(cleared.data.turns,[])
  assert.notEqual(cleared.data.at,empty.at)
  assert.match(await status('error',clear(cleared.data.at),n),/already/i)
  const late=await answer(pending)
  assert.equal(late.result,'error')
  assert.match(late.message,/changed/i)
  assert(!late.text && !late.receipt,'A clear must not be undone by a late reply')
  assert.deepEqual(await desktop(),cleared.data)
  const revoked=await grant(false)
  assert.notEqual(revoked.grant,scope.grant)
  await status('unavailable',read(scope))
  await status('unavailable',read(revoked))
  await status('unavailable',clear(cleared.data.at))
  assert.deepEqual(await desktop(),cleared.data)
  console.log('Encrypted history kept identical questions separate, required direct approval, rejected stale sends and replayed clears, and stayed empty after a late answer.')
}
