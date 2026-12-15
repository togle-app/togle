import { useEffect, useRef, useState } from 'react'
import { geniError } from '@shared/geni'
import type { GeniNative } from '@shared/geni-review'
import { operationTitle } from '@shared/geni-operations'
import { Heading, Links } from './Common'
import { desktopPlan, type ReviewPlan } from './desktop-actions'
import { useGeni } from './desktop'

/** Render the exact operation for the desktop owner. Only the review's
 * button enters this code path. Never let incoming chat trigger a write. */
export function NativeReview({ proposal, epoch }: { proposal: GeniNative; epoch: string }) {
  const manager = useGeni()
  const { state, client, view } = manager
  const [initial] = useState({ view: view!, call: state.live ?? '' })
  const [plan, setPlan] = useState<ReviewPlan>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const active = useRef(true)
  useEffect(() => {
    active.current = true
    let ignore = false
    void desktopPlan(initial.view, proposal, initial.call).then(plan => {
      if (!ignore) setPlan(plan)
    }, e => { if (!ignore) setError(geniError(e)) })
    return () => { ignore = true; active.current = false }
  }, [initial, proposal])
  const valid = () => {
    const latest = client.get()
    if (!latest.view || latest.offline || latest.view.epoch !== epoch || (latest.live ?? '') !== initial.call) return false
    if (plan?.target && !latest.view.sessions.some(s => s.id === plan.target!.id && s.version === plan.target!.version)) return false
    return latest.view.enabled && latest.view.connection.available && !latest.view.paused &&
      (!plan?.refreshed || latest.view.connection.tools)
  }
  const run = async () => {
    if (!plan?.run || busy) return
    const page = client.page
    setBusy(true)
    try {
      await client.refresh()
      if (!active.current || page !== client.page || !valid()) return
      await plan.run(manager)
      if (!active.current || page !== client.page || client.get().error) return
      client.back()
      if (plan.refreshed) client.tell('Done · ' + plan.title)
      void client.refresh()
    } catch (err) { if (active.current) setError(geniError(err)) }
    finally { if (active.current) setBusy(false) }
  }
  return <>
    <Heading>{plan?.title || operationTitle(proposal.operation)}</Heading>
    {plan?.detail && <section className="g-confirm"><p className="g-body">{plan.detail}</p></section>}
    {plan?.target && <Links ids={[plan.target.id]} />}
    {error ? <p className="g-danger" role="alert">{error}</p> : !plan ? <p>Checking availability…</p> :
      !valid() ? <p className="g-sub">This action is no longer available. Request a fresh suggestion.</p> :
        plan.run && <div className="g-actions">
          <button onClick={client.back} disabled={busy}>Cancel</button>
          <button className={'primary' + (plan.danger ? ' stop' : '')} disabled={busy || state.busy}
            onClick={() => void run()}>{busy ? 'Checking…' : plan.label}</button>
        </div>}
  </>
}
