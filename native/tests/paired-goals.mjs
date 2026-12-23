// Exercise shared goals through the host and a separate paired viewer.
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

async function checkModelChoice({client, status, scope, until}) {
  const local = command => client.call('geni_models',{context:scope.connection,command})
  const phone = command => ({operation:'models',scope,command})
  const list = {op:'list'}
  const first = await until(async () => {
    const view = await status('models',phone(list))
    if (view.loading) return false
    assert.equal(view.problem,undefined)
    return view
  },'public chat model choices', 20)
  assert.deepEqual(first.rows,[
    {id:'fixture-fast',label:'Fast'},
    {id:'fixture-plan',label:'Planning'},
    {id:'fixture-no-label',label:'fixture-no-label'}
  ])
  assert.equal(first.automatic,'Codex · ChatGPT account')
  assert.equal(first.selected,null)
  assert.deepEqual((await local(list)).data,first)
  const pick = (at,id) => ({op:'choose',at,id})
  for (const id of ['fixture-hidden','arbitrary','fixture-audio']) {
    assert.match(await status('error',phone(pick(first.at,id))), /offered/)
  }
  const choice = pick(first.at,'fixture-plan')
  await status('unavailable',{...phone(choice),scope:{...scope,connection:'stale'}})
  const requestId = randomBytes(12).toString('hex')
  const chosen = await status('models',phone(choice),requestId)
  assert.match(await status('error',phone(choice),requestId),/already received/)
  assert.equal(chosen.selected,'fixture-plan')
  assert.notEqual(chosen.at,first.at)
  assert.equal((await local(pick(first.at,null))).result,'error')
  const read = async () => (await client.call('geni_connection')).data
  const active = await read()
  assert.equal(active.chat_model.id,'fixture-plan')
  assert.equal(active.context,scope.connection)
  assert.equal(active.model,null)
  const reset = (await local(pick(chosen.at,null))).data
  assert.equal(reset.selected,null)
  assert.notEqual(reset.at,first.at)
  await status('error',phone(choice))
  const fresh = (await local(pick(reset.at,'fixture-plan'))).data
  assert.deepEqual(await status('models',phone(list)),fresh)
  console.log('Desktop and phone agreed on the model. Hidden, stale, replayed and unlisted choices failed. Automatic retained the connection.')
  return async () => {
    const result = await status('models',phone(pick(fresh.at,null)))
    assert.equal(result.selected,null)
    assert.equal((await read()).chat_model.id,null)
  }
}

async function checkGoalPlanning({client, status, scope, active, target, log, saveTurn, phoneId, root, until}) {
  const session = target.session
  const lines = async () => (await readFile(log,'utf8')).trimEnd().split(/\r?\n/).slice(3)
  assert.deepEqual(await lines(), [])
  const local = async () => (await client.call('codex_chat',{session})).data
  const draft = await client.call('codex_draft',{session, text:'PrivateLocalDraft', version:(await local()).draft.version})
  assert.equal(draft.result,'draft')
  await saveTurn('Inspect the buttons','The margin changed')
  const updates = await status('goal', {operation:'goal', scope, command:{op:'updates'}})
  assert.equal(updates.rows.length, 1)
  assert.equal(updates.rows[0].detail, 'The margin changed')
  assert(!/PrivateLocalDraft|FixturePrivateToolData|Private outside label/.test(JSON.stringify(updates)))
  assert.deepEqual(await lines(), [])
  const terminal = async enabled => {
    const result = await client.call('set_device_terminal', {device:phoneId, enabled})
    assert.equal(result.result,'device_setup')
  }
  const command = (op, fields={}) => ({operation:'goal',scope,command:{op,at:active.at,...fields}})
  const call = (op, fields) => status('goal', command(op, fields))
  const plan = async () => {
    const started = await call('plan')
    assert.equal(started.result,'started')
    const ticket = started.ticket
    const response = await until(async () => {
      const result = await call('poll',{ticket})
      if (result.result==='pending') return false
      assert.equal(result.result,'planned')
      return result
    },'a local reviewable goal plan', 20)
    assert.equal(response.summary,'Check the pricing layout.')
    const records = (await readFile(path.join(root,'goal-requests.jsonl'),'utf8')).trim().split('\n').map(line=>JSON.parse(line))
    const choices = (await readFile(path.join(root,'goal-models.jsonl'),'utf8')).trim().split('\n').map(line => JSON.parse(line))
    assert.deepEqual(choices,records.map(() => 'fixture-plan'))
    const request=records.at(-1)
    assert.equal(request.goal,active.title)
    assert.equal(request.sessions.length,1)
    assert.equal(request.sessions[0].source,1)
    assert.equal(request.sessions[0].recent.at(-1).text, 'The margin changed')
    assert(!/PrivateLocalDraft|Private outside label|FixturePrivateToolData|--session-id|\.jsonl/i.test(JSON.stringify(request)))
    assert(!JSON.stringify(request).includes(target.version))
    return {ticket,drafts:response.drafts}
  }
  const reset = await checkModelChoice({client, status, scope, until})
  const reviewOnly = await plan()
  assert.deepEqual(reviewOnly.drafts, [], 'Without Terminal permission the phone can only read the plan')
  await terminal(true)
  try {
    const located = await call('open', {target})
    assert.deepEqual(located, {result:'located', target, terminal:true})
    const older = await plan()
    assert.deepEqual(older.drafts,[{target,text:'Review the pricing page.'}])
    assert.deepEqual(await lines(), [], 'Planning cannot send terminal input')
    const text='Review the pricing page on a phone.'
    const deliver = ticket => ({ticket,target,text})
    const forwarded = {command:command('send',deliver(older.ticket)).command,context:scope.connection}
    assert.equal((await client.call('geni_goal',forwarded)).result,'error','A different viewer cannot send a phone proposal')
    await status('error',command('send',{...deliver(older.ticket),text:'/exit'}))
    await terminal(false)
    await terminal(true)
    await status('error',command('send',deliver(older.ticket)))
    const fresh = await plan()
    assert.deepEqual(fresh.drafts,older.drafts)
    assert.deepEqual(await lines(), [])
    const requestId = randomBytes(12).toString('hex')
    const send = command('send',deliver(fresh.ticket))
    assert.deepEqual(await status('goal', send, requestId), {result:'sent',target})
    assert.match(await status('error', send, requestId), /already received/)
    const chat = await local()
    assert.equal(active.sender,'Nora · on your behalf')
    const sent = chat.messages.filter(item => item.user && item.text === active.sender+'\n'+text)
    assert.equal(sent.length, 1)
    const receipts = chat.delivered_replies.filter(item => item.origin.request === requestId)
    assert.equal(receipts.length, 1)
    assert.equal(receipts[0].origin.device, phoneId)
    assert.equal(receipts[0].message, sent[0].id)
    await status('error',command('send',deliver(fresh.ticket)))
    await until(async () => (await lines()).includes(text), 'the reviewed text in the existing CLI')
    assert.deepEqual(await lines(), [active.sender,text])
    assert.equal((await local()).draft.text,'PrivateLocalDraft')
    console.log('An isolated model saw only the chosen agent. Edited proposals required the original viewer and Terminal grant, and reached the master exactly once without consuming its desktop draft.')
  } finally {
    await reset()
    await terminal(false)
  }
}

export async function checkPairedGoals({client, status, scope, session, outside, phoneId, log, saveTurn, root, until, goalModel}) {
  const host = async (command = {op:'view'}) => {
    const result = await client.call('geni_goal', {context:scope.connection, command})
    assert.equal(result.result, 'geni_goal', JSON.stringify(result))
    return result.data.view
  }
  const request = command => ({operation:'goal', scope, command})
  const read = async () => (await status('goal', request({op:'view'}))).view
  assert.equal((await client.call('host_info')).data.geni_goals, true)
  const local = await host()
  const phone = await read()
  const target = phone.sessions.find(item => item.target.session === session)?.target
  const privateTarget = local.sessions.find(item => item.target.session === outside)?.target
  assert(target && privateTarget)
  assert.deepEqual(local.sessions.map(row => row.target.session).sort(), [session,outside].sort())
  assert.deepEqual(phone.sessions.map(row => row.target.session), [session])
  assert(!JSON.stringify(phone).includes('Private outside label'))
  assert.equal(phone.sessions[0].can_send,false)
  assert.equal(phone.title,null)
  const updates = () => status('goal', request({op:'updates'}))
  const open = (item, at = null) => request({op:'open', target:item, at})
  const listed = await updates()
  assert.equal(listed.result, 'updates')
  assert.deepEqual(listed.rows.map(item => item.session.target), [target])
  assert(!JSON.stringify(listed).includes('Private outside label'))
  assert.deepEqual(await status('goal',open(target)),{result:'located',target,terminal:false})
  await status('error',open(privateTarget))
  await status('error',open({...target,version:'old'}))
  await status('error',open(target,phone.at))
  const located = await client.call('geni_goal', {context:scope.connection, command:open(target).command})
  assert.equal(located.data.result,'located')
  assert.equal(located.data.process,(await client.call('list')).data.find(item => item.id===session).pid)
  assert.equal(located.data.terminal,true)
  const save = {op:'save', at:phone.at, sources:[target], title:'Deliver pricing page'}
  for (const sources of [[], [target,target], [privateTarget], [{...target,version:'stale'}]]) {
    await status('error',request({...save,sources}))
  }
  await status('error',request({...save,title:'password=private'}))
  const id = randomBytes(12).toString('hex')
  const active = (await status('goal',request(save),id)).view
  assert.equal(active.title,save.title)
  assert.deepEqual(active.linked,[target])
  assert.deepEqual(await status('goal',open(target,active.at)), {result:'located',target,terminal:false})
  await status('error',open(target,phone.at))
  assert.notEqual(active.at,local.at)
  assert.deepEqual((await host()).linked,[target])
  assert.match(await status('error',request(save),id), /already received/)
  assert.match(await status('error',request(save)), /changed/)
  const mixed = await host({...save,at:active.at,sources:[target, privateTarget],title:'Private goal across projects'})
  const error = await status('error',request({op:'view'}))
  assert.match(error,/on the computer/)
  assert(!error.includes('Private'))
  const allowed = await updates()
  assert.deepEqual(allowed.rows.map(item => item.session.target), [target])
  assert.deepEqual(allowed, listed, 'A mixed-project goal cannot change the permitted activity list')
  assert(!/Private outside label|Private goal across projects/.test(JSON.stringify(allowed)))
  await status('error',open(target,mixed.at))
  await status('error',open(privateTarget))
  await status('error',open(target,active.at))
  await status('error',request({op:'clear', at:mixed.at}))
  assert.equal((await host()).title,mixed.title)
  const shared = await host({...save, at:mixed.at})
  assert.equal((await read()).title,save.title)
  assert.equal((await client.call('set_device_chat', {device:phoneId,enabled:false})).result,'device_setup')
  await status('denied',request({op:'view'}))
  await status('denied',request({op:'updates'}))
  await status('denied',open(target))
  assert.equal((await client.call('set_device_chat', {device:phoneId,enabled:true})).result,'device_setup')
  assert.equal((await read()).at,shared.at)
  await status('error',request({op:'send',at:shared.at,target,text:'Do not send',ticket:'unissued'}))
  const after = (await status('goal',request({op:'clear', at:shared.at}))).view
  assert.equal(after.title,null)
  await status('error',open(target,shared.at))
  console.log('Shared updates kept the private board out. Stale, unlinked, cross-project and revoked opens were rejected, and the desktop matched the live master PID.')
  assert.notEqual(after.at,phone.at)
  await status('error',request(save))
  const remaining = await host({...save,at:after.at})
  assert.equal(remaining.missing,0)
  if (goalModel) await checkGoalPlanning({client, status, scope, active:remaining, target, log, saveTurn, phoneId, root, until})
  console.log('Desktop and phone linked only verified master sessions, blocked mixed projects, replay, changed versions and unissued sends, and cleared a goal without stopping its CLI.')
  return {host, read}
}
