// Both parties run in disposable Dev homes. The installed CLI is the local
// PTY fixture, and the hosts are paired over the development relay.
import assert from 'node:assert/strict'
import {mkdir,realpath} from 'node:fs/promises'
import path from 'node:path'
import {checkPairedQuickTask} from './paired-quick-task.mjs'

export async function checkGroupControls({client, call, peerId, hostId, root, share, master, readMaster, stopFixture, twin, shell, until}) {
  const set = async enabled => {
    const setup = await client.call('set_device_workspace', {device:peerId,view:'agent_setup',enabled})
    assert.equal(setup.result,'device_setup')
    const host = setup.data.hosts.find(host => host.device === peerId)
    assert.equal(host.can_start_here,enabled)
    if (enabled) {
      assert.equal(host.group_changes,false)
      assert.equal((await inspect()).group_access,undefined)
      await grant(true)
    }
  }
  const grant = async enabled => {
    const status = await client.call('set_device_workspace',{device:peerId,view:'group_changes',enabled})
    assert.equal(status.result,'device_setup')
    assert.equal(status.data.hosts.find(host => host.device === peerId).group_changes,enabled)
  }
  const local = async change => {
    const {version} = (await client.call('agent_groups')).data
    const saved = await client.call('change_agent_groups',{version,change})
    assert.equal(saved.result,'agent_groups')
    return saved.data
  }
  const inspect = async () => {
    assert.equal((await readMaster()).panes.length,0)
    const report = await call('start_device_read',{device:hostId,include_setup:true})
    assert.equal(report.result,'paired_sessions')
    return report.data
  }
  const run = (revision,change) => call('start_device_agent_request',{
    device:hostId, request:{operation:'organize',revision,change}
  })
  const edit = async (revision,change) => {
    const reply = await run(revision,change)
    assert.equal(reply.result,'device_agent_result',JSON.stringify(reply))
    assert.equal(reply.data.result,'arranged',JSON.stringify(reply))
  }
  const group = (data,row) => data.sessions.find(entry => entry.key === String(row.id))?.group
  const initial = [master, twin, shell].map(({id,pid})=>[id,pid])
  const made = await local({kind:'make',name:'Shared release'})
  const key = made.made.at(-1).key
  await local({kind:'place',session:twin.id,group:key})
  await set(false)
  assert.equal((await inspect()).group_access,undefined)
  await set(true)
  const view = await inspect()
  const {member} = group(view,twin)
  assert.equal(member,twin.id)
  assert(view.group_access.editable.includes(member))
  assert(!view.group_access.projects.includes(member))
  assert(!JSON.stringify(view.group_access).includes(share))
  const change = {kind:'rename',member,name:'Team review'}
  await grant(false)
  assert.equal((await inspect()).group_access,undefined)
  assert.equal((await run(view.group_access.revision,change)).result,'error')
  await grant(true)
  assert.equal((await run(view.group_access.revision,change)).result,'error')
  await set(false)
  assert.equal((await run(view.group_access.revision,change)).result,'error')
  await set(true)
  assert.equal((await run(view.group_access.revision,change)).result,'error')
  const revision = (await inspect()).group_access.revision
  assert.notEqual(view.group_access.revision,revision)
  await edit(revision,change)
  assert.equal((await run(revision,{kind:'remove',member})).result,'error')
  const updated = await inspect()
  assert.equal(group(updated,twin).name,'Team review')
  const refused = await run(updated.group_access.revision,{kind:'place',member,session:shell.id})
  assert.equal(refused.data?.result,'error',JSON.stringify(refused))
  await edit(updated.group_access.revision,{kind:'place',member,session:master.id})
  const moved = await inspect()
  assert.deepEqual(group(moved,master),group(moved,twin))
  await edit(moved.group_access.revision,{kind:'remove',member:group(moved,twin).member})
  const restored = await inspect()
  assert.equal(group(restored,master).kind,'project')
  assert.deepEqual(group(restored,master),group(restored,twin))
  const folder = path.join(share,'team-project')
  await mkdir(folder)
  const profile = (await client.call('save_profile',{provider:'claude',name:'Shared projects'})).data.id
  const created = []
  const launch = await client.call('launch_profile',{provider:'claude',id:profile,folder})
  assert.equal(launch.result,'started')
  created.push(launch.data.id)
  try {
    const projects = await inspect()
    const target = group(projects, launch.data)
    assert(projects.group_access.projects.includes(target.member))
    const open = {kind:'start',member:target.member,provider:'claude',profile}
    const reply = await run(projects.group_access.revision,open)
    assert.equal(reply.data?.result,'started',JSON.stringify(reply))
    const id = Number(reply.data.data)
    assert(id && id !== launch.data.id)
    created.push(id)
    const list = (await client.call('list')).data
    const agent = list.find(row => row.id === id)
    assert.equal(agent.cli.id,profile)
    assert(!agent.parent)
    assert.equal(await realpath(agent.folder),await realpath(folder))
    assert.equal((await run(projects.group_access.revision,open)).result,'error')
    assert.equal((await client.call('list')).data.filter(row=> row.cli?.id === profile).length,2)
    for(const [session,pid] of initial) assert(list.some(row=>row.id===session && row.pid===pid && !row.ended))
    await checkPairedQuickTask({client, call, peerId, hostId, root, until, readMaster, profile, created, local:launch.data})
  } finally {
    for (const session of created) await stopFixture(client,session)
    await set(false)
  }
  console.log('A paired computer renamed, moved and removed a shared group and opened one CLI in the chosen subfolder. Stale permissions, a shell and a second launch were refused.')
}
