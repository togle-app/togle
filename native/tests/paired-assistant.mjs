// Both clients use the same assistant on the selected desktop. A cached
// settings view cannot authorize a write after any rename or grant change.
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'

export async function checkAssistant({client,scope,status}) {
  const current = async () => (await client.call('geni_connection')).data.assistant
  const local = (at,name) => client.call('rename_assistant',{context:scope.connection,change:{at,name}})
  const phone = (at,name) => ({operation:'rename_assistant',scope,change:{at,name}})
  const first = await current()
  assert.equal(first.name,'Geni')
  assert.deepEqual(await status('identity'),first)
  for (const bad of [' Renamed','Geni/1','X'.repeat(25),'X\nRun','sk-test0001234567890000']) {
    assert.equal((await local(first.at,bad)).result,'error')
    await status('error',phone(first.at,bad))
  }
  assert.deepEqual(await current(),first)
  const reply = await local(first.at,'Zoë')
  assert.equal(reply.result,'geni_connection',JSON.stringify(reply))
  const second = reply.data.assistant
  assert.deepEqual(await status('identity'),second)
  assert.equal(second.name,'Zoë')
  assert.match(await status('error',phone(first.at,'Nora')),/assistant changed/)
  const id = randomBytes(12).toString('hex')
  const request = phone(second.at,'Nora')
  const third = await status('renamed',request,id)
  assert.equal(third.name,'Nora')
  assert.deepEqual(await current(),third)
  assert.match(await status('error',request,id),/already received/)
  assert.equal((await local(second.at,'Zoë')).result,'error')
  console.log('Desktop and phone shared the assistant name. Invalid, stale, replayed and secret-shaped names were rejected.')
}
