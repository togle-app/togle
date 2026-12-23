// Keep this rehearsal on the disposable Windows host, the marked mobile
// fixture and a print-only CLI built from native/tests/terminal-agent.rs.
import assert from 'node:assert/strict'
import { readdir, readFile } from 'node:fs/promises'
import path from 'node:path'
import { seedScheduleProfile } from './schedule-chat.mjs'

export async function testAndroidSchedules({local, guest, root, home, schedule, until, tapLabel, tapEditor, type, capture, labels, named}) {
  const {title, instructions} = schedule.schedule
  const history = 'History for ' + title
  const options = 'Options for ' + title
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
  await tapLabel('Tasks')
  await tapLabel('Scheduled')
  await show(title)
  assert(!snapshot(history) && !snapshot(options))
  await grant(true)
  await show(history, options)
  await tapLabel(history)
  await show('Run history', 'No runs yet', 'Close history')
  await tapLabel('Close history')
  await tapLabel(options)
  await show('Run now', 'View history', 'Pause', 'Cancel')
  capture('android-native-schedule-menu.png')
  await tapLabel('Pause')
  await until(async () => !(await readJob()).enabled, 'schedule paused', 18)
  await show(options)
  await tapLabel(options)
  await show('Resume')
  await tapLabel('Resume')
  await until(async () => (await readJob()).enabled, 'schedule resumed', 18)
  await show(options)
  await tapLabel(options)
  await show('Run now')
  await grant(false)
  await until(() => snapshot(title) && !snapshot('Run now') && !snapshot(options), 'clear open menu on revocation', 32)
  assert.equal((await readJob()).version, schedule.version + 2)
  await grant(true)
  await show(options)
  await tapLabel(options)
  await tapLabel('Run now')
  await until(async () => (await readJob()).latest?.state === 'finished', 'isolated scheduled CLI finishes', 22)
  await show(options)
  await tapLabel(options)
  await tapLabel('View history')
  await show('Run history', 'Finished', 'Close history')
  capture('android-native-schedule-history.png')
  await tapLabel('Close history')
  const log = (await readdir(home)).filter(name => /^fixture-\d+\.txt$/.test(name))
  assert.equal(log.length,1,'Run now started one process')
  const trace = (await readFile(path.join(home,log[0]),'utf8')).trimEnd().split(/\r?\n/)
  assert.deepEqual(trace.slice(1),['CLAUDE_CONFIG_DIR','--print --output-format text',instructions])
  assert.equal((await readJob()).version, schedule.version + 3)
  await createSchedule({local, guest, root, folder: schedule.schedule.folder, until, tapLabel, tapEditor, type, capture,
    labels, named, show, snapshot, readJob})
  assert.deepEqual(await before(), terminals, 'The foreground terminals were untouched')
  await grant(false)
  await show(title)
  assert(!snapshot(options))
  console.log('LDPlayer paused and resumed the exact job, closed a revoked menu, ran the test CLI once and displayed only the run status and time.')
}

// Only the disposable host uses the non-networked CLI. Seed a disposable
// account with a recent usage record and check the actual launch receipt.
async function createSchedule({local,guest,root,folder,until,tapLabel,tapEditor,type,capture,labels,named,show,snapshot,readJob}) {
  const {profile,home} = await seedScheduleProfile({local,root,folder})

  const control = async enabled => {
    const reply=await local.call('set_device_workspace',{device:guest,view:'schedule_creation',enabled})
    assert.equal(reply.result,'device_setup')
    const phone=reply.data.phones.find(row=>row.device===guest)
    assert.equal(phone.schedule_creation,enabled)
    assert.equal(phone.schedule_control,true)
  }
  assert(!snapshot('Schedule a task'))
  await control(true)
  await show('Schedule a task')
  await tapLabel('Schedule a task')
  await show('Schedule a job','Task title','Task instructions')
  capture('android-native-schedule-form.png')
  const title='Review open items'
  const prompt='Summarize the remaining tests'
  const choose=async (label,hint)=>{
    const rows=labels()
    const match=rows.find(r=>r.includes('class="android.widget.EditText"')&&(named(r,label)||named(r,hint)))
    assert(match,'Missing '+label+' in '+JSON.stringify(rows.filter(r=>r.includes('EditText')).map(r=>r.match(/(?:text|content-desc)="[^"]+"/g))))
    await tapEditor(named(match,label)?label:hint)
  }
  await choose('Task title','Visible in shared Tasks')
  type(title)
  await choose('Task instructions','Describe the work and the result you need')
  type(prompt)
  const pick='Project planner · Codex'
  if(snapshot('Choose an agent')){
    await tapLabel('Choose an agent')
    await until(()=>labels().some(row=>named(row,pick)&&row.includes('enabled="true"')&&row.includes('clickable="true"')),
      'available confirmed subscription',90)
    await tapLabel(pick)
  }
  await show('Today','Tomorrow','+15 min','Weekdays')
  await tapLabel('Tomorrow')
  await tapLabel('+15 min')
  await tapLabel('Weekdays')
  capture('android-native-schedule-filled.png')
  await tapLabel('Review what the agent receives')
  await show('Review schedule',title,prompt,'Schedule job')
  capture('android-native-schedule-review.png')
  await tapLabel('Schedule job')
  const jobs = async ()=>(await local.call('scheduled_jobs')).data
  const job = async ()=>(await jobs()).jobs.find(row=>row.schedule.title===title)
  const saved=await until(job,'reviewed phone job',24)
  assert.deepEqual((await jobs()).phone_jobs,[saved.id])
  assert.equal(saved.enabled,true)
  assert.equal(saved.schedule.instructions,prompt)
  assert.equal(saved.schedule.profile,profile.data.id)
  assert.equal(saved.schedule.repeat,'weekdays')
  assert.equal(saved.schedule.timezone,(await jobs()).timezone)
  // Windows canonical paths may have the extended length prefix.
  assert.equal(path.toNamespacedPath(saved.schedule.folder),path.toNamespacedPath(folder))
  assert(saved.next_at> Date.now()/1000)
  await show('Options for '+title)
  assert(!snapshot(prompt))
  await tapLabel('Options for '+title)
  await tapLabel('Run now')
  await until(async()=> (await job()).latest?.state==='finished','phone-created schedule launched once',22)
  const logs=async()=> (await readdir(home)).filter(name=>/^fixture-\d+\.txt$/.test(name))
  assert.equal((await logs()).length,1)
  const trace=(await readFile(path.join(home,(await logs())[0]),'utf8')).trimEnd().split(/\r?\n/)
  assert.deepEqual(trace.slice(1),['CODEX_HOME','exec --sandbox read-only --ephemeral -',prompt])
  if (process.env.TOGLE_NATIVE_TEST_ANDROID_MANAGE_JOB === '1') {
    await managePhoneJob({local,title,prompt,logs,job,jobs,readJob,until,labels,named,show,snapshot,tapLabel,capture})
    await control(false)
    return
  }
  await control(false)
  const paused=await job()
  assert(!paused.enabled)
  assert((await readJob()).enabled)
  await until(()=>snapshot('Options for '+title)&&!snapshot('Schedule a task'),'creation revoked, schedule controls intact',28)
  await control(true)
  const target={id:paused.id,version:paused.version}
  assert.equal((await local.call('set_schedule_enabled',{...target,enabled:true})).result,'error')
  assert.equal((await local.call('run_scheduled_job',target)).result,'error')
  assert.deepEqual(await job(),paused)
  assert.equal((await logs()).length,1)
  await control(false)
  console.log('LDPlayer reviewed and scheduled a weekday task on the selected computer. The CLI got the exact instructions once. Re-granting could not restart the paused job.')
}

export async function testScheduleShortcuts({local,guest,ask,tapLabel,tapEditor,type,until,labels,named,capture,reloadState}) {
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
      return nodes.some(row=>named(row,'Schedule a job')) &&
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
  await tapLabel('All')
  await tapEditor('Add a task')
  const prompt='Check remaining tasks'
  type(prompt)
  await tapLabel('Task options')
  await tapLabel('Schedule a task')
  await editor(prompt,'the original task in the schedule')
  capture('android-native-schedule-options.png')
  await discard()
  await tapLabel('All')
  await until(()=>labels().some(row=>row.includes('class="android.widget.EditText"')&&row.includes(prompt)),'the original task was kept')
  assert.deepEqual(await jobs(),previous)
  assert.deepEqual(await sessions(),active)
  await grant('schedule_creation',false)
  await grant('schedule_control',false)
  console.log('LDPlayer opened the correct schedule draft from Ask Geni and task options. Revocation kept the draft private and Cancel preserved every job, session, shell and the original task.')
}

// Reopen only the phone's own report. Pausing on the computer while
// the sheet is visible invalidates its version and keeps the first result.
async function managePhoneJob({local,title,prompt,logs,job,jobs,readJob,until,labels,named,show,snapshot,tapLabel,capture}) {
  const menu = 'Options for ' + title
  const original = await job()
  const other = await readJob()
  const edit = async () => {
    await tapLabel(menu)
    await show('Edit schedule','Remove schedule')
    assert(!snapshot(prompt))
    await tapLabel('Edit schedule')
    await until(() => {
      const rows = labels()
      return rows.some(row => named(row,'Task instructions')) &&
        rows.some(row => row.includes('class="android.widget.EditText"') && row.includes(prompt))
    }, 'instructions for the reviewed version of this job', 25)
    await tapLabel('+15 min')
  }
  await tapLabel('History for ' + title)
  await show('Run history','Finished','Close history')
  await tapLabel('Close history')
  await until(()=>snapshot(menu)&&!snapshot('Close history'),'the completed run in Scheduled')
  await tapLabel('Options for ' + other.schedule.title)
  await show('View history','Run now')
  assert(!snapshot('Edit schedule') && !snapshot('Remove schedule'), 'Desktop jobs stay private')
  await tapLabel('Cancel')
  await until(()=>snapshot(menu)&&!snapshot('Run now'),'the original menu closed')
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
  await show(menu)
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
  await show(menu)
  const confirm = async () => {
    await tapLabel(menu)
    await tapLabel('Remove schedule')
    await show('Confirm removal','Cancel','Remove this schedule?')
  }
  await confirm()
  await tapLabel('Cancel')
  await show(menu)
  assert.deepEqual(await job(),saved)
  await confirm()
  capture('android-native-schedule-remove.png')
  await tapLabel('Confirm removal')
  await until(async () => !(await job()) && !snapshot(menu),'confirmed removal of this phone job',24)
  const left = await jobs()
  assert.equal(left.past_jobs?.[saved.id],title)
  assert.deepEqual(left.history?.[saved.id].at(-1),original.latest)
  assert.deepEqual(await readJob(),other)
  assert.equal((await logs()).length,1)
  console.log('LDPlayer refused an outdated edit, moved its own paused job once, kept the prior report and removed only that job after confirmation.')
}
