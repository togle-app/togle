import { useState, type ReactNode } from 'react'
import { GENI_SOURCE_LIMIT, geniDate, geniTaskName, type GeniSession, type GeniSnapshot } from '@shared/geni'
import { matchesSession } from '@shared/geni-logic'
import { Icon, type IconName } from '../Icon'
import { useGeni } from './desktop'

export function GeniMark({ state }: { state: 'paused' | 'online' | 'offline' }) {
  return <span aria-hidden className="g-mark" data-state={state}><span /><span /><span /><Icon name="geniSpark" size={15} /></span>
}
export function ToolButton({ title, icon, onClick, pressed, disabled, size = 15 }: {
  title: string; icon: IconName; onClick(): void; pressed?: boolean; disabled?: boolean; size?: number
}) {
  return <button type="button" className="g-icon" onClick={onClick} title={title} aria-label={title}
    aria-pressed={pressed} disabled={disabled}><Icon name={icon} size={size} /></button>
}
export function Heading({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return <div className="g-heading"><h3>{children}</h3>{action}</div>
}
export function Section({ title, children, detail }: { title: string; children: ReactNode; detail?: ReactNode }) {
  return <section className="g-section"><div className="g-section-title"><h4>{title}</h4>{detail}</div>{children}</section>
}
export function Row({ icon, title, note, onClick, tail, checked, disabled, className }: {
  icon?: IconName; title: ReactNode; note?: ReactNode; onClick(): void; tail?: ReactNode; checked?: boolean; disabled?: boolean; className?: string
}) {
  return <button type="button" className={'g-row ' + (className ?? '')} onClick={onClick} aria-pressed={checked} disabled={disabled}>
    {icon && <Icon name={icon} size={16} />}<span className="g-grow"><b>{title}</b>{note && <small>{note}</small>}</span>
    {tail !== undefined ? tail : checked === undefined ? <Icon name="chevron" size={13} /> : <span className="g-checkbox">{checked && <Icon name="check" size={13} />}</span>}
  </button>
}
export function Toggle({ checked, onChange, title, detail, disabled }: {
  checked: boolean; onChange(value: boolean): void; title: string; detail?: string; disabled?: boolean
}) {
  return <button type="button" role="switch" aria-checked={checked} aria-label={title} className="g-row g-toggle" disabled={disabled}
    onClick={() => onChange(!checked)}>
    <span className="g-grow"><b>{title}</b>{detail && <small>{detail}</small>}</span><span className="g-switch" />
  </button>
}
export function GeniSessionRow({ session: s, open = false, onClick, checked, disabled }: {
  session: GeniSession; disabled?: boolean; open?: boolean; onClick?(): void; checked?: boolean
}) {
  const { client, openTask } = useGeni()
  return <Row disabled={disabled} className="g-session-row" title={<><span className="g-dot" data-state={s.online ? s.state : 'offline'} />{s.title}</>}
    note={geniTaskName(s) + ' · ' + s.status} onClick={onClick || (open ? () => openTask(s.id) : () => client.push({ page: 'session', id: s.id }))}
    checked={checked} tail={open ? <Icon name="corner" size={13} /> : undefined} />
}
export function Links({ ids, max = 4 }: { ids: string[]; max?: number }) {
  const { view, openTask } = useGeni()
  const [all, setAll] = useState(false)
  const sessions = ids.map(id => view?.sessions.find(s => s.id === id)).filter((s): s is GeniSession => !!s)
  if (!sessions.length) return null
  return <div className="g-links">{sessions.slice(0, all ? undefined : max).map(s =>
    <button type="button" key={s.id} title={geniTaskName(s) + ' · ' + s.title} aria-label={'Open session ' + s.title} onClick={() => openTask(s.id)}>
      <Icon name="corner" size={12} /><span>{s.title}</span>
    </button>)}
    {!all && sessions.length > max && <button type="button" onClick={() => setAll(true)}>+{sessions.length - max} more</button>}
  </div>
}

export function SessionPicker({ view, value, onChange, sessions = view.sessions, single = false, byAgent = false, search = '' }: {
  view: GeniSnapshot; sessions?: GeniSession[]; value: string[]; onChange(ids: string[]): void; single?: boolean; byAgent?: boolean; search?: string
}) {
  const [filter, setFilter] = useState(search)
  const [max, setMax] = useState(24)
  const sorted = sessions.filter(s => matchesSession(s, filter))
  const available = value.filter(id => view.sessions.some(s => s.id === id))
  const groups = new Map<string, GeniSession[]>()
  for (const s of sorted) {
    const key = s.device + '/' + s.runner
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key)!.push(s)
  }
  const pick = (items: GeniSession[]) => {
    const ids = items.map(s => s.id)
    const all = ids.every(id => value.includes(id))
    if (single) onChange(ids)
    else if (all) onChange(value.filter(id => !ids.includes(id)))
    else onChange([...new Set([...value, ...ids])].slice(0, GENI_SOURCE_LIMIT))
  }
  return <div className="g-picker">
    <input type="search" aria-label="Search sessions" placeholder="Find a session, device or project" value={filter} onChange={e => setFilter(e.target.value)} />
    {!single && <div className="g-line"><small>{value.length} of {GENI_SOURCE_LIMIT} selected</small>
      {!!value.length && <button type="button" className="link" onClick={() => onChange([])}>Clear</button>}</div>}
    {available.length < value.length && <button className="link" type="button"
      onClick={() => onChange(available)}>Remove unavailable sessions</button>}
    {!sorted.length && <p className="g-sub">No matching sessions.</p>}
    {(byAgent ? [...groups.entries()] : [['all', sorted] as const]).map(([key, list]) => {
      const all = list.every(s => value.includes(s.id))
      const count = list.filter(s => !value.includes(s.id)).length
      return <div key={key}>
        {byAgent && <button type="button" className="g-all" onClick={() => pick(list)}
          disabled={!all && value.length + count > GENI_SOURCE_LIMIT}>
          <b>{geniTaskName(list[0])}</b><span>{all ? 'Clear' : 'Select all'} · {list.length}</span>
        </button>}
        {list.slice(0, max).map(s => <GeniSessionRow key={s.id} session={s} checked={value.includes(s.id)}
          disabled={!single && !value.includes(s.id) && value.length >= GENI_SOURCE_LIMIT} onClick={() => pick([s])} />)}
        {list.length > max && <button type="button" className="link" onClick={() => setMax(n => n + 50)}>Show more sessions</button>}
      </div>
    })}
  </div>
}

export function Copy({ value, label = 'Copy' }: { value: string; label?: string }) {
  const [copied, setCopied] = useState(false)
  const { client } = useGeni()
  return <button type="button" className="g-action" disabled={!value} onClick={() => {
    void navigator.clipboard.writeText(value).then(() => { setCopied(true); setTimeout(() => setCopied(false), 2000) }, client.error)
  }}><Icon name={copied ? 'check' : 'copy'} />{copied ? 'Copied' : label}</button>
}
export function Time({ at }: { at: number }) {
  const zone = useGeni().view?.zone
  return <time className="g-time" dateTime={new Date(at).toISOString()} title={geniDate(at, zone)}>
    {new Date(at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}
  </time>
}
