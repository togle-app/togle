// Keep this rehearsal on the disposable Windows host, the marked mobile
// fixture and a print-only CLI built from native/tests/terminal-agent.rs.
import assert from 'node:assert/strict'
import { readdir, readFile } from 'node:fs/promises'
import path from 'node:path'
import { seedScheduleProfile } from './schedule-chat.mjs'

export async function testAndroidSchedules({local, guest, root, home, schedule, nativeComputer, openPlace, until, tapLabel, tapEditor, type, capture, labels, named}) {
  const {title, instructions} = schedule.schedule
  const snapshot = (...names) => {
    const rows = labels()
    assert(!rows.some(row => row.includes(instructions) || row.includes('Scheduled response')),
      'No private instructions, replies or output in phone task reports')
    return names.every(name => rows.some(row => named(row, name)))
  }
  const show = (...names) => until(() => snapshot(...names), names.join(', '), 32)
  const readJob = async () => {
    const saved = (await local.call('scheduled_jobs')).data.jobs.find(row => row.id === schedule.id)
    assert.deepEqual(saved.schedule, schedule.schedule)
    return saved
  }
  const grant = async enabled => {
    const setup = await local.call('set_device_workspace', {device: guest, view: 'schedule_control', enabled})
    assert.equal(setup.result, 'device_setup', JSON.stringify(setup))
    const phone = setup.data.phones.find(peer => peer.device === guest)
    assert.equal(phone.schedule_control, enabled)
    assert.equal(phone.project_tasks, true)
  }
  const before = async () => (await local.call('list')).data.filter(row => !row.ended).map(row => [row.id,row.pid])
  const terminals = await before()
  // Every schedule has a page. Its details keep Run now until someone opens them.
  const openPage = async () => {
    await show(title)
    await tapLabel(title)
    await show('Back to list', 'Run history')
  }
  await openPlace('Tasks')
  await tapLabel('Scheduled')
  await show('New task')
  assert(!snapshot('Pause') && !snapshot('Run now'))
  await grant(true)
  await openPage()
  await show('Next run', 'Pause', 'No runs yet.')
  assert(!snapshot('Edit') && !snapshot('Remove'), 'The phone did not make this schedule')
  capture('android-native-schedule-page.png')
  await tapLabel('Pause')
  await until(async () => !(await readJob()).enabled, 'schedule paused', 18)
  await show('Paused', 'Resume')
  await tapLabel('Resume')
  await until(async () => (await readJob()).enabled, 'schedule resumed', 18)
  await show('Pause')
  await tapLabel('Details')
  await show('Run now')
  await tapLabel('Run now')
  await show(`Run once now on ${nativeComputer}?`, 'Confirm run')
  await grant(false)
  await until(() => snapshot('Scheduled') && !snapshot('Confirm run') && !snapshot('Pause'), 'clear the open question on revocation', 32)
  assert.equal((await readJob()).version, schedule.version + 2)
  await grant(true)
  await show('New task')
  await openPage()
  if (!snapshot('Run now')) await tapLabel('Details')
  await tapLabel('Run now')
  await tapLabel('Confirm run')
  await until(async () => (await readJob()).latest?.state === 'finished', 'isolated scheduled CLI finishes', 22)
  await show('Run history', 'Ready')
  capture('android-native-schedule-history.png')
  await tapLabel('Back to list')
  const log = (await readdir(home)).filter(name => /^fixture-\d+\.txt$/.test(name))
  assert.equal(log.length,1,'Run now started one process')
  const trace = (await readFile(path.join(home,log[0]),'utf8')).trimEnd().split(/\r?\n/)
  assert.deepEqual(trace.slice(1),['CLAUDE_CONFIG_DIR','--print --output-format text',instructions])
  assert.equal((await readJob()).version, schedule.version + 3)
  await createSchedule({local, guest, root, folder: schedule.schedule.folder, nativeComputer, until, tapLabel, tapEditor, type, capture,
    labels, named, show, snapshot, readJob})
  assert.deepEqual(await before(), terminals, 'The foreground terminals were untouched')
  await grant(false)
  await until(() => snapshot('New task') && !snapshot('Pause'), 'the list without a schedule to change', 32)
  console.log('LDPlayer paused and resumed the exact job, closed a revoked question, ran the test CLI once and displayed only the run status and time.')
}

// Only the disposable host uses the non-networked CLI. Seed a disposable
// account with a recent usage record and check the actual launch receipt.
async function createSchedule({local,guest,root,folder,nativeComputer,until,tapLabel,tapEditor,type,capture,labels,named,show,snapshot,readJob}) {
  const {profile,home} = await seedScheduleProfile({local,root,folder})

  const control = async enabled => {
    const reply=await local.call('set_device_workspace',{device:guest,view:'schedule_creation',enabled})
    assert.equal(reply.result,'device_setup')
    const phone=reply.data.phones.find(row=>row.device===guest)
    assert.equal(phone.schedule_creation,enabled)
    assert.equal(phone.schedule_control,true)
  }
  // A sentence with a time is one schedule. Its words without the time name it
  // and go to the agent.
  const prompt='Summarize the remaining tests'
  const title=prompt
  const field='What should Geni do and when?'
  const sentence=async()=>{
    await show(field)
    await tapEditor(field)
    type(`${prompt} every weekday at 10 AM on ${nativeComputer}`)
    await until(()=>labels().some(row=>row.includes('class="android.widget.EditText"')&&row.includes(prompt)),'the sentence in the box',12)
    await tapLabel('Schedule task')
  }
  const jobs = async ()=>(await local.call('scheduled_jobs')).data
  const job = async ()=>(await jobs()).jobs.find(row=>row.schedule.title===title)
  await sentence()
  await show(`Schedule access is off on ${nativeComputer}. Check access on the managing computer.`)
  assert(!(await job()))
  capture('android-native-schedule-denied.png')
  await control(true)
  // The words stay in the box until the computer takes them. It first confirms
  // the allowance of the subscription.
  const saved=await until(async()=>{
    if(labels().some(row=>named(row,'Schedule task')&&row.includes('enabled="true"'))) await tapLabel('Schedule task')
    return job()
  },'the sentence saved as one phone job',90)
  capture('android-native-schedule-sentence.png')
  assert.deepEqual((await jobs()).phone_jobs,[saved.id])
  assert.equal(saved.enabled,true)
  assert.equal(saved.schedule.instructions,prompt)
  assert.equal(saved.schedule.profile,profile.data.id)
  assert.equal(saved.schedule.repeat,'weekdays')
  assert.equal(saved.schedule.time,'10:00')
  assert.equal(saved.schedule.timezone,(await jobs()).timezone)
  // Windows canonical paths may have the extended length prefix.
  assert.equal(path.toNamespacedPath(saved.schedule.folder),path.toNamespacedPath(folder))
  assert(saved.next_at> Date.now()/1000)
  await show(title)
  await tapLabel(title)
  await show('Back to list','Edit','Remove','Pause')
  if(!snapshot('Run now')) await tapLabel('Details')
  await tapLabel('Run now')
  await tapLabel('Confirm run')
  await until(async()=> (await job()).latest?.state==='finished','phone-created schedule launched once',22)
  const logs=async()=> (await readdir(home)).filter(name=>/^fixture-\d+\.txt$/.test(name))
  assert.equal((await logs()).length,1)
  const trace=(await readFile(path.join(home,(await logs())[0]),'utf8')).trimEnd().split(/\r?\n/)
  assert.deepEqual(trace.slice(1),['CODEX_HOME','exec --sandbox read-only --ephemeral -',prompt])
  if (process.env.TOGLE_NATIVE_TEST_ANDROID_MANAGE_JOB === '1') {
    await managePhoneJob({local,title,prompt,nativeComputer,logs,job,jobs,readJob,until,labels,named,show,snapshot,tapLabel,capture})
    await control(false)
    return
  }
  await control(false)
  const paused=await job()
  assert(!paused.enabled)
  assert((await readJob()).enabled)
  await until(()=>snapshot(title,'Resume')&&!snapshot('Edit')&&!snapshot('Remove'),'creation revoked, schedule controls intact',28)
  await tapLabel('Back to list')
  await control(true)
  const target={id:paused.id,version:paused.version}
  assert.equal((await local.call('set_schedule_enabled',{...target,enabled:true})).result,'error')
  assert.equal((await local.call('run_scheduled_job',target)).result,'error')
  assert.deepEqual(await job(),paused)
  assert.equal((await logs()).length,1)
  await control(false)
  console.log('LDPlayer scheduled a weekday task from one sentence on the selected computer. The CLI got the exact instructions once. Re-granting could not restart the paused job.')
}

export async function testScheduleShortcuts({local,guest,nativeComputer,ask,tapLabel,tapControl,tapEditor,type,until,labels,named,capture,reloadState}) {
  const jobs=async()=> (await local.call('scheduled_jobs')).data.jobs
  const sessions=async()=> (await local.call('list')).data.map(row=>[row.id,row.pid])
  const previous=await jobs()
  const active=await sessions()
  const grant=async(view,enabled)=>{
    const reply=await local.call('set_device_workspace',{device:guest,view,enabled})
    assert.equal(reply.result,'device_setup')
    assert.equal(reply.data.phones.find(phone=>phone.device===guest)[view],enabled)
  }
  const editor=async (text,caption)=>{
    await until(()=>{
      const nodes=labels()
      return nodes.some(row=>named(row,'Task name')) &&
        nodes.some(row=>row.includes('class="android.widget.EditText"')&&row.includes(text))
    },caption,40)
    assert(reloadState().includes('TogleDevReload=busy'),'Schedule draft blocks automatic reload')
  }
  const discard=async()=>{
    await tapLabel('Cancel')
    await tapLabel('Discard draft')
    await until(()=>labels().some(row=>named(row,'Scheduled')),'the Scheduled page')
  }
  await grant('schedule_control',true)
  await grant('schedule_creation',true)
  await ask('/schedule-agent Review QA milestones')
  await editor('Review QA milestones','the local schedule shortcut')
  capture('android-native-schedule-shortcut.png')
  await grant('schedule_creation',false)
  await until(()=>{
    const rows=labels()
    return rows.some(row=>row.includes('original computer or permission is unavailable')) &&
      rows.some(row=>row.includes('Review QA milestones')) && !rows.some(row=>named(row,'Review what the agent receives'))
  },'a revoked schedule stays local',38)
  await grant('schedule_creation',true)
  await tapLabel('Cancel')
  await tapLabel('Keep editing')
  await editor('Review QA milestones','review kept the original draft')
  await discard()
  // A time in the name of a new task makes it a schedule.
  await tapLabel('All')
  await tapLabel('New task')
  await tapEditor('Task name')
  const prompt='Check remaining tasks every weekday at 9 AM'
  type(prompt)
  await tapControl('Device',row=>row.includes('="Device: '))
  await tapLabel(nativeComputer)
  await until(()=>{
    const rows=labels()
    return rows.some(row=>row.includes('Scheduled run · ')&&row.includes(nativeComputer)) &&
      rows.some(row=>named(row,'Schedule')&&row.includes('enabled="true"')) && !rows.some(row=>named(row,'Create task'))
  },'the new task as a schedule on the computer',16)
  assert(reloadState().includes('TogleDevReload=busy'),'A new task blocks automatic reload')
  capture('android-native-schedule-options.png')
  await tapLabel('Cancel')
  await until(()=>!labels().some(row=>named(row,'Task name')),'the closed form',12)
  assert.deepEqual(await jobs(),previous)
  assert.deepEqual(await sessions(),active)
  await grant('schedule_creation',false)
  await grant('schedule_control',false)
  console.log('LDPlayer opened the correct schedule draft from Ask Geni and turned a new task with a time into a schedule. Revocation kept the draft private and Cancel preserved every job, session and shell.')
}

// Change only the phone's own schedule. Pausing on the computer while
// the form is visible invalidates its version and keeps the first result.
async function managePhoneJob({local,title,prompt,nativeComputer,logs,job,jobs,readJob,until,labels,named,show,snapshot,tapLabel,capture}) {
  const original = await job()
  const other = await readJob()
  const edit = async () => {
    await show('Edit','Remove')
    await tapLabel('Edit')
    await until(() => {
      const rows = labels()
      return rows.some(row => named(row,'Instructions')) &&
        rows.some(row => row.includes('class="android.widget.EditText"') && row.includes(prompt))
    }, 'instructions for the reviewed version of this job', 25)
    await tapLabel('+15 min')
  }
  await show('Run history','Ready')
  await tapLabel('Back to list')
  await show(other.schedule.title)
  await tapLabel(other.schedule.title)
  await show('Pause','Run history')
  assert(!snapshot('Edit') && !snapshot('Remove'), 'Only the computer changes its own jobs')
  await tapLabel('Back to list')
  await show(title)
  await tapLabel(title)
  await edit()
  capture('android-native-schedule-edit.png')
  const paused = await local.call('set_schedule_enabled',{id:original.id,version:original.version,enabled:false})
  assert.equal(paused.result,'scheduled_job')
  await until(() => {
    const rows = labels()
    return rows.some(row => row.includes('schedule or its permission changed')) &&
      rows.some(row=>row.includes(prompt)) && !rows.some(row => named(row,'Review what the agent receives'))
  },'a desktop change blocks the old mobile editor', 35)
  capture('android-native-schedule-conflict.png')
  await tapLabel('Cancel')
  await tapLabel('Discard draft')
  await show(title,'Resume')
  const prior = await job()
  assert.equal(prior.enabled,false)
  assert.equal(prior.version,original.version+1)
  assert.deepEqual(prior.latest,original.latest)
  await edit()
  await tapLabel('Review what the agent receives')
  await show('Review schedule','Save changes',title,prompt)
  await tapLabel('Save changes')
  const saved = await until(async () => {
    const latest = await job()
    return latest?.version === prior.version+1 && latest
  },'time updated once on the original schedule',24)
  assert.equal(saved.id,original.id)
  assert.equal(saved.enabled,false)
  assert.equal(saved.schedule.instructions,prompt)
  assert.equal(saved.schedule.profile,original.schedule.profile)
  assert.notEqual(saved.schedule.time,original.schedule.time)
  assert.deepEqual(saved.latest,original.latest)
  assert.deepEqual((await jobs()).phone_jobs,[saved.id])
  const confirm = async () => {
    await show('Remove')
    await tapLabel('Remove')
    await show('Remove schedule','Cancel','Remove this schedule and its history?',
      `Future runs stop. ${nativeComputer} keeps earlier results.`)
  }
  await confirm()
  await tapLabel('Cancel')
  await show('Edit','Remove')
  assert.deepEqual(await job(),saved)
  await confirm()
  capture('android-native-schedule-remove.png')
  await tapLabel('Remove schedule')
  await until(async () => !(await job()) && !snapshot(title),'confirmed removal of this phone job',24)
  const left = await jobs()
  assert.equal(left.past_jobs?.[saved.id],title)
  assert.deepEqual(left.history?.[saved.id].at(-1),original.latest)
  assert.deepEqual(await readJob(),other)
  assert.equal((await logs()).length,1)
  console.log('LDPlayer refused an outdated edit, moved its own paused job once, kept the prior report and removed only that job after confirmation.')
}
