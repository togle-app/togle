// Isolated profiles on the real host. A grant to read project Tasks never
// implies permission to read or deliver an unassigned desktop task.
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { readFile, writeFile, unlink } from 'node:fs/promises'
import path from 'node:path'

export async function checkPairedChecks({client, phoneId, status, scope, folder, root, stopFixture, until}) {
  const call = (action, fields) => client.call(action,fields)
  const granted = async (view, enabled) => {
    const result = await call('set_device_workspace',{device:phoneId,view,enabled})
    assert.equal(result.result,'device_setup',JSON.stringify(result))
    return result.data.phones.find(row=>row.device===phoneId)
  }
  const permission = async enabled => {
    const result = await call('set_device_checks',{device:phoneId,enabled})
    assert.equal(result.result,'device_setup',JSON.stringify(result))
    assert.equal(result.data.phones.find(row=>row.device===phoneId).task_checks,enabled)
    if (enabled) return status('checks-ready')
  }
  const setup = await call('save_profile',{provider:'claude',name:'Checks fixture'})
  assert.equal(setup.result,'profile')
  const profile = setup.data.id
  const home = path.join(root,'claude',profile)
  const hold = path.join(home,'fixture-hold-prompt')
  const tasks = async () => (await call('tasks')).data
  const save = async (title, item) => {
    const reply = await call('save_task',{title,done:false,notes:'',id:item?.id,version:item?.version})
    assert.equal(reply.result,'task',JSON.stringify(reply))
    return reply.data
  }
  const list = async () => (await call('list')).data
  const launches = async () => (await list()).filter(row=>row.cli?.id===profile)
  const first = await save('Review desktop copy')
  const second = await save('Check mobile layout')
  const edited = await save('Before edit')
  await save('Check my emails')
  await save('/resume')
  const local = async (command = {op:'open'}, project=folder) =>
    call('geni_checks',{context:scope.connection,folder:project,command})
  const open = async () => {
    const result = await local()
    assert.equal(result.result,'geni_checks',JSON.stringify(result))
    return result.data
  }
  const view = await until(async () => {
    const state = await open()
    return !state.reading_usage && state
  }, 'a current local allowance reading')
  assert.equal(view.frequency,'hourly')
  assert(!view.items.some(item=>/email|resume/.test(item.text)))
  const worker = state => state.workers.find(row=>row.name.includes('Checks fixture')).key
  const ref = (state,task) => state.items.find(item=>item.at.task===task.id).at
  const batch = (state,...rows) => ({op:'save',at:state.at,frequency:'hourly',
    batch:{worker:worker(state),items:rows.map(row=>ref(state,row))}})
  const firstAndSecond = batch(view,first,second)
  assert.match((await local(firstAndSecond)).data,/confirmed sign-in/)
  assert.match((await local(batch(view,first,first))).data,/different tasks/)
  assert.equal((await local(batch(view,first),root)).result,'error')
  await save('After edit',edited)
  assert.match((await local(batch(view,edited))).data,/changed/)
  assert.equal((await launches()).length,0)
  let grant = 'missing'
  const request = (command={op:'open'}) => ({operation:'checks',scope,grant,command})
  await status('denied',request())
  await granted('tasks',true)
  await granted('agent_setup',true)
  await status('denied',request())
  grant = await permission(true)
  const phone = await status('checks',request())
  assert(!JSON.stringify(phone).includes(root))
  assert.equal(ref(phone,first).stamp,ref(view,first).stamp)
  const changed = await local({op:'save',at:view.at,frequency:'daily'})
  assert.equal(changed.data.frequency,'daily')
  assert.match(await status('error',request(batch(phone,first))),/changed/)
  const latest = await status('checks',request())
  const send = request(batch(latest,first))
  const receipt = randomBytes(12).toString('hex')
  const started = await status('checks',send,receipt)
  assert.equal(started.starting,true)
  assert.match(await status('error',send,receipt),/already received/)
  const linked = (await tasks()).find(row=>row.id===first.id)
  assert.equal(linked.sessions.length,1)
  const [master] = await launches()
  assert.equal(master.id,linked.sessions[0])
  assert(!master.parent)
  const trace = async row => (await readFile(path.join(home,'fixture-'+row.pid+'.txt'),'utf8')).trimEnd().split(/\r?\n/).slice(3)
  const openShell = await call('open_shell',{parent:master.id})
  assert.equal(openShell.result,'started')
  try {
    await until(async()=> (await trace(master)).includes(first.title),'the reviewed direct CLI submission')
    const finished = await until(async()=> {
      const row = await open()
      return !row.starting && row
    }, 'the first linked task')
    assert.equal(finished.queued.length,0)
    assert.match((await status('checks',request())).note,/Started the linked agent/)
    assert.equal((await launches()).length,1)
    assert.equal(latest.sender,'Nora · on your behalf')
    assert.deepEqual(await trace(master),[latest.sender,first.title])
    assert.equal((await list()).find(row=>row.id===openShell.data.id).parent,master.id)
    assert.equal((await local(batch(view,first))).result,'error')

    // Hold the next prompt until access is revoked. A pending launch must
    // never paste into someone else's shell or an unauthorised terminal.
    await writeFile(hold,'wait')
    const before = await status('checks',request())
    const deferred = await status('checks',request(batch(before,second)))
    assert(deferred.starting)
    const waiting = (await launches()).find(row=>row.id!==master.id)
    assert(waiting && !waiting.parent)
    const previous = request()
    const off = await granted('agent_setup',false)
    assert.equal(off.task_checks,false)
    await status('denied',previous)
    await granted('agent_setup',true)
    const current = await permission(true)
    assert.notEqual(current,grant)
    await status('denied',previous)
    grant = current
    await unlink(hold)
    await until(async()=> !(await open()).starting,'the revoked submission to stop')
    await until(async()=> (await call('codex_chat',{session:waiting.id})).data.ready,'the unauthorised prompt to become ready')
    assert.deepEqual(await trace(waiting),[])
    assert.deepEqual(await trace(master),[latest.sender,first.title])
    assert.equal((await launches()).length,2)
    assert.equal((await list()).find(row=>row.id===openShell.data.id).pid,openShell.data.pid)
    const currentView = await status('checks',request())
    assert.equal(currentView.note,'','a new grant cannot read a previous receipt')
    const stopped = await status('checks',request({op:'save',at:currentView.at,frequency:'off'}))
    assert.equal(stopped.next,null)
    assert.equal(stopped.frequency,'off')
    const extra=[]
    for (let i=0; i<49; i++) extra.push(await save('Review section '+(i+1)))
    const split=await status('checks',request())
    assert(split.more && split.open>=49)
    await save('Revised section',extra[0])
    assert.match(await status('error',request({op:'more',page:split.more})),/changed/)
    let part=await status('checks',request())
    const all=[...part.items]
    while (part.more) {
      assert(all.length < 160)
      part=await status('checks',request({op:'more',page:part.more}))
      all.push(...part.items)
    }
    assert.equal(all.length,part.open)
    assert.equal(all.length,new Set(all.map(item=>item.at.task)).size)
    assert(extra.every(row=>all.some(item=>item.at.task===row.id)))
    assert(!all.some(item=>[first.id,second.id].includes(item.at.task)))
    for (const task of extra) {
      const current=(await tasks()).find(row=>row.id===task.id)
      const result=await call('remove_task',{id:task.id,version:current.version,links_version:current.links_version})
      assert.equal(result.result,'ok',JSON.stringify(result))
    }
    console.log('To-do checks rejected duplicate, changed, cross-folder and unmetered batches. One reviewed item reached its own CLI once. Revocation stopped the next send and left both masters and the shell intact.')
  } finally {
    await unlink(hold).catch(()=>{})
    await permission(false)
    await granted('agent_setup',false)
    await granted('tasks',false)
    await stopFixture(client,openShell.data.id)
    for (const row of await launches()) if (!row.ended) await stopFixture(client,row.id)
  }
}
