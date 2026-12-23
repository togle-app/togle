// Two isolated Native computers. No email account, calendar or provider is used.
import assert from 'node:assert/strict'

export function mailboxFixture(workspace, shared, privateFolder, label = 'Work') {
  const at = Math.trunc(Date.now()/1000)
  const bindings = workspace.bindings ??= {}
  for (const folder of [shared, privateFolder]) {
    const id = ++workspace.next_job
    workspace.jobs.push({
      id, version:1, enabled:false, next_at:null, latest:null,
      schedule: {
        title: label + ' mail', profile:'fixture-mail', service:'email', instructions:'Fixture status only',
        folder, time:'09:00', timezone:'UTC', first_day:'2026-12-21', repeat:'daily',
      },
    })
    bindings[id] = 'channel-' + id
    workspace.reports[id] = {
      job:id, updated_at:at, published_run:id, rows:{kind:'inbox',items:[{
        title: folder === shared ? label + ' project update' : 'Outside shared project',
        next:'Review project dates', urgent:label==='Work', sender:null, due:null,
        thread:'mailbox-thread-reference', draft:label + ' private reply',
      }]},
    }
  }
}

export async function checkPairedServices({client,peer,peerId,hostId,secondConnection,until,fixture}) {
  const setup = async () => (await peer.call('device_setup')).data.hosts.find(host => host.device === hostId)
  const scope = (await setup()).project_task_scope
  assert.match(scope,/^[a-f0-9]{64}$/)
  const grant = async (view,enabled=true) => {
    const reply=await client.call('set_device_workspace',{device:peerId,view,enabled})
    assert.equal(reply.result,'device_setup',reply.result==='error' ? reply.data : 'unexpected grant failure')
    return reply.data.hosts.find(host=>host.device===peerId).services
  }
  const wait = ticket => until(async () => {
    const report=await peer.call('device_read',{ticket})
    if(report.result!=='device_read_pending')return report
  },'a scoped desktop service reply',19)
  const start = (request,target=scope) => peer.call('start_paired_service',{device:hostId,scope:target,request})
  const send = async (request,checkOwner=false) => {
    const begin=await start(request)
    assert.equal(begin.result,'device_read_ticket',begin.result==='error'?begin.data:'missing service ticket')
    if(checkOwner){
      const other=await secondConnection()
      try{assert.equal((await other.call('device_read',{ticket:begin.data})).result,'error')}
      finally{other.close()}
    }
    const reply=await wait(begin.data)
    assert.equal(reply.result,'paired_service',reply.result==='error'?reply.data:'unexpected service result')
    assert.equal(reply.data.device,hostId)
    assert.equal(reply.data.scope,scope)
    assert.equal(reply.data.response.operation,request.operation)
    return reply.data.response.data
  }
  const list = (data,checkOwner) => send({operation:'list',data},checkOwner)
  const chat = (access,command={operation:'read'}) => send({operation:'inbox',data:{access,command}})
  const status = async () => {
    const begin=await peer.call('start_device_read',{device:hostId,task:null,include_setup:true,rich_chat:true})
    assert.equal(begin.result,'device_read_ticket')
    const report=await wait(begin.data)
    assert.equal(report.result,'paired_sessions')
    assert.doesNotMatch(JSON.stringify(report),/project update|private reply|mailbox-thread-reference/)
    return report.data.services
  }
  assert.equal((await start({operation:'list',data:'inbox'},'stale-pairing')).result,'error')
  assert.equal((await list('inbox',true)).report,null)
  assert.equal((await list('meetings')).report,null)
  assert.equal(await status(),undefined)
  assert.equal((await client.call('set_device_workspace',{device:peerId,view:'inbox_chat',enabled:true})).result,'error')
  const initial={inbox:false,discussion:false,calendar:false,inbox_agents:false,github_agents:false,calendar_agents:false,schedule_control:false,schedule_creation:false}
  assert.deepEqual(await grant('inbox'),{...initial,inbox:true})
  assert.deepEqual((await setup()).services,initial)
  assert.deepEqual(await status(),{inbox:1,calendar:false})
  const first=await list('inbox')
  assert.equal(first.report.page,'inbox')
  assert.equal(first.report.data.items.length,1)
  assert.equal(first.report.data.items[0].title,'Work project update')
  const [source]=first.report.data.checks
  assert.equal(first.report.data.checks.length,1)
  assert.equal(source.service,'email')
  assert(!source.enabled && !source.next_at && source.checked_at>0)
  assert.doesNotMatch(JSON.stringify(source),/fixture-mail|Fixture status only|channel-|access|job|grant|thread|private reply/)
  assert(!first.report.data.items[0].access)
  assert.doesNotMatch(JSON.stringify(first),/mailbox-thread-reference|private reply|Outside shared project/)
  assert.equal((await list('meetings')).report,null)
  assert.equal((await grant('inbox_chat')).discussion,true)
  const opened=(await list('inbox')).report.data
  assert.equal(opened.agents.length,1)
  const target=opened.items[0].access
  const thread=await chat(target)
  assert.equal(thread.result,'discussion')
  assert.equal(thread.data.turns.at(-1).text,'Work private reply')
  assert.equal((await chat(opened.agents[0].access)).result,'discussion')
  const mark={operation:'set_handled',revision:thread.data.revision,handled:true}
  assert.equal((await chat(target,mark)).result,'discussion')
  assert.equal((await list('inbox')).report.data.items[0].handled,true)
  assert.equal((await status()).inbox,0)
  assert.equal((await grant('calendar')).calendar,true)
  const calendar=await list('meetings')
  assert.equal(calendar.report.page,'meetings')
  assert.equal(calendar.report.data.items.length,1)
  assert.equal(calendar.report.data.items[0].title,'Fixture planning')
  assert.equal(calendar.report.data.checks.length,1)
  assert.equal(calendar.report.data.checks[0].service,'calendar')
  assert(calendar.report.data.checks[0].checked_at>0)
  assert.equal(calendar.report.data.items[0].preparation,'Review the fixture agenda.')
  assert(!calendar.report.data.items[0].prepare)
  assert.doesNotMatch(JSON.stringify(calendar),/fixture-event|Review the test agenda|geni_history|mailbox-thread-reference/)
  const current=(await list('inbox')).report.data.items[0].access
  assert.equal((await grant('inbox',false)).discussion,false)
  assert.equal((await chat(current)).result,'denied')
  assert.equal((await list('inbox')).report,null)
  assert.equal((await list('meetings')).report.data.items.length,1)
  await grant('inbox')
  await grant('inbox_chat')
  assert.equal((await chat(current)).result,'denied')
  await grant('inbox',false)
  await grant('agent_setup')
  const detail=(await client.call('meeting',{id:1})).data
  assert(!detail.device_preparation && !(await list('meetings')).report.data.items[0].prepare)
  const profile=await client.call('save_profile',{provider:'claude',name:'Fixture meeting'})
  assert.equal(profile.data.id,'profile-1')
  const ready=await client.call('allow_device_preparation',{id:1,version:detail.version,allow:true})
  assert.equal(ready.result,'meeting',JSON.stringify(ready))
  const prepared=await list('meetings')
  assert(prepared.preparation)
  const {meeting,version,grant:proof}=prepared.report.data.items[0].prepare
  assert.equal(meeting,1)
  const previous={operation:'prepare',data:{meeting,version,grant:proof}}
  await grant('calendar',false)
  assert.equal((await list('meetings')).report,null)
  assert.equal((await send(previous)).result,'unavailable')
  await grant('calendar')
  assert.notEqual((await list('meetings')).report.data.items[0].prepare.grant,proof)
  assert.equal((await send(previous)).result,'unavailable')
  await grant('calendar',false)
  await grant('agent_setup',false)
  assert.equal(await status(),undefined)
  if(fixture) {
    const {serviceSetupProof}=await import('./service-setup.mjs')
    await serviceSetupProof({...fixture,client,grant,send,until,peerId})
  }
  console.log('Paired computers combined scoped Inbox and Calendar access. Private replies, counts, status and stale grants stayed bound to the original device.')
}
