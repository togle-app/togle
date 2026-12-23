// Touch rehearsal using the disposable desktop and LDPlayer fixture only.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

export async function testAndroidChecks({local, guest, master, shell, root, grantSetup, ask, openShortcut, tapLabel,
  tapEditor, adb, type, until, seeSummary, seeLabel, capture, stopFixture, reloadState}) {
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
    await tapLabel('Ask Geni')
    const account=async ()=>(await local.call('geni_connection')).data
    const firstName=await account()
    assert.equal(firstName.assistant.name,'Geni')
    await openShortcut('/settings, Assistant settings')
    await tapEditor('Assistant name')
    adb('shell','input','keyevent','KEYCODE_MOVE_END')
    adb('shell','input','keyevent',...Array(4).fill('KEYCODE_DEL'))
    type('Nora')
    await until(()=>seeLabel('Save name') && seeSummary('Nora'),'the reviewed assistant name',18)
    assert(reloadState().includes('TogleDevIssue=geni'))
    capture('android-native-assistant-name.png')
    const desktop=await local.call('rename_assistant',{context:firstName.context,change:{at:firstName.assistant.at,name:'Alex'}})
    assert.equal(desktop.result,'geni_connection')
    await until(()=>seeLabel('Keep my edit') && seeLabel('Use saved name'),'a concurrent desktop rename',22)
    capture('android-native-assistant-stale.png')
    await tapLabel('Keep my edit')
    await until(()=>seeLabel('Save name') && seeSummary('Nora'),'the preserved local name',15)
    assert.equal((await account()).assistant.name,'Alex')
    await tapLabel('Save name')
    await until(async()=> (await account()).assistant.name==='Nora' && seeLabel('Ask Nora'),'the name saved on both clients',22)
    assert.equal((await account()).context,firstName.context)
    assert.deepEqual((await list()).filter(row=>[master,shell.id].includes(row.id)).map(row=>row.pid),original)
    console.log('LDPlayer protected an edited assistant name from Dev reload and a concurrent desktop rename. Saving it kept the account and both original terminal PIDs.')
    await tapLabel('Back to Ask Geni')
    await ask('/checks','Nora')
    await until(()=>seeLabel('Give work to an agent') && seeLabel('Daily'),'To-do checks on the selected desktop',32)
    capture('android-native-task-checks.png')
    await tapLabel('Daily')
    await tapLabel(first.title)
    await until(()=>seeLabel('Start task') && seeLabel('Run on'),'one selected task',18)
    await tapLabel('Review · Claude Code')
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
    await until(()=>!seeLabel('Give work to an agent') && seeLabel('Ask Nora a question'),'withdraw the unassigned list after revocation',24)
    console.log('LDPlayer selected desktop tasks in order and waited for a confirmed allowance. Only the reviewed item reached its own master. Both original panes survived and revocation hid the list.')
  } catch(error) {
    capture('android-native-checks-missed.png')
    throw error
  } finally {
    for (const row of await started()) if (!row.ended) await stopFixture(local,row.id)
  }
}
