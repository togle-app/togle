import { useEffect, useState } from 'react'
import { geniDate } from '@shared/geni'
import { noticeCount, otherNotices } from '@shared/geni-client'
import { assistantName } from '@shared/geni-presence'
import { upcoming } from '@shared/geni-logic'
import { Icon } from '../Icon'
import { GeniMark, ToolButton } from './Common'
import { useGeni } from './desktop'
import './geni.css'

const loadPanel = () => import('./Panel')
const prepare = () => { void loadPanel().catch(() => {}) }

export function GeniButton() {
  const { open, toggle, status, view, call, nav, state, now } = useGeni()
  const count = call.listening ? 0 : noticeCount(view) + otherNotices(view)
  const display = state.offline ? 'offline' : status
  const name = assistantName(view)
  const ask = 'Ask ' + name
  return <>
    {!!call.recordingSince && <button className="g-rec-indicator" onClick={nav.showLive} title="Return to live recording">
      <Icon name="record" size={12} />Recording</button>}
    {!open && <button className="g-trigger" aria-expanded={false} aria-controls="geni-panel" aria-label={ask} data-state={display}
      title={now ? ask + ' · ' + now.status + ' · ' + now.context : ask + ' · ' + display}
      onPointerEnter={prepare} onFocus={prepare} onClick={toggle}>
      <GeniMark state={display} /><span>{display === 'paused' ? name + ' paused' : display === 'offline' ? name + ' offline' :
        now?.active.length ? name + ' · ' + now.headline : ask}</span>
      {count > 0 && display === 'online' && <span className="g-count" aria-label={count + ' to review'}>{count > 9 ? '9+' : count}</span>}
    </button>}
  </>
}

/** Keep the ordinary meetings browser the main way to see notes. */
export function MeetingPlan() {
  const { view, state, client, show } = useGeni()
  if (!view?.enabled || state.live) return null
  const next = upcoming(view.events, view.now)[0]
  const run = (action: 'prepare' | 'schedule' | 'open') => {
    client.meeting(action === 'open' ? next?.id : undefined)
    if (action !== 'open') void client.run('/' + action)
    show()
  }
  return <div className="g-plan">
    {next && <button className="g-plan-next" onClick={() => run('open')}>
      <Icon name="calendar" size={16} /><span><b>{next.title}</b><small>{geniDate(next.start!, view.zone)}</small></span>
    </button>}
    <div className="g-actions">
      <button onClick={() => run('prepare')}><Icon name="sparkle" />Prepare</button>
      <button onClick={() => run('schedule')}><Icon name="calendar" />Schedule</button>
    </div>
  </div>
}

/** The status indicator and meeting controls work immediately. Load the
 * review screens on first use and keep them mounted to preserve drafts. */
export function GeniPanel() {
  const { open, setOpen, view } = useGeni()
  const [Panel, ready] = useState<typeof import('./Panel').Panel>()
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    if (!open || Panel) return
    let ignore = false
    setFailed(false)
    void loadPanel().then(module => {
      if (!ignore) ready(() => module.Panel)
    }, () => { if (!ignore) setFailed(true) })
    return () => { ignore = true }
  }, [open, Panel])
  if (Panel) return <Panel />
  if (!open) return null
  return <aside className="g-panel" aria-label={'Ask ' + assistantName(view)} id="geni-panel" aria-busy={!failed}>
    <header className="g-head">
      <b className="g-grow">Ask {assistantName(view)}</b>
      <ToolButton title="Close Geni" icon="close" onClick={() => setOpen(false)} />
    </header>
    <div className="g-scroll" role="status">{failed ? 'Geni couldn’t open. Restart Togle to try again.' : 'Opening Geni…'}</div>
  </aside>
}
