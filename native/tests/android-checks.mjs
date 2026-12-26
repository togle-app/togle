// Touch rehearsal using the disposable desktop and LDPlayer fixture only.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

export async function testAndroidChecks({local, guest, master, shell, root, grantSetup, ask, openGeni, openShortcut, tapLabel,
  tapControl, until, seeSummary, seeLabel, seeComposer, capture, stopFixture, reloadState}) {
  const profile = (await local.call('save_profile',{provider:'claude',name:'Review'})).data
  const task = async title => (await local.call('save_task',{title,notes:'',done:false})).data
  const first = await task('Review task details')
  const second = await task('Keep this task local')
  const list = async () => (await local.call('list')).data
  const started = async () => (await list()).filter(row=>row.cli?.provider==='claude' && row.cli.id===profile.id)
  const linked = async item => (await local.call('tasks')).data.find(row=>row.id===item.id).sessions??[]
  const original = (await list()).filter(row=>[master,shell.id].includes(row.id)).map(row=>row.pid)
  assert.equal(original.length,2)
  const grant = async enabled => {
    const result = await local.call('set_device_checks',{device:guest,enabled})
    assert.equal(result.result,'device_setup',JSON.stringify(result))
    assert.equal(result.data.phones.find(row=>row.device===guest).task_checks,enabled)
  }
  assert.equal((await grantSetup(true)).result,'device_setup')
  await grant(true)
  try {
    await openGeni()
    const account=async ()=>(await local.call('geni_connection')).data
    const firstName=await account()
    assert.equal(firstName.assistant.name,'Geni')
    // The computer keeps the name. The phone follows it and offers no editor.
    const renamed=await local.call('rename_assistant',{context:firstName.context,change:{at:firstName.assistant.at,name:'Nora'}})
    assert.equal(renamed.result,'geni_connection')
    await until(()=>seeLabel('Ask Nora'),'the new name of the assistant on the phone',22)
    await openShortcut('/settings')
    await until(()=>seeSummary('Manage its settings there.') && seeLabel('Assistant') && seeLabel('Nora'),
      'the name on the page about Geni',18)
    assert(!seeSummary('Assistant name') && !seeLabel('Save name'))
    capture('android-native-assistant-name.png')
    assert.equal((await account()).context,firstName.context)
    assert.deepEqual((await list()).filter(row=>[master,shell.id].includes(row.id)).map(row=>row.pid),original)
    await tapLabel('Close dialog')
    await until(()=>seeComposer() && reloadState().includes('TogleDevReload=ready'),'the conversation again',12)
    console.log('LDPlayer followed a rename of the assistant on the computer and offered no editor for it. The account and both original terminal PIDs stayed.')
    await ask('/checks')
    await until(()=>seeLabel('Give work to an agent') && seeLabel('Daily'),'To-do checks on the selected desktop',32)
    capture('android-native-task-checks.png')
    await tapLabel('Daily')
    await tapLabel(first.title)
    await until(()=>seeLabel('Start task') && seeLabel('Run on'),'one selected task',18)
    // The list has the name of its title and of the agent that is chosen.
    const worker='Review · Claude Code'
    const runsOn=row=>row.includes('="Run on: ')
    if(!seeSummary('="Run on: '+worker+'"')) {
      await tapControl('Run on',runsOn)
      await tapLabel(worker)
    }
    await until(()=>seeSummary('="Run on: '+worker+'"'),'the chosen agent',12)
    await tapLabel(second.title)
    await until(()=>seeSummary('Queued work needs a confirmed sign-in') && seeLabel('Start first and queue 1'),
      'a queue blocked by unknown allowance',20)
    capture('android-native-task-checks-queue.png')
    assert(reloadState().includes('TogleDevIssue=geni'))
    assert.deepEqual(await started(),[])
    await tapLabel(second.title)
    await until(()=>seeLabel('Start task') && seeLabel(first.title),'one task remains',12)
    assert(seeSummary('Nora · on your behalf'))
    capture('android-native-task-checks-start.png')
    await tapLabel('Start task')
    const session = await until(async()=> (await started())[0],'a new master for the selected task',18)
    assert(!session.parent)
    const trace = path.join(root,'claude',profile.id,'fixture-'+session.pid+'.txt')
    const read = () => readFile(trace,'utf8').catch(error => {
      if (error.code === 'ENOENT') return ''
      throw error
    })
    await until(async()=> (await read()).includes(first.title),'the reviewed CLI input',18)
    assert.deepEqual((await readFile(trace,'utf8')).trimEnd().split(/\r?\n/).slice(3),['Nora · on your behalf',first.title])
    assert.deepEqual(await linked(first),[session.id])
    assert.deepEqual(await linked(second),[])
    assert.equal((await started()).length,1)
    assert.deepEqual((await list()).filter(row=>[master,shell.id].includes(row.id)).map(row=>row.pid),original)
    await until(()=>seeLabel('Save checks') && seeSummary('Started the linked agent'), 'a scoped delivery confirmation',24)
    capture('android-native-task-checks-result.png')
    await grant(false)
    await until(()=>!seeLabel('Give work to an agent') && seeComposer() && seeLabel('Ask Nora'),'withdraw the unassigned list after revocation',24)
    console.log('LDPlayer selected desktop tasks in order and waited for a confirmed allowance. Only the reviewed item reached its own master. Both original panes survived and revocation hid the list.')
  } catch(error) {
    capture('android-native-checks-missed.png')
    throw error
  } finally {
    for (const row of await started()) if (!row.ended) await stopFixture(local,row.id)
  }
}
