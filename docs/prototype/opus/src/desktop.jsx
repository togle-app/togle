import { useState } from 'react'
import { NOW, ago } from './data'
import { Agent, Icon, Logo, Mark } from './icons'
import { IconBtn, NotYet, Toasts } from './parts'
import { AskBar, GeniButton, GeniPanel } from './geni'
import { Today } from './today'
import { Inbox } from './inbox'
import { Calendar } from './calendar'
import { SessionView } from './terminal'
import { DeviceView, DevicesView, SettingsView, sorted } from './devices'
import { hostOf } from './shell'
import { desk, isReady, newShell, nextEvent, offerSetup, openView, sessionsOn, useStore, waiting } from './store'

function You() {
  const s = useStore()
  const { view } = s.desk
  const next = nextEvent(s)
  const mail = isReady(s, 'inbox')
  const done = s.setup.stage === 'done'
  const dates = isReady(s, 'calendar') && s.setup.stage !== 'google' && s.setup.stage !== 'browser'
  const need = isReady(s, 'agents') ? waiting(s).filter(q => q.kind !== 'reply' || mail).filter(q => q.kind !== 'overlap' || dates).length : 0
  const people = Object.values(s.threads).filter(t => t.group === 'you').length
  const rows = [
    ['today', 'Today', 'today', need ? <span className="count" key="c">{need}</span> : null],
    ['inbox', 'Inbox', 'inbox', mail ? people ? `${people} to answer` : 'All answered' : 'Not connected'],
    ['calendar', 'Calendar', 'calendar', dates ? next ? `In ${ago(next.start - NOW)}` : '' : 'Not connected']
  ]
  return (
    <section>
      <h2><button type="button" onClick={() => done ? openView('settings') : offerSetup()} title="Accounts">You</button><small>{mail ? 'Work, Personal' : ''}</small></h2>
      <ul>{rows.map(([id, name, icon, tail]) => <li key={id}><button type="button" className="nav-row" aria-current={view === id ? 'page' : undefined} onClick={() => done ? openView(id) : offerSetup()}><Icon name={icon} size={17} /><b>{name}</b><small>{tail}</small></button></li>)}</ul>
    </section>
  )
}

function Tree() {
  const s = useStore()
  const [shut, setShut] = useState([])
  const { view, id } = s.desk
  const devices = Object.values(s.devices).filter(d => d.here || isReady(s, 'server'))
  const go = (...to) => s.setup.stage === 'done' ? openView(...to) : offerSetup()
  return (
    <section className="tree">
      <h2><button type="button" onClick={() => go('devices')} title="All devices">Devices</button><IconBtn name="plus" size={14} label="Add a device" onClick={() => go('devices')} /></h2>
      {devices.map(d => {
        const list = isReady(s, 'agents') ? sessionsOn(s, d.id) : []
        const projects = [...new Set([...(d.here ? ['storefront'] : []), ...list.map(x => x.project)])]
        const closed = shut.includes(d.id)
        const wait = closed && list.some(x => x.state === 'waiting')
        return (
          <div key={d.id} className="tree-device">
            <div className="tree-head">
              <button type="button" className="tree-toggle" aria-label={`${closed ? 'Show' : 'Hide'} ${d.name}`} aria-expanded={!closed} onClick={() => setShut(closed ? shut.filter(x => x !== d.id) : [...shut, d.id])}><Icon name={closed ? 'chevron' : 'down'} size={12} /></button>
              <button type="button" className="tree-name" aria-current={view === 'device' && id === d.id ? 'page' : undefined} onClick={() => go('device', d.id)}><Icon name={d.icon} size={15} /><b>{d.name}</b><small>{d.here ? '' : d.note}</small>{wait && <Mark kind="waiting" />}</button>
            </div>
            {!closed && projects.map(p => (
              <div key={p} className="tree-project">
                <p>{p}</p>
                <ul>
                  {sorted(list.filter(x => x.project === p)).map(x => (
                    <li key={x.id} data-fresh={x.fresh || undefined}><button type="button" className="tree-row" aria-current={view === 'session' && id === x.id ? 'page' : undefined} title={x.title} onClick={() => openView('session', x.id)}><Mark kind={x.state} /><span>{x.title}</span><Agent id={x.agent} size={13} /></button></li>
                  ))}
                  {d.here && p === 'storefront' && Object.values(s.shells).map(x => <li key={x.id}><button type="button" className="tree-row" aria-current={view === 'session' && id === x.id ? 'page' : undefined} onClick={() => openView('session', x.id)}><span className="mark"><Icon name="terminal" size={13} /></span><span>Terminal{hostOf(x) ? ` on ${hostOf(x)}` : x.id === 'shell' ? '' : ' ' + x.id.replace('shell', '')}</span></button></li>)}
                </ul>
              </div>
            ))}
            {!closed && !projects.length && <p className="tree-none">{d.note === 'Connecting' ? 'Installing Togle’s host' : 'No sessions'}</p>}
          </div>
        )
      })}
    </section>
  )
}
const newTerminal = () => openView('session', newShell())

/** A small window has room for the sidebar or Geni, so each one makes way for the other. */
export function Desktop({ small }) {
  const s = useStore()
  const { view, id, geni } = s.desk
  const slim = s.desk.slim || (small && geni)
  return (
    <div className="desk" data-geni={geni || undefined} data-slim={slim || undefined} data-bar={s.desk.bar || undefined}>
      <header className="desk-top">
        <div className="brand"><Logo /><b>Togle</b><IconBtn name="sidebar" label="Hide or show the sidebar" onClick={() => desk({ slim: !slim, geni: geni && !small })} /></div>
        <AskBar />
        <div className="desk-end"><GeniButton /><div className="window-buttons" aria-hidden="true"><Icon name="minimize" size={14} /><Icon name="maximize" size={12} /><Icon name="close" size={14} /></div></div>
      </header>
      <nav className="side" aria-label="Togle">
        <div className="side-scroll"><You /><Tree /></div>
        <footer><button type="button" className="nav-row" onClick={newTerminal}><Icon name="plus" size={16} /><b>New terminal</b></button><button type="button" className="nav-row" aria-current={view === 'settings' ? 'page' : undefined} onClick={() => openView('settings')}><Icon name="settings" size={16} /><b>Settings</b></button></footer>
      </nav>
      <main className="main" data-view={view}>
        {view === 'today' && <Today />}
        {view === 'inbox' && (isReady(s, 'inbox') ? <Inbox /> : <NotYet part="inbox" />)}
        {view === 'calendar' && (isReady(s, 'calendar') ? <Calendar /> : <NotYet part="calendar" />)}
        {view === 'session' && <SessionView key={id} />}
        {view === 'devices' && <DevicesView />}
        {view === 'device' && <DeviceView id={id} />}
        {view === 'settings' && <SettingsView />}
      </main>
      {geni && <GeniPanel />}
      <Toasts where="desktop" />
    </div>
  )
}
