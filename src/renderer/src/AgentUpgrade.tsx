import { useEffect, useState } from 'react'
import { profileAgent } from '@shared/agent-account'
import { agentTitle, sameUpgrade, upgradeAction, upgradeBusy, upgradeChanged, upgradeFailed, type AgentUpgrade } from '@shared/agent-upgrade'
import { FormOver } from './Rows'
import { useKeptState } from './kept'

export interface UpgradeTarget {
  plan: AgentUpgrade
  host?: { device: string; name: string; token: string }
}

export function offerFor(runner: string, upgrades?: (AgentUpgrade | undefined)[]) {
  return upgrades?.find(plan => plan && plan.agent === profileAgent(runner) && (plan.kind === 'install' || runner === plan.agent))
}

export function UpgradeDetails({ plan, host }: UpgradeTarget) {
  return <>
    <p>{agentTitle(plan.agent)} {plan.from} → <strong>{plan.to}</strong> on {host?.name ?? 'this computer'}.</p>
    {plan.kind === 'install' && <p>Togle will download a verified copy for your {agentTitle(plan.agent)} profiles. Your system installation stays in place.</p>}
    {plan.agent === 'codex' && <p>Save anything typed directly into Codex terminals. Idle sessions may need to reconnect. Togle checks for active turns first.</p>}
    {plan.pin && <p>Codex will pin its shared server to this CLI version. To return to automatic updates, run <code>codex app-server daemon update</code> on this device.</p>}
  </>
}

export async function runUpgrade({ plan, host }: UpgradeTarget): Promise<string> {
  try {
    if (host) {
      const runner = await window.togle.reachAgentSetup(host.device, {
        token: host.token, id: crypto.randomUUID(), action: 'upgrade', runner: plan.agent, plan
      })
      if (runner !== plan.agent) throw new Error(upgradeChanged)
    } else await window.togle.upgradeAgent(plan)
  } catch (error) {
    const detail = error instanceof Error ? error.message : ''
    throw new Error([upgradeChanged,upgradeBusy].find(problem => detail.endsWith(problem)) ?? upgradeFailed)
  }
  return agentTitle(plan.agent) + ' ' + plan.to + ' is ready on ' + (host?.name ?? 'this computer') + '.'
}

type Progress = { dismissed?: true; busy?: true; done?: string; problem?: string }

/** Show a repair only on a provider version failure. Keep it through a
 * server restart without queuing or resending the failed turn. */
export function UpgradeRecovery({ session, issue, plan, host, blocked, active, review }: {
  session: string
  issue?: string
  plan?: AgentUpgrade
  host?: { device: string; name: string; token?: string }
  blocked?: boolean
  active: boolean
  review?: () => void
}) {
  const [progress,set] = useKeptState<Progress | undefined>('upgrade:' + session, undefined)
  const [offer,confirm] = useState<UpgradeTarget>()
  useEffect(() => {
    if (active && !progress?.busy) set(undefined)
  }, [active,progress?.busy,set])
  const available = !blocked && plan && (!host || host.token)
  const current = offer && available && sameUpgrade(offer.plan,plan) &&
    host?.device === offer.host?.device && host?.token === offer.host?.token
  async function start() {
    if (!current || !offer || progress?.busy) return
    confirm(undefined)
    set({busy:true})
    try { set({ done: await runUpgrade(offer) }) }
    catch (error) { set({ problem:(error as Error).message }) }
  }
  if (active || progress?.dismissed || (!issue && !progress)) return null
  if (progress?.done) return <div className="task-banner task-login-success" role="status">
    <span>{progress.done} Your message hasn’t been resent.</span>
    {review && <button type="button" className="small" onClick={() => { set({dismissed:true}); review() }}>Review message</button>}
    <button type="button" className="ghost small" onClick={() => set({dismissed:true})}>Dismiss</button>
  </div>
  if (progress?.busy) return <div className="task-banner" role="status"><span>Checking for active work and updating on {host?.name ?? 'this computer'}…</span></div>
  return <div className="task-banner" role="status">
    <span>{progress?.problem || issue} {!plan && !progress?.problem && (host
      ? 'Check for agent updates on ' + host.name + ' or update Togle on the host.'
      : 'Check the CLI version or update Togle for newer releases.')}</span>
    {plan && <button type="button" className="primary small" disabled={!available}
      onClick={() => confirm({plan,host: host?.token ? {...host,token:host.token} : undefined})}>{upgradeAction(plan)}</button>}
    {progress?.problem && <button type="button" className="ghost small" onClick={() => set(undefined)}>Dismiss</button>}
    {offer && <FormOver label={upgradeAction(offer.plan)} onClose={() => confirm(undefined)} onSubmit={() => void start()}>
      <h3>{upgradeAction(offer.plan)}?</h3>
      <UpgradeDetails {...offer} />
      {!current && <p className="error">{upgradeChanged}</p>}
      <div className="row">
        <button type="button" className="small" onClick={() => confirm(undefined)}>Cancel</button>
        <button type="submit" className="primary small" disabled={!current}>{upgradeAction(offer.plan)}</button>
      </div>
    </FormOver>}
  </div>
}
