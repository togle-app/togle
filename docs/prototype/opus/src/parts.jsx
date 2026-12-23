import { useEffect, useRef, useState } from 'react'
import { ACCOUNTS } from './data'
import { Icon } from './icons'
import { addPart, dropToast, openView, useStore } from './store'

export function Btn({ kind = '', icon, children, className = '', ...rest }) {
  return <button type="button" className={`btn ${kind} ${className}`} {...rest}>{icon && <Icon name={icon} size={15} />}{children}</button>
}
export function IconBtn({ name, label, size = 16, className = '', ...rest }) {
  return <button type="button" className={`icon-btn ${className}`} aria-label={label} title={label} {...rest}><Icon name={name} size={size} /></button>
}
/** The account's color and its name together, so color never carries it alone. */
export function Account({ id, bare }) {
  return <span className="account"><i data-account={id} />{!bare && ACCOUNTS[id].name}</span>
}
export function Avatar({ name, via, account }) {
  return <span className="avatar" aria-hidden="true">{name.replace('You to ', '')[0]}{via && <i data-account={account}><Icon name={via} size={9} /></i>}</span>
}
export function Segmented({ options, value, onChange, label, small }) {
  return (
    <div className={`segmented${small ? ' small' : ''}`} role="group" aria-label={label}>
      {options.map(([id, name, hint]) => <button type="button" key={id} aria-pressed={value === id} title={hint} onClick={() => onChange(id)}>{name}</button>)}
    </div>
  )
}
export function Switch({ on, onChange, label }) {
  return <button type="button" role="switch" className="switch" aria-checked={on} aria-label={label} onClick={() => onChange(!on)}><i /></button>
}
/** A word in a sentence that opens its other choices. */
export function Pick({ options, value, onChange, disabled }) {
  const [open, setOpen] = useState(false)
  const box = useRef(null)
  useEffect(() => {
    if (!open) return
    const close = e => { if (!box.current?.contains(e.target)) setOpen(false) }
    const esc = e => { if (e.key === 'Escape') setOpen(false) }
    addEventListener('pointerdown', close)
    addEventListener('keydown', esc)
    return () => { removeEventListener('pointerdown', close); removeEventListener('keydown', esc) }
  }, [open])
  return (
    <span className="pick" ref={box}>
      <button type="button" className="pick-word" aria-haspopup="listbox" aria-expanded={open} disabled={disabled} onClick={() => setOpen(!open)}>{options[value]}</button>
      {open && (
        <span className="pick-menu" role="listbox">
          {options.map((name, i) => (
            <button type="button" role="option" aria-selected={i === value} key={name} onClick={() => { onChange(i); setOpen(false) }}>
              {name[0].toUpperCase() + name.slice(1)}{i === value && <Icon name="check" size={14} />}
            </button>
          ))}
        </span>
      )}
    </span>
  )
}
/** Someone left this out of the setup. One click brings it in. */
export function NotYet({ part }) {
  const [title, text, verb] = {
    inbox: ['Your inbox isn’t set up', 'Claude Code and Codex already reach your mail, Slack and GitHub. Geni can start sorting now.', 'Set up the inbox'],
    calendar: ['Your calendar isn’t set up', 'Claude Code already reaches your Work calendar, and Codex your Personal mail. Personal events need one Google sign-in.', 'Set up the calendar']
  }[part]
  return <div className="not-yet"><Icon name={part} size={26} /><h2>{title}</h2><p>{text}</p><Btn kind="primary" onClick={() => addPart(part)}>{verb}</Btn></div>
}
export function Meter({ value, label }) {
  return <span className="meter" role="meter" aria-valuenow={value} aria-valuemin={0} aria-valuemax={100} aria-label={label}><i style={{ width: value + '%' }} /></span>
}
export function Toasts({ where }) {
  const { toasts } = useStore()
  return (
    <div className="toasts" role="status">
      {toasts.map(t => (
        <div className="toast" key={t.id}>
          <span>{t.text}</span>
          {t.view && where === 'desktop' && <button type="button" onClick={() => { openView(...t.view); dropToast(t.id) }}>Show</button>}
          {t.undo && <button type="button" onClick={() => { t.undo(); dropToast(t.id) }}>Undo</button>}
          <button type="button" className="toast-x" aria-label="Dismiss" onClick={() => dropToast(t.id)}><Icon name="close" size={13} /></button>
        </div>
      ))}
    </div>
  )
}
/** Lines of a diff, shared by the terminal, the list and the Changes view. */
export function Diff({ lines }) {
  return <pre className="diff">{lines.map(([sign, number, text], i) => <span key={i} data-sign={sign}><i>{number}</i><b>{sign}</b>{text || ' '}{'\n'}</span>)}</pre>
}
