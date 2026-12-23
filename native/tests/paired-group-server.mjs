// Use real Native hosts and a disposable Android app, with a synthetic
// local AI provider on the VPS. All fixture grants start off.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'
import { mailboxFixture } from './paired-services.mjs'
import { seedScheduleProfile } from './schedule-chat.mjs'
import { verifyVpsAssistant } from './vps-assistant.mjs'

export function vpsGroupWorkspace(folder,privateFolder) {
  const at=Math.trunc(Date.now()/1000)
  const start=at+1800
  const schedule={title:'VPS calendar',instructions:'Check the fixture calendar',profile:'codex',folder,
    first_day:new Date(at*1000).toISOString().slice(0,10),time:'09:00',timezone:'UTC',repeat:'daily',service:'calendar'}
  const event={remote:'fixture-event',title:'VPS standup',start,end:start+900}
  const jobs=[{id:1,version:1,schedule,enabled:false,next_at:null,latest:null}]
  const meeting={id:1,version:1,title:event.title,starts_at:start,calendar:{job:1,event:event.remote},sources:[],
    preparation:'Brief from the VPS.',share_preparation:true,preparation_job:null}
  const reports={1:{job:1,updated_at:at,rows:{kind:'calendar',events:[event],complete:true}}}
  const workspace={format:1,next_task:0,tasks:[],next_job:1,jobs,reports,next_meeting:1,meetings:[meeting]}
  mailboxFixture(workspace,folder,privateFolder,'Server')
  return workspace
}

// A dump may be empty while Android switches surfaces. Compare related
// controls in one frame and require a positive signal on negative checks.
function visible(app) {
  const rows=app.labels()
  return {
    has: label=>rows.some(row=>app.named(row,label)),
    actionable: label=>rows.some(row=>app.named(row,label)&&row.includes('clickable="true"')&&row.includes('enabled="true"')),
    includes: text=>rows.some(row=>row.includes(text)),
    event: name=>rows.find(row=>row.includes('="'+name+', ')),
  }
}

// Read and update the isolated server through the same private review as
// the managing window. A changed group or a stale receipt must fail closed.
async function serverAccess(owner,reviewAccess,scope,device) {
  const setup=(await owner.call('device_setup')).data
  const recipient=setup.server_recipients.find(r=>r.device===device)
  assert(recipient && recipient.binding && recipient.binding!==device)
  const target={scope, recipient:recipient.binding}
  const inspect=()=>reviewAccess(target)
  const change=(review,allow)=>reviewAccess({...target,change:{review:review.review,allow}})
  const replace=async allow=>{
    const previous=await inspect()
    const saved=await change(previous,allow)
    assert.deepEqual(saved.allow,allow)
    assert.notEqual(saved.review,previous.review)
    return saved
  }
  return {target,inspect,change,replace}
}

export async function verifyServerGroup({owner,server,app,info,device,manager,pairPhone,until,goalModel,root,share,serverFolder,reviewAccess,reviewAssistant}){
  const grant=async (host,device,view,enabled=true)=>{
    const result=await host.call('set_device_workspace',{device,view,enabled})
    assert.equal(result.result,'device_setup',result.result==='error'?result.data:view)
  }
  const setup=(await owner.call('device_setup')).data.hosts.find(p=>p.device===device)
  assert(setup.server && setup.project_task_scope)
  assert.equal((await owner.call('set_device_workspace',{device,view:'inbox',enabled:true})).result,'error')
  assert.equal((await server.call('start_paired_project_tasks',{device:manager})).result,'error')
  const read=async page=>{
    const ticket=await owner.call('start_paired_service',{device,scope:setup.project_task_scope,request:{operation:'list',data:page}})
    assert.equal(ticket.result,'device_read_ticket')
    const response=await until(async()=>{
      const answer=await owner.call('device_read',{ticket:ticket.data})
      return answer.result!=='device_read_pending'&&answer
    },'the desktop receives the server report',25)
    assert.equal(response.result,'paired_service',response.result==='error'?response.data:page)
    assert.equal(response.data.device,device)
    return response.data.response.data.report
  }
  assert.equal(await read('inbox'),null)
  const access = await serverAccess(owner,reviewAccess,setup.project_task_scope,manager)
  assert.equal(await reviewAccess({...access.target,scope:'a-different-pairing'}),'unavailable')
  assert.equal(await reviewAccess({...access.target,recipient:'unknown'}),'unavailable')
  const initial=await access.inspect()
  assert.deepEqual(initial.allow,[])
  assert.equal(await access.change(initial,['inbox_agents']),'unavailable')
  assert.equal(await access.change(initial,['github_agents']),'unavailable')
  const shared=await access.replace(['inbox','calendar'])
  assert.equal(await access.change(initial,['tasks']),'unavailable')
  assert.deepEqual((await access.inspect()).allow,shared.allow)
  console.log('VPS sharing matched the manager, rejected a different pairing, stale reviews and missing dependencies, and applied a single review without chat or terminal grants.')
  const items=(await read('inbox')).data.items
  assert.equal(items.length,1)
  assert.equal(items[0].title,'Server project update')
  assert(!items[0].access)
  assert.equal((await read('meetings')).data.items[0].preparation,'Brief from the VPS.')
  console.log('Windows read only authorized VPS mail and meetings. The server could not read the computer.')
  await access.replace(['inbox','inbox_agents','calendar'])
  const check={service:'email'}
  const ready=async (get,label)=>until(async()=>{
    const answer=await get()
    assert.equal(answer.result,'options',label+' reported '+answer.result)
    const candidate=answer.data.choices.find(c=>c.name==='Server reports · Codex')
    if(answer.data.reading) return false
    assert(candidate,label+' missing the server profile')
    assert.equal(candidate.state,'available',label+' server profile state')
    assert(candidate.ready,label+' remaining '+candidate.remaining)
    assert.equal(candidate.remaining,53,label+' used a fresh read of both windows')
    return true
  },label+' profile ready',25)
  await ready(async()=>{
    const reply=await server.call('service_agent',{folder:serverFolder,request:check})
    assert.equal(reply.result,'service_agent')
    return reply.data
  },'Local server')
  const remoteOptions=async data=>{
    const request={operation:'agent',data}
    const ticket=await owner.call('start_paired_service',{device,scope:setup.project_task_scope,request})
    assert.equal(ticket.result,'device_read_ticket')
    const result=await until(async()=>{
      const answer=await owner.call('device_read',{ticket:ticket.data})
      return answer.result!=='device_read_pending'&&answer
    },'the paired service review',25)
    assert.equal(result.result,'paired_service')
    return result.data.response.data
  }
  await ready(()=>remoteOptions(check),'Paired server')
  const github={service:'github'}
  assert.equal((await remoteOptions(github)).result,'denied')
  await access.replace(['inbox','inbox_agents','github_agents','calendar'])
  await ready(()=>remoteOptions(github),'Paired GitHub')
  await access.replace(['inbox','inbox_agents','calendar'])
  assert.equal((await remoteOptions(github)).result,'denied')
  await grant(server,manager,'inbox_agents',false)
  console.log('The VPS offered the same eligible worker locally and to the Windows reviewer.')
  if(app){
    const phone = await pairPhone()
    await until(async ()=>(await info()).phones.find(p=>p.device===phone),'VPS learns the phone')
    const phoneAccess = await serverAccess(owner,reviewAccess,setup.project_task_scope,phone)
    const permit=await verifyVpsAssistant({server,info,phone,computer:access.target,
      target:phoneAccess.target,review:reviewAssistant})
    const phoneReview=await phoneAccess.inspect()
    assert.deepEqual(phoneReview.allow,[])
    assert.equal(await access.change(phoneReview,['tasks']),'unavailable')
    await phoneAccess.replace(['inbox','calendar'])
    await grant(owner,phone,'inbox')
    await grant(owner,phone,'calendar')
    await grant(server,phone,'inbox_chat')
    await permit(true)
    const {seeLabel,tapLabel,tapTab,tapEditor,type,capture}=app
    const both=()=>{
      const screen=visible(app)
      return screen.has('Work project update') && screen.has('Server project update') ? screen : null
    }
    const header='Geni runs on Fixture VPS, VPS · Codex · ChatGPT account, change Geni host'
    let paired=false
    try{
      await tapTab('Ask Geni')
      paired=true
      await until(()=>seeLabel(header)&&seeLabel('Ask Geni a question'),'Geni on the VPS with the host name visible',35)
      capture('android-native-vps-geni.png')
      await tapEditor('Ask Geni a question')
      type('/inbox')
      await until(()=>seeLabel('/inbox'),'the VPS Inbox shortcut')
      await tapLabel('Send to Geni')
      const inbox=await until(both,'the VPS model opens one Inbox on the phone',45)
      assert(!inbox.includes('Outside shared project') && !inbox.includes('private reply'))
      assert(inbox.has('Urgent') && inbox.has('Updates'))
      assert(!inbox.actionable('Work project update'),'a summary cannot open a private conversation')
      assert(inbox.actionable('Server project update'),'the shared thread opens from the update row')
      capture('android-native-multi-inbox.png')
      await tapLabel('Check status · 2')
      await until(()=>{
        const screen=visible(app)
        return screen.has('Background checks') && screen.includes('Last update ·') &&
          screen.includes('Fixture VPS') && screen.includes('Native fixture manager')
      },'the two published mail checks from the correct computers',24)
      capture('android-native-inbox-checks.png')
      await tapLabel('Close')
      await until(both,'dismiss status without launching anything',20)
      await tapLabel('Server project update')
      const thread=await until(()=>{
        const screen=visible(app)
        return screen.has('Server private reply')&&screen.has('Mark handled')&&screen
      },'the VPS update thread',22)
      assert(!thread.has('Work private reply'))
      capture('android-native-vps-thread.png')
      await tapLabel('Mark handled')
      await until(async()=>both()?.has('Handled')&&(await read('inbox')).data.items[0].handled,
        'the phone and desktop both see the one handled update',25)
      assert.equal((await owner.call('inbox_unread')).data,2,'both local fixture messages are intact')
      await tapTab('Meetings')
      const agenda=await until(()=>{
        const screen=visible(app)
        return screen.event('Fixture planning')&&screen.event('VPS standup')&&screen
      },'the group agenda from Windows and TSOL',35)
      const top = name => Number(agenda.event(name).match(/bounds="\[\d+,(\d+)\]/)[1])
      assert(top('VPS standup')<top('Fixture planning'))
      const time=screen=>screen.event('VPS standup')?.match(/\b\d{1,2}:\d{2} [AP]M\b/)?.[0]
      assert(time(agenda),'the requested VPS meeting has a visible local time')
      capture('android-native-multi-calendar.png')
      await tapLabel('Check status · 2')
      await until(()=>{
        const screen=visible(app)
        return screen.has('Background checks')&&screen.includes('Recurring checks off')
      },'both inactive calendars without starting a check',22)
      capture('android-native-calendar-checks.png')
      await tapLabel('Close')
      await app.openMeeting()
      const brief=await until(()=>{
        const screen=visible(app)
        return screen.has('Review the fixture agenda.')&&screen
      },'the desktop brief from the correct calendar')
      assert(!brief.has('Brief from the VPS.')&&!brief.has('Start recording'))
      await grant(owner,phone,'calendar',false)
      const remaining=await until(()=>{
        const screen=visible(app)
        return !screen.has('Review the fixture agenda.')&&!screen.event('Fixture planning')&&screen.event('VPS standup')&&screen
      },'one host revoked while the other calendar remains',35)
      assert.equal(time(remaining),time(agenda),'the remaining meeting stays on the phone clock')
      capture('android-native-multi-calendar-revoked.png')
      await tapTab('Ask Geni')
      await until(()=>seeLabel(header)&&seeLabel('AI checked your request.'),'the VPS model turn retained in Geni',25)
      await permit(false)
      await until(()=>{
        const screen=visible(app)
        return screen.has('Geni host · Fixture VPS, VPS, change Geni host') &&
          screen.includes('Ask Geni on this VPS') &&
          !screen.has('Ask Geni a question')&&!screen.has('AI checked your request.')
      },'Geni access removed without switching hosts',30)
      capture('android-native-vps-geni-revoked.png')
      console.log('LDPlayer requested Geni on TSOL and merged Windows and VPS mail and dates. One remote update changed, one calendar was withdrawn and revoking Geni cleared the reply.')
      if(goalModel){
        const fixture={owner,server,phone,app,root,share,grant,read,until,phoneAccess}
        await preferServer(fixture)
        await scheduleOnServer({...fixture,manager,device,scope:setup.project_task_scope})
        await draftBetweenHosts({...fixture,permit})
      }
    }catch(error){if(paired)capture('android-native-vps-group-missed.png');throw error}
  }
  await grant(server,manager,'inbox',false)
  await grant(server,manager,'calendar',false)
  assert.equal(await read('inbox'),null)
}

// Choosing another available host must not submit the old editor. Exercise
// both decisions with the real clients and check both model call counts.
async function draftBetweenHosts({app,until,permit,root}) {
  const {seeLabel,seeSummary,tapLabel,tapEditor,type,capture}=app
  const desktop='Geni runs on Native fixture manager, Computer · Codex · ChatGPT account, change Geni host'
  const server='Geni runs on Fixture VPS, VPS · Codex · ChatGPT account, change Geni host'
  const draft='UnsentTestQuestion'
  await permit(true)
  await tapEditor('Ask Geni a question')
  type(draft)
  await until(()=>seeSummary(draft),'the private unsent phone question')
  const review=async ()=>{
    await tapLabel(desktop)
    await tapLabel('Fixture VPS')
    const sheet=await until(()=>{
      const screen=visible(app)
      return screen.has('Switch Geni to Fixture VPS?')&&screen.has('Keep my draft')&&screen
    },'a review before changing the host')
    assert(!sheet.includes(draft))
  }
  await review()
  capture('android-native-vps-switch-review.png')
  await tapLabel('Keep my draft')
  await until(()=>seeLabel(desktop)&&seeSummary(draft),'the private draft restored only on the chosen host',30)
  await review()
  await tapLabel('Discard draft and switch')
  const empty=async (header,description)=>{
    const composer=await until(()=>{
      const screen=visible(app)
      return screen.has(header)&&screen.has('Ask Geni a question')&&screen
    },description,30)
    assert(!composer.includes(draft))
  }
  await empty(server,'the selected server with an empty composer')
  await tapLabel(server)
  await tapLabel('Native fixture manager')
  await empty(desktop,'an explicit switch back to Windows')
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,2)
  await permit(false)
  console.log('LDPlayer kept a draft on the original Geni, discarded only on confirmation, and never sent the draft to either model.')
}

// The model and the service job can have different destinations. Both hosts
// have spare allowance and a usable profile. No CLI credentials are shared.
async function preferServer({owner,server,phone,app,root,share,grant,read,until,phoneAccess}){
  const {seeLabel,seeSummary,tapLabel,tapEditor,type,capture}=app
  const {profile}=await seedScheduleProfile({local:owner,root,folder:share,name:'Windows reports'})
  await grant(owner,phone,'inbox_agents')
  await phoneAccess.replace(['inbox','inbox_agents','calendar'])
  assert.equal((await owner.call('use_geni_profile',{profile:profile.data.id})).result,'geni_connection')
  assert.equal((await owner.call('set_device_geni',{device:phone,enabled:true})).result,'device_setup')
  const jobs=async host=>(await host.call('scheduled_jobs')).data.jobs.filter(job=>job.schedule.service==='email')
  const before=await jobs(owner)
  const existing=(await jobs(server)).length
  await tapLabel('Geni host · Fixture VPS, VPS, change Geni host')
  await tapLabel('Native fixture manager')
  const header='Geni runs on Native fixture manager, Computer · Codex · ChatGPT account, change Geni host'
  await until(()=>seeLabel(header)&&seeLabel('Ask Geni a question'),'the phone switches explicitly to the Windows Geni',30)
  assert(!seeLabel('AI checked your request.'))
  await tapEditor('Ask Geni a question')
  type('Set up email')
  await until(()=>seeLabel('Set up email'),'the plain language service request')
  await tapLabel('Send to Geni')
  await until(()=>seeLabel('Check now and schedule')&&seeSummary('Run on Fixture VPS'),'recommended background agent on the separate server',50)
  assert(seeLabel(header)&&seeSummary('Server reports')&&seeSummary('Recommended · VPS'))
  assert(seeSummary('Only the check runs on Fixture VPS'))
  assert.equal((await jobs(server)).length,existing)
  capture('android-native-vps-service-review.png')
  await tapLabel('Check now and schedule')
  await until(()=>seeLabel('Pause checks'),'the VPS confirmed and scheduled the first successful check',50)
  assert(seeLabel(header)&&seeSummary('Run on Fixture VPS'))
  capture('android-native-vps-service-enabled.png')
  const remote=await jobs(server)
  assert.equal(remote.length,existing+1)
  const report=remote.find(job=>job.schedule.profile==='profile-1')
  assert(report?.enabled&&!report.latest.session&&report.latest.state==='finished')
  assert.deepEqual(await jobs(owner),before)
  const rows=(await read('inbox')).data.items.map(item=>item.title)
  assert(rows.includes('Server project update')&&rows.includes('Grouped service update'))
  await phoneAccess.replace(['inbox','calendar'])
  await until(async()=>!(await jobs(server)).find(j=>j.id===report.id).enabled,'grant removal pauses the VPS job')
  await until(()=>!seeLabel('Pause checks')&&seeSummary('permission changed'),'the selected connection was revoked',45)
  assert(seeLabel(header))
  await tapLabel('Back to Geni')
  await until(()=>seeLabel('Ask Geni a question'),'Windows Geni stays ready independently')
  await grant(owner,phone,'inbox_agents',false)
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,1)
  await assert.rejects(readFile(path.join(root,'service-checks.jsonl')), {code:'ENOENT'})
  console.log('Windows Geni stayed selected on LDPlayer. With two eligible hosts only the reviewed VPS ran the check. Windows received its report and the revoked job paused.')
}

// Geni answers on the desktop. The phone sends a new reviewed request
// directly to the VPS. A second reviewer cannot fetch its private draft.
async function scheduleOnServer({owner,server,phone,app,root,grant,until,manager,device,scope,phoneAccess}){
  const {seeLabel,seeSummary,tapLabel,tapEditor,type,capture,labels,named,tapTab}=app
  const jobs=async host=>(await host.call('scheduled_jobs')).data
  const before=await jobs(owner)
  const start=await jobs(server)
  const hour=(Number(new Intl.DateTimeFormat('en-GB',{timeZone:start.timezone,hour:'2-digit',hourCycle:'h23'}).format(new Date()))+5)%24
  const time=String(hour).padStart(2,'0')+':25'
  const displayed=(hour%12||12)+':25 '+(hour>=12?'PM':'AM')
  const title='Review release builds'
  const prompt=title+' every weekday at '+time
  const job=async()=>(await jobs(server)).jobs.find(j=>j.schedule.title===title)
  const grantJobs=async (host,client)=>{
    for(const view of ['tasks','schedule_control','schedule_creation'])await grant(host,client,view)
  }
  await grantJobs(owner,phone)
  await phoneAccess.replace(['inbox','calendar','tasks','schedule_control','schedule_creation'])
  await grantJobs(server,manager)
  await tapEditor('Ask Geni a question')
  type(prompt)
  await until(()=>seeLabel(prompt),'the requested weekday and time')
  await tapLabel('Send to Geni')
  const target='Fixture VPS · shared'
  const menu='Options for '+title
  await until(()=>{
    const rows=labels()
    const first=rows.findIndex(row=>named(row,target))
    return first>=0 && rows.some(row=>row.includes('Recommended · VPS')) &&
      rows.findIndex(row=>row.includes('Native fixture manager · '))>first
  },'the authorized server offered first, before Windows',70)
  capture('android-native-vps-schedule-choices.png')
  await tapLabel(target)
  await until(()=>seeLabel('Schedule a job') && seeSummary('Run on Fixture VPS') && seeSummary(title) && seeSummary(time),'the server’s prefilled time and requested instructions',30)
  if(seeLabel('Choose an agent')){
    await tapLabel('Choose an agent')
    await tapLabel('Server tasks · Codex')
  }
  await until(()=>seeSummary('53% left'),'the fresh allowance for the VPS scheduling worker',35)
  capture('android-native-vps-schedule-form.png')
  await tapLabel('Review what the agent receives')
  await until(()=>seeLabel('Schedule job')&&seeSummary('Schedule on Fixture VPS')&&seeSummary('Weekdays at '+displayed)&&seeSummary(start.timezone),'review on the correct server clock',24)
  assert(seeSummary('Geni runs on Native fixture manager'))
  assert(!await job())
  capture('android-native-vps-schedule-review.png')
  await tapLabel('Schedule job')
  const saved=await until(job,'a schedule saved only on the server',40)
  assert.equal(saved.schedule.profile,'profile-93')
  assert.equal(saved.schedule.time,time)
  assert.equal(saved.schedule.repeat,'weekdays')
  assert.equal(saved.schedule.instructions,title)
  assert.equal(saved.schedule.timezone,start.timezone)
  assert(saved.enabled && saved.next_at>Date.now()/1000)
  assert.equal((await jobs(server)).jobs.length,start.jobs.length+1)
  assert.deepEqual((await jobs(owner)).jobs,before.jobs)
  await until(()=>seeLabel(menu),'the remote schedule listed on the phone',45)
  capture('android-native-vps-schedule-list.png')
  const ticket=await owner.call('start_paired_service',{device,scope,request:{operation:'schedule',data:{action:'list'}}})
  assert.equal(ticket.result,'device_read_ticket')
  const report=await until(async()=>{
    const answer=await owner.call('device_read',{ticket:ticket.data})
    return answer.result!=='device_read_pending'&&answer
  },'the paired desktop schedule list',25)
  assert.equal(report.result,'paired_service')
  const feed=report.data.response.data.data
  assert(feed.scheduled.some(row=>row.title===title && row.details.target.id===saved.id))
  assert(!feed.schedule_setup.managed?.some(row=>row.id===saved.id))
  assert(!JSON.stringify(feed).includes('"instructions"'))
  await phoneAccess.replace(['inbox','calendar','tasks','schedule_control'])
  await until(async()=>!(await job()).enabled,'revoking the phone grant pauses the server schedule')
  await tapTab('Ask Geni')
  await until(()=>seeSummary('Geni runs on Native fixture manager')&&seeLabel('Ask Geni a question'),'the Geni host remained unchanged',35)
  assert(!seeSummary('Schedule on Native fixture manager'))
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,2)
  for(const host of [owner,server])await grant(host,phone,'tasks',false)
  await grant(server,manager,'tasks',false)
  console.log('LDPlayer kept Windows Geni, selected the recommended VPS, preserved weekday timing, saved exactly one job there, separated the author from the Windows reviewer and paused on revocation.')
}
