// Sample requests for the offline preview. Matching never executes an action.
import {people} from './model.js'

// Only resolve an unqualified request for the next meeting. A named person,
// another date, a tie or incomplete coverage needs the user's choice.
const nextMeeting=/^(?:please )?(?:prep(?:are)?(?: me)?(?: for)?|brief me (?:on|for)) (?:my |the )?next (?:meeting|event|call|appointment)[.!?]?$/i
export function nextBrief(text,events,recaps,report,now=9*60+15){
 if(report.notices.length||!nextMeeting.test(text.trim()))return null
 const [first,second]=events.filter(e=>report.allows(e.account,'cal')&&e.day*1440+e.at>=now&&!recaps[e.id])
 if(!first||first.day===second?.day&&first.at===second.at)return null
 return first
}

// A name alone never selects an arbitrary conversation. Only an explicit
// reply request with exactly one accessible match can skip the picker.
export function replyChoices(text,messages){
 const request=text.trim().match(/^(?:please )?(?:(?:draft|write|prepare) (?:a )?)?(?:reply|respond|response) to ([\p{L} '-]+?)[.?!]?$/iu)
 if(!request)return null
 const name=request[1].toLowerCase().split(/\s+(?:that|about|saying)\s+/)[0]
 if(/^(?:this|that|the)\b/.test(name))return null
 return messages.filter(m=>{
  const full=people[m.who]?.name.toLowerCase()
  return full&&(full===name||full.split(' ')[0]===name)
 })
}

export function routeText(text,context){
 const q=text.toLowerCase()
 const together=/\b(?:all|both) (?:my )?(?:accounts|calendars|inboxes)\b|\bwork (?:and|\+) personal\b|\bpersonal (?:and|\+) work\b/.test(q)
 const account=together?undefined:/personal|gmail|google|avery/.test(q)?'personal':/\bwork\b|microsoft|outlook|\bmaya\b/.test(q)?'work':undefined
 const services=['mail','slack','jira'].filter(k=>k==='mail'?/mail|outlook/.test(q):q.includes(k))
 const source=services.length===1?services[0]:undefined
 const inbox=services.length>0||/inbox|messages/.test(q)
 const allTools=/one agent|single agent|same agent|all (my |the )?tools/.test(q)
 const cal=/calendar|meeting|agenda/.test(q)
 const time=q.match(/\b(1[0-2]|[1-9])(?::([0-5]\d))?\s*(am|pm)\b/)
 const clock=q.match(/\b([01]?\d|2[0-3]):([0-5]\d)\b/)
 const at=time?(+time[1]%12+(time[3]==='pm'?12:0))*60+Number(time[2]||0):clock?+clock[1]*60+Number(clock[2]):null
 const minutes=q.match(/\b(15|30|45|60)[ -]?min/)
 const hint={
  at,duration:minutes?Number(minutes[1]):/\ban hour\b|\b1 hour\b/.test(q)?60:null,
  day:/tomorrow|wednesday/.test(q)?1:/today|this afternoon|tuesday/.test(q)?0:/thursday/.test(q)?2:/friday/.test(q)?3:null,
  guests:Object.keys(people).filter(k=>k!=='alex'&&q.split(/\W+/).includes(k)),
  title:/release review/.test(q)?'Release review':/launch review/.test(q)?'Storefront launch review':null
 }
 let intent='help'
 const delegation=/^\/goal(?:\s|$)|^(?:plan|start|new|create|set|give)(?: me| geni)? (?:a |an |the )?(?:new )?goal\b|\b(?:delegate|coordinate)\b|\b(?:claude(?: code)?|codex|antigravity)\b.*\b(?:fix|implement|review|build|check|test|audit)\b|\b(?:fix|implement|build)\b.*\b(?:review|verify|codex|claude)\b/.test(q)
 if(/^plan (the )?friday release\b/.test(q)||delegation&&!/^(what|when|why|where|who|did|has|is|are|how)\b/.test(q))intent='goal'
 else if(/offline|asleep|sleeps?|disconnect|depends? on/.test(q))intent='impact'
 else if(/ship.*friday|release check|release status|friday.*ship/.test(q))intent='release'
 else if(allTools&&/use|set ?up|connect|choose|control/.test(q))intent='connect'
 else if(/(?:which|show|list|who|what).*(?:agents?|mcp).*(?:mail|inbox|calendar)|(?:mail|inbox|calendar).*agents?|(?:who|which).*handles? (?:my )?(?:mail|inbox|calendar)|mcp tools/.test(q))intent='routes'
 else if(/every (?:day|morning|weekday)|morning brief|each day|weekday|recurring|daily|routine/.test(q)&&!/tomorrow morning/.test(q))intent='routine'
 else if(/new task|create.*task|make.*task|turn .*task|add .*task/.test(q))intent='newTask'
 else if(/(?:open|start|new|launch).*(?:terminal|shell)/.test(q))intent='terminal'
 else if(context==='meetings'&&/\b(?:free|available|availability|busy)\b/.test(q)&&!/\b(?:book|invite|schedule|reschedule|move)\b/.test(q))intent='free'
 else if(/(?:set ?up|schedule|book|plan|create|new).*meeting|\bschedule\b|\bbook\b|time (with|for)|find .*time|invite/.test(q)&&!/my schedule|reschedule/.test(q))intent='schedule'
 else if(/connect|set ?up|add (my |a |an )?(account|inbox|gmail|outlook|calendar)|link my/iu.test(q))intent='connect'
 else if(/move |reschedule|change the time/.test(q))intent='move'
 else if(/\bfree\b|available|availability|\bbusy\b/.test(q))intent='free'
 else if(/^prepare (?:a )?(reply|response)\b/.test(q))intent='reply'
 else if(/prepare|brief me|prep|meeting brief/.test(q))intent='brief'
 else if(context==='inbox'&&/needs? (a |my )?(reply|response)|should i (answer|respond|reply)|waiting (for|on) (me|my)/.test(q))intent='summary'
 else if(/draft|write|reply|respond|comment/.test(q)&&!/needs? (a |my )?reply/.test(q))intent='reply'
 else if(/terminal|shell|explain|error|fail|console|\blog\b/.test(q))intent='explain'
 else if((cal&&!inbox)||/my schedule/.test(q))intent='agenda'
 else if(services.length&&!/this |thread/.test(q))intent='summary'
 else if(/working|tasks?|agents?|blocked|review|status|devices?/.test(q))intent='work'
 else if(/today|day|attention|unread|priority|priorities|catch.*up|missed|need me|needs? (a |my )?reply/.test(q)||inbox&&!/this|thread/.test(q))intent='summary'
 else if(/summar|about|thread|message|this|asking/.test(q))intent=context==='inbox'?'thread':context==='meetings'?'brief':context==='agents'?'explain':'work'
 const feature=intent==='connect'?allTools||services.length>1?'both':inbox&&!cal?source||'mail':cal&&!inbox?'cal':'both':undefined
 const result={intent,account,feature,hint,wantsMail:inbox}
 if(source&&!allTools&&!cal)result.source=source
 if(intent==='routine'&&at!==null)result.at=String(Math.floor(at/60)).padStart(2,'0')+':'+String(at%60).padStart(2,'0')
 return result
}
