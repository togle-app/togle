// Deterministic examples for the offline design. An unmatched time never turns
// an ordinary task into an automatic one.
const days=['sunday','monday','tuesday','wednesday','thursday','friday','saturday']
const dates='(?:tomorrow|today|tonight|once|daily|every (?:day|morning|evening|weekday)|(?:on )?weekdays|(?:every |on |next )?(?:'+days.join('|')+')|(?:on )?\\d{4}-\\d\\d-\\d\\d)'
const clock='(?:\\d{1,2}(?::\\d\\d)?(?:\\s*[ap]m)?|noon|midnight)'
const when='(?:'+dates+'(?: (?:at '+clock+'|morning|evening|afternoon))?|at '+clock+'(?: '+dates+')?|in \\d+ (?:minutes?|hours?))'
const end=new RegExp('^(.+?)[, ]+('+when+')(?: on (.+))?$','i')
const begin=new RegExp('^('+when+')[, ]+(.+)$','i')
const only=new RegExp('^('+when+')$','i')
const namedDay=new RegExp('\\b('+days.join('|')+')\\b','i')
const timePart=new RegExp('\\bat ('+clock+')\\b','i')
export function timeRequest(text){
 const raw=text.trim().replace(/^(?:\/schedule-agent\b|schedule (?:a |an )?(?:task|job|agent)\b[: ]*|schedule\b|please\b)\s*/i,'').replace(/[.!?]+$/,'').trim()
 let [,work,phrase,named]=only.test(raw)?['','',raw]:raw.match(end)||[]
 if(!phrase){
  const prefix=raw.match(begin)
  if(prefix){
   phrase=prefix[1]
   const parts=prefix[2].match(/^(.+?) on (this computer|[^,]+ (?:pc|computer|laptop|server))$/i)
   work=parts?.[1]||prefix[2]
   named=parts?.[2]
  }else if(only.test(raw)){
   phrase=raw
   work=''
  }
 }
 const timing=(phrase||'').toLowerCase()
 const token=timing.match(timePart)?.[1]||(/evening|tonight/.test(timing)?'18':/afternoon/.test(timing)?'14':'9')
 const [,h,m='00',ampm]=token.match(/^(\d+)(?::(\d\d))?\s*([ap]m)?$/)||[]
 const hour=token==='noon'?12:token==='midnight'?0:ampm?+h%12+(ampm==='pm'?12:0):+h
 const at=ampm&&(+h===0||+h>12)||hour>23||+m>59?'':String(hour).padStart(2,'0')+':'+m
 const weekday=days.indexOf(timing.match(namedDay)?.[1])
 const cadence=weekday>=0&&timing.includes('every ')?'weekly':/weekday/.test(timing)?'weekdays':/\bdaily\b|every (day|morning|evening)/.test(timing)?'daily':'once'
 const day=timing.match(/\d{4}-\d\d-\d\d|today|tomorrow|tonight/)?.[0]?.replace('tonight','today')
 const relative=timing.match(/^in (\d+) (minute|hour)/)
 const minutes=relative?+relative[1]*(relative[2]==='hour'?60:1):undefined
 return {work:work?.trim()??raw,phrase,named,at,day,cadence,weekday,minutes}
}
export function isTimedRequest(text){
 if(!text||/^(?:what|when|how|where|which|why|did|is|are|do I|don't|do not|cancel|stop|pause|remove|show|list|reschedule|move|book|can we|am I|do we)\b/i.test(text.trim()))return false
 if(/\b(?:brief(?:ing)?|inbox|calendar|agenda|available|availability|free (?:time|minutes?|slots?)|messages?|e-?mails?|meetings?|appointments?|invite|call)\b/i.test(text))return false
 const {work,phrase}=timeRequest(text)
 return !!(work&&phrase)&&!/\b(every|daily|weekdays|tomorrow|today|at \d|instead of|except|until)\b/i.test(work)
}
