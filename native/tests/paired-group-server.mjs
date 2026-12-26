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
    composer: host=>rows.some(composer(app,host)),
    includes: text=>rows.some(row=>row.includes(text)),
    // A capital heading keeps its own words.
    heading: text=>rows.some(row=>row.toLowerCase().includes('="'+text.toLowerCase()+'"')),
    // One row says who wrote, the subject and what this phone may read.
    letter: title=>rows.find(row=>row.includes(title)&&row.includes('clickable="true"')),
    event: name=>rows.find(row=>row.includes('="'+name+' · ')),
  }
}

const windows='Native fixture manager'
const vps='Fixture VPS'
const answers=host=>'Geni computer: '+host
const composer=(app,host)=>row=>row.includes('class="android.widget.EditText"')&&app.named(row,'Ask on '+host+'…')

// Asks Geni on the computer that the phone has chosen.
async function ask(app,until,host,words) {
  await app.openGeni()
  await until(()=>visible(app).composer(host),'the composer for '+host,35)
  await app.tapControl('Ask on '+host,composer(app,host),false)
  app.type(words)
  await until(()=>app.seeLabel(words),'the words for Geni on '+host)
  await app.tapLabel('Send to Geni')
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
    const {seeLabel,tapLabel,tapControl,openPlace,openGeni,capture}=app
    const both=()=>{
      const screen=visible(app)
      return screen.letter('Work project update') && screen.letter('Server project update') ? screen : null
    }
    const letter=title=>tapControl(title,row=>row.includes(title))
    const header=answers(vps)
    const model=()=>app.labels().some(row=>/="AI (?:report|checked)/.test(row))
    // The page of a source has the same name as the button that opens it.
    const checks=()=>visible(app).includes('Select a source to review its latest update and check schedule.')
    let paired=false
    try{
      await openGeni()
      paired=true
      await until(()=>seeLabel(header)&&visible(app).composer(vps),'Geni on the VPS with the host name visible',35)
      capture('android-native-vps-geni.png')
      await ask(app,until,vps,'Which model are you using?')
      await until(model,'the VPS model answers the phone',45)
      // The phone opens a page without a model.
      await ask(app,until,vps,'/inbox')
      const inbox=await until(both,'one Inbox of both computers on the phone',45)
      assert(!inbox.includes('Outside shared project') && !inbox.includes('private reply'))
      assert(inbox.heading('Your turn') && inbox.heading('Worth knowing'))
      assert(inbox.letter('Work project update').includes('Summary only'),'a summary cannot open a private conversation')
      assert(!inbox.letter('Server project update').includes('Summary only'),'the shared thread opens from its row')
      capture('android-native-multi-inbox.png')
      await tapLabel('Check status')
      await until(()=>{
        const screen=visible(app)
        return checks() && screen.includes(vps+' Email check status.') && screen.includes(windows+' Email check status.')
      },'the two published mail checks from the correct computers',24)
      capture('android-native-inbox-checks.png')
      await tapLabel('Close dialog')
      await until(()=>!checks()&&both(),'dismiss status without launching anything',20)
      await letter('Server project update')
      const thread=await until(()=>{
        const screen=visible(app)
        return screen.has('Back to list')&&screen.has('Mark handled')&&screen
      },'the VPS update thread',22)
      assert(!thread.includes('Work private reply'))
      capture('android-native-vps-thread.png')
      await tapLabel('Mark handled')
      await until(async()=>(await read('inbox')).data.items[0].handled,'the VPS keeps the mark',25)
      await until(()=>{
        const screen=visible(app)
        return screen.letter('Work project update')&&!screen.letter('Server project update')
      },'the handled update leaves Priority',25)
      await tapLabel('Handled')
      await until(()=>{
        const screen=visible(app)
        return screen.letter('Server project update')&&!screen.letter('Work project update')
      },'the phone and desktop both see the one handled update',25)
      await tapLabel('Priority')
      assert.equal((await owner.call('inbox_unread')).data,2,'both local fixture messages are intact')
      await openPlace('Calendar')
      const agenda=await until(()=>{
        const screen=visible(app)
        return screen.event('Fixture planning')&&screen.event('VPS standup')&&screen
      },'the group agenda from Windows and VEGA',35)
      const top = name => Number(agenda.event(name).match(/bounds="\[\d+,(\d+)\]/)[1])
      assert(top('VPS standup')<top('Fixture planning'))
      const time=screen=>screen.event('VPS standup')?.match(/\b\d{1,2}:\d{2} [AP]M\b/)?.[0]
      assert(time(agenda),'the requested VPS meeting has a visible local time')
      capture('android-native-multi-calendar.png')
      await tapLabel('Check status')
      await until(()=>{
        const screen=visible(app)
        return checks()&&screen.includes(vps+' Calendar check status.')&&screen.includes(windows+' Calendar check status.')
      },'both inactive calendars without starting a check',22)
      capture('android-native-calendar-checks.png')
      await tapLabel('Close dialog')
      await app.openMeeting()
      const brief=await until(()=>{
        const screen=visible(app)
        return screen.includes('Review the fixture agenda.')&&screen
      },'the desktop brief from the correct calendar')
      assert(!brief.includes('Brief from the VPS.')&&!brief.has('Record'))
      await grant(owner,phone,'calendar',false)
      const remaining=await until(()=>{
        const screen=visible(app)
        return !screen.includes('Review the fixture agenda.')&&!screen.event('Fixture planning')&&screen.event('VPS standup')&&screen
      },'one host revoked while the other calendar remains',35)
      assert.equal(time(remaining),time(agenda),'the remaining meeting stays on the phone clock')
      capture('android-native-multi-calendar-revoked.png')
      await openGeni()
      await until(()=>seeLabel(header)&&model(),'the VPS model turn retained in Geni',25)
      await permit(false)
      await until(()=>{
        const screen=visible(app)
        return screen.has(header) && screen.includes('Ask Geni on this VPS') && !screen.composer(vps) && !model()
      },'Geni access removed without switching hosts',30)
      capture('android-native-vps-geni-revoked.png')
      console.log('LDPlayer requested Geni on VEGA and merged Windows and VPS mail and dates. One remote update changed, one calendar was withdrawn and revoking Geni cleared the reply.')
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
  const {seeLabel,seeSummary,tapLabel,tapControl,openGeni,type,capture}=app
  const desktop=answers(windows)
  const server=answers(vps)
  const draft='UnsentTestQuestion'
  await permit(true)
  await openGeni()
  await tapControl('Ask on '+windows,composer(app,windows),false)
  type(draft)
  await until(()=>seeSummary(draft),'the private unsent phone question')
  const review=async ()=>{
    await tapLabel(desktop)
    await tapLabel(vps)
    const sheet=await until(()=>{
      const screen=visible(app)
      return screen.has('Switch to '+vps+'?')&&screen.has('Keep my draft')&&screen
    },'a review before changing the host')
    assert(!sheet.includes(draft))
  }
  await review()
  capture('android-native-vps-switch-review.png')
  await tapLabel('Keep my draft')
  await until(()=>seeLabel(desktop)&&seeSummary(draft),'the private draft restored only on the chosen host',30)
  await review()
  await tapLabel('Discard draft and switch')
  const empty=async (host,description)=>{
    const shown=await until(()=>{
      const screen=visible(app)
      return screen.has(answers(host))&&screen.composer(host)&&screen
    },description,30)
    assert(!shown.includes(draft))
  }
  await empty(vps,'the selected server with an empty composer')
  await tapLabel(server)
  await tapLabel(windows)
  await empty(windows,'an explicit switch back to Windows')
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,1)
  await permit(false)
  console.log('LDPlayer kept a draft on the original Geni, discarded only on confirmation, and never sent the draft to either model.')
}

// The model and the service job can have different destinations. Both hosts
// have spare allowance and a usable profile. No CLI credentials are shared.
async function preferServer({owner,server,phone,app,root,share,grant,read,until,phoneAccess}){
  const {seeLabel,seeSummary,tapLabel,capture}=app
  const {profile}=await seedScheduleProfile({local:owner,root,folder:share,name:'Windows reports'})
  await grant(owner,phone,'inbox_agents')
  await phoneAccess.replace(['inbox','inbox_agents','calendar'])
  assert.equal((await owner.call('use_geni_profile',{profile:profile.data.id})).result,'geni_connection')
  assert.equal((await owner.call('set_device_geni',{device:phone,enabled:true})).result,'device_setup')
  const jobs=async host=>(await host.call('scheduled_jobs')).data.jobs.filter(job=>job.schedule.service==='email')
  const before=await jobs(owner)
  const existing=(await jobs(server)).length
  await tapLabel(answers(vps))
  await tapLabel(windows)
  const header=answers(windows)
  await until(()=>seeLabel(header)&&visible(app).composer(windows),'the phone switches explicitly to the Windows Geni',30)
  assert(!app.labels().some(row=>/="AI (?:report|checked)/.test(row)))
  await ask(app,until,windows,'Set up email')
  await until(()=>seeLabel('Check now and schedule')&&seeSummary('Run on Fixture VPS'),'recommended background agent on the separate server',50)
  assert(seeSummary('Server reports')&&seeSummary('Recommended · VPS'))
  assert(seeSummary('Only the check runs on '+vps+'. Geni stays on '+windows+'.'))
  assert.equal((await jobs(server)).length,existing)
  capture('android-native-vps-service-review.png')
  await tapLabel('Check now and schedule')
  await until(()=>seeLabel('Pause checks'),'the VPS confirmed and scheduled the first successful check',50)
  assert(seeSummary('Geni stays on '+windows)&&seeSummary('Run on Fixture VPS'))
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
  await tapLabel('Back to Geni')
  await until(()=>seeLabel(header)&&visible(app).composer(windows),'Windows Geni stays ready independently')
  await grant(owner,phone,'inbox_agents',false)
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,1)
  await assert.rejects(readFile(path.join(root,'service-checks.jsonl')), {code:'ENOENT'})
  console.log('Windows Geni stayed selected on LDPlayer. With two eligible hosts only the reviewed VPS ran the check. Windows received its report and the revoked job paused.')
}

// Geni answers on the desktop. The phone saves a sentence with a time
// directly on the VPS. A second reviewer cannot fetch its instructions.
async function scheduleOnServer({owner,server,phone,app,root,grant,until,manager,device,scope,phoneAccess}){
  const {seeLabel,seeSummary,tapLabel,openGeni,capture}=app
  const jobs=async host=>(await host.call('scheduled_jobs')).data
  const before=await jobs(owner)
  const start=await jobs(server)
  const hour=(Number(new Intl.DateTimeFormat('en-GB',{timeZone:start.timezone,hour:'2-digit',hourCycle:'h23'}).format(new Date()))+5)%24
  const time=String(hour).padStart(2,'0')+':25'
  const title='Review release builds'
  const prompt=title+' every weekday at '+time+' on '+vps
  const job=async()=>(await jobs(server)).jobs.find(j=>j.schedule.title===title)
  const grantJobs=async (host,client)=>{
    for(const view of ['tasks','schedule_control','schedule_creation'])await grant(host,client,view)
  }
  await grantJobs(owner,phone)
  await phoneAccess.replace(['inbox','calendar','tasks','schedule_control','schedule_creation'])
  await grantJobs(server,manager)
  const listed=async()=>{
    const ticket=await owner.call('start_paired_service',{device,scope,request:{operation:'schedule',data:{action:'list'}}})
    assert.equal(ticket.result,'device_read_ticket')
    const report=await until(async()=>{
      const answer=await owner.call('device_read',{ticket:ticket.data})
      return answer.result!=='device_read_pending'&&answer
    },'the paired desktop schedule list',25)
    assert.equal(report.result,'paired_service')
    return report.data.response.data.data
  }
  // The phone saves at once, so the VPS needs a current allowance first.
  await until(async()=>{
    const setup=(await listed()).schedule_setup
    return setup && !setup.reading && setup.workers.some(worker=>worker.automatic)
  },'the allowance for the VPS scheduling worker',45)
  assert(!await job())
  await ask(app,until,windows,prompt)
  const saved=await until(job,'a schedule saved only on the server',45)
  await until(()=>seeSummary('Weekdays · ')&&seeSummary(' at '+time+' '+start.timezone+' · '+vps)&&seeLabel('View schedule'),
    'the answer with the server clock and its computer',24)
  assert(seeLabel(answers(windows)))
  capture('android-native-vps-schedule-saved.png')
  assert(['profile-1','profile-93'].includes(saved.schedule.profile))
  assert.equal(saved.schedule.time,time)
  assert.equal(saved.schedule.repeat,'weekdays')
  assert.equal(saved.schedule.instructions,title)
  assert.equal(saved.schedule.timezone,start.timezone)
  assert(saved.enabled && saved.next_at>Date.now()/1000)
  assert.equal((await jobs(server)).jobs.length,start.jobs.length+1)
  assert.deepEqual((await jobs(owner)).jobs,before.jobs)
  await tapLabel('View schedule')
  await until(()=>!seeLabel('Close Ask Geni')&&seeSummary(title),'the remote schedule listed on the phone',45)
  capture('android-native-vps-schedule-list.png')
  const feed=await listed()
  assert(feed.scheduled.some(row=>row.title===title && row.details.target.id===saved.id))
  assert(!feed.schedule_setup.managed?.some(row=>row.id===saved.id))
  assert(!JSON.stringify(feed).includes('"instructions"'))
  await phoneAccess.replace(['inbox','calendar','tasks','schedule_control'])
  await until(async()=>!(await job()).enabled,'revoking the phone grant pauses the server schedule')
  await openGeni()
  await until(()=>seeLabel(answers(windows))&&visible(app).composer(windows),'the Geni host remained unchanged',35)
  // No model read the sentence.
  assert.equal((await readFile(path.join(root,'workspace-requests.jsonl'),'utf8')).trim().split(/\r?\n/).length,1)
  for(const host of [owner,server])await grant(host,phone,'tasks',false)
  await grant(server,manager,'tasks',false)
  console.log('LDPlayer kept Windows Geni, scheduled one sentence on the VPS that it named, preserved weekday timing, separated the author from the Windows reviewer and paused on revocation.')
}
