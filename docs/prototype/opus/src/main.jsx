import '../styles/base.css'
import '../styles/shared.css'
import '../styles/desktop.css'
import '../styles/phone.css'
import '../styles/frame.css'
import { StrictMode, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { STEPS } from './data'
import { Icon, Logo } from './icons'
import { Btn, IconBtn, Segmented } from './parts'
import { Desktop } from './desktop'
import { toggleGeni } from './geni'
import { Phone } from './phone'
import { Research } from './research'
import { desk, get, put, reset, setSetup, stepAfter, useStore, walk } from './store'

/** Watches the space around the frames, so each one can shrink to fit. */
function useSize() {
  const ref = useRef(null)
  const [size, setSize] = useState({ w: innerWidth, h: innerHeight })
  useLayoutEffect(() => {
    const watch = new ResizeObserver(([e]) => setSize({ w: e.contentRect.width, h: e.contentRect.height }))
    watch.observe(ref.current)
    return () => watch.disconnect()
  }, [])
  return [ref, size]
}
function Stage() {
  const { frames, step } = useStore()
  const [ref, { w, h }] = useSize()
  const small = w < 740
  const showPhone = small || frames !== 'desktop'
  const showDesk = !small && frames !== 'phone'
  const phoneScale = Math.min(1, h / 868)
  const phoneWidth = 414 * phoneScale
  const room = showPhone ? w - phoneWidth - 22 : w
  const scale = Math.min(1, room / 1120, Math.max(.62, h / 640))
  return (
    <div className="stage" ref={ref} data-small={small || undefined}>
      {showDesk && <div className="frame" style={{ width: room, height: h }}><div style={{ width: room / scale, height: h / scale, transform: `scale(${scale})` }}><Desktop small={room / scale < 1360} /></div></div>}
      {showPhone && (small ? <Phone /> : <div className="frame" data-point={step === 'phone' || undefined} style={{ width: phoneWidth, height: 868 * phoneScale }}><div className="handset" style={{ transform: `scale(${phoneScale})` }}><Phone /></div></div>)}
    </div>
  )
}

const KINDS = [['found', 'Tools found'], ['none', 'Nothing connected'], ['blocked', 'Work blocks Outlook']]
function Caption() {
  const { step, setup } = useStore()
  const at = STEPS.find(s => s.id === step)
  const next = stepAfter(step)
  return (
    <div className="caption">
      <p><b>Before</b> {at.before}</p>
      <p><b>After</b> {at.now}</p>
      <p className="try"><b>Try</b> {step === 'start' && setup.stage === 'done' ? 'Open Today. The sample jumps ahead to a normal workday.' : at.hint}</p>
      {step === 'start' && setup.stage === 'offer' ? <>
        <Segmented small label="What Togle finds on this computer" options={KINDS} value={setup.kind} onChange={kind => { setSetup({ kind }); desk({ geni: true }) }} />
        <Btn kind="small only-small" onClick={() => walk(next.id)}>{next.name}<Icon name="right" size={14} /></Btn>
      </> : next ? <Btn kind="small" onClick={() => walk(next.id)}>{next.name}<Icon name="right" size={14} /></Btn> : <Btn kind="small" onClick={() => put({ mode: 'research' })}>Read the research<Icon name="right" size={14} /></Btn>}
    </div>
  )
}
function Toolbar() {
  const { mode, frames, theme, step } = useStore()
  const research = mode === 'research'
  const steps = useRef(null)
  // Keeps the current step in sight when the row scrolls on a small screen.
  useEffect(() => { steps.current?.querySelector('[aria-current]')?.scrollIntoView({ inline: 'center', block: 'nearest' }) }, [step, research])
  return (
    <header className="toolbar">
      <div className="toolbar-name"><Logo size={20} /><b>Togle design</b></div>
      <Segmented small label="View" options={[['design', 'Design'], ['research', 'Research']]} value={mode} onChange={value => put({ mode: value })} />
      {!research && <nav className="steps-nav" aria-label="Walkthrough" ref={steps}>{STEPS.map(s => <button type="button" key={s.id} aria-current={step === s.id ? 'step' : undefined} onClick={() => walk(s.id)}>{s.name}</button>)}</nav>}
      <span className="grow" />
      {!research && <Segmented small label="Screens" options={[['desktop', 'Desktop'], ['both', 'Both'], ['phone', 'Phone']]} value={frames} onChange={value => put({ frames: value })} />}
      <IconBtn name={theme === 'dark' ? 'sun' : 'moon'} label={theme === 'dark' ? 'Light mode' : 'Dark mode'} onClick={() => put({ theme: theme === 'dark' ? 'light' : 'dark' })} />
      {!research && <IconBtn name="refresh" label="Start over" onClick={reset} />}
    </header>
  )
}

function App() {
  const { mode, theme, step } = useStore()
  useLayoutEffect(() => { document.documentElement.dataset.theme = theme }, [theme])
  useEffect(() => { history.replaceState(null, '', '#' + (mode === 'research' ? 'research' : step)) }, [mode, step])
  useEffect(() => {
    const key = e => {
      if (!(e.ctrlKey || e.metaKey) || get().mode !== 'design') return
      if (e.key.toLowerCase() === 'k') { e.preventDefault(); desk({ bar: !get().desk.bar }) }
      if (e.key.toLowerCase() === 'g' && e.shiftKey) { e.preventDefault(); toggleGeni() }
    }
    addEventListener('keydown', key)
    return () => removeEventListener('keydown', key)
  }, [])
  return (
    <div className="app">
      <Toolbar />
      {mode === 'research' ? <Research /> : <><Caption /><Stage /></>}
    </div>
  )
}

// #inbox, #calendar&theme=light&frames=both or #research open that part directly.
const [place, ...options] = location.hash.slice(1).split('&')
const asked = Object.fromEntries(options.map(o => o.split('=')))
put({
  theme: asked.theme ?? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'),
  ...(['desktop', 'both', 'phone'].includes(asked.frames) ? { frames: asked.frames } : {}),
  ...(place === 'research' ? { mode: 'research' } : {})
})
if (STEPS.some(s => s.id === place) && place !== 'start') walk(place)
if (['none', 'blocked'].includes(asked.kind)) setSetup({ kind: asked.kind })
createRoot(document.getElementById('root')).render(<StrictMode><App /></StrictMode>)
