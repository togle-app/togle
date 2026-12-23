import { profileEntries } from './work.mjs'
import { latestReview, reviewForReport } from './reviews.mjs'
import { meetingForReport, stageOf, meetings, calendarEvent, planningId } from './meetings.mjs'

// Conversation examples only. A profile name here stands for a verified sample
// sign-in and its authorized services. A real display name cannot establish either.
const intents = [
  ['team', /\b(?:team|onboard|set up my agents)\b/i],
  ['email', /\b(?:e-?mails?|mail|inbox(?:es)?|gmail|outlook)\b/i],
  ['meeting', /\b(?:meetings?|calendar|call)\b/i],
  ['jira', /\b(?:jira|tickets?)\b/i],
  ['slack', /\b(?:slack|messages?|mentions?)\b/i]
]
const reports = {
  Work: {
    email:'Maya needs a reply by 3 PM. Can the export ship on Friday?',
    meeting:'Your export design review starts at 10 AM. Decide whether the export can ship on Friday.',
    slack:'Maya asked in #storefront which time zone to use for EXP-42.',
    jira:'EXP-42 is in progress. Check the UTC fallback before Friday’s release.',
    team:'Email, meetings, Jira and Slack are connected. What should I start with?'
  },
  Personal: {
    email:'Sam needs a head count for Saturday’s dinner. Can you confirm by 6 PM?',
    meeting:'Your volunteer call starts at 6 PM. Bring the venue shortlist.',
    team:'Email and meetings are connected. What should I start with?'
  }
}

export function accountReply(question, last, accounts, phone, workState) {
  const answer=question.trim().replace(/[.!?]+$/,'')
  const choice=last?.choices?.find(label=>label.toLowerCase()===answer.toLowerCase())
  if (last?.pending && /^(cancel|stop|no|not now|skip)$/i.test(answer))
    return {response:'Okay. I haven’t checked anything.',scope:last.scope}

  const linking=/\b(?:already (?:use|have|signed in)|link (?:my |an )?existing|another account|(?:two|2|multiple|several) accounts)\b/i.test(answer)
  const noAgent=/\b(?:no (?:agent|cli)|don['’]?t have (?:one|either|an? (?:agent|cli|account)))\b/i.test(answer)
  if (/\b(?:every|daily|weekdays?|schedule|tomorrow at)\b/i.test(answer) ||
    /\bset up\b.*\b(?:jira|slack|e-?mail)\b/i.test(answer)) return
  const found=intents.filter(([,pattern])=>pattern.test(answer)).map(([name])=>name)
  const pending=found[0] || last?.pending || (linking || noAgent ? 'team' : null)
  const services=found.length && pending!=='team'?found:last?.services || [pending]
  if (!pending || /^(?:open|show|list) (?:my )?(?:scheduled jobs|to-do|tasks|settings|agents|inbox|meetings)$/i.test(answer)) return

  // These labels stand for two known identities. Never select a profile based
  // on the project folder or an unrelated use of "work" in a message.
  const personal=/\bpersonal\b/i.test(answer)
  const work=/^(?:use |my |the )?work$|\bwork (?:account|profile|codex|inbox|email|meeting|jira|slack)\b|\b(?:for|on|use|at) work$/i.test(answer)
  // "Both Jira and Slack on Personal" names two services and just one profile.
  const namedPair=/\b(?:work and personal|personal and work)\b/i.test(answer)
  if ((work && personal || namedPair) && services.length>1)
    return {response:'Which service should I check on each profile? I haven’t opened either one.'}
  const both=namedPair || work && personal || !work && !personal &&
    /^(?:use )?both$|\bboth (?:of my )?(?:accounts|profiles|inboxes|calendars)\b|\b(?:on|for|in) both$/i.test(answer)
  const requested=both ? null : work ? 'Work' : personal ? 'Personal' : last?.requested
  const provider=/\bclaude\b/i.test(answer)?'Claude Code':/\bcodex\b/i.test(answer)?'Codex':last?.provider
  const next={pending,services,requested,provider}
  const ask=(response,...choices)=>({...next,response,choices})

  // Only a chosen action simulates verification. The existing sign-ins in this
  // example were previously registered outside the default CLI directory.
  let updated
  if ((choice==='Try again' && accounts===null) || (choice==='Use existing sign-in' && !phone))
    updated={Work:'Codex',Personal:'Codex',...accounts}
  if (!phone && (choice==='Sign in to Codex' || choice==='Sign in to Claude Code'))
    updated={...accounts,[requested || 'Work']:choice.slice('Sign in to '.length)}
  const available=updated ?? accounts
  if (!available) return ask('I couldn’t check which accounts are signed in on Work laptop. Try again?', 'Try again')

  const labels=Object.keys(available)
  if (linking && !choice && labels.length<2) {
    if (phone) return ask('Link your existing sign-in on Work laptop, then try again here.', 'Try again')
    return ask('Choose the configuration folder you already use. Your other accounts will stay signed in.', 'Use existing sign-in')
  }
  if (!labels.length || requested && !available[requested]) {
    if (phone) return ask('Finish signing in on Work laptop, then try again here.', 'Try again')
    if (noAgent) return ask('You can keep chatting here. For live checks, I can help you set up an agent. Which one would you like to use?', 'Codex','Claude Code')
    const agent=provider || 'Codex'
    const why=requested?'I don’t see a '+requested+' account.':'I don’t see a signed-in agent.'
    return ask(why+' Sign in once and I’ll pick up your request.', 'Sign in to '+agent, 'Use existing sign-in')
  }

  if (both && labels.length===1)
    return ask('I can see only '+labels[0]+'. Which profile should I use?',labels[0],labels[0]==='Work'?'Personal':'Work')

  // Each result is attributed separately. Only the local chat displays both.
  // An explicit choice never falls back to another sign-in or service.
  const result=label=>{
    const profile=available[label]
    if (provider && profile!==provider)
      return 'I don’t see a '+provider+' sign-in for '+label+'. You can link it in Agent accounts on Work laptop. I haven’t checked anything.'
    const lines=services.map(service=>{
      const source={scope:label,agent:profile,service}
      const meeting=meetingForReport(source,workState)
      if (meeting && stageOf(meeting,workState)==='ended') return 'The meeting ended. '+meetings[meeting].decision
      if (meeting && stageOf(meeting,workState)==='live') return 'The meeting is live on Work laptop.'
      if (workState?.calendar && service==='meeting') {
        const event=calendarEvent(meeting,workState)
        if (!event) return 'I can’t see an upcoming meeting on this calendar.'
        const when=new Date(event.start).toLocaleString('en-US',{timeZone:workState.calendar.zone,weekday:'short',
          month:'short',day:'numeric',hour:'numeric',minute:'2-digit'})
        return event.title+' · '+when+(meeting===planningId?'\nBring the venue shortlist to your volunteer call.':'')
      }
      const review=reviewForReport(source)
      if (review && workState?.received?.[review.source]) return latestReview(review,workState).headline
      return reports[label][service] || (service==='jira'?'Jira':'Slack')+' isn’t connected here.'
    })
    return [label+' · '+profile,...lines].join('\n')
  }
  if (both) return {updated,response:labels.map(result).join('\n\n')}

  const eligible=labels.filter(label=>services.every(service=>reports[label][service]) && (!provider || provider===available[label]))
  const followUp=/\b(next|that profile|same profile|there)\b/i.test(answer) || last?.pending
  const scope=requested || (followUp && last?.scope) || (labels.length===1 && labels[0]) ||
    (eligible.length===1 && eligible[0])
  if (!scope || !available[scope]) {
    const prompt=pending==='email'?'Which inbox should I check?':'Which profile should I use?'
    return {...ask(prompt,...labels,'Both'),updated}
  }
  const report=services.length===1 && reports[scope][pending] && (!provider || provider===available[scope])
    ? {service:pending,agent:available[scope],scope} : undefined
  if (report?.service==='meeting' && workState?.calendar) report.event=meetingForReport(report,workState)
  return {scope,updated,report,response:result(scope),choices:pending==='team'?['Check my email','Next meeting']:[]}
}

// A single ambiguous pair in the example. This owner preference controls
// usage accounting alone. No provider, credential or permission is changed.
export function profileReply(question,last,status) {
  const words=question.trim().replace(/[.!?]+$/,'')
  const list=/^(show|list|which|what).*?\b(?:profiles|agent accounts)\b/i.test(words)
  const limits=/\b(subscriptions?|shared? limits?|share (?:a |the )?limit|same plan)\b/i.test(words)
  const choice=last?.reviewLimits && last.choices.find(label=>label.toLowerCase()===words.toLowerCase())
  if (!(list || limits || choice)) return
  const entries=profileEntries(status)
  if (status.accountCase && !status.accounts) return {response:'I couldn’t check the sign-ins. Try again on Work laptop.'}
  if (!entries.length) return {response:'I don’t see a signed-in agent. What would you like to set up?'}
  if (list && !limits) return {response:entries.map(([,p])=>[p.name,p.agent,p.host].join(' · ')).join('\n')}
  const pair=entries.filter(([id])=>id==='team' || id==='office')
  if (pair.length!==2 || /\b(claude|personal)\b/i.test(words))
    return {response:'I can’t confirm shared usage for those profiles. I’ll keep their limits separate.'}
  const names='Work Codex on Work laptop and Office Mac'
  const review=(response)=>({response,reviewLimits:true,choices:['Yes, shared','No, separate','I’m not sure']})
  if (choice==='I’m not sure') return {response:'I left the limits unchanged. Both profiles are available.'}
  if (choice) {
    const shared=choice==='Yes, shared'
    return {shared,response:shared?'I’ll count one shared limit for '+names+'. Access stays separate.':
      'I’ll track the two limits separately. Both profiles are available.'}
  }
  if (status.sharedLimit!==undefined && !/\b(change|review|edit)\b/i.test(words)) {
    return {response:'You marked the limits for '+names+' as '+(status.sharedLimit?'shared.':'separate.')+
      ' I can’t verify the subscription with the provider.',choices:['Review shared limits']}
  }
  return review('I can see '+names+'. The sign-ins don’t tell me how they’re billed. Do these two profiles share a usage limit?')
}
