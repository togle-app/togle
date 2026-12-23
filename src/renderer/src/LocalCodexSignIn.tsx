import { useEffect, useRef, useState } from 'react'
import { codexSwitchProblem, hasActiveTurn, type RunnerStatus, type TaskView } from '@shared/runner'

const api = window.togle

export function codexPaused(task: TaskView, agent?: RunnerStatus) {
  return !!(task.accountChanged || task.signedOut || agent?.signingIn || agent?.signInFailed ||
    agent?.login?.state === 'signed-out' || task.origin && agent?.login?.tag && task.origin !== agent.login.tag)
}

/** Local browser and Terminal logins both update the account on the profile.
 * A successful sign-in can still leave this particular conversation paused. */
export function LocalCodexSignIn({ task, agent, onContinue, onStop }: {
  task: TaskView; agent?: RunnerStatus; onContinue: () => void; onStop: () => Promise<void>
}) {
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [connected, setConnected] = useState('')
  const [checked, setChecked] = useState(false)
  const waiting = useRef(false)
  const login = agent?.login
  const paused = codexPaused(task, agent)
  const signedOut = login?.state === 'signed-out'
  const different = !!login?.tag && !!task.origin && task.origin !== login.tag
  const name = agent?.name || task.agent || 'Codex'
  const { runner, folder } = task

  // Returning from a browser or another terminal must bypass the display
  // cache. Main publishes the same observation to every open task window.
  useEffect(() => {
    let checking = false
    const check = () => {
      if (checking) return
      checking = true
      void api.runnerStatus(folder, runner).catch(() => {}).finally(() => { checking = false })
    }
    check()
    window.addEventListener('focus', check)
    const timer = paused && !different ? setInterval(check, 3000) : undefined
    return () => { clearInterval(timer); window.removeEventListener('focus', check) }
  }, [runner, folder, paused, different])
  useEffect(() => {
    setError('')
    setChecked(false)
    if (paused) {
      setConnected('')
      if (signedOut || different || agent?.signingIn) waiting.current = true
    } else if (login?.tag && waiting.current) {
      waiting.current = false
      setConnected(login.tag)
      const timer = setTimeout(() => setConnected(''), 10_000)
      return () => clearTimeout(timer)
    }
  }, [paused, signedOut, different, login?.tag, agent?.signingIn])

  const run = async (action: string, work: () => Promise<unknown>) => {
    if (busy) return
    setBusy(action)
    setError('')
    setChecked(false)
    try { await work() }
    catch (e) { setError((e instanceof Error ? e.message : String(e)).replace(/^Error invoking remote method '[^']+': (Error: )?/, '')) }
    finally { setBusy('') }
  }
  if (!paused) return connected && connected === login?.tag ? <div className="task-banner task-login-success" role="status">
    <span>Signed in to {name}. {task.mine ? 'You can continue this chat. No message was sent.' : 'You can continue this conversation.'}</span>
  </div> : null

  const problem = different && task.accountChanged ? codexSwitchProblem(task) : undefined
  const opening = busy === 'login' || agent?.signingIn
  const message = different
    ? <>{name} is signed in with a different ChatGPT account. {problem || 'Continuing will share this chat’s history with that account.'}</>
    : opening ? <>Finish signing in to {name} in your browser.</>
    : checked && signedOut ? <>{name} is still signed out. Try signing in again.</>
    : agent?.signInFailed ? <>Togle couldn’t confirm the sign-in to {name}. Check again or retry.</>
    : signedOut ? <>{name} is signed out on this computer.</>
    : task.signedOut && login?.tag ? <>Codex rejected this sign-in. Sign out in Terminal and sign in again.</>
    : <>Togle can’t confirm the ChatGPT account for this conversation. Check your sign-in in Codex.</>
  return <div className="task-banner signed-out local-codex-login" role="group" aria-label="Codex account">
    <span role={error ? 'alert' : 'status'}>{error || message}</span>
    <span className="row">
      {different && task.accountChanged && !problem && <button type="button" className="primary small" disabled={!!busy}
        onClick={() => void run('switch', async () => {
          if (await api.continueCodexSession(task.key, login.tag)) onContinue()
        })}>{busy === 'switch' ? 'Checking…' : 'Continue with this account…'}</button>}
      {different && <button type="button" className="small" disabled={!!busy}
        onClick={() => void run('new', () => api.openTaskBox({ runner, folder, newTask: true }))}>New Codex task</button>}
      {!different && signedOut && !opening && <button type="button" className="primary small" disabled={!!busy}
        onClick={() => void run('login', () => api.signInAgent(runner, { profile: agent?.profile ? 'resume' : 'default' }))}>Sign in with ChatGPT</button>}
      {!different && <button type="button" className="small" disabled={!!busy}
        onClick={() => void run('check', async () => {
          const status = (await api.runnerStatus(folder, runner)).find(row => row.runner === runner)
          if (status?.login?.state === 'signed-out') setChecked(true)
          else if (!status?.login?.tag) setError('Togle still can’t confirm your account. Check the sign-in in Codex.')
        })}>{busy === 'check' ? 'Checking…' : 'Check again'}</button>}
      {agent?.signingIn && <button type="button" className="small" disabled={!!busy}
        onClick={() => void run('cancel', () => api.cancelCodexSignIn(runner))}>Cancel</button>}
      {task.mine && hasActiveTurn(task) && <button type="button" className="small" disabled={!!busy}
        onClick={() => void run('stop', onStop)}>Stop</button>}
    </span>
  </div>
}
