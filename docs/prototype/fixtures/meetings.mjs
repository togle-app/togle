import { entries, initialWork, profiles, profileEntries, sources } from './work.mjs'
import { backgroundAgents, latestReview, reviewForMessage } from './reviews.mjs'

export const reviewId='000000000000000000000395'
export const planningId='000000000000000000000092'
export const syncId='000000000000000000000394'
const store='session/work/claude:storefront'
const volunteer='session/work/codex-p-10000000000000000001:volunteer'
const mail='mail/storefront/193'
const dinner='mail/volunteers/18'
const ticket='jira/storefront/721'
const support='mail/support/284'
const releases='mail/releases/517'
const regression='session/work/claude:regression'

// A calendar can include several authorized CLI profiles and several Inbox
// agents. An alias or a folder match never gives an agent access.
export const calendarGrants=[
  {id:'outlook',account:'alex@storefront.example',profile:'team',sessions:['team','build'],
    agents:['work-mail','work-jira','work-slack','support-mail','releases-mail']},
  {id:'google',account:'alex@example.test',profile:'own',sessions:['own'],agents:['personal-mail']}
]
function grantFor(provider,work) {
  const info=work.calendar.calendars?.find(row=>row.id===provider && row.connected)
  return info && calendarGrants.find(grant=>grant.id===provider && grant.account===info.account)
}

// Project the same shared sessions as Agents. This fixture only publishes
// local tasks, for which GeniSession.id is the original task key.
const seedSessions=Object.fromEntries(entries('session'))
export function sessionIndex(tasks) {
  const result={}
  for (const task of tasks) {
    const [profile]=Object.entries(profiles).find(([,p])=>p.device==='work' && p.runner===task.runner) || []
    if (task.device && !['local','work'].includes(task.device)) continue
    if (!profile || !task.mine || !task.key?.startsWith(task.runner+':') || task.read===false || task.accountChanged) continue
    const key='session/work/'+task.key
    result[key]={kind:'session',profile,key:task.key,title:task.title || task.folder || task.key,folder:task.folder,line:task.line}
  }
  return result
}

const helpers={
  [store]:{title:'One check left before Friday',
    summary:'Exports use the workspace time zone. The UTC fallback still needs a test.',
    question:'Can we verify the fallback before we promise a release date?',
    answer:'The UTC fallback test is still running. I don’t have a passing result yet.'},
  [ticket]:{question:'Who can verify the fallback and close EXP-42?'},
  [mail]:{question:'What can we tell Maya before the customer call?'},
  [volunteer]:{title:'Check the sign-up form before the event',
    summary:'The dark mode review is open. The sign-up form still needs a readability check.',
    question:'Who can test the sign-up form on a phone?',
    answer:'The dark mode review is open. Check the sign-up form on a phone before merging.'},
  [dinner]:{question:'Who can confirm the final dinner count for Sam?'}
}

export const meetings={
  [reviewId]:{suggested:[store,mail,regression,ticket,support],
    decision:'Hold the release announcement until the UTC fallback passes.',
    owner:'Leo will check the export dates and share the test result.',
    followUp:'Send Maya the release decision',target:'export',message:mail,
    turns:[
      ['Maya','Can we tell the customer the CSV export is shipping on Friday?'],
      ['You','We agreed to use the workspace time zone. What happens if it hasn’t been set?'],
      ['Leo','I’ll check the fallback and share the test result here.'],
      ['You','Let’s hold the announcement until that passes. I’ll update Maya before the customer call.'],
      ['Maya','What should I tell the customer if the test is still running?']
    ]},
  [planningId]:{suggested:[dinner,volunteer],
    decision:'Review two venues before reserving a table.',owner:'Sam will confirm how many volunteers can attend.',
    followUp:'Share the venue shortlist with Sam',target:'review',message:dinner,
    turns:[
      ['Sam','Can you send me the venue shortlist?'],
      ['You','Yes, I’ll send you both options so we can compare them.'],
      ['Sam','I’ll confirm the head count. What should I ask the venue?']
    ]},
  [syncId]:{suggested:[store,ticket,mail],past:true,
    decision:sources[syncId].body,owner:'Leo owns the UTC fallback check.',target:'export',message:mail,
    turns:[
      ['Maya','Which time zone should we use for the export?'],
      ['You','Use the workspace time zone. Fall back to UTC if none is set.'],
      ['Leo','I’ll check the UTC fallback.'],
      ['Maya','I’ll confirm the release date.']
    ]}
}
export function calendarEvent(id,work) {
  return work?.calendar?.events.find(item=>item.id===id)
}
export function stageOf(id,work) {
  const item=calendarEvent(id,work)
  if (item?.cancelled) return 'cancelled'
  if (item?.endedAt || meetings[id]?.past) return 'ended'
  return work?.meetings?.[id]?.stage || 'upcoming'
}
// Suggestions only affect the order of the picker. Eligibility always comes
// from the current list of shared sessions and explicit calendar grants.
export function eligibleSources(id,work) {
  const row=calendarEvent(id,work)
  if (row?.cancelled || work?.calendar && !row) return []
  const grant=row?grantFor(row.calendar,work):calendarGrants.find(g=>g.profile===sources[id]?.profile)
  if (!grant) return []
  const sessions=Object.entries(work?.sharedSessions ?? seedSessions)
    .filter(([,session])=>grant.sessions.includes(session.profile)).map(([key])=>key)
  const reports=backgroundAgents.filter(agent=>grant.agents.includes(agent.id)).map(agent=>agent.source)
  return [...sessions,...reports]
}
export function meetingForReport(report,work) {
  if (report?.service!=='meeting') return
  if (work?.calendar) {
    const provider=calendarGrants.find(grant=>{
      const profile=profiles[grant.profile]
      return profile.name===report.scope && profile.agent===report.agent && grantFor(grant.id,work)===grant
    })?.id
    if (!provider) return
    return work.calendar.events.filter(row=>row.calendar===provider && row.start &&
      ['upcoming','live'].includes(stageOf(row.id,work))).sort((a,b)=>a.start-b.start)[0]?.id
  }
  return [reviewId,planningId].find(id=>{
    const profile=profiles[sources[id].profile]
    return profile.name===report.scope && profile.agent===report.agent
  })
}
export function helperFor(key,work) {
  const session=(work?.sharedSessions ?? seedSessions)[key]
  const report=reviewForMessage(key)
  const info=report?sources[key]:session
  if (!info) return
  const profile=profiles[info.profile]
  const category=report?report.mailbox?'Email':'Other':'Coding'
  const name=report?report.mailbox?report.title:report.service:info.title
  const project=info.folder?.split(/[\\/]/).at(-1)
  const summary=info.line || 'No status update yet.'
  const detail=report?.mailbox || info.channel || info.key
  return {key,name,category,profile,sessionId:session?.key,agentId:report?.agentKey,
    service:report?.service,detail:project || detail,title:name,summary,answer:summary,
    question:'What should we check with '+name+'?',...helpers[key]}
}
// Reuse these lookups across a directory, including when names are identical.
function sourceAccess(state) {
  const allowed=new Set(profileEntries(state).map(([,profile])=>profile))
  const shared=state.tasks && new Map(state.tasks.map(task=>[task.key,task.runner]))
  return item=>!!item && state.connection!=='offline' && allowed.has(item.profile) &&
    (!item.sessionId || !shared || shared.get(item.sessionId)===item.profile.runner)
}
export function availableHelper(key,state) {
  return sourceAccess(state)(helperFor(key,state.work))
}

export function sourceDirectory(id,state) {
  const suggested=meetings[id]?.suggested || []
  const canUse=sourceAccess(state)
  const rows=eligibleSources(id,state.work).map(key=>helperFor(key,state.work))
  const sameLabel=item=>JSON.stringify([item.name,item.profile.agent,item.detail])
  const counts=new Map()
  for (const item of rows) {
    const label=sameLabel(item)
    counts.set(label,(counts.get(label) || 0)+1)
  }
  return rows.map(item=>{
    // Two conversations in the same project can share a title. Show the
    // session identifier only if the normal label would be ambiguous.
    const suffix=item.sessionId && counts.get(sameLabel(item))>1 && item.sessionId.slice(item.profile.runner.length+1)
    const detail=suffix?item.detail+' · '+suffix:item.detail
    const tags=[item.name,item.profile.agent,item.profile.name,item.profile.host,item.service,detail,item.category]
    return {...item,detail,rank:suggested.indexOf(item.key),available:canUse(item),search:tags.filter(Boolean).join(' ').toLowerCase()}
  }).sort((a,b)=>(a.rank<0)-(b.rank<0) || a.rank-b.rank || a.name.localeCompare(b.name))
}
// Geni opens the same picker from either phase of the meeting. No selection
// changes until the user reviews and confirms it.
export function sourcePickerIntent(question) {
  const request=question.trim()
  if (!/^(?:please )?(?:add|choose|edit|manage|show|pick|select|change)\b.*\b(?:sources?|agents?)(?: (?:to|for|in) (?:this|the) (?:brief|call|meeting))?[.!?]?$/i.test(request)) return
  if (/\b(?:e-?mail|mailboxes?)\b/i.test(request)) return 'Email'
  if (/\b(?:coding|cli|code)\b/i.test(request)) return 'Coding'
  if (/\b(?:slack|jira)\b/i.test(request)) return 'Other'
  return 'All'
}

export function matchSources(directory,category,query) {
  const words=query.toLowerCase().split(/\s+/).filter(Boolean)
  return directory.filter(item=>(category==='All' || item.category===category) && words.every(word=>item.search.includes(word)))
}

export function prepareBrief(id,key,work) {
  if (!eligibleSources(id,work).includes(key)) throw Error('Choose an agent linked to this meeting.')
  const agent=helperFor(key,work)
  const report=reviewForMessage(key)
  if (!report) return {...agent,id}
  const message=latestReview(report,work)
  return {...agent,id,title:message.headline,summary:message.note,answer:message.why,revision:message.received || 0}
}

// One event owns a single list of preparation turns. The desktop holds live
// and follow-up turns separately under that same event ID.
export function preparation(id,work) {
  const saved=work?.meetings?.[id] || {}
  const event=calendarEvent(id,work)
  const choices=eligibleSources(id,work)
  const reportLinks=work?.calendar?.reportLinks?.[id] || []
  const sessions=work?.sharedSessions ?? seedSessions
  const keys=event?choices.filter(key=>sessions[key]?
    event.sources.includes(sessions[key].key):reportLinks.includes(reviewForMessage(key)?.key)):(id===reviewId?[store,mail]:[])
  const briefs=event?.cancelled?saved.briefs || []:keys.map(key=>
    saved.briefs?.find(row=>row.key===key) || prepareBrief(id,key,work))
  const stale=briefs.filter(row=>row.revision!==undefined && row.revision!==(work?.received?.[row.key] || 0))
  return {id,keys,choices,briefs,stale,ready:!!saved.prepared || !!event?.prepared || id===reviewId,log:saved.turns || []}
}

export function combinedBrief(id,briefs,work) {
  const text=briefs.map(row=>row.summary).join(' ')
  const deadline=briefs.find(row=>row.key===mail)?.summary.match(/\b[34] PM\b/)?.[0]
  if (id===reviewId) {
    const has=key=>briefs.some(row=>row.key===key)
    const code=has(store)
    const jira=has(ticket)
    const details=[
      code?'The export uses the workspace time zone. The UTC fallback test is still running.':'',
      jira?'EXP-42 is open. Jira has no passing result.':'',
      deadline?'Maya needs a decision by '+deadline+' for the customer call.':'',
      has(support)?'Two customers saw dates shift by a day. Support needs a corrected sample.':'',
      has(releases)?'Nina reserved Friday’s release window pending sign-off.':''
    ].filter(Boolean)
    const more=briefs.filter(row=>![store,mail,ticket,support,releases].includes(row.key))
    for (const row of more) {
      if (details.length>=4) break
      details.push(row.summary)
    }
    return {title:'Can we ship the export on Friday?',summary:details.join(' ') || sources[id].body,
      question:code || jira?'Can Leo confirm the fallback before we promise Friday?':'What still needs checking before we confirm a release date?'}
  }
  if (id===planningId) return {title:'Which venue works for the volunteers?',summary:text || sources[id].body,
    question:'How many people should we book for?'}
  return {title:calendarEvent(id,work)?.title || 'New meeting',
    summary:briefs.slice(0,4).map(row=>row.summary).join(' ') || 'Start by agreeing on the outcome you need. Leave time to confirm an owner and a due date.',
    question:'What decision should we leave with today?'}
}

export function agentReply(id,key,question,work) {
  const brief=prepareBrief(id,key,work)
  if (/\b(send|post|share|deliver)\b/i.test(question)) return 'Nothing was sent. This is a private question.'
  if (/\b(agenda|ask|discuss|cover)\b/i.test(question)) return brief.question
  if (/\b(summary|summari[sz]e|recap|brief)\b/i.test(question)) return brief.summary
  return brief.answer
}

function sourceAnswer(question,items) {
  const query=question.toLowerCase()
  const mailbox=/\b(e-?mails?|mailboxes|inboxes)\b/.test(query)
  // Session titles can overlap, e.g. "Search service 1" and "Search service 12".
  const mentions=name=>query.split(name.toLowerCase()).some((part,i,parts)=>i>0 &&
    !/[\p{L}\p{N}]$/u.test(parts[i-1]) && !/^[\p{L}\p{N}]/u.test(part))
  const fromTeam=/\b(?:from|did|does|has|ask|what about) (support|releases)\b/i.exec(question)?.[1].toLowerCase()
  const mailboxes=backgroundAgents.filter(agent=>agent.mailbox && (mentions(agent.title) ||
    mentions(agent.mailbox) || agent.profile.name.toLowerCase()===fromTeam))
  if (mailboxes.length) {
    const selected=items.filter(row=>mailboxes.some(agent=>agent.source===row.key))
    if (!selected.length) return 'That mailbox isn’t included in this meeting. Check the selected sources.'
    return selected.map(row=>row.name+' · '+(row.text || row.summary)).join('\n')
  }
  const named=items.filter(row=>row.name && mentions(row.name))
  const rows=named.length?named:mailbox?items.filter(row=>row.name?.endsWith(' email')):[]
  if (rows.length) return rows.map(row=>row.name+' · '+(row.text || row.summary)).join('\n')
  if (mailbox) return 'I have no email summaries for this meeting. Choose an email agent in Sources.'
}

export function meetingReply(id,question,briefs,work) {
  const brief=combinedBrief(id,briefs,work)
  if (/\b(send|forward|post|invite)\b/i.test(question)) return 'Nothing was sent. Use the calendar to review guest changes.'
  const answer=sourceAnswer(question,briefs)
  if (answer) return answer
  if (/\b(agenda|ask|discuss|cover|prepare|recap)\b/i.test(question)) return brief.title+' '+brief.question
  if (/\b(when|by what time|deadline|maya|customer)\b/i.test(question) && id===reviewId)
    return briefs.find(row=>row.key===mail)?.summary || 'The invitation has no deadline. Add Work email in Sources to check Maya’s request.'
  if (/\b(test|passed|fallback|utc|risk|blocker)\b/i.test(question) && id===reviewId)
    return briefs.find(row=>row.key===store)?.answer || briefs.find(row=>row.key===ticket)?.answer ||
      'I have no test result in the selected sources. Add Storefront to check the implementation.'
  if (/\b(sources?|agents?)\b/i.test(question)) return briefs.length?
    briefs.map(row=>row.name+' · '+row.summary).join('\n'):'I’m using the calendar event alone.'
  return brief.summary
}

export function meetingChange(state,id,action) {
  const work=state.work || initialWork
  const item=calendarEvent(id,work)
  if (work.calendar?!item:!meetings[id]) throw Error('Meeting unavailable.')
  const saved=work.meetings?.[id] || {}
  const data={...saved}
  const {type}=action
  const stage=stageOf(id,work)
  if (type==='start' || type==='end') {
    if (type==='start' && (stage!=='upcoming' || Object.values(work.meetings || {}).some(row=>row.stage==='live')))
      throw Error('This meeting cannot start.')
    if (type==='end' && stage!=='live') throw Error('The meeting is not live.')
    data.stage=type==='start'?'live':'ended'
  } else {
    if (stage!=='upcoming') throw Error('Preparation has closed for this meeting.')
    const prep=preparation(id,work)
    if (item && action.version!==undefined && action.version!==item.version) throw Error('The meeting changed. Open it again.')
    if (type==='prepare') {
      const keys=prep.keys
      if (keys.some(key=>!prep.choices.includes(key) || !availableHelper(key,state)))
        throw Error('Choose available sources for this meeting.')
      data.prepared=true
      data.briefs=keys.map(key=>prepareBrief(id,key,work))
    } else if (type==='ask') {
      if (!['api','chatgpt'].includes(state.connection)) throw Error('Connect AI to ask Geni.')
      const question=action.question.trim()
      if (!question) return work
      const briefs=prep.briefs.filter(row=>availableHelper(row.key,state)).map(row=>
        prep.stale.includes(row)?prepareBrief(id,row.key,work):row)
      const answer=meetingReply(id,question,briefs,work)
      data.turns=[...saved.turns || [],{id:action.id,at:action.at,question,answer,sources:briefs.map(row=>row.key)}]
    } else throw Error('Unsupported meeting action.')
  }
  return {...work,meetings:{...work.meetings,[id]:data}}
}

export function sampleTranscript(id,since) {
  const rows=meetings[id]?.turns || [['Guest','Can we confirm the next steps?']]
  return rows.map(([name,text],index)=>{
    const speaker=name==='You'?'me':'them'
    const at=since+1000+index*11000
    return {id:'turn-'+index,speaker,voiceId:speaker==='me'?'me':'voice:'+name,
      voiceName:speaker==='me'?undefined:name,voiceNamedBy:'user',text,at,end:at+6000}
  })
}

export function lastQuestion(transcript) {
  return transcript.findLast(line=>line.speaker==='them' && line.text.trim().endsWith('?'))
}

// Look up a previous turn locally within this occurrence. Nothing is replayed
// to the model, and a background check is never treated as Geni's own reply.
export function recallMeeting(question,before,during=[]) {
  if (!/\b(what|which|remind|repeat|recall)\b/i.test(question)) return
  const prep=/\b(before (?:this |the )?(?:call|meeting)|during prep(?:aration)?|earlier in prep|while preparing)\b/i.test(question)
  const live=/\b(during (?:this |the )?(?:call|meeting)|while (?:we were )?live)\b/i.test(question)
  if (!prep && !live) return
  const turns=(prep?before:during).filter(turn=>!turn.agent && turn.answer)
  if (/\b(?:I ask(?:ed)?|my question)\b/i.test(question)) {
    const last=turns.at(-1)
    return last?'You asked “'+last.question+'”':'I don’t see an earlier question from you here.'
  }
  if (!/\b(Geni|you|suggestion|advice|answer)\b/i.test(question)) return
  const suggestion=/\b(suggest(?:ed|ion)?|advice)\b/i.test(question)
  const turn=suggestion?turns.findLast(item=>item.question==='What should I say?'):turns.at(-1)
  return turn?'I said '+(turn.answer.startsWith('“')?turn.answer:'“'+turn.answer+'”'):'I don’t have a matching answer in this meeting.'
}

// A short private cue changes with the most recent completed question.
export function liveCue(transcript) {
  const text=lastQuestion(transcript)?.text || ''
  if (/test is still running/i.test(text)) return 'Offer a time for an update. Keep Friday tentative until Leo confirms the test.'
  if (/csv export/i.test(text)) return 'Check whether the fallback passed before confirming Friday.'
  if (/ask the venue/i.test(text)) return 'Ask about availability and the cancellation policy.'
  return ''
}

// Live answers have no route to a CLI. Their inputs are the local call and
// the excerpts explicitly included by the user for this call.
export function liveAnswer(question,transcript,references=[]) {
  const text=transcript.map(line=>line.text).join(' ')
  const latest=lastQuestion(transcript)
  if (!transcript.length) return 'I’m waiting for someone to speak.'
  if (/\b(send|post|forward|speak|unmute)\b/i.test(question)) return 'This answer is private. I haven’t sent or spoken anything.'
  const selected=sourceAnswer(question,references)
  if (selected) return selected
  if (/\b(heard|repeat|last question|say exactly|what did .+ ask)\b/i.test(question))
    return latest?(latest.voiceName || 'Someone')+' asked “'+latest.text+'”':'I haven’t heard a question yet.'
  if (/\b(references?|briefs?|agents?|know|sources?)\b/i.test(question))
    return references.length?references.map(item=>item.name+' · '+item.text).join('\n'):'I’m using the live transcript only. You can include an agent’s answer as context.'
  const recap=/\b(catch|recap|miss(?:ed)?|decid(?:e|ed)|decisions?|summary|owner|actions?|follow.ups?|who|next steps?)\b/i.test(question)
  if (/venue shortlist/i.test(text)) return recap?
    'You’ll send two venue options. Sam will confirm the head count.':'“Let’s check availability and the cancellation policy before we book.”'
  if (!/csv export/i.test(text)) return 'Ask who owns the next step and when they can confirm it.'
  if (recap)
    return 'Leo will check the fallback. You’ll update Maya before the customer call. The announcement is on hold until the test passes.'
  const status=references.map(item=>item.text).join(' ')
  const time=status.match(/\b[34] PM\b/)?.[0]
  if (/\b(deadline|when|what time|how long)\b/i.test(question)) return time?
    'Maya needs an answer by '+time+'.':'Maya needs a decision before the customer call. No time was mentioned. Check the email thread for the deadline.'
  if (/\b(passed|result|test status|verified)\b/i.test(question)) {
    const evidence=references.find(item=>/still running|still needs|no test result/i.test(item.text))
    return evidence?evidence.name+' · '+evidence.text:'Nobody has confirmed a passing result on this call. Leo agreed to check.'
  }
  const detail=/UTC/.test(status)?'the UTC fallback':'the fallback test'
  return '“We’re aiming for Friday. We’ll confirm once '+detail+' passes.'+(time?' I’ll update you by '+time+'.':'')+'”'
}

export function approvedReferences(id,state,keys) {
  if (!eligibleSources(id,state.work).length) return []
  const {briefs,stale}=preparation(id,state.work)
  return briefs.filter(row=>keys.includes(row.key) && !stale.includes(row) && availableHelper(row.key,state))
    .map(row=>({key:row.key,name:row.name,text:row.summary}))
}
