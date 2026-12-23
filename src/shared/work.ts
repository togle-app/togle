import type { GeniRun, GeniSnapshot, GeniWorker } from './geni'
import { teamSkills, teamWorker, type TeamAgent } from './geni-team'
import type { TodoItem, TodoRef } from './todo'

/** A thread belongs to one assignment, which binds the exact device and CLI.
 * Provider identities never have to leave the managing desktop. */
export interface InboxItem {
  id: string
  member: string
  version: number
  run: string
  at: number
  title: string
  next: string
  sender?: string
  due?: string
  handled: boolean
  urgent?: boolean
}
export type InboxTarget = { member: string; thread?: string }
export type TaskFilter = 'All' | 'Suggested' | 'Scheduled'
export type WorkDestination =
  | { page:'inbox'; member?:string; thread?:string }
  | { page:'tasks'; filter?:TaskFilter; workId?:string; job?:string }
  | { page:'meeting'; event?:string; sources?:boolean; route?:import('./calendar').CalendarRoute }
  | { page:'session'; id:string }
export type DiscussionTurn = {
  id: string
  run: string
  at: number
  role: 'user' | 'agent' | 'draft' | 'update' | 'notice'
  text: string
  title?: string
  sender?: string
  thread?: string
}
export type WorkRef = { kind: 'inbox' | 'meeting' | 'session' | 'run' | 'followup'; id: string }
export type WorkLink = WorkRef & { workId: string }
export type FollowUp = { id: string; event: string; text: string }
export interface WorkView {
  inbox: InboxItem[]
  links: WorkLink[]
  suggestions: FollowUp[]
}
export type WorkChange =
  | {op:'inbox-handle'; id:string; version:number; handled:boolean}
  | ({op:'inbox-ask'; text:string; version?:number; draft?:true} & InboxTarget)
  | {op:'link-work'; source:WorkRef; version:string; todo?:TodoRef}
  | {op:'unlink-work'; source:WorkRef; workId:string}
  | {op:'dismiss-followup'; id:string}
  | {op:'run-job'; id:string; version:number}

export function profileName(w?: GeniWorker) {
  return w?.profile || w?.name.split(' · ').slice(1).join(' · ') || w?.account || w?.name || 'Unavailable'
}
export function memberName(view: Pick<GeniSnapshot,'workers'>, member: TeamAgent) {
  const worker = view.workers.find(w => w.id === member.worker)
  const name = profileName(worker)
  const duplicates = view.workers.some(w => w.id !== member.worker && profileName(w) === name)
  return teamSkills[member.role].name + ' · ' + name + (worker && duplicates ? ' · ' + worker.host : '')
}
export function teamStatus(view: GeniSnapshot, member: TeamAgent) {
  const worker = teamWorker(view, member)
  const full = view.workers.find(w => w.id === member.worker)
  const latest = view.runs.find(r => r.teamId === member.id && !r.discussion)
  const problem = latest?.status === 'failed' ? latest.result || 'Check the MCP sign-in and try again.' : undefined
  return { worker, problem, reviewed: !!latest?.reviewedService, label: memberName(view, member), service: teamSkills[member.role].name,
    schedule: view.schedules.find(j => j.call.team?.id === member.id && !j.finished),
    unread: view.work?.inbox.filter(item => item.member === member.id && !item.handled).length ?? 0,
    status: worker ? worker.name + ' on ' + worker.host : full?.login?.state === 'signed-out' ? 'Sign in again' :
      full && !full.online ? full.host + ' is offline' : 'Review profile access' }
}
export const waitingForUser = (view:GeniSnapshot) => view.sessions.filter(s =>
  s.online && !s.accountChanged && (s.state === 'waiting' || s.requests.some(q => q.canAnswer || q.canDecide)))
export function greeting(view?:GeniSnapshot, phone=false) {
  const waiting = view && waitingForUser(view).length
  return waiting ? 'You have '+waiting+(waiting === 1 ? ' decision' : ' decisions')+' waiting in Tasks'+
    (phone ? ' on '+view!.host : '')+'. Want to review '+(waiting === 1 ? 'it?' : 'them?') :
    'What would you like help with first? I can help you start a task or catch up on missed messages.'
}
export const openUpdates = (view?: GeniSnapshot) => view?.work?.inbox.filter(row => !row.handled).length ?? 0
export const sameSource = (a: WorkRef,b: WorkRef) => a.kind === b.kind && a.id === b.id
export const workIdFor = (view: GeniSnapshot, source: WorkRef) =>
  view.work?.links.find(link => sameSource(link,source))?.workId
export function linkedTodo(view: GeniSnapshot, source: WorkRef) {
  const id = workIdFor(view, source)
  const matches = view.todos.filter(t => id ? t.workId === id : source.kind === 'session' && t.task === source.id)
  return matches.length === 1 ? matches[0] : undefined
}
export function linkSource(view: GeniSnapshot, source: WorkRef) {
  switch (source.kind) {
    case 'inbox': {
      const item = view.work?.inbox.find(row => row.id === source.id)
      const member = item && view.team?.find(m => m.id === item.member)
      if (item && member) return {title:item.title, label:memberName(view,member), version:String(item.version)}
      break
    }
    case 'session': {
      const session = view.sessions.find(s => s.id === source.id && !s.inbox && !s.accountChanged)
      if (session) return {title:session.title, label:session.agent + ' · ' + session.host, version:session.version}
      break
    }
    case 'meeting': {
      const event = view.events.find(e => e.id === source.id)
      if (event) return {title:event.title, label:'Meeting', version:String(event.version)}
      break
    }
    case 'followup': {
      const suggestion = view.work?.suggestions.find(row => row.id === source.id)
      if (suggestion) return {title:suggestion.text, label:'Meeting follow-up', version:suggestion.id}
      break
    }
    case 'run': {
      const run = view.runs.find(r => r.id === source.id && !r.stale && r.status === 'done' && !r.discussion)
      if (run) return {title:run.title,label:'Report · ' + run.agent,version:run.id}
    }
  }
}
export function taskLinks(view: GeniSnapshot, item: TodoItem): WorkRef[] {
  const links: WorkRef[] = (view.work?.links ?? []).filter(link => link.workId === item.workId && linkSource(view,link))
  if (item.task && !links.some(link => link.kind === 'session' && link.id === item.task) &&
      view.sessions.some(s => s.id === item.task && !s.inbox)) links.push({kind:'session',id:item.task})
  return links
}
export function threadForReport(view: GeniSnapshot, run: GeniRun): InboxTarget | undefined {
  if (!run.teamId || !view.team?.some(m => m.id === run.teamId)) return
  const thread = run.discussion?.thread || run.findings?.find(f => f.thread)?.thread ||
    view.work?.inbox.find(row => row.run === run.id)?.id
  return {member:run.teamId, thread:thread && view.work?.inbox.some(x => x.member === run.teamId && x.id === thread) ? thread : undefined}
}
export function activeDiscussion(view: GeniSnapshot, target: InboxTarget) {
  return view.runs.find(r => r.teamId === target.member && r.discussion && r.discussion.thread === target.thread &&
    ['working','sending','waiting','unknown'].includes(r.status) && !(r.status === 'unknown' && r.seen))
}
export function backgroundKeys(view?: GeniSnapshot): Set<string> {
  return new Set([...(view?.sessions.filter(s => s.inbox).map(s => s.id) ?? []),
    ...(view?.runs.flatMap(r => r.teamId && r.session ? [r.session] : []) ?? [])])
}
