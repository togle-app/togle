import { profiles, profileEntries, targetOf } from './work.mjs'
import { stamp, timeOf } from '../schedule-view'

// A small set of scripted chat examples. Only an explicit confirmation
// applies the returned operation to the local sample list.
const prompt='What should I do and when? For example, “Review storefront changes every weekday at 9 AM.”'
export function scheduleDraft(text,jobs,previous,status) {
  const request=text.replace(/[.!?]+$/,'').trim()
  const edit=request.match(/^(?:move|reschedule) (.+?) to (.+)$/i)
  const remove=request.match(/^(?:remove|delete) (?:the )?(?:schedule (?:for )?)?(.+?)$/i)
  const title=(edit || remove)?.[1]
  const existing=title && jobs.find(job=>job.call.instructions.toLowerCase()===title.toLowerCase())
  if (remove && existing) return {
    response:'Remove “'+existing.call.instructions+'” from Scheduled?',button:'Remove',
    operation:{op:'schedule',action:'remove',id:existing.id,version:existing.version}
  }
  if (edit && !existing) return {response:'Which schedule do you want to move? Use its name from Tasks → Scheduled.'}
  const command=/^(?:\/schedule-agent|schedule)\b\s*/i
  const cleaned=request.replace(command,'')
  const match=(edit?.[2] || cleaned).match(/^(.*?)(?:(every weekday|weekdays|daily|every day|tomorrow|today|once)\s+)?(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?$/i)
  if (!match || !(edit || match[2] || previous?.askWhen || command.test(request))) {
    if (command.test(request)) return {response:prompt,askWhen:true}
    return
  }
  const [,what,repeat,hour,minute='00',suffix]=match
  const named=what.trim().match(/^(?:have|ask|use)\s+(?:my )?(?:(work|personal) )?(claude(?: code)?|codex)(?: profile)?(?: on (work laptop|office mac))?\s+(?:to\s+)?(.+)$/i)
  const instruction=existing?.call.instructions || (named?.[4] || what).trim().replace(/^["“]|["”]$/g,'')
  if (!instruction) return {response:prompt,askWhen:true}
  if (+minute>59 || +hour>23 || (suffix && (+hour<1 || +hour>12))) {
    return {response:'Please give a valid time, such as 9 AM or 14:30.',askWhen:true}
  }
  const timing=repeat ? (/weekday/i.test(repeat)?'weekdays':/^(every day|daily)$/i.test(repeat)?'daily':'once')
    : existing?.call.timing || 'once'
  const hours=suffix ? +hour%12+(/pm/i.test(suffix)?12:0) : +hour
  const next=new Date()
  if (/^tomorrow$/i.test(repeat)) next.setDate(next.getDate()+1)
  next.setHours(hours,+minute,0,0)
  if (/^today$/i.test(repeat) && +next<=Date.now()) return {response:'That time has passed. Try a later time today or tomorrow.',askWhen:true}
  while (+next<=Date.now() || (timing==='weekdays' && [0,6].includes(next.getDay()))) next.setDate(next.getDate()+1)
  const agent=named?.[2].toLowerCase().startsWith('claude')?'Claude Code':'Codex'
  const name=named?.[1]?.toLowerCase()==='personal'?'Personal':'Work'
  const host=named?.[3]?.toLowerCase()==='office mac'?'Office Mac':'Work laptop'
  const profile=Object.values(profiles).find(p=>p.name===name && p.agent===agent && p.host===host)
  const target=existing?.call.target || (profile && targetOf(profile))
  const owner=profileEntries(status).find(([,p])=>targetOf(p)===target)?.[1]
  if (!owner) return {response:'I can’t find that profile on the requested device. Your schedules are unchanged.'}
  const call={kind:'custom',target,sources:[],...existing?.call,instructions:instruction,timing,when:+next}
  const cadence=timing==='once'?stamp(+next):(timing==='weekdays'?'every weekday':'every day')+' at '+timeOf(+next)
  return {
    response:'Run “'+instruction+'” '+cadence+' with '+owner.name+' · '+owner.agent+' on '+owner.host+'?',
    button:existing?'Save changes':'Schedule',
    operation:existing?{op:'reschedule',id:existing.id,version:existing.version,call}:{op:'call',call}
  }
}
