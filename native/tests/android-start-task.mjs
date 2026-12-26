// Only a marked phone fixture, isolated project, disposable host and print-only
// CLI enter this test. No installed provider receives the prompt.
import assert from 'node:assert/strict'
import { readFile, realpath } from 'node:fs/promises'
import path from 'node:path'

// The page of a task names its reply box.
const taskReply = 'Reply to task'

export async function testAndroidStartTask({
  local, guest, profile, home, share, nativeComputer, until, tapLabel, tapControl, tapEditor, type, capture,
  labels, named, seeLabel, seeSummary, openPlace, openSessions, onTab, stopFixture, reloadState, restartDevView,
}) {
  const prompt = 'Review QA milestones'
  const agent = profile.name + ' · Claude Code'
  const tasks = async () => (await local.call('tasks')).data
  const sessions = async () => (await local.call('list')).data
  const initial = new Map((await sessions()).map(row => [row.id, row.pid]))
  const previous = await tasks()
  const fresh = async () => (await sessions()).filter(row => !initial.has(row.id))
  const grant = async (view, enabled) => {
    const reply = await local.call('set_device_workspace', {device:guest, view, enabled})
    assert.equal(reply.result,'device_setup', JSON.stringify(reply))
    const phone = reply.data.phones.find(phone => phone.device === guest)
    assert.equal(phone[view === 'agent_setup' ? 'can_start_here' : view], enabled)
    return phone
  }
  const hasDraft = text => row => row.includes('class="android.widget.EditText"') && row.includes(text)
  // A list says its name and what is chosen, such as "Device: This phone only".
  const choose = async (list, option) => {
    if (seeLabel(`${list}: ${option}`)) return
    await tapControl(list, row => row.includes(`="${list}: `))
    await tapLabel(option)
    await until(() => seeLabel(`${list}: ${option}`), `${option} chosen as ${list}`, 12)
  }
  const ready = (text, list, start) => until(() => {
    const rows = labels()
    return rows.some(hasDraft(text)) && rows.some(row => named(row,`${list}: ${agent}`))
      && rows.some(row => named(row,start) && row.includes('enabled="true"'))
  },'the task and profile together in review', 18)
  const newTask = async title => {
    await tapLabel('New task')
    await tapEditor('Task name')
    type(title)
    await until(() => labels().some(hasDraft(title)), 'the name of the new task', 12)
  }
  // The computer has no permission for plain to-dos, so its task starts an
  // agent. The details close once the task leaves the phone.
  const onComputer = async () => {
    await tapControl('Device', row => row.includes('="Device: '))
    await until(() => seeLabel(nativeComputer), 'the computer that allows new tasks', 38)
    await tapLabel(nativeComputer)
    await until(() => seeLabel('Create and start'), 'a task for the computer', 12)
    if (!seeSummary('="Master agent profile: ')) await tapLabel('New session · ' + path.basename(share))
    await choose('Master agent profile', agent)
    await ready(prompt, 'Master agent profile', 'Create and start')
    assert(reloadState().includes('TogleDevReload=busy'), 'An unsent task must block a live reload')
  }
  const review = async saved => {
    await tapLabel(saved)
    await tapLabel('More')
    await tapLabel('Start with an agent')
    await until(() => seeSummary('="Agent: '), 'the chosen project to offer the installed profile', 35)
    await choose('Agent', agent)
    await ready(saved, 'Agent', 'Start task')
    assert(reloadState().includes('TogleDevReload=busy'), 'An unsent task must block a live reload')
  }
  assert.equal((await grant('agent_setup',true)).task_creation,false)
  await grant('task_creation',true)
  await openPlace('Tasks')
  await newTask(prompt)
  await onComputer()
  capture('android-native-start-review.png')
  await grant('task_creation',false)
  await until(() => {
    const rows = labels()
    return rows.some(row => named(row,'Device: This phone only')) && rows.some(hasDraft(prompt))
      && !rows.some(row => named(row,'Create and start'))
  }, 'revocation preserves the words and keeps the task on this phone', 38)
  await grant('task_creation',true)
  assert.deepEqual(await fresh(),[])
  assert.deepEqual(await tasks(),previous)
  await onComputer()
  await tapLabel('Create and start')
  const master = await until(async () => (await fresh()).find(row =>
    row.cli?.id === profile.id && row.cli.provider === 'claude'), 'one native CLI for the new task', 27)
  try {
    const file = path.join(home,'fixture-' + master.pid + '.txt')
    const trace = async () => (await readFile(file,'utf8')).trimEnd().split(/\r?\n/)
    const linked = async () => (await tasks()).filter(task => task.sessions.includes(master.id))
    await until(async () => (await linked()).length === 1, 'first message queued and linked', 22)
    const [task] = await linked()
    assert.equal(task.title,prompt)
    assert.deepEqual(task.sessions,[master.id])
    assert.equal((await tasks()).length,previous.length + 1)
    await until(() => seeLabel('New shell tab'), 'the new CLI in the phone terminal', 27)
    assert(!seeSummary('="Close Terminal '))
    const [cwd, variable, args, ...messages] = await trace()
    assert.equal(await realpath(cwd), await realpath(share))
    assert.equal(variable,'CLAUDE_CONFIG_DIR')
    assert.match(args,/^--session-id [0-9a-f-]{36}$/)
    assert.deepEqual(messages,[prompt])
    capture('android-native-start-master.png')
    for (const number of [2,3]) {
      await tapLabel('New shell tab')
      await until(async () => (await fresh()).length === number && onTab('Terminal ' + number)
        && seeLabel('Close Terminal ' + number), 'a normal terminal beside the same master', 18)
      const added = await fresh()
      assert.deepEqual(added.filter(row => !row.parent).map(row => [row.id,row.pid]), [[master.id,master.pid]])
      assert(added.every(row => !row.ended &&
        (row.id === master.id || (row.parent === master.id && !row.cli && !row.sign_in))))
      assert.deepEqual((await trace()).slice(3), [prompt])
      assert.deepEqual((await linked()).map(row => [row.id,row.sessions]),[[task.id,[master.id]]])
    }
    capture('android-native-start-three-terminals.png')
    await grant('task_creation',false)
    assert.deepEqual(new Map((await sessions()).filter(row => initial.has(row.id)).map(row => [row.id,row.pid])),initial)
    console.log('LDPlayer kept a revoked draft. Start task opened one CLI, delivered one message and linked one task. Two extra terminals stayed under that same master.')
  } finally {
    // Release the remote input lease before stopping the disposable children.
    await openSessions()
    for (const row of (await fresh()).filter(row => row.parent === master.id && !row.ended)) {
      await stopFixture(local,row.id)
    }
    await stopFixture(local,master.id)
  }

  const saved = 'Saved personal check'
  const existing = new Set((await sessions()).map(row=>row.id))
  const created = async () => (await sessions()).filter(row=>!existing.has(row.id))
  const shared = await tasks()
  await grant('task_creation',true)
  await openPlace('Tasks')
  await newTask(saved)
  assert(seeLabel('Device: This phone only'))
  await tapLabel('Create task')
  await until(() => seeLabel(saved) && !seeLabel('Create task'), 'the saved phone task', 12)
  await review(saved)
  capture('android-native-start-personal.png')
  await grant('task_creation',false)
  await until(() => {
    const rows = labels()
    return rows.some(row => row.includes('original computer or permission is unavailable'))
      && rows.some(hasDraft(saved)) && !rows.some(row => named(row,'Start task'))
  }, 'revocation preserves the draft without an action', 38)
  await grant('task_creation',true)
  await tapLabel('Cancel')
  await until(() => seeLabel(saved) && seeLabel('Back to list'), 'the saved task after cancellation', 12)
  assert.deepEqual(await created(),[])
  await tapLabel('Back to list')
  await review(saved)
  await tapLabel('Start task')
  const root = await until(async () => (await created()).find(row=>row.cli?.id===profile.id),
    'a master for the saved phone task',27)
  try {
    const verify = async () => {
      assert.deepEqual((await created()).map(row=>[row.id,row.pid,!!row.parent,!!row.ended]),[[root.id,root.pid,false,false]])
      const trace = await readFile(path.join(home,'fixture-'+root.pid+'.txt'),'utf8')
      assert.deepEqual(trace.trimEnd().split(/\r?\n/).slice(3),[saved])
      assert.deepEqual(await tasks(),shared,'Starting a saved phone task must not create a shared copy')
    }
    await until(()=>seeLabel('Open task') && seeLabel('New shell tab'),'the personal task on its CLI',30)
    await verify()
    await tapLabel('Open task')
    const reviewLinked = () => {
      const rows=labels()
      return [saved,'Open agent',taskReply].every(label=>rows.some(row=>named(row,label)))
    }
    await until(reviewLinked,'the original saved task and conversation',25)
    await grant('task_creation',false)
    await restartDevView()
    await until(reviewLinked,'the same saved phone task after reauthorizing the Dev view',45)
    capture('android-native-start-personal-restored.png')
    await tapLabel('Open agent')
    await until(()=>seeLabel('Open task') && seeLabel('New shell tab'),'reopened the exact master',33)
    await verify()
    console.log('A saved personal task opened one agent CLI, stayed only on the phone and reopened the same master after Dev reload without repeating the prompt.')
  } finally {
    await openSessions()
    await stopFixture(local,root.id)
  }
}
