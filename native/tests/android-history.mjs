import assert from 'node:assert/strict'
import {readFile,writeFile,unlink} from 'node:fs/promises'
import path from 'node:path'

// Use the disposable host and the same isolated model as the desktop checks.
// The real phone's grants and assistant history are never accessed.
export async function testAndroidHistory({local,guest,context,folder,root,tapEditor,tapLabel,tapControl,type,until,
  ask,openGeni,composer,seeComposer,seeLabel,seeSummary,capture,reloadState}) {
  const grant=async enabled=>{
    const changed=await local.call('set_device_geni_history',{device:guest,enabled})
    assert.equal(changed.result,'device_setup')
    const phone=changed.data.phones.find(row=>row.device===guest)
    assert.equal(phone.assistant_history,enabled)
    assert.equal(phone.geni,true)
  }
  const history=async()=>{
    const view=await local.call('geni_history',{context,command:{action:'open'}})
    assert.equal(view.result,'geni_history')
    return view.data
  }
  const live=async()=> (await local.call('list')).data.map(({id,pid})=>[id,pid])
  const before=await live()
  const submit=async(text='Check pause',response='Preference test passed.')=>{
    const revision=(await history()).at
    const started=await local.call('ask_geni_workspace',{context,folder,prompt:{text,history:revision}})
    assert.equal(started.result,'geni_ticket')
    const done=await until(async()=>{
      const result=await local.call('geni_answer',{ticket:started.data})
      return result.result!=='geni_pending' && result
    },'the local model answering the desktop',24)
    assert.equal(done.result,'geni_saved',JSON.stringify(done))
    assert.equal(done.data.answer.text,response)
  }
  const reply='Preference test passed.'
  assert.deepEqual((await history()).turns,[])
  await openGeni()
  await ask('First mobile question')
  await until(()=>seeSummary('Desktop answered the phone.'),'the selected desktop answering an unshared question',38)
  await ask('Followup mobile question')
  await until(()=>seeSummary('Desktop kept the context.'),'a question continued using only a desktop receipt',38)
  assert.deepEqual((await history()).turns,[],'unshared messages cannot enter saved desktop history')
  await submit('First desktop question','From the selected desktop.')
  assert(!seeSummary('From the selected desktop.'))
  await grant(true)
  await until(()=>seeComposer() && seeSummary('From the selected desktop.') && !seeSummary('Desktop kept the context.'),
    'the exact approved conversation on the phone',38)
  capture('android-native-geni-restored.png')
  await tapEditor(composer)
  type('Continue%son%sphone')
  await until(()=>reloadState().includes('TogleDevReload=busy'),'the edited question to block Dev reload')
  await tapLabel('Send to Geni')
  const both=await until(async()=>{
    const view=await history()
    return view.turns.length===2 && reloadState().includes('TogleDevReload=ready') && view
  },'the answer saved once on this host',38)
  assert.equal(both.turns[1].answer,'Shared context on the phone.')
  assert.notEqual(both.turns[0].id,both.turns[1].id)
  await submit('Back on desktop','Shared context on the desktop.')
  await until(()=>seeSummary('Shared context on the desktop.'),'the same three-turn conversation on both devices',36)
  const saved=await history()
  assert.equal(saved.turns.length,3)
  capture('android-native-geni-two-way.png')
  await tapLabel('Clear conversation')
  await tapLabel('Cancel')
  assert.deepEqual(await history(),saved)
  await tapLabel('Clear conversation')
  await until(()=>seeSummary('Clear saved conversation?'),'the question before the saved conversation goes',10)
  capture('android-native-geni-clear.png')
  await tapLabel('Clear saved chat')
  await until(async()=>!(await history()).turns.length && !seeLabel('Clear conversation'),'clearing both devices',18)
  await until(()=>seeLabel('Send to Geni') && !seeSummary('Shared context on the desktop.'),'an empty conversation')

  await checkShortcuts({local,context,history,ask,tapEditor,tapLabel,tapControl,composer,type,until,seeLabel,seeSummary,capture,reloadState})
  await submit()
  await until(()=>seeSummary('Check pause'),'the new desktop answer',27)
  await grant(false)
  await until(()=>!seeSummary(reply) && !seeSummary('Check pause'),'history hidden on revocation',28)
  assert.equal((await history()).turns.length,8)
  assert.deepEqual(await live(),before)
  capture('android-native-geni-history-revoked.png')
  await ask('After revocation')
  await until(()=>seeSummary('New private reply.'),'a clean private conversation after access changed',38)
  assert.equal((await history()).turns.length,8)
  // Revoke access while the desktop awaits an answer. No delayed reply
  // may show on the phone or affect the saved conversation.
  const hold=path.join(root,'workspace-hold')
  const requests=async()=>{
    try{return (await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length}
    catch (e) {if(e.code==='ENOENT')return 0; throw e}
  }
  const beforeCount=await requests()
  await writeFile(hold,'hold',{flag:'wx'})
  try{
    await ask('/activity')
    await until(async()=>await requests()===beforeCount+1,'the desktop actually received the question',25)
    const changed=await local.call('set_device_geni',{device:guest,enabled:false})
    assert.equal(changed.result,'device_setup')
  }finally{
    await unlink(hold)
  }
  await until(()=>seeSummary('Allow Geni access for this phone on the managing computer.') && !seeSummary('New private reply.'),
    'revocation before a delayed answer',36)
  assert(!seeSummary('AI report') && !seeComposer())
  assert.equal((await history()).turns.length,8)
  assert.deepEqual(await live(),before)
  capture('android-native-geni-interrupted.png')
  console.log('One desktop model continued private and shared phone conversations. Verified exact prompts in both directions, shared clear, revoked history and a delayed answer blocked on revocation. Both terminals stayed open.')
}

// Exercise the real list of commands. The disposable model rejects any
// expansion that uses a style learned from only one answer or applies it to
// normal chat.
async function checkShortcuts({local,context,history,ask,tapEditor,tapLabel,tapControl,composer,type,until,seeLabel,seeSummary,capture,reloadState}) {
  const library=async (command={op:'list'})=>{
    const reply=await local.call('geni_skills',{command})
    assert.equal(reply.result,'geni_skills')
    return reply.data.skills
  }
  const habits=async()=> (await local.call('geni_memory',{context,command:{op:'open'}})).data.habits
  const send=async (text,search=false)=>{
    const count=(await history()).turns.length
    if(search) {
      await ask('/help')
      await until(()=>seeLabel('Geni commands'),'the commands and saved skills',16)
      await tapEditor('Find a Geni command')
      type('ail')
      await tapControl('/daily',row=>row.includes('="/daily '))
      // The missing detail is marked, so typing replaces it.
      await until(()=>seeSummary('/daily {input}'),'the chosen skill in the composer',12)
      type(text.split(' ')[1])
    } else {
      await tapEditor(composer)
      type(text)
    }
    await until(()=>reloadState().includes('TogleDevReload=busy'),'the pending question')
    await tapLabel('Send to Geni')
    const last=await until(async()=>{
      const rows=(await history()).turns
      return rows.length===count+1 && reloadState().includes('TogleDevReload=ready') && rows.at(-1)
    },'the shortcut or correction answered once',34)
    assert.equal(last.question,text)
    assert.equal(last.answer,'Preference test passed.')
  }
  const skill={key:'daily',name:'Daily summary',instructions:'Brief report for {input}'}
  const [saved]=await library({op:'save',at:null,skill})
  await send('/daily first',true)
  assert.equal((await library())[0].favorite_rank,undefined)
  await send('Use bullet points')
  await send('Use bullets')
  const once=await habits()
  assert.equal(once.length,2)
  assert(once.every(row=>row.count===1 && row.title.startsWith('/daily')))
  await send('/daily second',true)
  assert.equal((await library())[0].favorite_rank,1)
  await ask('/help')
  await tapEditor('Find a Geni command')
  type('da')
  await until(()=>seeSummary('="/daily ') && seeSummary('="/updates '),'the promoted shortcut next to built-ins',17)
  capture('android-native-geni-favorite.png')
  await tapLabel('Close dialog')
  await send('Use bullets')
  await send('Check pause')
  await send('/daily third')
  assert.equal((await habits()).length,2)
  const [revised]=await library({op:'save',at:saved.at,skill})
  assert.equal(revised.favorite_rank,undefined)
  assert.deepEqual(await habits(),[])
  await library({op:'delete',at:revised.at})
  console.log('LDPlayer promoted a shortcut after two runs, scoped corrections to distinct answers and dropped the old ranking and style after an edit.')
}
