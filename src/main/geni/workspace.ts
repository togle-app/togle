import { onBehalf } from '@shared/geni-presence'
import type { SpaceMember } from '@shared/geni-space'
import { changedLogin, isAgentLogin, unknownLogin, type AgentLogin } from '@shared/agent-account'
/** Reads the same local views and permission-filtered Reach reports as Agents.
 * No chat sends are used to learn status, activity, cost, or capacity. */
import { createHash, randomBytes } from 'node:crypto'
import { realpath, stat } from 'node:fs/promises'
import { hostname } from 'node:os'
import path from 'node:path'
import type { RunnerHub } from '../runners/hub'
import { withFilePaths } from '@shared/pasted-pictures'
import { savePastedPicture } from '../pasted-pictures'
import type { Reach } from '../reach/reach'
import { shareTask } from '../reach/share'
import { remoteTaskKey, type DeviceTasks, type RemoteRequest, type RemoteTask } from '@shared/reach'
import { hideSecrets } from '@shared/secret-redaction'
import { sessionStatus } from '@shared/session-status'
import { runsInTerminal, type TaskView } from '@shared/runner'
import type { HistoryCursor, PhoneUsageReport } from '@shared/phone-report'
import type { RunnerUsage } from '@shared/runner-usage'
import type { TaskGroups } from '@shared/task-groups'
import {
  GENI_LOCAL, GENI_YOLO_MS, geniShort, geniWorkerId, type GeniDecision, type GeniEvidence,
  type GeniRequestItem, type GeniSession, type GeniTarget, type GeniWorker, type WorkerPolicy
} from '@shared/geni'
import { matchingTasks } from '@shared/geni-logic'

export const digest = (...data: unknown[]): string => createHash('sha256').update(JSON.stringify(data)).digest('hex').slice(0, 32)
export const newId = (): string => randomBytes(12).toString('hex')
export const asData = (text: string, length = 2000): string => hideSecrets(text.replace(/\u0000/g, '')).slice(0, length)
export type Check = () => void
type Hub = Pick<RunnerHub, 'currentLogin' | 'list' | 'readAccount' | 'checkSessionAccount' | 'managedView' | 'workIdentity' | 'activity' | 'history' | 'status' | 'usage' |
  'limits' | 'limitsAt' | 'start' | 'stop' | 'sendFromPhone' | 'decideApproval' | 'reply' | 'replyChoice' | 'setYolo' | 'endLease'>
type Network = Pick<Reach, 'remoteTasks' | 'loadMoreSessions' | 'sendFiles' | 'readSession' | 'readAgentUsage' | 'state' | 'act' | 'startRemoteTask' | 'checkRemoteStart'>
export type SessionCatalog = { host: string; device: string; version: string }
type Grant = { key: string; device: string; id: string; until: number; ending?: boolean; pending?: boolean }
type Local = { task: TaskView; shared: RemoteTask }
type Row = { kind: string; text: string; at?: number; queued?: true }
export type ThreadPage = { rows: readonly Row[]; earlier?: HistoryCursor; partial?: boolean }

export const stale = (): never => { throw new Error('The session or its permissions changed. Review the current session and try again.') }
const localFolder = (folder: string) => process.platform === 'win32' ? path.resolve(folder).toLowerCase() : path.resolve(folder)
const project = (label: string) => digest('linked-project', label)

function requestItem(q: RemoteRequest, task: RemoteTask, canAct: boolean, local?: TaskView): GeniRequestItem {
  const item: GeniRequestItem = { id: q.id, kind: q.kind,
    text: q.kind === 'question' ? q.question || 'Answer this question in the agent’s session.' :
      q.command || q.files?.join('\n') || 'Review the full request in the agent’s session.',
    danger: q.danger, folder: q.folder }
  if (!canAct || q.appSignIn) return item
  if (q.kind !== 'question') {
    // A review must include the entire command / file list, never the one-line preview.
    item.canDecide = !!q.approval
    item.canRefuse = !!q.approval || task.canRefuse !== false
  } else {
    if (q.choices?.length) item.choices = q.choices
    const pending = local?.pending.find(req => (req.codexInputId ?? req.id) === q.id || req.id === q.id)
    const question = pending?.questions?.length === 1 && pending.questions[0]
    if (question && !question.secret && q.question === question.text && question.free && !pending?.codexInputId)
      item.canAnswer = true
  }
  return item
}

export function latestEvidence(session: GeniSession, rows: readonly Row[], limit = 1200): GeniEvidence {
  const base = { id: session.id, version: session.version, at: session.at }
  if (!session.online) return { ...base, text: 'Offline · last known status only.', kind: 'status' }
  const last = rows.findLast(row => !row.queued && (row.kind === 'agent' || row.kind === 'you') && row.text.trim())
  if (last?.kind === 'you') return { ...base, text: 'No update since the last instruction.', kind: 'status' }
  if (last) return { ...base, at: last.at || base.at, text: asData(last.text, limit), kind: 'agent' }
  const text = session.terminal ? 'Terminal session · status only.' : session.line || 'No shared reply yet.'
  return { ...base, text: geniShort(text, limit), kind: 'status' }
}

export class GeniWorkspace {
  // Undefined is the original single-manager mode. An empty roster has no
  // agent access. Scope is checked again at every dispatch.
  private members?: readonly SpaceMember[]
  restrict(members: readonly SpaceMember[]): void { this.members = members }
  private mayUse(id: string, login?: string): boolean {
    return !this.members || this.members.some(m => m.id === id && m.login === login)
  }
  private mayRead(session: GeniSession, login?: string): boolean {
    if (session.accountChanged) return false
    if (!this.members) return true
    const id = geniWorkerId(session.device, session.runner)
    const member = this.members.find(m => m.id === id)
    return !!member && login === member.login &&
      (session.origin ? session.origin === member.login : !!member.existing || !member.login)
  }

  private localUsage = new Map<string, RunnerUsage>()
  private remoteUsage = new Map<string, PhoneUsageReport>()
  private reading?: Promise<void>
  private measured = 0
  private generation = 0
  private grants = new Map<string, Grant>()

  constructor(private readonly hub: Hub, private readonly network: () => Network | null | undefined,
    private readonly groups: () => TaskGroups, private readonly now: () => number = Date.now) {}

  host(): string { return this.network()?.state().me?.name || hostname() }
  private peers(): DeviceTasks[] { return this.network()?.remoteTasks() ?? [] }

  catalogs(): SessionCatalog[] {
    return this.peers().flatMap(peer => (!this.members || this.members.some(m => m.id.startsWith(peer.device + '/'))) && peer.online && peer.desktopReports && peer.sessionCatalog?.more ?
      [{ host: peer.name, device: peer.device, version: peer.sessionCatalog.id }] : [])
  }

  async loadCatalog(catalog: SessionCatalog): Promise<void> {
    const network = this.network()
    const current = () => network?.remoteTasks().find(peer => peer.device === catalog.device &&
      peer.name === catalog.host && peer.online && peer.desktopReports && peer.sessionCatalog?.id === catalog.version)
    if (!network || !current()?.sessionCatalog?.more) return stale()
    await network.loadMoreSessions(catalog.device)
    if (this.network() !== network || !current()) return stale()
  }

  private share(task: TaskView): Local {
    const shared = shareTask(task, true, true, { device: 'owner', revision: 0, yolo: true, approve: true })
    return { task, shared }
  }

  private session(task: RemoteTask, policies: WorkerPolicy[], local?: TaskView, peer?: DeviceTasks): GeniSession {
    const device = peer?.device ?? GENI_LOCAL
    const host = peer?.name ?? this.host()
    const online = peer?.online ?? true
    const canAct = !task.accountChanged && online && task.mine && !task.terminal && (!peer || peer.canAct === true)
    const active = sessionStatus(local ?? task, online)
    const runner = local?.runner ?? task.key.split(':')[0]
    const id = peer ? remoteTaskKey(device, task.key) : task.key
    const policy = policies.find(w => w.id === geniWorkerId(device, runner))
    const work = local ? this.hub.workIdentity(task.key) : task.work
    const folder = local?.folder && !local.outsideProject ? localFolder(local.folder) : undefined
    const linked = policy?.project && (local ? folder && policy.folder && folder === localFolder(policy.folder) :
      work && policy.root && policy.root === peer?.start?.workspace)
    const projectId = linked ? project(policy!.project!) : folder ? digest('local', folder) : work && peer?.start?.workspace ?
      digest(device, peer.start.workspace) : undefined
    const grant = this.grants.get(id)
    if (grant && (!task.yolo?.enabled && !grant.pending && !grant.ending && this.now() - grant.until + GENI_YOLO_MS > 20_000 || grant.until + 60_000 <= this.now())) this.grants.delete(id)
    const mode = task.yolo && { enabled: task.yolo.enabled, change: !!(canAct && task.yolo.token && (task.yolo.enabled || task.yolo.timed)),
      ...(task.yolo.enabled && this.grants.has(id) ? { until: grant?.until } : {}) }
    const requests = task.pending.map(request => requestItem(request, task, canAct, local))
    const read = !task.accountChanged && online && !task.terminal && (!peer || !!peer.desktopReports && (task.mine || !!task.canRead))
    const send = canAct && task.canSend === true
    const stop = canAct && task.canStop !== false && (active.state === 'working' || active.state === 'waiting') && !task.turnOver
    const version = digest(device, task, local?.sessionId, local?.held, local?.pending, host, online, stop, read, send, projectId, work)
    return { id, key: task.key, host, device, runner, ...(task.background ? {inbox:true as const} : {}), origin: task.origin, accountChanged: task.accountChanged, agent: task.agent, project: task.folder, title: task.title,
      online, line: task.line, state: active.state, status: active.label, at: task.updatedAt, version, requests, read, send, stop, files: send && (!peer || !!peer.attachments),
      ...(task.terminal ? { terminal: true } : {}), yolo: mode, projectId,
      instructionId: work?.instruction, progress: work?.progress, fresh: local?.fresh, queue: local?.held?.length }
  }

  async sessions(policies: WorkerPolicy[]): Promise<GeniSession[]> {
    const local = await this.hub.list('geni')
    const signins = this.members ? new Map((await this.hub.status()).map(a => [a.runner, a.login?.tag])) : undefined
    const hidden = this.groups().visibility
    const sessions: GeniSession[] = []
    for (const task of local) {
      if (hidden?.[task.key]) continue
      const { shared } = this.share(task)
      const session = this.session(shared, policies, task)
      if (this.mayRead(session, signins?.get(session.runner))) sessions.push(session)
    }
    for (const peer of this.peers()) for (const task of peer.tasks) {
      if (hidden?.[remoteTaskKey(peer.device, task.key)]) continue
      const session = this.session(task, policies, undefined, peer)
      if (this.mayRead(session, peer.start?.agents.find(a => a.runner === session.runner)?.login?.tag)) sessions.push(session)
    }
    return sessions.sort((a, b) => b.at - a.at)
  }

  private current(target: GeniTarget, policies: WorkerPolicy[]) {
    if (this.groups().visibility?.[target.id]) return stale()
    const local = this.hub.managedView(target.id)
    const peer = local ? undefined : this.peers().find(row =>
      row.tasks.some(task => remoteTaskKey(row.device, task.key) === target.id))
    const task = local ? this.share(local).shared : peer?.tasks.find(row => remoteTaskKey(peer.device, row.key) === target.id)
    if (!task) return stale()
    const session = this.session(task, policies, local, peer)
    const login = local ? this.hub.currentLogin?.(session.runner)?.tag : peer?.start?.agents.find(a => a.runner === session.runner)?.login?.tag
    if (session.accountChanged) throw new Error(changedLogin)
    if (!this.mayRead(session, login)) return stale()
    if (session.version !== target.version || !session.online) return stale()
    return { local, task, session }
  }

  private async rows(session: GeniSession): Promise<readonly Row[]> {
    if (!session.read || !session.online || session.terminal) return []
    if (session.device === GENI_LOCAL) {
      const log = this.hub.activity(session.key)
      if (log.some(row => row.kind === 'you' || row.kind === 'agent')) return log
      const recorded = await this.hub.history(session.key, false)
      return recorded?.entries ?? []
    }
    return (await this.network()?.readSession(session.device, session.key))?.activity ?? []
  }

  async sessionUsage(session: GeniSession): Promise<RunnerUsage | undefined> {
    if (!session.read || !session.online || session.terminal) return
    if (session.device !== GENI_LOCAL)
      return (await this.network()?.readSession(session.device, session.key))?.usage.measured
    const task = this.hub.managedView(session.key)
    if (task) return this.hub.usage(task.runner, task.sessionId || task.id, 'chat')
  }

  /** Correlate a single answer with the exact last typed question. Never
   * return other messages, even when the source is an Inbox agent. */
  async meetingReply(session: GeniSession, question: string, assistant?: string) {
    if (!session.read || !session.online || session.terminal || session.state !== 'idle') return
    const rows = (await this.rows(session)).filter(r => !r.queued)
    const i = rows.findLastIndex(r => r.kind === 'you')
    if (i < 0 || rows[i].text.trim() !== onBehalf(assistant) + '\n' + question.trim()) return
    const answer = rows.slice(i+1).findLast(r => r.kind === 'agent' && r.text.trim())
    return answer ? asData(answer.text, 2500) : undefined
  }

  async evidence(session: GeniSession, length?: number): Promise<GeniEvidence> {
    try { return latestEvidence(session, await this.rows(session), length) }
    catch { return { id: session.id, version: session.version, at: session.at, kind: 'status', text: 'The latest reply is unavailable.' } }
  }

  /** Use Chat's read-only paging contracts. Page cursors stay inside this process. */
  async thread(session: GeniSession, older?: HistoryCursor): Promise<ThreadPage> {
    if (!session.read || !session.online || session.terminal || session.inbox) return stale()
    if (session.device !== GENI_LOCAL) {
      const report = await this.network()?.readSession(session.device, session.key, older)
      if (!report || report.task !== session.key) return stale()
      const { history } = report
      if (older && (history?.session !== older.session || history.recorded !== older.recorded || history.before !== older.before))
        return stale()
      const earlier = history?.earlier ? { session: history.session, recorded: history.recorded, before: history.earlier } : undefined
      return { rows: report.activity, earlier }
    }
    const task = this.hub.managedView(session.key)
    const id = task?.sessionId ?? task?.id
    if (older && id && older.session !== id) return stale()
    const saved = await this.hub.history(session.key, !!older, older?.session ?? id, older?.before)
    if (older && (!saved || saved.before !== older.before)) return stale()
    const rows = saved?.entries.length || saved?.earlier || older ? saved!.entries : this.hub.activity(session.key)
    // Unmanaged sessions have the immutable runner key as their identity.
    const sessionId = id ?? session.key.slice(session.key.indexOf(':') + 1)
    const earlier = saved?.earlier ? { session: sessionId, recorded: true, before: saved.earlier } : undefined
    return { rows, earlier, partial: saved?.more && !earlier }
  }

  /** No network or agent usage probe during an ordinary status render. */
  async refreshUsage(force = false): Promise<void> {
    if (this.reading) return this.reading
    if (!force && this.measured && this.now() - this.measured < 60_000) return
    const generation = this.generation
    const read = async () => {
      const assigned = (device: string, runner?: string) => !this.members || this.members.some(member =>
        runner ? member.id === geniWorkerId(device, runner) : member.id.startsWith(device + '/'))
      const agents = (await this.hub.status()).filter(agent => agent.installed && !agent.removed && assigned(GENI_LOCAL, agent.runner))
      const remote = new Map<string, PhoneUsageReport>()
      const local = new Map<string, RunnerUsage>()
      const network = this.network()
      await Promise.all([
        ...agents.map(async ({ runner }) => {
          await this.hub.readAccount?.(runner, force)
          const used = await this.hub.usage(runner).catch(() => undefined)
          if (used) local.set(runner, used)
        }),
        ...this.peers().filter(host => host.online && host.agentUsage && assigned(host.device)).map(async ({ device }) => {
          const report = await network?.readAgentUsage(device).catch(() => undefined)
          if (report) remote.set(device, report)
        })
      ])
      if (generation !== this.generation) return
      this.localUsage = local
      this.remoteUsage = remote
      this.measured = this.now()
    }
    const reading = read()
    this.reading = reading
    try { await reading } finally { if (this.reading === reading) this.reading = undefined }
  }

  /** Owner-only profile setup. No usage reports or session reads are needed. */
  async refreshLogins(unassignedOnly = false): Promise<void> {
    const agents = (await this.hub.status()).filter(a => a.installed && !a.removed &&
      (!unassignedOnly || !this.members?.some(m => m.id === geniWorkerId(GENI_LOCAL, a.runner))))
    await Promise.all(agents.map(({ runner }) => this.hub.readAccount?.(runner, true)))
  }

  async workers(sessions: GeniSession[], policies: WorkerPolicy[], inventory = false): Promise<GeniWorker[]> {
    const agents = await this.hub.status()
    const workers: GeniWorker[] = []
    const add = (base: Omit<GeniWorker, 'auto' | 'busy' | 'mailbox'>, agentIdentity: string) => {
      const w = policies.find(w => w.id === base.id)
      const local = base.device === GENI_LOCAL
      const folder = local ? w?.folder : base.folder
      const root = local ? w?.root : base.root
      const login: AgentLogin = isAgentLogin(base.login) ? base.login : { state: 'unknown' }
      if (!inventory && !this.mayUse(base.id, login.tag)) return
      const accountChanged = !!w?.login && w.login !== login.tag
      const confirmed = !!login.tag && w?.login === login.tag
      const linked = !accountChanged && (local || (!!root && root === w?.root))
      const busy = sessions.filter(s => s.device === base.device && s.runner === base.runner &&
        (s.state === 'working' || s.state === 'waiting')).length
      const usageId = login.state === 'verified' ? login.tag : digest('account', base.id, login.tag)
      const scope = digest(base.id, agentIdentity, root, folder, w?.project, w?.account, w?.auto, w?.mailbox,
        login.state, login.tag, w?.login, w?.pool, ...(w?.teamOnly ? ['team-only'] : []))
      workers.push({ ...base, login, usageId, scope, folder, root, busy, confirmed, accountChanged, teamOnly: w?.teamOnly,
        start: base.start && !accountChanged && login.state !== 'signed-out',
        account: accountChanged ? undefined : w?.account, pool: linked && confirmed ? w?.pool : undefined,
        auto: linked && confirmed && !!w?.auto, mailbox: linked && confirmed && !!w?.mailbox, project: linked ? w?.project : undefined,
        projectId: linked && w?.project ? project(w.project) :
          local && linked && folder ? digest('local', localFolder(folder)) : undefined })
    }
    const host = this.host()
    for (const agent of agents) {
      if (!agent.installed || agent.removed) continue
      const id = geniWorkerId(GENI_LOCAL, agent.runner)
      const folder = policies.find(w => w.id === id)?.folder
      const usage = this.localUsage.get(agent.runner)
      add({ id, device: GENI_LOCAL, host, runner: agent.runner, name: agent.name, online: true,
        login: agent.login, profile: agent.profile,
        start: !runsInTerminal(agent.runner) && !!folder && !(usage?.kind === 'unavailable' && usage.reason === 'signed-out'),
        windows: this.hub.limits(agent.runner), measuredAt: usage && this.hub.limitsAt(agent.runner), usage },
      agent.command || agent.name)
    }
    const present = new Set<string>()
    for (const peer of this.peers()) {
      if (peer.online && peer.agentUsage) present.add(peer.device)
      const readings = present.has(peer.device) ? this.remoteUsage.get(peer.device)?.agents : undefined
      const available = peer.start?.agents ?? []
      const known = [...available, ...(readings ?? []).filter(item => !available.some(a => a.runner === item.runner))]
      for (const agent of known) {
        const usage = readings?.find(a => a.runner === agent.runner)?.usage
        add({ id: geniWorkerId(peer.device, agent.runner), device: peer.device, host: peer.name,
          runner: agent.runner, name: agent.name, online: peer.online,
          login: 'login' in agent ? agent.login : undefined, profile: 'profile' in agent ? agent.profile : undefined,
          start: !runsInTerminal(agent.runner) && available.includes(agent),
          folder: peer.start?.folder, root: peer.start?.workspace, usage: usage?.measured, windows: usage?.limits ?? [],
          measuredAt: usage?.measured && peer.start?.workspace ? usage.limitsAt : undefined }, agent.name)
      }
    }
    for (const device of this.remoteUsage.keys()) if (!present.has(device)) this.remoteUsage.delete(device)
    return workers
  }

  async bindWorker(policy: WorkerPolicy, current: GeniWorker): Promise<WorkerPolicy> {
    if (policy.id !== current.id || !this.mayUse(current.id, current.login?.tag)) return stale()
    if (policy.login !== current.login?.tag) throw new Error(changedLogin)
    if (policy.login && current.device === GENI_LOCAL) {
      const fresh = await this.hub.readAccount(current.runner, true)
      if (fresh.tag !== policy.login) throw new Error(changedLogin)
    }
    if (!policy.login && (policy.auto || policy.mailbox || policy.pool)) throw new Error(unknownLogin)
    if (current.device !== GENI_LOCAL) {
      if (!current.root && (policy.auto || policy.mailbox || policy.project))
        throw new Error('Update the worker’s desktop before linking a shared project or scheduling work.')
      return { ...policy, folder: current.folder ?? '', root: current.root }
    }
    if (!policy.folder) {
      if (policy.auto || policy.mailbox || policy.project) throw new Error('Choose the folder this agent may work in.')
      return { ...policy, root: undefined }
    }
    if (!path.isAbsolute(policy.folder) || !(await stat(policy.folder).catch(() => null))?.isDirectory())
      throw new Error('Choose an existing project folder.')
    const folder = await realpath(policy.folder)
    return { ...policy, folder, root: digest(localFolder(folder)) }
  }

  async start(worker: GeniWorker, title: string, text: string, id: string, check: Check, assistant?: string,
    linkTodoAfterStart = false, background = false): Promise<string> {
    if (!this.mayUse(worker.id, worker.login?.tag)) return stale()
    if (worker.accountChanged) throw new Error(changedLogin)
    if ((worker.mailbox || worker.auto) && (!worker.login?.tag || !worker.confirmed)) throw new Error(unknownLogin)
    if (!worker.start || !worker.online || !worker.folder) return stale()
    const prompt = onBehalf(assistant) + '\n' + text
    if (worker.device === GENI_LOCAL) {
      const folder = await realpath(worker.folder)
      if (digest(localFolder(folder)) !== worker.root) return stale()
      check()
      const task = await this.hub.start({ runner: worker.runner, folder, title, prompt, asks: true,
        expectedLogin: worker.login?.tag, linkTodoAfterStart: linkTodoAfterStart || undefined, background:background || undefined }, check)
      return task.key
    }
    const network = this.network()
    const peer = this.peers().find(h => h.device === worker.device)
    if (!network || !peer?.online || !peer.start || worker.folder !== peer.start.folder ||
        peer.start.workspace !== worker.root || !peer.start.agents.some(a => a.runner === worker.runner && a.login?.tag === worker.login?.tag)) return stale()
    check()
    const key = await network.startRemoteTask(worker.device, { what: 'start-task', id, runner: worker.runner,
      text: prompt, token: peer.start.token, expectedLogin: worker.login?.tag, ...(background ? {background:true as const} : {}) })
    return remoteTaskKey(worker.device, key)
  }

  async checkStart(worker: GeniWorker, id: string): Promise<string | undefined> {
    if (worker.device === GENI_LOCAL || !worker.online) return
    const key = await this.network()?.checkRemoteStart(worker.device, id)
    return key && remoteTaskKey(worker.device, key)
  }

  async sendPicture(target: GeniTarget, policies: WorkerPolicy[], bytes: Uint8Array, text: string, check: Check, assistant?: string): Promise<string> {
    const { session } = this.current(target, policies)
    if (!session.files) return stale()
    check()
    const expected = session.origin ?? this.members?.find(m => m.id === geniWorkerId(session.device, session.runner))?.login
    const words = onBehalf(assistant) + '\n' + (text.trim() || 'Review this meeting screenshot.')
    if (session.device === GENI_LOCAL) {
      await this.hub.checkSessionAccount?.(session.key, expected)
      const file = await savePastedPicture(bytes, 'image/png')
      this.current(target, policies)
      check()
      return this.hub.sendFromPhone(session.key, withFilePaths(words, [file]), undefined, expected)
    }
    const network = this.network()
    if (!network) return stale()
    return (await network.sendFiles(session.device, { what: 'send-message', text: words, id: newId(), createdAt: this.now(),
      task: session.key, ifUpdatedAt: session.at, ...(expected ? { ifLogin: expected } : {}) }, [{ name: 'Meeting.png', bytes }], () => {
      check()
      this.current(target, policies)
    })) ?? 'sent'
  }

  /** Refetch immediately before dispatch. The UI and the model never receive
   * host approval capabilities, and a draft cannot silently follow a new turn. */
  async decide(d: GeniDecision, policies: WorkerPolicy[], check: Check, assistant?: string): Promise<string> {
    const { local, task, session } = this.current(d, policies)
    const { key, device } = session
    const expected = session.origin ?? this.members?.find(m => m.id === geniWorkerId(device, session.runner))?.login
    if (local && expected) {
      await this.hub.checkSessionAccount(key, expected)
      this.current(d, policies)
    }
    const network = this.network()
    const remote = (act: Parameters<Network['act']>[1]) => {
      if (!network || local) return stale()
      check()
      return network.act(device, { ...act, ifUpdatedAt: task.updatedAt, ...(expected ? { ifLogin: expected } : {}) })
    }
    check()
    switch (d.action) {
      case 'stop': {
        if (!session.stop) return stale()
        if (d.keep) {
          const keep = this.current(d.keep, policies).session
          if (!matchingTasks([session, keep]).some(pair => pair[0].id === keep.id && pair[1].id === session.id)) return stale()
        }
        if (local) await this.hub.stop(key)
        else await remote({ what: 'stop', task: key })
        return 'Stopped the current turn'
      }
      case 'send': {
        if (!session.send) return stale()
        if (/^\s*\//.test(d.text)) throw new Error('Run agent commands directly in the session.')
        const text = onBehalf(assistant) + '\n' + d.text.trim()
        const state = local ? await this.hub.sendFromPhone(key, text, d.quote, expected) :
          await remote({ what: 'send-message', task: key, text, quote: d.quote, id: newId(), createdAt: this.now() })
        return state === 'queued' ? 'Queued a message for the next turn' : 'Sent a message'
      }
      case 'reply': {
        const item = session.requests.find(q => q.id === d.request)
        if (!local || !item?.canAnswer) return stale()
        await this.hub.reply(key, d.request, d.text)
        return 'Answered a question'
      }
      case 'choose': {
        const item = session.requests.find(q => q.id === d.request)
        if (!item?.choices?.[d.choice]) return stale()
        if (local) await this.hub.replyChoice(key, d.request, d.choice)
        else await remote({ what: 'reply-choice', task: key, request: d.request, choice: d.choice })
        return 'Answered a question'
      }
      case 'decide': {
        const item = session.requests.find(q => q.id === d.request)
        const request = task.pending.find(q => q.id === d.request)
        if (!item || !request || item.kind === 'question' || !(d.allow ? item.canDecide : item.canRefuse)) return stale()
        if (local) {
          const shown = local.pending.find(q => q.id === d.request)
          this.hub.decideApproval(key, d.request, d.allow ? 'allow-once' : 'refuse', q => digest(q) === digest(shown))
        } else if (request.approval) {
          await remote({ what: d.allow ? 'allow-once' : 'refuse-approval', task: key, request: d.request, token: request.approval })
        } else if (!d.allow) await remote({ what: 'refuse', task: key, request: d.request })
        else return stale()
        return d.allow ? 'Allowed a request once' : 'Refused a request'
      }
      case 'yolo': {
        if (!session.yolo?.change || d.enabled === session.yolo.enabled || !task.yolo?.token) return stale()
        const grant: Grant | undefined = d.enabled ? { key, device, id: newId(), until: this.now() + GENI_YOLO_MS, pending: true } : undefined
        if (grant) this.grants.set(session.id, grant)
        const allowed = () => {
          try { check(); return !grant || this.grants.get(session.id) === grant && !grant.ending }
          catch { return false }
        }
        try {
          if (local) this.hub.setYolo(key, d.enabled, local.yolo!.version, allowed, grant?.id)
          else await remote({ what: 'set-yolo', task: key, enabled: d.enabled, token: task.yolo.token, lease: grant?.id })
          if (!grant) this.grants.delete(session.id)
        } catch (error) {
          if (grant) grant.ending = true
          throw error
        } finally {
          if (grant) {
            grant.pending = false
            if (!allowed()) grant.ending = true
            this.releaseExpired()
          }
        }
        return d.enabled ? 'Enabled YOLO for this turn, up to 10 minutes' : 'Turned off YOLO'
      }
    }
  }

  releaseExpired(): void {
    for (const [id, grant] of this.grants) {
      if (grant.pending || !grant.ending && grant.until > this.now()) continue
      if (grant.device === GENI_LOCAL) {
        this.hub.endLease(grant.key, grant.id)
        this.grants.delete(id)
        continue
      }
      // Retry against fresher reports if a pause raced the enable acknowledgement.
      const peer = this.peers().find(p => p.device === grant.device)
      const mode = peer?.tasks.find(task => task.key === grant.key)?.yolo
      const network = this.network()
      if (grant.until + 60_000 < this.now()) { this.grants.delete(id); continue }
      if (!peer?.online || !mode?.enabled || !mode.token || !network) continue
      grant.pending = true
      void network.act(grant.device, { what: 'set-yolo', task: grant.key, enabled: false, token: mode.token, lease: grant.id })
        .then(() => { if (this.grants.get(id) === grant) this.grants.delete(id) })
        .catch(() => { grant.pending = false })
    }
  }

  reset(): void {
    ++this.generation
    this.measured = 0
    this.reading = undefined
    this.localUsage.clear()
    this.remoteUsage.clear()
    for (const grant of this.grants.values()) grant.ending = true
    this.releaseExpired()
  }
}
