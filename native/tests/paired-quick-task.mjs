// These are real, paired Rust hosts. A fixture CLI runs only in the shared
// project and logs exactly which messages arrive on its PTY.
import assert from 'node:assert/strict'
import {readFile} from 'node:fs/promises'
import path from 'node:path'

export async function checkPairedQuickTask({client, call, peerId, hostId, root, until, readMaster, profile, created, local}) {
  const permission = async (view, enabled) => {
    const reply = await client.call('set_device_workspace', {device:peerId,view,enabled})
    assert.equal(reply.result,'device_setup')
    return reply.data.hosts.find(host => host.device === peerId)
  }
  const inventory = async () => {
    const reply = await call('start_device_agent_request',{device:hostId,request:{operation:'inventory'}})
    assert.equal(reply.data?.result,'setup')
    return !!reply.data.data.create_tasks
  }
  const inspect = async id => {
    await readMaster()
    const reply = await until(async () => {
      const result = await call('start_device_read',{device:hostId,task:String(id),rich_chat:true})
      return result.data?.can_send && result.data
    },'the fresh paired CLI is ready')
    return reply.conversation
  }
  const start = async () => {
    const launched = await call('start_device_agent_request',{
      device:hostId, request:{operation:'start',provider:'claude',profile}
    })
    assert.equal(launched.data?.result,'started')
    const session=Number(launched.data.data)
    created.push(session)
    const row=(await client.call('list')).data.find(item=>item.id===session)
    assert(!row.parent && row.cli.id===profile)
    return row
  }
  const send = (id,conversation,text) => call('start_paired_message',{
    device:hostId,task:String(id),conversation,text,link_task:true,
  })
  const lines = async row => {
    const log=path.join(root,'claude',profile,'fixture-'+row.pid+'.txt')
    return (await readFile(log,'utf8')).trimEnd().split(/\r?\n/).slice(3)
  }
  const tasks = async session => (await client.call('tasks')).data
    .filter(row=>row.sessions?.includes(session))
  assert.equal(await inventory(),false)
  assert.equal((await permission('tasks',true)).task_creation,false)
  assert.equal(await inventory(),false)
  assert.equal((await permission('task_creation',true)).task_creation,true)
  assert.equal(await inventory(),true)
  try {
    const original = await inspect(local.id)
    assert.equal((await send(local.id,original,'Unrelated local session')).result,'error')
    assert.deepEqual(await lines(local),[])
    const stale = await start()
    const before = await inspect(stale.id)
    assert.equal((await permission('tasks',false)).task_creation,false)
    await permission('tasks',true)
    await permission('task_creation',true)
    assert.equal((await send(stale.id,before,'Expired launch')).result,'error')
    assert.deepEqual(await tasks(stale.id),[])
    assert.deepEqual(await lines(stale),[])
    const agent = await start()
    const conversation = await inspect(agent.id)
    const line='Compare the release notes'
    const sent = await send(agent.id,conversation,line)
    assert.equal(sent.result,'paired_task_created',JSON.stringify(sent))
    assert(sent.data.id && sent.data.scope)
    await until(async () => (await lines(agent)).includes(line),'the new agent received the first request')
    assert.equal((await send(agent.id,conversation,line)).result,'error')
    assert.deepEqual(await lines(agent),[line])
    const rows=await tasks(agent.id)
    assert.equal(rows.length,1)
    assert.deepEqual(rows[0].sessions,[agent.id])
    assert.equal(rows[0].title,line)
    assert.equal(sent.data.id,rows[0].id)
    const shared = await call('start_paired_project_tasks',{device:hostId})
    assert.equal(shared.result,'paired_project_tasks')
    assert.equal(shared.data.scope,sent.data.scope)
    const task=shared.data.tasks.find(row=>row.id===sent.data.id)
    assert.deepEqual(task.agents,[String(agent.id)])
    assert.equal(task.revision,undefined,'creation did not enable editing')
    assert.equal(task.title,line)
    await readMaster()
    assert.equal((await permission('task_creation',false)).task_creation,false)
    assert.equal(await inventory(),false)
    console.log('The paired computer linked exactly one new task to its original CLI. Revoked launches, local agents and duplicate sends made no changes.')
  } finally {
    await permission('tasks',false)
  }
}
