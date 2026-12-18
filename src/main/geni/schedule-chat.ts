import { geniDate, geniError, geniWorkerName, type GeniCall, type GeniCommand, type GeniJob, type GeniMessage,
  type GeniPrompt, type GeniResult, type GeniSnapshot, type GeniWorker } from '@shared/geni'
import { eligibleWorkers, inboxIntent, localFields, recurringAt, reviewedCall, routeCall } from '@shared/geni-logic'
import { profileAgent } from '@shared/agent-account'
import { scheduleInfo } from '@shared/schedules'
import { wallTime } from '@shared/wall-time'
import { assistantName } from '@shared/geni-presence'
import { checkCall } from './validation'
import { newId, type Check } from './workspace'

type Change = Extract<GeniCommand,{op:'call'|'reschedule'|'schedule'}>
type Draft = { instructions:string; timing:GeniCall['timing']; when:number }
type Plan = {kind:'when'} | {kind:'choose'; choices:{id:string;scope:string}[]; draft:Draft} |
  {kind:'review'; change:Change}
type Actions = { check:Check; change(command:Change):Promise<GeniResult> }
const example = 'What should I do and when? Try “Review storefront changes every weekday at 9 AM”.'
const lower = (s:string) => s.trim().toLowerCase().replace(/\s+/g,' ')
const label = (w:GeniWorker) => geniWorkerName(w)+(w.folder ? ' · '+w.folder : '')

function requestedProfile(text:string, workers:GeniWorker[]) {
  const start = /^(?:have|ask|use)\s+(?:my\s+)?/i.exec(text)
  if (!start) return {instructions:text,choices:workers,explicit:false}
  const words = text.slice(start[0].length)
  const candidates = workers.flatMap(w => {
    const provider = profileAgent(w.runner)
    const profile = w.profile || w.name.split(' · ')[1] || w.account
    const names = [w.name,provider,provider === 'claude' && 'Claude Code',profile,
      profile && profile+' '+provider,profile && provider === 'claude' && profile+' Claude Code'].filter(Boolean)
    const matches = names.flatMap(name => [name+' on '+w.host,name+' profile on '+w.host,name+' profile',String(name)])
      .filter(name => lower(words).startsWith(lower(name)+' '))
    if (!matches.length) return []
    return [{w,length:Math.max(...matches.map(m => m.length))}]
  })
  const count = Math.max(0,...candidates.map(c => c.length))
  const remainder = words.slice(count).trim().replace(/^to\s+/i,'')
  if (!count || /^on\s+/i.test(remainder) || /^(?:claude|codex|hermes)\b/i.test(remainder))
    return {instructions:text,choices:[],explicit:true}
  return {instructions:remainder,choices:candidates.filter(c => c.length === count).map(c => c.w),explicit:true}
}

/** A proposed schedule is a short-lived local capability. Only a direct
 * reply on the originating device can approve the exact displayed change. */
export class ScheduleChat {
  private pending?: {id:string;phone?:string;epoch:string;until:number;plan:Plan}
  clear() { this.pending = undefined }
  review(id:string,phone:string|undefined,epoch:string,now:number) {
    const item = this.pending
    if (item && item.id === id && item.epoch === epoch && item.phone === phone && item.until > now) return item.plan
  }

  async reply(prompt:GeniPrompt, last:string|undefined, view:GeniSnapshot, phone:string|undefined,
    actions:Actions):Promise<GeniMessage|undefined> {
    const previous = last && this.review(last,phone,view.epoch,view.now)
    const text = prompt.text.trim().replace(/[.!?]+$/,'').replace(/^(?:please |can you |could you )+/i,'').replace(/\s+/g,' ')
    const say = (text:string,plan?:Plan,extra:Partial<GeniMessage>={}):GeniMessage => {
      actions.check()
      const id = newId()
      if (plan) this.pending = {id,phone,epoch:view.epoch,until:view.now+15*60000,plan}
      return {id,role:'assistant',author:assistantName(view),text,at:view.now,work:{kind:'local',at:view.now},...extra}
    }
    if (prompt.answerTo && (prompt.answerTo !== last || !previous || previous.kind !== 'review'))
      return say('That review has expired or changed. Ask me to show the schedule again.')
    if (previous) {
      this.clear()
      if (/^(?:cancel|no|never ?mind|stop)$/i.test(text)) return say('Cancelled. Your schedules are unchanged.')
      if (previous.kind === 'review' && /^(?:confirm|yes|go ahead|schedule it|save changes|remove it)$/i.test(text)) {
        try {
          const result = await actions.change(previous.change)
          return say(result.message)
        } catch (error) { return say(geniError(error)) }
      }
    }
    const ticket = /^(?:open|show|find)(?: task)? ([a-z][a-z0-9_]*-\d+)$/i.exec(text)
    if (ticket) {
      const matches = view.todos.filter(item => item.text.toLowerCase().match(/\b[a-z][a-z0-9_]*-\d+\b/g)?.includes(lower(ticket[1])))
      const source = view.work?.inbox.filter(row => row.title.toLowerCase().match(/\b[a-z][a-z0-9_]*-\d+\b/g)?.includes(lower(ticket[1])))
      const linked = view.work?.links.filter(l => l.kind === 'inbox' && source?.some(i => i.id === l.id))
      const items = [...new Set([...matches,...view.todos.filter(t => linked?.some(l => l.workId === t.workId))])]
      if (items.length === 1) return say('Opening '+items[0].text,undefined,{place:'todo',openWork:items[0].workId || items[0].task})
      if (items.length > 1) return say('More than one task has that number. Choose it in Tasks.',undefined,{place:'todo'})
    }
    const review = (call:GeniCall,existing?:GeniJob):GeniMessage => {
      try { checkCall(call) } catch (error) { return say(geniError(error)) }
      const route = routeCall(view,call)
      if (route.reason || !route.choice) return say(route.reason || 'Choose an available worker in Settings → Agents.')
      const cadence = call.timing === 'daily' ? 'every day starting ' : call.timing === 'weekdays' ? 'every weekday starting ' : 'once on '
      const target = call.target === 'auto' ? 'the same approved workers' : label(route.choice.worker)
      const description = existing ? scheduleInfo(view,existing).title : call.instructions
      const change:Change = existing ? {op:'reschedule',id:existing.id,version:existing.version,call} : {op:'call',call}
      return say('Run “'+description+'” '+cadence+geniDate(call.when!,view.zone)+' ('+view.zone+') with '+target+'?'+
        (existing?.paused ? ' This schedule will stay paused.' : ''),{kind:'review',change},
        {confirmSchedule:existing ? 'Save changes' : 'Schedule'})
    }
    const select = (draft:Draft, worker:GeniWorker) =>
      review(reviewedCall(view,{kind:'custom',target:worker.id,sources:[],...draft}))
    if (previous && previous.kind === 'choose') {
      const choices = previous.choices.map(c => view.workers.find(w => w.id === c.id && w.scope === c.scope))
      const choice = choices.filter((w,i) => w && (text === String(i+1) ||
        [w.name,w.profile,w.host,w.account,label(w),geniWorkerName(w)].some(s => s && lower(s) === lower(text))))
      if (choice.length === 1 && choice[0]) return select(previous.draft,choice[0])
      if (/^\d+$/.test(text) || choice.length > 1)
        return say('Choose one of the current profiles by number, or cancel.',previous)
    }
    const edit = /^(?:move|reschedule) (?:the )?(?:schedule (?:for )?)?(.+?) to (.+)$/i.exec(text)
    const remove = /^(?:remove|delete) (?:the )?(?:schedule (?:for )?)?(.+?)$/i.exec(text)
    let existing:GeniJob | undefined
    if (edit || remove) {
      const title = lower((edit || remove)![1].replace(/^["“]|["”]$/g,''))
      const matches = view.schedules.filter(j => !j.finished && [scheduleInfo(view,j).title,j.call.instructions]
        .some(s => s && lower(s) === title))
      if (!matches.length && !/\bschedule\b/i.test(text)) return
      if (matches.length !== 1) return say('I need one matching schedule. Check the name in Tasks → Scheduled.')
      existing = matches[0]
      if (existing.editable === false || phone && existing.call.team) return say('Edit this schedule on its managing desktop.')
      if (remove) return say('Remove “'+scheduleInfo(view,existing).title+'” from Scheduled?',
        {kind:'review',change:{op:'schedule',id:existing.id,version:existing.version,action:'remove'}},{confirmSchedule:'Remove'})
    }
    const command = /^(?:\/schedule-agent|schedule (?:a |an )?(?:task|job)(?: to)?)\b\s*/i
    const request = edit?.[2] || text.replace(command,'')
    const match = /^(.*?)(?:^|\s)(?:(every weekday|weekdays|daily|every day|tomorrow|today|once|\d{4}-\d\d-\d\d)\s+)?(?:at\s+)?(\d{1,2}(?::\d\d)?\s*(?:am|pm)?)$/i.exec(request)
    if (!match) {
      if (command.test(text) || existing) return say(example,{kind:'when'})
      return
    }
    const repeat = lower(match[2] || '')
    if (!existing && !command.test(text) && !(previous && previous.kind === 'when')) {
      if (!repeat || /^schedule\b/i.test(text) && !/weekday|daily|every day/.test(repeat) ||
          /\b(meeting|appointment|calendar|invite|call with|sync with)\b/i.test(text) ||
          !/^(review|check|run|summarize|find|prepare|have|ask|use|monitor|build|test|analyze|schedule|report|audit|read|draft)\b/i.test(text)) return
    }
    if (existing && match[1]) return say('Give a time such as “Move '+scheduleInfo(view,existing).title+' to 10:30 AM”.')
    const timing = /weekday/.test(repeat) ? 'weekdays' : /daily|every day/.test(repeat) ? 'daily' :
      repeat === 'once' ? 'once' : existing?.call.timing ?? 'once'
    const date = /^(?:tomorrow|today|\d{4}-\d\d-\d\d)$/.test(repeat) ? repeat : ''
    const dateOnly = existing?.call.timing === 'once' && timing === 'once' ? localFields(existing.due,view.zone).day : undefined
    let when = wallTime(view,date,match[3],dateOnly)
    if (!Number.isFinite(when) || when <= view.now) return say('Choose a future time on '+view.host+', for example tomorrow at 10 AM.',{kind:'when'})
    if (timing === 'weekdays') when = recurringAt(when,view.now,timing,true)
    if (existing) {
      const call = {...existing.call,when,timing}
      if (call.team && timing !== 'weekdays') return say('This background agent supports weekday checks.')
      return review(call,existing)
    }
    const work = match[1].trim().replace(/^schedule\s+/i,'').replace(/^["“]|["”]$/g,'')
    if (!work) return say(example,{kind:'when'})
    if (inboxIntent(work) || /\b(?:e-?mails?|jira|slack|github|pull requests?)\b/i.test(work) &&
        (!command.test(text) || /\bagent\b/i.test(work))) return
    const workers = eligibleWorkers(view.workers,'custom').filter(w => w.scope && w.online && !w.accountChanged)
    const {instructions,choices,explicit} = requestedProfile(work,workers)
    if (!choices.length) return say(explicit ? 'I couldn’t find that profile on the requested device. Check Settings → Agents.' :
      'Connect a profile and allow tasks in Settings → Agents before scheduling.')
    const draft = {instructions,when,timing}
    if (choices.length === 1) return select(draft,choices[0])
    return say('Which profile should run “'+instructions+'”? Reply with a number.\n\n'+
      choices.map((w,i) => (i+1)+'. '+label(w)).join('\n'),{kind:'choose',draft,choices:choices.map(w => ({id:w.id,scope:w.scope!}))})
  }
}
