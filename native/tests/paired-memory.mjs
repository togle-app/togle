// The same preferences are visible to the current desktop and only a
// verified phone with the current Ask Geni grant and connection.
import assert from 'node:assert/strict'
import {randomBytes} from 'node:crypto'

export async function checkMemory({client,scope,status,goalModel,until}) {
  const request = (command = {op:'open'}) => ({operation:'memory',scope,command})
  const phone = command => status('memory',request(command))
  const local = async (command={op:'open'}) => {
    const result = await client.call('geni_memory',{context:scope.connection,command})
    assert.equal(result.result,'geni_memory')
    return result.data
  }
  const start = await local()
  assert.equal(start.enabled,true)
  assert.deepEqual(start.notes,[])
  assert.deepEqual(await phone(),start)
  const add = (at, text, area='all') => ({op:'preference',at,text,area})
  for (const value of ['a@b.example','https://example.org','access token','X'.repeat(241)]) {
    assert.match(await status('error',request(add(start.at,value))), /preferences|characters/)
  }
  const id = randomBytes(12).toString('hex')
  const save = request(add(start.at,'Mention important blockers.','agents'))
  const saved = await status('memory',save,id)
  assert.deepEqual(await local(),saved)
  assert.match(await status('error',save,id),/already received/)
  assert.match(await status('error',save),/Memory changed/)
  assert.match(await status('error',request(add(saved.at,'  MENTION  important blockers.','agents'))),/already knows/)
  const extra = await local(add(saved.at,'Identify attendees.','meeting'))
  assert.deepEqual(await phone(),extra)
  assert.equal(extra.notes.length,2)
  assert.match(await status('error',request({op:'reset',at:saved.at})),/Memory changed/)
  assert.deepEqual(await phone(),extra)
  if (goalModel) {
    const onPhone = async text => {
      const started = await status('turn',{operation:'ask',scope,messages:[{user:true,text}]})
      assert.equal(started.result,'started',started.message)
      const answer = await until(async () => {
        const result = await status('turn',{operation:'answer',scope,ticket:started.ticket})
        if (result.result !== 'pending') return result
      }, 'the local model confirming the phone preferences')
      assert.deepEqual(answer,{result:'answer',text:'Preference test passed.'})
    }
    const onDesktop = async text => {
      const started = await client.call('ask_geni',{context:scope.connection,messages:[{user:true,text}]})
      assert.equal(started.result,'geni_ticket',started.data)
      const answer = await until(async () => {
        const response = await client.call('geni_answer',{ticket:started.data})
        if (response.result !== 'geni_pending') return response
      }, 'the local model confirming desktop preferences')
      assert.equal(answer.result,'geni_answer',answer.data?.message)
      assert.equal(answer.data.text,'Preference test passed.')
    }
    await onPhone('Shorter')
    const first = await local()
    assert.equal(first.habits[0].count,1)
    await onDesktop('More concise')
    const learned = await phone()
    assert.equal(learned.habits.length,1)
    assert.equal(learned.habits[0].count,2)
    assert.match(learned.habits[0].detail,/Use brief answers/)
    await onPhone('Check style')
    const habit = learned.habits[0].id
    const muted = await phone({op:'mute',at:learned.at,id:habit,muted:true})
    await onDesktop('Check preference')
    const unmuted = await local({op:'mute',at:muted.at,id:habit,muted:false})
    await onDesktop('Check style')
    const paused = await phone({op:'learn',at:unmuted.at,enabled:false})
    await onPhone('Check pause')
    assert.deepEqual(await local(),paused)
    console.log('An isolated model verified meeting exclusion, two-device style learning, Ignore, Use again and Pause.')
  }
  const current = await phone()
  const empty = await local({op:'reset',at:current.at})
  assert.deepEqual(empty.notes,[])
  assert.deepEqual(empty.habits,[])
  assert.equal(empty.enabled,current.enabled)
  const next = await phone({op:'learn',at:empty.at,enabled:true})
  assert.deepEqual(await local(),next)
  console.log('Paired memory rejected stale, replayed, private and duplicate edits. A confirmed reset kept the learning setting.')
}
