// What the window can ask of the agents' tasks: each a message from the window to the hub, and one back when
// something changed (the window then asks again for what it shows).
import path from 'node:path'
import { setupAgent } from '@shared/agent-setup'
import type { AgentPrograms } from './agent-programs'
import { validUpgrade, upgradeChanged } from '@shared/agent-upgrade'
import { installAgent } from './agent-setup'
import { splitPictures } from '@shared/pasted-pictures'
import { attachmentPictureType } from '@shared/remote-attachments'
import { readAttachmentPicture } from '../reach/attachments'
import { addedAgentProblem, agentIdOf, KNOWN_AGENTS, runsInTerminal, type AddedAgent, type RunnerKind, type RunnerStatus, type StartRequest, type TaskView } from '@shared/runner'
import type { TodoRef } from '@shared/todo'
import { AcpBackend, commandIsAcp, commandWords, whereIs } from './acp'
import { agentCatalog, fetchRegistry, rememberedWhere } from './agent-catalog'
import { ClaudeBackend } from './claude'
import { CodexBackend } from './codex'
import { HermesBackend } from './hermes'
import { nextAccountName, profileAgent, isProfile, type AgentProfile } from '@shared/agent-account'
import { profiled, profileOutput, profileEnv } from './profiled'
import type { RunnerProfiles } from './profiles'
import { claudeHome } from './session-formats/claude'
import { RunnerHub, type FreshStore, type RecordStore, type TitleStore } from './hub'
import { NO_GROUPS, type GroupChange, type TaskGroups } from '@shared/task-groups'
import { widenSearchPath } from './search-path'
import type { SortTask } from './subjects'
import { TerminalBackend, type TerminalChunk } from './terminal'
import type { Backend } from './types'

/**
 * An agent the person added: started by their command, its program found the way a terminal would find it. One that runs
 * in a terminal of Togle's own tells what it prints through `told`.
 */
export function addedBackend(agent: AddedAgent, version: string, told?: (chunk: TerminalChunk) => void, keepIn?: string): Backend {
  if (runsInTerminal(agent.id)) return new TerminalBackend({ runner: agent.id, name: agent.name, command: agent.command }, told)
  return new AcpBackend({
    runner: agent.id,
    name: agent.name,
    costFile: keepIn ? path.join(keepIn, `agent-usage-${encodeURIComponent(agent.id)}.json`) : undefined,
    version,
    command: async () => {
      const [program, ...args] = commandWords(agent.command)
      const found = program ? await whereIs(program) : null
      return found ? [found, ...args] : null
    }
  })
}

export interface RunnerDeps {
  programs?: AgentPrograms
  profiles?: RunnerProfiles
  loginProfile?: (profile: AgentProfile, complete: (ok: boolean) => void, cancel: AbortSignal, hub: RunnerHub) => Promise<void>
  confirmCodexSwitch?: (title: string, account: string) => Promise<boolean>
  /** Enable Codex's input tool for threads in the private phone smoke test. */
  pilotInputTool?: boolean
  /** `ipcMain.handle`, without the event the window's message came with. */
  handle(channel: string, listener: (...args: unknown[]) => unknown): void
  send(channel: string, payload: unknown): void
  draftTerminalOutput?(chunk: TerminalChunk): void
  titles: TitleStore
  /** Which tasks Togle started, for the agents that cannot list their own. */
  records?: RecordStore
  /** Which tasks finished since the person last looked at them. */
  fresh?: FreshStore
  /** The person's own arrangement of the list: groups they made, names they gave, tasks they moved. */
  groups?: { get(): TaskGroups; change(change: GroupChange): TaskGroups }
  /** Togle's sorting by subject (subjects.ts). A task the person moved is theirs: it is not sorted. */
  subjects?: { of(key: string, place: string): string | undefined; notice(tasks: SortTask[]): void }
  /** Something in the tasks changed, told to the main process as it is told to the window. */
  changed?: () => void
  /** Asks the person for a folder; null when they close the dialog. */
  pickFolder(): Promise<string | null>
  /** Togle's version, told to the agents that ask who is talking. */
  version: string
  /** The agents to work with: Codex, Claude Code and Hermes when left out. */
  backends?: Backend[]
  /** A folder of Togle's own where what Claude Code's tasks need to go on without Togle is kept: see ClaudeOptions.keep. */
  keep?: string
  /** A folder of Togle's own where Codex and Hermes keep what their tasks need between runs (a folder of each one's name in it). */
  keepIn?: string
  /** Dev keeps default agents' resume files separate for each choice of homes. */
  defaultAgentState?: string
  /** The agents the person added (any that speaks ACP), and keeping a changed list. */
  added?(): AddedAgent[]
  saveAdded?(agents: AddedAgent[]): Promise<void>
  /**
   * What Add another agent reads: the ACP registry (from the network when left out, with a copy kept in `registryFile` so that the list
   * does not wait for the network each time Togle starts) and where a program is on this computer.
   */
  catalog?: { registry?(): Promise<unknown>; registryFile?: string; whereIs?(program: string): Promise<string | null> }
  /** The agents Togle finds by itself that the person took off its lists, and keeping a changed list. */
  hidden?(): string[]
  saveHidden?(ids: string[]): Promise<void>
  /** A task was started locally or by a desktop with Terminal access. */
  started?(task: TaskView, request: StartRequest, remote: boolean, reviewed: boolean): void
  linkGivenTodo?(item: TodoRef, key: string): Promise<unknown>
}

/** The to-do item a task is for, as the window names it: its line and its words. */
function todoOf(value: unknown): TodoRef | undefined {
  if (value === undefined || value === null) return undefined
  const given = value as Record<string, unknown>
  if (typeof given.line !== 'number' || !Number.isInteger(given.line) || given.line < 0 || typeof given.text !== 'string') throw new Error('Pick an item.')
  return { line: given.line, text: given.text }
}

function word(value: unknown, what: string): string {
  if (typeof value !== 'string' || !value) throw new Error(`${what} is missing.`)
  return value
}

export function registerRunners(deps: RunnerDeps): RunnerHub {
  // What a terminal of Togle's own prints goes to the window as it comes.
  const told = (chunk: TerminalChunk): void => deps.send('runners:terminal-data', chunk)
  const accountChanged = (runner: string) => () => { void hub.readAccount(runner, true).catch(() => undefined) }
  const profileBackend = (p: AgentProfile): Backend => {
    const options = { env: profileEnv(p), told: profileOutput(p.id, told),
      keep: deps.keepIn && path.join(deps.keepIn, 'profiles', p.id, 'state') }
    return profiled(p.agent === 'claude' ? new ClaudeBackend(options) :
      new CodexBackend({ ...options, isolated: true, directTerminal: true, version: deps.version, accountChanged: accountChanged(p.id) }), p)
  }
  const claude = () => {
    const backend = new ClaudeBackend({ told, ...(deps.keep ? { keep: deps.keep } : {}) })
    return deps.profiles ? profiled(backend, { id: 'claude', agent: 'claude', name: '', directory: claudeHome() }) : backend
  }
  // The agents Togle finds by itself, one by its id: what is started again when one is added back.
  const defaults = deps.defaultAgentState ?? deps.keepIn
  const known = (runner: string): Backend | undefined =>
    runner === 'codex'
      ? new CodexBackend({ isolated: true, directTerminal: true, version: deps.version, told, accountChanged: accountChanged('codex'), pilotInputTool: deps.pilotInputTool, ...(defaults ? { keep: path.join(defaults, 'codex') } : {}) })
      : runner === 'claude'
        ? claude()
        : runner === 'hermes'
          ? new HermesBackend({ told, ...(defaults ? { keep: path.join(defaults, 'hermes') } : {}) })
          : undefined
  const hidden = (): string[] => deps.hidden?.() ?? []
  const signingIn = new Map<string, AbortController>()
  const failedSignIns = new Set<string>()
  const loginChanged = () => {
    deps.send('runners:changed', null)
    deps.changed?.()
  }
  const hub = new RunnerHub({
    shellOutput: told,
    accounts: deps.profiles,
    defaultName: runner => deps.profiles?.defaultName(runner),
    limitsChanged: (runner, windows) => deps.send('runners:limits-changed', { runner, windows }),
    backends: [
      // The ones the person took off Togle's lists are not started.
      ...(deps.backends ?? Object.keys(KNOWN_AGENTS).filter((runner) => !hidden().includes(runner)).map((runner) => known(runner) as Backend)),
      ...(deps.profiles?.list ?? []).map(profileBackend),
      ...(deps.added?.() ?? []).map((agent) => addedBackend(agent, deps.version, told, deps.keepIn))
    ],
    changed: () => {
      // Terminal can finish a different login while a browser tab is open.
      // Retire only our own pending attempt once the profile is signed in.
      for (const [runner, pending] of signingIn) {
        if (profileAgent(runner) !== 'codex' || !hub.currentLogin(runner)?.tag) continue
        signingIn.delete(runner)
        pending.abort()
      }
      loginChanged()
    },
    titles: deps.titles,
    records: deps.records,
    fresh: deps.fresh,
    ...(deps.subjects
      ? {
          subjects: {
            of: (key: string, place: string) => deps.subjects?.of(key, place),
            notice: (tasks: SortTask[]) => {
              const placed = deps.groups?.get().placed ?? {}
              deps.subjects?.notice(tasks.filter((task) => !(task.key in placed)))
            }
          }
        }
      : {}),
    started: (task, request, remote, reviewed) => {
      if (request.rememberProfile && !remote && deps.profiles?.list.some(p => p.agent === profileAgent(request.runner)))
        deps.profiles.setDefault(request.folder, profileAgent(request.runner), request.runner)
      deps.started?.(task, request, remote, reviewed)
    },
    // The agents on this computer, looked for as the person's terminal would; stand-ins are not looked for.
    ...(deps.backends ? {} : { widenPath: widenSearchPath })
  })
  deps.profiles?.register(async (p, add) => {
    if (add) hub.addBackend(profileBackend(p), true)
    else await hub.removeBackend(p.id)
  }, id => hub.canRemoveProfile(id))
  // Tasks that went on while Togle was closed are Togle's own again, with what they ask.
  void hub.restore()
  const { handle } = deps
  // What Togle works with, and the agents it finds that were taken off its lists, so that Settings can add them back.
  const statusOf = async (folder?: string): Promise<RunnerStatus[]> => {
    const added = deps.added?.() ?? []
    // An added agent says its command, so that its Edit form can show it.
    const listed = (await hub.status()).map((status) => {
      const own = status.added ? added.find((agent) => agent.id === status.runner) : undefined
      if (folder && deps.profiles?.preferred(folder, profileAgent(status.runner)) === status.runner)
        return { ...status, preferred: true }
      return own ? { ...status, command: own.command } : status
    })
    // The added ones keep the order they were added in, whatever order their programs were started in (an edit starts its again,
    // after the others): they take the places they had, in the order of the saved list.
    const places = listed.flatMap((status, at) => (status.added ? [at] : []))
    const inOrder = listed.filter((status) => status.added).sort((a, b) => added.findIndex((agent) => agent.id === a.runner) - added.findIndex((agent) => agent.id === b.runner))
    places.forEach((at, n) => { listed[at] = inOrder[n] })
    return [
      ...listed,
      ...hidden().filter((runner) => runner in KNOWN_AGENTS && !hub.has(runner)).map((runner): RunnerStatus => ({ runner, name: KNOWN_AGENTS[runner], installed: false, removed: true }))
    ]
  }
  handle('runners:status', async (folder, preflight) => {
    const rows = await statusOf(typeof folder === 'string' ? folder : undefined)
    return Promise.all(rows.map(async row => {
      if (row.installed && setupAgent(profileAgent(row.runner))) {
        const login = preflight === true || preflight === row.runner
          ? await hub.readAccount(row.runner, preflight === row.runner) : row.login
        if (login?.tag) failedSignIns.delete(row.runner)
        return { ...row, ...(login ? { login } : {}),
          ...(!login?.tag && signingIn.has(row.runner) ? { signingIn: true as const } : {}),
          ...(failedSignIns.has(row.runner) ? { signInFailed: true as const } : {}) }
      }
      return row
    }))
  })
  handle('runners:rename-profile', async (runner, name) => {
    if (!deps.profiles || typeof runner !== 'string' || !hub.has(runner) ||
        !setupAgent(profileAgent(runner)) || typeof name !== 'string') throw new Error('Choose an agent profile.')
    await deps.profiles.rename(runner, name)
    await hub.rescanAgents()
  })
  handle('runners:upgrade', async plan => {
    if (!deps.programs || !validUpgrade(plan)) throw new Error(upgradeChanged)
    await hub.upgradeAgent(plan, deps.programs)
  })
  handle('runners:install', async agent => {
    if (!deps.programs || !setupAgent(agent)) throw new Error('Choose an available agent.')
    await installAgent(hub, deps.programs, agent)
  })
  handle('runners:limits', runner => hub.limits(word(runner, 'The agent')))
  handle('runners:usage', (runner, sessionId) => {
    if (sessionId !== undefined && (typeof sessionId !== 'string' || !sessionId.length || sessionId.length > 512)) throw new Error('Invalid session ID.')
    return hub.usage(word(runner, 'The agent'), sessionId)
  })
  handle('runners:list', () => hub.list())
  handle('runners:detail', (key) => hub.detail(word(key, 'The task')))
  handle('runners:history', (key, all, before) => {
    if (before !== undefined && (typeof before !== 'string' || !/^[\w-]{43}$/.test(before))) return null
    return hub.history(word(key, 'The task'), all === true, undefined, before)
  })
  handle('runners:step', (key, more) => hub.step(word(key, 'The task'), word(more, 'The step').slice(0, 300)))
  handle('runners:groups', () => deps.groups?.get() ?? NO_GROUPS)
  handle('runners:groups-change', (change) => (deps.groups ? deps.groups.change(change as GroupChange) : NO_GROUPS))
  const startRequest = (request: unknown): StartRequest => {
    const given = (request ?? {}) as Record<string, unknown>
    const runner = given.runner as RunnerKind
    if (typeof runner !== 'string' || !hub.has(runner)) throw new Error('Pick an agent.')
    const todo = todoOf(given.todo)
    const group = typeof given.group === 'string' && given.group !== 'scheduled' ? word(given.group, 'The group') : undefined
    const arrangement = deps.groups?.get()
    if (group?.startsWith('made:') && !arrangement?.made.some(item => `made:${item.id}` === group)) throw new Error('That group is gone.')
    return { runner, ...(given.expectedLogin !== undefined ? { expectedLogin: word(given.expectedLogin, 'The sign-in') } : {}),
      ...(given.rememberProfile === true ? { rememberProfile: true } : {}), folder: word(given.folder, 'The folder'), prompt: word(given.prompt, 'The task'), title: typeof given.title === 'string' ? given.title : undefined, ...(todo ? { todo } : {}), ...(group ? { group } : {}), ...(given.asks === true ? { asks: true } : {}) }
  }
  handle('runners:start', request => hub.start(startRequest(request)))
  handle('runners:open', (key) => hub.open(word(key, 'The task')))
  handle('runners:continue-codex', (key, expected) => {
    if (!deps.confirmCodexSwitch) throw new Error('Open this conversation on its computer to change accounts.')
    return hub.continueCodexSession(word(key, 'The task'), word(expected, 'The account'), deps.confirmCodexSwitch)
  })
  handle('runners:give', async (key, text, item): Promise<{ todoProblem?: string }> => {
    const task = word(key, 'The task')
    const prompt = word(text, 'The message')
    const todo = todoOf(item)
    await hub.giveToTask(task, prompt)
    if (todo && deps.linkGivenTodo) {
      try { await deps.linkGivenTodo(todo, task) }
      catch (error) { return { todoProblem: (error as Error).message } }
    }
    return {}
  })
  handle('runners:take-over', (key) => hub.takeOver(word(key, 'The task')))
  // What the person sends from Chat: words an agent cannot take while it works wait, and go in when its turn ends.
  handle('runners:send', (key, text) => hub.sendOrHold(word(key, 'The task'), typeof text === 'string' ? text : ''))
  // An interrupt: what the agent does is stopped and these words go in as soon as it has stopped (what was queued waits for the end of that turn).
  handle('runners:interrupt', (key, text) => hub.interrupt(word(key, 'The task'), typeof text === 'string' ? text : ''))
  // The model and the effort a task's agent works with now, for its status line.
  handle('runners:model', (key) => hub.model(word(key, 'The task')))
  // What waits in the agent's own queue, given back to change: the words, in the order they were queued.
  handle('runners:take-back', (key) => hub.takeBack(word(key, 'The task')))
  handle('runners:held', (key, action, index) => hub.held(word(key, 'The task'), action === 'send' ? 'send' : action === 'interrupt' ? 'interrupt' : 'drop', typeof index === 'number' && Number.isInteger(index) && index >= 0 ? index : undefined))
  handle('runners:picture', async (key, picture) => {
    const task = word(key, 'The task')
    const source = word(picture, 'The picture')
    if (path.isAbsolute(source) && deps.keepIn && attachmentPictureType(source)) {
      if (source.length > 2_000) return null
      const hasPicture = (entries: readonly import('@shared/runner').LogEntry[]) => entries.some(entry => entry.kind === 'you' && splitPictures(entry.text).files.includes(source))
      const history = await hub.history(task, true).catch(() => null)
      if (!hasPicture(history?.entries ?? []) && !hasPicture((await hub.detail(task).catch(() => null))?.log ?? [])) return null
      const file = await readAttachmentPicture(source, deps.keepIn, { olderProfiles: true, localReply: true })
      return file ? `data:${file.type};base64,${file.bytes.toString('base64')}` : null
    }
    const found = await hub.picture(task, source.slice(0, 200))
    return found ? `data:${found.type};base64,${found.data}` : null
  })
  handle('runners:answer', (key, requestId, decision) => hub.answer(word(key, 'The task'), word(requestId, 'The request'), decision as 'allow-once' | 'allow-always' | 'refuse'))
  handle('runners:yolo', (key, enabled, version) => {
    if (typeof enabled !== 'boolean') throw new Error('Choose whether to enable YOLO.')
    hub.setYolo(word(key, 'The task'), enabled, word(version, 'The setting'))
  })
  handle('runners:reply', (key, requestId, text) => hub.reply(word(key, 'The task'), word(requestId, 'The request'), typeof text === 'string' ? text : ''))
  handle('runners:hand-back', (key) => hub.handBack(word(key, 'The task')))
  handle('runners:offers', (key) => hub.offers(word(key, 'The task')))
  handle('runners:stop', (key) => hub.stop(word(key, 'The task')))
  handle('runners:end-commands', (key) => hub.endCommands(word(key, 'The task')))
  handle('runners:close', (key) => hub.close(word(key, 'The task')))
  handle('runners:pick-folder', () => deps.pickFolder())
  handle('runners:setup-hermes', () => hub.openHermesSetup(deps.draftTerminalOutput ?? (() => {})))
  handle('runners:review-claude-folder', request => hub.reviewClaudeFolder(startRequest(request), deps.draftTerminalOutput))
  handle('runners:reviewed-claude-start', key => hub.reviewedClaudeStart(word(key, 'The review')))
  handle('runners:close-draft-terminal', key => hub.closeDraftTerminal(word(key, 'The review')))
  // A task in a terminal of Togle's own: what it printed, the keys the person types, its size, and its words typed in.
  handle('runners:session-shell', key => hub.openSessionShell(word(key, 'The task')))
  handle('runners:terminal-panes', key => hub.terminalPanes(word(key, 'The task')))
  handle('runners:open-terminal-pane', key => hub.openTerminalPane(word(key, 'The task'), told))
  handle('runners:close-terminal-pane', (key, pane) => hub.closeTerminalPane(word(key, 'The task'), word(pane, 'The extra terminal')))
  handle('runners:terminal-read', (key) => hub.terminalRead(word(key, 'The task')))
  handle('runners:terminal-write', (key, data) => {
    if (typeof data !== 'string' || data.length > 65_536) throw new Error('That is not what a terminal is sent.')
    hub.terminalWrite(word(key, 'The task'), data)
  })
  handle('runners:terminal-resize', (key, cols, rows) => {
    const size = (value: unknown): number => (typeof value === 'number' && Number.isInteger(value) && value >= 2 && value <= 1000 ? value : NaN)
    if (Number.isNaN(size(cols)) || Number.isNaN(size(rows))) throw new Error('That is not a size.')
    hub.terminalResize(word(key, 'The task'), size(cols), size(rows))
  })
  handle('runners:terminal-words', (key) => hub.typeWords(word(key, 'The task')))
  // Settings → Agents → Add an agent, by its name and the command that starts it. A command for ACP is talked to directly;
  // any other runs in a terminal of Togle's own (commandIsAcp says which).
  handle('runners:add-agent', async (name, command) => {
    const problem = addedAgentProblem(name, command)
    if (problem) throw new Error(problem)
    const given = (name as string).trim()
    if (Object.values(KNOWN_AGENTS).some((known) => known.toLowerCase() === given.toLowerCase())) throw new Error(`Togle finds ${given} by itself.`)
    const added = deps.added?.() ?? []
    const base = agentIdOf(given, !commandIsAcp((command as string).trim()))
    let id = base
    for (let n = 2; hub.has(id) || added.some((agent) => agent.id === id); n++) id = `${base}-${n}`
    const agent: AddedAgent = { id, name: given, command: (command as string).trim() }
    await deps.saveAdded?.([...added, agent])
    hub.addBackend(addedBackend(agent, deps.version, told, deps.keepIn))
    return statusOf()
  })
  // An agent that refused a task until the person signs in (Cline, for one): the ways it offered, and Sign in, which the agent does
  // itself in its own page and answers when the person is done there.
  handle('runners:sign-in-choices', (runner) => (typeof runner === 'string' ? hub.signInChoices(runner) : []))
  handle('runners:cancel-codex-sign-in', runner => {
    if (typeof runner !== 'string' || profileAgent(runner) !== 'codex') throw new Error('Choose a Codex account.')
    const pending = signingIn.get(runner)
    if (!pending) return
    signingIn.delete(runner)
    pending.abort()
    loginChanged()
  })
  handle('runners:sign-in', async (runner, method) => {
    if (typeof runner !== 'string' || !hub.has(runner)) throw new Error('Pick an agent.')
    // Only the local account picker can request a new, isolated configuration.
    // An agent-provided sign-in method is always just a string.
    if (method && typeof method === 'object' && 'profile' in method) {
      const { profiles, loginProfile } = deps
      if (!loginProfile || (!profiles && method.profile !== 'default')) throw new Error('Account settings are unavailable on this computer.')
      const name = 'name' in method ? method.name : undefined
      if (name !== undefined && (method.profile !== 'add' || typeof name !== 'string')) throw new Error('Enter an account name.')
      const profile = method.profile === 'default' && setupAgent(runner) && (await hub.readAccount(runner, true)).state === 'signed-out'
        ? { id: runner, agent: runner, name: '', directory: '' }
        : method.profile === 'add' && profiles && (runner === 'claude' || runner === 'codex')
        ? await profiles.add(runner, name ?? nextAccountName(profiles.list, runner, profiles.defaultNames?.[runner]))
        : method.profile === 'resume' && profiles?.list.find(p => p.id === runner)
      if (!profile) throw new Error('Choose a Claude Code or Codex account.')
      if (method.profile === 'resume' && (await hub.readAccount(profile.id, true)).state !== 'signed-out')
        throw new Error('Check the selected profile before signing in again.')
      if (signingIn.has(profile.id)) return profile.id
      const controller = new AbortController()
      signingIn.set(profile.id, controller)
      failedSignIns.delete(profile.id)
      loginChanged()
      try {
        await loginProfile(profile, ok => {
          // A cancelled attempt may settle after a retry has already started.
          if (signingIn.get(profile.id) !== controller) return
          const finish = () => {
            if (signingIn.get(profile.id) !== controller) return
            signingIn.delete(profile.id)
            if (profile.agent === 'codex' && !hub.currentLogin(profile.id)?.tag) failedSignIns.add(profile.id)
            loginChanged()
          }
          // Codex already confirmed a successful login on this profile.
          if (ok && profile.agent === 'codex') finish()
          else void hub.readAccount(profile.id, true).then(finish, finish)
        }, controller.signal, hub)
      } catch (error) {
        if (signingIn.get(profile.id) !== controller) return profile.id
        signingIn.delete(profile.id)
        loginChanged()
        throw error
      }
      return profile.id
    }
    if (typeof method !== 'string' || !method) throw new Error('Pick a way to sign in.')
    await hub.signIn(runner, method)
  })
  // Settings → Agents → Add another agent: the agents on this computer and the ones of the ACP registry, with their commands.
  // Where a program is, remembered for a minute: the list is opened again and again, and each lookup starts a program.
  const lookup = rememberedWhere(deps.catalog?.whereIs ?? whereIs, 60_000)
  handle('runners:agent-catalog', () => agentCatalog({ added: deps.added?.() ?? [], fetchRegistry: deps.catalog?.registry ?? (() => fetchRegistry(deps.catalog?.registryFile)), whereIs: lookup }))
  // Edit, on an agent the person added: its command and nothing else. It keeps its name and its id, so how it runs stays what it
  // was: a command that would run it the other way (as a conversation, or in a terminal) is refused, and the agent is added again.
  // Its tasks that run stop with its program, and stay in the list as stopped, as when it is removed.
  handle('runners:edit-agent', async (id, command) => {
    const added = deps.added?.() ?? []
    const agent = typeof id === 'string' ? added.find((one) => one.id === id) : undefined
    if (!agent) throw new Error('That agent is not on Togle’s lists.')
    const problem = addedAgentProblem(agent.name, command)
    if (problem) throw new Error(problem)
    const line = (command as string).trim()
    if (commandIsAcp(line) === runsInTerminal(agent.id)) {
      throw new Error(commandIsAcp(line) ? `With that command ${agent.name} would be a conversation, not a terminal. Remove it and add it again with that command.` : `With that command ${agent.name} would run in a terminal, not as a conversation. Remove it and add it again with that command.`)
    }
    const edited: AddedAgent = { ...agent, command: line }
    await deps.saveAdded?.(added.map((one) => (one.id === agent.id ? edited : one)))
    await hub.removeBackend(agent.id)
    hub.addBackend(addedBackend(edited, deps.version, told, deps.keepIn))
    return statusOf()
  })
  // Remove: an agent the person added is forgotten. One Togle finds by itself is taken off its lists: it stays installed, its
  // tasks go on in it, and Settings can add it back.
  handle('runners:remove-agent', async (id) => {
    const added = deps.added?.() ?? []
    if (typeof id === 'string' && id in KNOWN_AGENTS) {
      if (!hub.has(id)) throw new Error(`${KNOWN_AGENTS[id]} is not on Togle’s lists.`)
      await deps.saveHidden?.([...hidden().filter((one) => one !== id), id])
      await hub.removeBackend(id)
      return statusOf()
    }
    if (typeof id === 'string' && isProfile(id) && deps.profiles) {
      await deps.profiles.remove(id)
      return statusOf()
    }
    if (!added.some((agent) => agent.id === id)) throw new Error('That agent is not on Togle’s lists.')
    await deps.saveAdded?.(added.filter((agent) => agent.id !== id))
    await hub.removeBackend(id as string)
    return statusOf()
  })
  handle('runners:restore-agent', async (id) => {
    if (typeof id !== 'string' || !(id in KNOWN_AGENTS)) throw new Error('Togle finds only Claude Code, Codex and Hermes by itself.')
    if (hub.has(id)) return statusOf()
    const backend = deps.backends ? deps.backends.find((one) => one.runner === id) : known(id)
    if (!backend) throw new Error(`${KNOWN_AGENTS[id]} is not set up in this version of Togle.`)
    await deps.saveHidden?.(hidden().filter((one) => one !== id))
    // Its tasks that went on while it was off the lists are Togle's own again.
    hub.addBackend(backend, true)
    return statusOf()
  })
  return hub
}
