import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { profileAgent } from '@shared/agent-account'
import { setupTimeout, validClaudeCode, type AgentSetupRequest } from '@shared/agent-setup'
import type { DeviceTasks } from '@shared/reach'
import { CodexSignIn } from './CodexSignIn'

const api = window.togle
const SetupTerminal = lazy(async () => ({ default: (await import('./TerminalView')).TerminalView }))

export function HermesSetup({ terminal, device, online, where, close }: {
  terminal: string; device?: string; online: boolean; where: string; close(): void
}) {
  return <>
    <strong className="taskbox-review-title">Set up Hermes on {where}</strong>
    <p className="taskbox-context">Choose a provider and model in Hermes, then return to your draft.</p>
    <div className="taskbox-trust-terminal">
      <Suspense fallback={<p role="status">Opening Hermes…</p>}>
        <SetupTerminal taskKey={terminal} remoteDevice={device} hermesSetup remoteOnline={online} />
      </Suspense>
    </div>
    <div className="taskbox-trust-actions">
      <button type="button" className="small" onClick={close}>Back to draft</button>
    </div>
  </>
}

export function canSignIn(device?: DeviceTasks, runner?: string): boolean {
  if (!device?.online || device.role === 'phone' || device.canAct !== true || device.updateRequired || !runner) return false
  const offer = device.start
  if (offer?.agents.find(a => a.runner === runner)?.login?.state !== 'signed-out') return false
  return profileAgent(runner) === 'codex' ? offer.codexDeviceLogin === true
    : profileAgent(runner) === 'claude' && offer.setup?.claude === true
}

type Props = { device: DeviceTasks; runner: string; taskBox?: boolean }

export function AgentSignIn(props: Props) {
  const { device, runner } = props
  if (!device.start || !canSignIn(device, runner)) return null
  if (profileAgent(runner) === 'codex') return <CodexSignIn {...props} />
  return <ClaudeSignIn key={[device.device, device.start.token, runner].join(':')} {...props} token={device.start.token} />
}

function ClaudeSignIn({ device, runner, taskBox, token }: Props & { token: string }) {
  const [phase, setPhase] = useState<'idle' | 'opening' | 'browser' | 'checking'>('idle')
  const [error, setError] = useState('')
  const code = useRef<HTMLInputElement>(null)
  const active = useRef<AgentSetupRequest | undefined>(undefined)
  const submitted = useRef(false)
  const cancelling = useRef<Promise<unknown> | undefined>(undefined)
  const target = device.device
  const result = device.start?.setup?.result
  const label = device.start?.agents.find(a => a.runner === runner)?.name || 'Claude Code'

  const stop = useCallback((cancel: boolean) => {
    if (code.current) code.current.value = ''
    const request = active.current
    active.current = undefined
    submitted.current = false
    if (cancel && request) cancelling.current = api.reachAgentSetup(target, { ...request, action: 'cancel' }).catch(() => {})
  }, [target])
  const clear = useCallback((cancel: boolean, message = '') => {
    stop(cancel)
    setPhase('idle')
    setError(message)
  }, [stop])
  useLayoutEffect(() => () => stop(!submitted.current), [stop])
  useEffect(() => taskBox ? api.onTaskBoxHidden(() => clear(!submitted.current)) : undefined, [clear, taskBox])
  useEffect(() => {
    if (phase === 'idle') return
    const timer = setTimeout(() => clear(true, 'Sign-in expired. Try again.'), setupTimeout)
    return () => clearTimeout(timer)
  }, [phase, clear])
  useEffect(() => {
    if (!result || result.id !== active.current?.id || result.runner !== runner) return
    clear(false, result.state === 'connected' ? '' : result.state === 'expired' ? 'Sign-in expired. Try again.' : 'Claude Code could not confirm sign-in. Try again.')
  }, [result, runner, clear])

  const start = async () => {
    if (active.current) return
    const request: AgentSetupRequest = { action: 'sign-in', id: crypto.randomUUID(), runner, token }
    active.current = request
    setError('')
    setPhase('opening')
    try {
      if (cancelling.current) await cancelling.current
      if (active.current !== request) return
      await api.reachAgentSetup(target, request)
      if (active.current === request) setPhase('browser')
    } catch {
      if (active.current === request) clear(true, 'Couldn’t open Claude sign-in. Check Claude Code on that device.')
    }
  }
  const submit = async () => {
    const request = active.current
    if (phase !== 'browser' || submitted.current || !request || !code.current) return
    const value = code.current.value.trim()
    code.current.value = ''
    if (!validClaudeCode(value)) {
      setError('Enter only the one-time code from Claude.')
      code.current.focus()
      return
    }
    setError('')
    submitted.current = true
    setPhase('checking')
    try {
      await api.reachAgentSetup(target, { ...request, action: 'submit', code: value })
    } catch {
      if (active.current === request) clear(true, 'Couldn’t confirm the code. Try signing in again.')
    }
  }

  return <div role="group" aria-label="Sign in to Claude Code" className="task-banner signed-out claude-sign-in">
    <span role="status">{error || (phase === 'idle' ? <>{label} is signed out on <b>{device.name}</b>.</>
      : phase === 'opening' ? 'Opening Claude in your browser…'
      : phase === 'checking' ? <>Checking sign-in on <b>{device.name}</b>…</>
      : <>Finish signing in to {label} on <b>{device.name}</b> in your browser. If Claude gives you a code, paste it here.</>)}</span>
    <span className="row">
      {phase === 'idle' ? <button type="button" className="primary small" onClick={() => void start()}>Sign in with Claude</button> : <>
        {phase === 'browser' && <>
          <input ref={code} type="password" autoComplete="off" spellCheck={false} maxLength={769} placeholder="One-time code"
            aria-label="One-time code from Claude" onKeyDown={event => {
              if (event.key === 'Enter') { event.preventDefault(); event.stopPropagation(); void submit() }
            }} />
          <button type="button" className="small primary" onClick={() => void submit()}>Confirm</button>
        </>}
        <button type="button" className="small" onClick={() => clear(true)}>Cancel</button>
      </>}
    </span>
  </div>
}
