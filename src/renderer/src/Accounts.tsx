import { useEffect, useState } from 'react'
import type { ApiConnection, Settings, SubscriptionAccount } from '@shared/types'
import { modelSourceId } from '@shared/model-selection'

const api = window.togle
const message = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')

/**
 * The key connections on this computer, kept up to date. `read` turns true with the first answer: an empty list
 * before that is not "none connected", and nothing should be offered on its strength.
 */
export function useKeyConnectionsRead() {
  const [connections, setConnections] = useState<ApiConnection[]>([])
  const [error,setError] = useState('')
  const [retry,setRetry] = useState(0)
  const [read, setRead] = useState(false)
  useEffect(() => {
    let current = true, revision = 0
    const refresh = (): void => {
      const asked = ++revision
      void api.apiConnections().then(
        list => { if (current && asked === revision) { setConnections(list); setError(''); setRead(true) } },
        failure => { if (current && asked === revision) { setError(message(failure)); setRead(true) } })
    }
    refresh()
    const off = api.onApiConnectionsChanged(refresh)
    return () => { current = false; off() }
  }, [retry])
  return { connections, read, error, refresh: () => { setRead(false); setRetry(value => value+1) } }
}

export const useKeyConnections = (): ApiConnection[] => useKeyConnectionsRead().connections

/**
 * The plan sign-ins on this computer (ChatGPT's: Togle has no Claude sign-in), kept up to date. `read` turns true with
 * the first answer, as for the key connections.
 */
export function useAccounts() {
  const [accounts, setAccounts] = useState<SubscriptionAccount[]>([])
  const [read, setRead] = useState(false)
  const [settings, setSettings] = useState<Settings>()
  const [error, setError] = useState('')
  const [retry, setRetry] = useState(0)
  useEffect(() => {
    let active = true, revision = 0, settingsChanged = false
    const refresh = (): void => {
      const current = ++revision
      void api.subscriptionAccounts().then(
        value => { if (active && revision === current) { setAccounts(value); setError(''); setRead(true) } },
        error => { if (active && revision === current) { setError(message(error)); setRead(true) } })
    }
    refresh()
    void api.getSettings().then(value => { if (active && !settingsChanged) setSettings(value) }, () => {})
    const off = api.onAccountsChanged(refresh), changed = api.onSettingsChanged(value => { settingsChanged = true; setSettings(value) })
    return () => { active = false; off(); changed() }
  }, [retry])
  return { accounts, settings, error, read, globalId: settings ? modelSourceId(settings) : '', refresh: () => { setRead(false); setRetry(value => value + 1) } }
}
