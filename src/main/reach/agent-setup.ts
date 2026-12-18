import { upgradeMessage, validUpgrade, type AgentUpgrade } from '@shared/agent-upgrade'
import { setupAgent, setupProviders, setupTimeout, validSetupSelection, type AgentSetupOffer, type AgentSetupRequest, type SetupResult } from '@shared/agent-setup'
import { profileAgent, type ProfileAgent } from '@shared/agent-account'
import type { RunnerStatus } from '@shared/runner'
import type { HostedTerminal } from './terminal'
import { claudeAuthorization, type ClaudeChallenge } from '../runners/claude-login'

export interface SetupActions {
  available: readonly ProfileAgent[]
  install(agent: ProfileAgent, signal: AbortSignal): Promise<void>
  upgrade?(plan: AgentUpgrade, signal: AbortSignal, allowed: () => boolean): Promise<void>
  add?(agent: ProfileAgent, allowed: () => boolean): Promise<string>
  signIn(runner: string, signal: AbortSignal): Promise<ClaudeChallenge>
  rename?(runner: string, name: string, allowed: () => boolean): Promise<void>
  hermes?(checkAccess: () => void): Promise<HostedTerminal>
}

type Request = {
  device: string
  request: Pick<AgentSetupRequest, 'action' | 'id' | 'token' | 'runner'>
  allowed: () => boolean
  controller: AbortController
  timer: NodeJS.Timeout
  submit?: (code: string) => void
}

export class ServerAgentSetup {
  private active?: Request
  private last?: { device: string; token: string; result: SetupResult }
  private cancelled?: string
  constructor(private readonly changed: () => void) {}

  offer(device: string, token: string, status: RunnerStatus[], actions: SetupActions): AgentSetupOffer {
    const installed = (runner: string) => status.some(agent => agent.runner === runner && agent.installed && !agent.removed)
    const profiles = actions.add ? setupProviders.filter(installed) : []
    const install = actions.available.filter(runner => status.some(a => a.runner === runner && !a.installed && !a.removed) && !installed(runner))
    const upgrades = actions.upgrade ? setupProviders.flatMap(agent => {
      const plan = status.find(row => row.runner === agent && row.installed && !row.removed)?.upgrade
      return plan && plan.agent === agent && validUpgrade(plan) ? [plan] : []
    }) : []
    const claude = status.some(a => profileAgent(a.runner) === 'claude' && a.installed)
    return { install, profiles, ...(upgrades.length ? { upgrades } : {}), ...(claude ? { claude: true } : {}),
      ...(actions.rename && status.some(a => a.installed && a.profile) ? { rename: true } : {}),
      ...(actions.hermes && installed('hermes') ? { hermes: true } : {}),
      ...(claude && this.last?.device === device && this.last.token === token ? { result: this.last.result } : {}) }
  }

  /** A single operation owns the current grant. Browser links and codes
   * are confined to the direct, encrypted request and its reply. */
  async request(device: string, request: AgentSetupRequest, actions: SetupActions, allowed: () => boolean) {
    const { action, id, token, runner } = request
    const active = this.active
    const matches = active?.device === device && active.request.id === id && active.request.token === token &&
      active.request.runner === runner && active.request.action === 'sign-in'
    if (!allowed()) throw new Error('Setup is no longer available.')
    if (action === 'cancel') {
      this.cancelled = id
      if (matches) this.drop(active)
      return {}
    }
    if (action === 'submit') {
      if (!matches || !active.submit || !active.allowed()) throw new Error('This sign-in has ended.')
      const submit = active.submit
      active.submit = undefined
      submit(request.code)
      return {}
    }
    if (active || id === this.cancelled) throw new Error('Another setup is in progress.')
    const controller = new AbortController()
    const timer = setTimeout(() => this.finish(operation, 'expired'), setupTimeout)
    timer.unref()
    const operation: Request = this.active = { device, request: { action, id, token, runner }, allowed, timer, controller }
    const current = () => this.active === operation && allowed()
    try {
      if (request.action === 'rename') {
        if (!actions.rename) throw new Error()
        await actions.rename(runner, request.name, current)
        if (!current()) throw new Error()
        this.drop(operation)
        this.changed()
        return {}
      }
      if (request.action === 'upgrade') {
        if (!actions.upgrade || !validUpgrade(request.plan) || request.plan.agent !== runner) throw new Error()
        await actions.upgrade(request.plan, controller.signal, current)
        if (!current()) throw new Error()
        this.drop(operation)
        this.changed()
        return { setupRunner:runner }
      }
      if (action === 'install' || action === 'add') {
        if (!setupAgent(runner)) throw new Error()
        if (action === 'install') await actions.install(runner, controller.signal)
        const selected = action === 'add' ? await actions.add?.(runner, current) : runner
        if (!current() || !validSetupSelection(request, selected)) throw new Error()
        this.drop(operation)
        this.changed()
        return { setupRunner: selected }
      }
      this.last = undefined
      const login = await actions.signIn(runner, controller.signal)
      if (!current() || !claudeAuthorization(login.authUrl)) throw new Error()
      operation.submit = code => login.submit(code)
      void login.completed.then(ok => this.finish(operation, ok ? 'connected' : 'failed'), () => this.finish(operation, 'failed'))
      return { claudeAuthUrl: login.authUrl }
    } catch (error) {
      this.drop(operation)
      if (action === 'upgrade') throw new Error(upgradeMessage(error))
      throw new Error('Could not complete setup.')
    }
  }

  check(): void {
    if (this.active && !this.active.allowed()) this.drop(this.active)
  }

  close(device?: string): void {
    if (this.active && (!device || device === this.active.device)) this.drop(this.active)
    if (!device || device === this.last?.device) this.last = undefined
  }

  private drop(op: Request): void {
    if (this.active !== op) return
    this.active = undefined
    clearTimeout(op.timer)
    op.controller.abort()
  }

  private finish(op: Request, state: SetupResult['state']): void {
    if (this.active !== op) return
    const { id, runner, token, action } = op.request
    if (action === 'sign-in' && op.allowed()) this.last = { device: op.device, token, result: { id, runner, state } }
    this.drop(op)
    this.changed()
  }
}
