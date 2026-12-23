// Only the desktop owns scheduling. Both surfaces submit the same validated
// commands to the open-source Planner. No OAuth, storage or network adapters.
import { Planner, importEvents, detachOrDrop } from '../../../src/main/geni/planner'
import { serviceRequest } from '@shared/agent-request'
import { isAgentCalendar } from '@shared/geni'
import { calendarReply } from '../../../src/main/geni/agent-reply'
import { calendarProfiles, sampleSource } from './agenda'
import { checkQuery } from '../../../src/main/geni/validation'
import { fromLocalFields, localFields } from '@shared/geni-logic'
import { initialWork, sources } from './work.mjs'
import { reviewForMessage } from './reviews.mjs'
import { newId } from './planner-adapters.js'
import { reviewId, planningId, syncId, stageOf, availableHelper, calendarGrants, eligibleSources, meetingChange } from './meetings.mjs'

const dayMs=86400000
const clock=()=>Intl.DateTimeFormat().resolvedOptions().timeZone

function sampleEvents(now,zone) {
  const date=(offset,time)=>fromLocalFields(localFields(now+offset*dayMs,zone).day,time,zone)
  const work=['maya@storefront.example','leo@storefront.example']
  function event(id,title,calendar,day,time,minutes,guests,readOnly=false) {
    return {id,title,calendar,start:date(day,time),minutes,guests,version:1,sources:[],readOnly}
  }
  return [
    {...event(reviewId,sources[reviewId].title,'outlook',0,'10:00',30,work),prepared:true,
      sources:['claude:storefront']},
    event(newId(),'Platform stand-up','outlook',0,'11:30',15,['leo@storefront.example'],true),
    event(planningId,sources[planningId].title,'google',0,'18:00',25,['sam@example.test']),
    {...event(syncId,sources[syncId].title,'outlook',-1,'15:00',18,work,true),past:true,
      endedAt:date(-1,'15:18'),call:'previous-export',prepared:true},
    event(newId(),'Sprint planning','outlook',1,'09:30',45,work,true),
    event(newId(),'Volunteer dinner','google',2,'18:30',90,['sam@example.test']),
    event(newId(),'Platform stand-up','outlook',1,'11:30',15,['leo@storefront.example'],true),
    event(newId(),sources[reviewId].title,'outlook',7,'10:00',30,work)
  ]
}

// This in-memory provider handles exactly the event fields that Planner sends.
// Events from two calendars with the same remote key cannot replace each other.
function sandboxService(rows,links,now) {
  const calendars=calendarGrants.map(({id,account})=>({id,account,configured:true,connected:true,syncedAt:now-120000}))
  const remote=new Map()
  const info=id=>calendars.find(row=>row.id===id)
  const key=link=>link.calendar+'/'+link.remote
  for (const {id,title,start,minutes,guests,calendar,readOnly} of rows) {
    const link={calendar,remote:'sample-'+id,revision:'1'}
    links[id]=link
    remote.set(key(link),{link,draft:{title,start,minutes,guests,calendar},readOnly})
  }
  function check(calendar,link) {
    if (!info(calendar)?.connected) throw Error('Connect this calendar on the desktop first.')
    if (link && remote.get(key(link))?.link.revision!==link.revision)
      throw Error('The invitation changed. Sync your calendar and try again.')
  }
  return {
    status:()=>structuredClone(calendars),
    async connect({calendar}) {info(calendar).connected=true},
    async disconnect(id) {info(id).connected=false},
    async list(id) {
      check(id)
      info(id).syncedAt=now
      const events=[...remote.values()].filter(row=>row.link.calendar===id)
      return {events:structuredClone(events),from:now-2*dayMs,to:now+60*dayMs,complete:true}
    },
    async save(calendar,draft,link,requestId) {
      check(calendar,link)
      const next={link:{calendar,remote:link?.remote || requestId,revision:newId()},draft,readOnly:false}
      remote.set(key(next.link),structuredClone(next))
      return next
    },
    async remove(link) {check(link.calendar,link);remote.delete(key(link))}
  }
}

export function installCalendar(preview) {
  const zone=clock()
  // Freeze the sample morning so "today" and future-time validation agree.
  const now=fromLocalFields(localFields(Date.now(),zone).day,'09:15',zone)
  const epoch=newId()
  const data={events:sampleEvents(now,zone),links:{},chats:{},activity:[]}
  const reports={[reviewId]:[reviewForMessage('mail/storefront/193').key]}
  const service=sandboxService(data.events,data.links,now)
  const agents=[]
  // Only the profile's answer is simulated. Exercise the request, decoder
  // and event merge used by the app, without starting a CLI in the preview.
  function sampleCheck(info,profile) {
    const id=newId()
    const check={method:'calendar.list',calendar:info.id,from:now-dayMs,to:now+7*dayMs}
    const request=JSON.parse(serviceRequest(id,check).split('\n').at(-1))
    const start=now+3*3600000
    const result={calendarId:'sample-calendar-'+profile.key,complete:true,events:[{
      id:'event-1', title:profile.key==='own'?'Volunteer project check-in':'Engineering handoff',
      start:new Date(start).toISOString(),end:new Date(start+1800000).toISOString()
    }]}
    const reply=calendarReply(id,check,{kind:'agent',text:JSON.stringify({jsonrpc:request.jsonrpc,id:request.id,result})})
    importEvents(data,info.id,reply.page)
    info.connected=true
    info.syncedAt=now
    info.agent.through=check.to
  }
  function publish(next) {
    const calendar={now,zone,events:structuredClone(data.events),calendars:[...structuredClone(agents), ...service.status()],
      reportLinks:structuredClone(reports)}
    preview.updateWork(work=>({...next || work || initialWork,calendar}))
  }
  // Mirror GeniHost's local call linkage. The remote invitation never receives
  // a call ID or a transcript, and old event editors become stale at start.
  preview.callPhase=(id,call,type)=>{
    const event=data.events.find(row=>row.id===id)
    if (!event || !call || type==='end' && event.call!==call) throw Error('The call is no longer linked to this meeting.')
    const next=meetingChange(preview.get(),id,{type})
    event.call=call
    event.endedAt=type==='end'?Date.now():undefined
    ++event.version
    publish(next)
  }
  const store={data,async update(write) {
    const next=structuredClone(data)
    const result=write(next)
    Object.assign(data,next)
    return result
  }}
  const planner=new Planner(store,service,()=>now)
  preview.plan=async (change,owner)=>{
    const state=preview.get()
    if (state.connection==='offline') throw Error('Reconnect Work laptop to make changes.')
    const row=data.events.find(e=>e.id===change.id)
    if (row && (row.cancelled || stageOf(row.id,state.work)!=='upcoming'))
      throw Error('This meeting is no longer open for changes.')
    let excerpts
    if (change.op==='sources') {
      const choices=eligibleSources(row?.id,state.work)
      if (!row || !Array.isArray(change.ids) || new Set(change.ids).size!==change.ids.length ||
        change.ids.some(id=>!choices.includes(id) || !availableHelper(id,state)))
        throw Error('Choose an available source for this calendar.')
      // GeniHost accepts shared CLI sessions here. A private Inbox report is
      // a different type of source and never impersonates a runner session.
      const sessions=state.work.sharedSessions
      const ids=change.ids.filter(key=>sessions[key]).map(key=>sessions[key].key)
      if (ids.some(id=>!state.tasks?.some(task=>task.key===id))) throw Error('A selected session is no longer shared.')
      excerpts=change.ids.filter(key=>!sessions[key]).map(key=>reviewForMessage(key).key)
      change={...change,ids}
    }
    const request={id:newId(),epoch,change}
    checkQuery({op:'change',request},owner)
    if (['calendar','calendar-agent'].includes(change.op) && change.action==='disconnect' &&
      data.events.some(e=>e.calendar===change.calendar && stageOf(e.id,state.work)==='live'))
      throw Error('Finish the current meeting before disconnecting its calendar.')
    // The production planner checks these markers when removing an import.
    // Do not copy any messages, excerpts or live data into calendar records.
    for (const item of data.events) {
      const meeting=state.work.meetings?.[item.id]
      if (meeting?.prepared || meeting?.turns?.length || meeting?.stage) item.prepared=true
    }
    if (change.op==='calendar-agent' || change.op==='sync' && isAgentCalendar(change.calendar)) {
      const profiles=calendarProfiles(state)
      let info=agents.find(c=>c.id===change.calendar)
      if (change.action==='connect') {
        const profile=profiles.find(p=>p.id===change.worker && p.scope===change.scope)
        if (!profile || agents.some(c=>c.agent.worker===profile.id)) throw Error('Choose a different agent profile.')
        info={id:sampleSource(profile.key),configured:true,account:profile.name+' · '+profile.host,
          agent:{worker:profile.id,checking:false,automatic:false,canSchedule:true,profileVerified:true}}
        sampleCheck(info,profile)
        agents.push(info)
      } else if (!info) throw Error('Choose the connected agent again.')
      else if (change.action==='disconnect') {
        for (const event of [...data.events]) if (event.calendar===info.id) detachOrDrop(data,event)
        agents.splice(agents.indexOf(info),1)
      } else if (change.op==='sync') {
        const profile=profiles.find(p=>p.id===info.agent.worker)
        if (!profile) throw Error('Choose an available profile.')
        sampleCheck(info,profile)
      } else info.agent.automatic=change.action==='automatic'
      publish()
      return {message:change.action==='disconnect'?'Sample calendar disconnected.':
        change.action==='manual' || change.action==='automatic'?'Sample check frequency updated.':'Sample calendar checked.'}
    }
    const result=await planner.change(change,()=>{},request.id)
    if (excerpts) reports[row.id]=excerpts
    publish()
    return result
  }
  publish()
  preview.updateWork(()=>meetingChange(preview.get(),reviewId,{type:'prepare'}))
}
