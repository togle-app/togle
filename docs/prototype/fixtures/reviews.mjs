import { initialWork, profileEntries, profiles, sources, targetOf } from './work.mjs'

// A background agent belongs to one service and CLI profile. Its identity
// survives a change to the schedule. Each finding keeps its source thread.
function review(id,source,hour,minute,details) {
  const message=sources[source]
  const profile=profiles[message.profile]
  const role=message.service+' agent'
  const agentKey=targetOf(profile)+'/inbox/'+message.service.toLowerCase()
  return {
    id,source,hour,minute,profile,role,agentKey,service:message.service,
    title:profile.name+' '+({Email:'email',Slack:'Slack mentions',Jira:'Jira tickets'}[message.service]),
    key:agentKey+'/'+source,
    ...details
  }
}

export const backgroundAgents=[
  review('work-mail','mail/storefront/193',9,30,{
    mailbox:'alex@storefront.example',
    headline:'Maya needs a decision on Friday’s release by 3 PM.',
    note:'Maya needs an answer by 3 PM. I’d send her a quick update and wait for the date checks before promising Friday.',
    why:'Maya needs to update the customer by 3 PM. The email asks for a release date, but it doesn’t confirm that the date checks passed.',
    draft:'Hi Maya, we’re aiming for Friday. I’ll confirm the release date as soon as the export date checks pass.',
    shorter:'Hi Maya, Friday is the goal. I’ll confirm after the date checks.',
    followUp:{
      headline:'Maya can wait until 4 PM for the release decision.',
      body:'The customer moved the call back. Can you give me a yes or no by 4 PM instead?',
      note:'Maya followed up. The customer moved the call, so the deadline is now 4 PM. The release date still needs confirmation.',
      why:'The call moved back an hour. Maya needs a decision by 4 PM, and the date checks still need confirmation.',
      draft:'Hi Maya, thanks for the extra time. We’re aiming for Friday. I’ll check the export dates and give you an update by 4 PM.',
      shorter:'Hi Maya, Friday is the goal. I’ll update you by 4 PM.'
    }
  }),
  review('work-slack','slack/storefront/947',9,15,{
    headline:'Maya asked which time zone to use for exports.',
    note:'Maya is waiting in #storefront for a decision on EXP-42. She asked whether to use the viewer’s time zone or the workspace setting.',
    why:'The team needs one rule for dates in CSV exports. Maya asked for that decision in #storefront.',
    draft:'Maya, let’s use the workspace time zone for EXP-42 and fall back to UTC when none is set.',
    shorter:'Use the workspace time zone, with UTC as the fallback.'
  }),
  review('work-jira','jira/storefront/721',9,0,{
    headline:'EXP-42 still needs a check on the UTC fallback.',
    note:'EXP-42 is in progress. The Storefront session is testing the UTC fallback. I’d wait for the result before closing the ticket.',
    why:'Dates in a CSV can shift by a day if the workspace has no time zone. We need to confirm the UTC fallback.',
    draft:'The workspace time zone change is in progress. We’re checking that exports fall back to UTC when no time zone is set.',
    shorter:'Checking the UTC fallback before closing EXP-42.'
  }),
  review('personal-mail','mail/volunteers/18',8,30,{
    mailbox:'alex@example.test',
    headline:'Sam needs the dinner head count by 6 PM.',
    note:'Sam needs a head count by 6 PM to reserve a table for Saturday. I don’t have the final number yet.',
    why:'Sam is waiting for the number of guests before booking Saturday’s dinner. The deadline is 6 PM.',
    draft:'Hi Sam, I’m checking the final head count for Saturday and will get back to you by 6 PM.',
    shorter:'Hi Sam, I’ll confirm Saturday’s head count by 6 PM.'
  }),
  // These profile-bound agents answer on demand and have no scheduled jobs.
  review('support-mail','mail/support/284',null,null,{
    onDemand:true,mailbox:'support@storefront.example',
    headline:'Support needs a corrected CSV sample.',
    note:'Two customers reported a one-day shift. Ana wants a corrected sample before rollout.',
    why:'Ana needs an example she can use to verify the dates with both customers.'
  }),
  review('releases-mail','mail/releases/517',null,null,{
    onDemand:true,mailbox:'releases@storefront.example',
    headline:'The release window is reserved.',
    note:'Nina reserved Friday’s release window. Final sign-off depends on the test result.',
    why:'The release team needs a passing result before final sign-off.'
  })
]

export const reviews=[...backgroundAgents.filter(row=>!row.onDemand),
  review('work-mail','mail/storefront/188',9,30,{
    earlier:true,
    headline:'Leo asked you to review the sign-in changes.',
    note:'Leo is waiting for your review of PR #218. He changed what happens when a sign-in link expires.',
    why:'Leo needs a review of the expired-link flow. He hasn’t specified a deadline.',
    draft:'Hi Leo, I’ll review PR #218 and check the expired-link flow.',
    shorter:'Hi Leo, I’ll take a look at #218.'
  })
]
export const reportsFor=agent=>reviews.filter(row=>row.agentKey===agent.agentKey)
export const reviewForMessage=id=>reviews.find(review=>review.source===id) || backgroundAgents.find(agent=>agent.source===id)
export const reviewForJob=job=>backgroundAgents.find(review=>review.id===job.id && targetOf(review.profile)===job.call.target)
export function reviewForReport(report) {
  if (report) return backgroundAgents.find(row=>row.profile.name===report.scope && row.profile.agent===report.agent &&
    sources[row.source].service.toLowerCase()===report.service)
}

export function requestedChats(question,previous,state) {
  const match=question.trim().match(/^(?:let me )?(?:talk|chat|speak|open)(?: directly)?(?: to| with)?(?: my| the)?(?: (work|personal|support|releases))? (email|slack|jira) agent[.!?]?$/i)
  if (!match) return
  const scope=match[1]?.toLowerCase()
  const role=match[2].toLowerCase()+' agent'
  const matches=backgroundAgents.filter(row=>row.role.toLowerCase()===role &&
    (!scope || scope===row.profile.name.toLowerCase()) && canDiscuss(row,state))
  const recent=reviewForReport(previous)
  if (!scope && previous?.service===match[2].toLowerCase()) return matches.includes(recent)?[recent]:[]
  return matches
}

export function canDiscuss(review,state) {
  return state.connection!=='offline' && profileEntries(state).some(([,profile])=>profile===review.profile)
}

export function reviewJobs(now=Date.now()) {
  return backgroundAgents.filter(review=>!review.onDemand).map(review=>{
    const runs=[]
    let due
    for (let offset=-8;offset<=3;offset++) {
      const date=new Date(now)
      date.setDate(date.getDate()+offset)
      date.setHours(review.hour,review.minute,0,0)
      if (date.getDay()===0 || date.getDay()===6) continue
      if (+date<=now) runs.unshift(+date)
      else due ??= +date
    }
    const reports=Object.fromEntries(reportsFor(review).map(row=>[row.source,runs[row.earlier?1:0]]))
    return {id:review.id,version:1,paused:false,due,runs:runs.slice(0,5),reports,
      call:{kind:'inbox',instructions:review.title,target:targetOf(review.profile),sources:[],timing:'weekdays',when:due}}
  })
}

export function reportAt(job,work,at) {
  const agent=reviewForJob(job)
  if (!agent) return
  for (const row of reportsFor(agent)) {
    if (job.reports[row.source]===at) return row
    if (work?.received?.[row.source]===at) return latestReview(row,work)
  }
}

export function openReports(agent,work=initialWork) {
  return reportsFor(agent).filter(row=>!work.handled.includes(row.source)).map(row=>latestReview(row,work))
}

// The first manual Work email check delivers a single simulated reply.
// Message state outlives the schedule. Checking again is idempotent.
export function checkedWork(job,state,at) {
  const review=reviewForJob(job)
  if (!review) return state.work
  if (!canDiscuss(review,state)) throw Error('Reconnect the original profile before checking again.')
  const work=state.work ?? initialWork
  if (!review.followUp || work.received?.[review.source]) return state.work
  return {...work,received:{...work.received,[review.source]:at},
    handled:work.handled.filter(id=>id!==review.source)}
}

export function latestReview(review,work) {
  const received=work?.received?.[review.source]
  return received?{...review,...review.followUp,received}:review
}

// Scripted, private follow-ups. No provider calls or message delivery.
export function reviewReply(review,question,hasDraft) {
  const words=question.trim()
  if (/\b(send (?:it|this|that|the|a|now)|post|deliver|forward|approve|ship it)\b/i.test(words) ||
      /^send[.!]?$/i.test(words))
    return {text:'Nothing was sent. This is a private chat. You can copy a draft into the original conversation.'}
  if (/\b(shorter|shorten|concise|brief|one sentence)\b/i.test(words))
    return {text:review.shorter,draft:true}
  if (/\b(original|quote|read|show me|what (?:did|does) .+ say)\b/i.test(words)) {
    const item=sources[review.source]
    return {text:(item.from?item.from+' wrote ':item.key+' says ')+'“'+(review.body ?? item.body)+'”'}
  }
  if (/\b(why|when|who|urgent|deadline|due|explain|can we|risk|blocked|status)\b/i.test(words))
    return {text:review.why}
  if (/\b(draft|write|respond|reply|answer|say)\b/i.test(words))
    return {text:review.draft,draft:true}
  if (/\b(what|should|summari[sz]e|update|context|details)\b/i.test(words)) return {text:review.note}
  return {text:hasDraft?'Try “Make it shorter” or “Show the original message”.':'Try “Why did you flag this?” or “Draft a reply”.'}
}

// Agent-wide questions can surface several reports. Drafts always target a
// single source. A general request cannot borrow context from another profile.
function overviewReply(agent,question,work) {
  const reports=openReports(agent,work)
  if (/\b(send|post|forward|approve)\b/i.test(question)) return {text:'Nothing was sent. This conversation is private.'}
  if (agent.onDemand) return {text:/\b(why|when|who)\b/i.test(question)?agent.why:agent.note}
  const matches=reportsFor(agent).filter(row=>{
    const item=sources[row.source]
    return [item.from,item.key].some(label=>label && question.toLowerCase().includes(label.toLowerCase()))
  })
  if (matches.length===1) return {text:latestReview(matches[0],work).note,links:[matches[0].source]}
  if (!reports.length) return {text:'You’ve handled everything here. You can still ask about an earlier update.'}
  const draft=/\b(draft|write|respond|reply to)\b/i.test(question)
  return {text:draft?'Which one should we draft a reply for?':reports.length===1?'One item needs your attention.':
    'I’d start with the first one. You have '+reports.length+' open items.',links:reports.map(row=>row.source)}
}

export function conversation(work,review,general=false) {
  return work?.conversations?.[general?review.agentKey:review.key] ?? []
}

export function discuss(state,review,general,question,at=Date.now()) {
  const work=state.work ?? initialWork
  const words=question.trim()
  if (!words) return work
  if (!canDiscuss(review,state)) throw Error('Reconnect the original profile to continue.')
  const log=conversation(work,review,general)
  const key=general?review.agentKey:review.key
  const current=latestReview(review,work)
  const hasDraft=log.some(row=>row.draft && row.at>=(current.received || 0))
  const answer=general?overviewReply(review,words,work):reviewReply(current,words,hasDraft)
  const next=[...log,{kind:'you',text:words,at},{kind:'agent',...answer,at}]
  return {...work,conversations:{...work.conversations,[key]:next}}
}
