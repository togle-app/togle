import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { CODEX_DEVICE_PAGE, CODEX_LOGIN_MS, validDeviceCode, type CodexLoginRequest } from '@shared/codex-login'
import type { DeviceTasks } from '@shared/reach'

const api = window.togle
const help = 'Check that device code login is enabled in ChatGPT Settings → Security. Your workspace admin may need to enable it.'

type Props = { device: DeviceTasks; runner: string; taskBox?: boolean }

/** Keep the challenge confined to the view which explicitly requested it. */
export function CodexSignIn({ device, runner, taskBox }: Props) {
  const offer = device.start
  if (!offer?.codexDeviceLogin || !device.online || device.role === 'phone') return null
  return <SignInPrompt key={[device.device, offer.token, runner].join(':')} device={device}
    token={offer.token} runner={runner} taskBox={taskBox} />
}

function SignInPrompt({ device, runner, token, taskBox }: Props & { token: string }) {
  const active = useRef<CodexLoginRequest | undefined>(undefined)
  const browser = device.start?.codexBrowserLogin === true
  const [waiting, setWaiting] = useState<'browser' | 'start'>()
  const cancelling = useRef<Promise<void> | undefined>(undefined)
  const [code, setCode] = useState('')
  const [copied, setCopied] = useState<boolean>()
  const [error, setError] = useState('')
  const target = device.device
  const result = device.start?.codexLoginResult

  const stop = useCallback((cancel: boolean, dismiss = false) => {
    const request = active.current
    if (!request) return
    active.current = undefined
    if (cancel) cancelling.current = api.reachCodexLogin(target, { ...request, action: 'cancel', ...(dismiss ? { dismiss: true } : {}) }).then(() => undefined, () => undefined)
  }, [target])
  const clear = useCallback((cancel: boolean, message = '') => {
    stop(cancel)
    setWaiting(undefined)
    setCode('')
    setCopied(undefined)
    setError(message)
  }, [stop])

  // A fresh profile can arrive before the browser acknowledgement. Let the
  // main process finish an already submitted approval when this view goes away.
  useLayoutEffect(() => () => stop(true, true), [stop])
  useEffect(() => taskBox ? api.onTaskBoxHidden(() => { stop(true, true); clear(false) }) : undefined, [taskBox, clear, stop])
  useEffect(() => {
    if (!waiting) return
    const timer = setTimeout(() => clear(true, 'Sign-in expired. Try again.'), CODEX_LOGIN_MS)
    return () => clearTimeout(timer)
  }, [waiting, clear])
  useEffect(() => {
    if (!result || result.id !== active.current?.id || result.runner !== runner) return
    clear(false, result.state === 'connected' ? '' : result.state === 'expired'
      ? 'Sign-in expired. Try again.' : active.current.action === 'browser'
        ? 'Browser sign-in didn’t finish.' : 'Sign-in did not finish. ' + help)
  }, [result, runner, clear])

  const start = async (action: 'start' | 'browser') => {
    if (action === 'start' && active.current?.action === 'browser') stop(true)
    if (active.current) return
    const request: CodexLoginRequest = { action, id: crypto.randomUUID(), token, runner }
    active.current = request
    setError('')
    setWaiting(action)
    try {
      // Switching methods first releases the host's single pending login.
      if (cancelling.current) await cancelling.current
      if (active.current !== request) return
      const value = await api.reachCodexLogin(target, request)
      if (active.current !== request || action === 'browser') return
      if (!validDeviceCode(value)) throw new Error()
      setCode(value)
    } catch {
      if (active.current === request) clear(true, action === 'browser' ? 'Couldn’t open browser sign-in.'
        : 'Couldn’t start sign-in. Make sure Codex is up to date on that device. ' + help)
    }
  }

  const verify = async () => {
    const request = active.current
    if (!request || !code) return
    if (copied !== false) {
      try { await navigator.clipboard.writeText(code) } catch {
        if (request === active.current) setCopied(false)
        return
      }
      if (request !== active.current) return
      setCopied(true)
    }
    api.openExternal(CODEX_DEVICE_PAGE)
  }

  const agent = device.start?.agents.find(a => a.runner === runner)
  const label = agent?.profile ? 'Codex · ' + agent.profile : 'Codex'
  return <div className="task-banner signed-out codex-sign-in" role="group" aria-label="Sign in to Codex">
    <span role="status">
      {error || (!waiting ? <>{label} is signed out on <b>{device.name}</b>.</>
        : waiting === 'browser' ? <>Finish signing in to {label} on <b>{device.name}</b> in your browser.</>
        : !code ? <>Requesting a code from <b>{device.name}</b>…</>
        : <>{copied === false ? 'Copy manually and enter' : copied ? 'Paste' : 'Enter'} <code>{code}</code> only at auth.openai.com to sign in on <b>{device.name}</b>.
          {copied && <> If blocked, check ChatGPT Settings → Security.</>}</>)}
    </span>
    <span className="row">
      {!waiting && <button type="button" className="primary small" onClick={() => void start(browser ? 'browser' : 'start')}>
        {error && !browser ? 'Try again' : 'Sign in with ChatGPT'}
      </button>}
      {(waiting === 'browser' || (browser && error)) && <button type="button" className="small" onClick={() => void start('start')}>
        Use device code
      </button>}
      {code && <button type="button" className="primary small" onClick={() => void verify()}>
        {copied === false ? 'Open ChatGPT' : 'Copy code & open ChatGPT'}
      </button>}
      {waiting && <button type="button" className="small" onClick={() => clear(true)}>Cancel</button>}
    </span>
  </div>
}
