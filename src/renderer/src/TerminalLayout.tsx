import { useLayoutEffect, useEffect, useRef, useState, type ReactNode } from 'react'
import type { DeviceTasks } from '@shared/reach'
import { MAX_TERMINAL_PANES, addPane, paneGeometry, removePane, resizeSplit, terminalPanes,
  type PaneBox, type PaneLayout, type SplitAxis, type TerminalPane } from '@shared/terminal-layout'
import './terminal-layout.css'

const api = window.togle
const layouts = new Map<string, PaneLayout>()
const layoutKey = (key: string, device?: string) => JSON.stringify([device ?? '', key])
const percent = (n: number) => (100 * n) + '%'
const bounds = ({ x, y, w, h }: PaneBox) => ({ left: percent(x), top: percent(y), width: percent(w), height: percent(h) })
export function prunePaneLayouts(devices: DeviceTasks[]) {
  const allowed = new Map(devices.flatMap(device => device.tasks.filter(t => t.remoteTerminal && t.panes && !t.background)
    .map(t => [layoutKey(t.key, device.device), new Set(t.panes?.keys)] as const)))
  for (const [key, layout] of layouts) {
    const [device] = JSON.parse(key)
    if (!device) continue
    const open = allowed.get(key)
    if (!open) { layouts.delete(key); continue }
    let updated = layout
    for (const pane of terminalPanes(layout.root)) {
      if (!pane.primary && !open.has(pane.key)) updated = removePane(updated, pane.key)
    }
    if (updated !== layout) layouts.set(key, updated)
  }
}

const symbols = {
  terminal:'M4 5l6 6-6 6m8 0h8',
  x:'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM12 4v16',
  y:'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM2 12h20',
  expand:'M4 10V4h6M4 4l6 6m10 4v6h-6m6 0-6-6',
  restore:'M4 4l6 6m-6 0h6V4m10 16-6-6m6 0h-6v6', close:'M5 5l14 14M5 19 19 5'
}

function Glyph({ name }: { name: keyof typeof symbols }) {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path d={symbols[name]} /></svg>
}

export function TerminalLayout({ taskKey, title, remote, paneKeys, active, waiting, children }: {
  taskKey: string; title: string; remote?: DeviceTasks; paneKeys?: string[]; active: boolean; waiting?: boolean
  children: (pane: TerminalPane, focused: boolean, visible: boolean) => ReactNode
}) {
  const id = layoutKey(taskKey, remote?.device)
  const [state, setState] = useState<PaneLayout>(() => layouts.get(id) ??
    { root: { key: taskKey, title, primary: true }, active: taskKey, expanded: false })
  const current = useRef(state)
  const host = useRef<HTMLDivElement>(null)
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState('')
  const request = useRef<{ target: string; axis: SplitAxis; token: string } | undefined>(undefined)
  const shared = remote?.tasks.find(t => t.key === taskKey && t.remoteTerminal && !t.background)?.panes
  const keys = (remote ? shared?.keys : paneKeys) ?? []
  const { panes, dividers } = paneGeometry(state.root)
  const update = (next: PaneLayout) => {
    current.current = next
    if ('axis' in next.root || next.expanded) layouts.set(id, next)
    else layouts.delete(id)
    setState(next)
  }
  // Entering Terminal to answer the agent must reveal its own pane even
  // when a different shell was maximized. Never move focus mid-keystroke.
  const wasActive = useRef(false)
  useLayoutEffect(() => {
    if (active && !wasActive.current && waiting && current.current.active !== taskKey) {
      update({ ...current.current, active: taskKey, expanded: false })
    }
    wasActive.current = active
  }, [active, waiting, taskKey])
  const add = (target: string, axis: SplitAxis, key: string, focus = true) => {
    const before = current.current
    const taken = terminalPanes(before.root)
    if (taken.some(p => p.key === key)) return
    let n = 2
    while (taken.some(p => p.title === 'Terminal ' + n)) n++
    const after = addPane(before, taken.some(p => p.key === target) ? target : taskKey, axis, key, 'Terminal ' + n)
    update(focus ? after : { ...after, active: before.active, expanded: before.expanded })
  }

  // The host owns shell lifetimes. Layout and focus belong to this display.
  // A new tab from the phone must not steal keyboard focus or undo a zoom.
  const signature = keys.join(',')
  useEffect(() => {
    if (!remote && !paneKeys) return
    let next = current.current
    for (const pane of terminalPanes(next.root)) {
      if (!pane.primary && !keys.includes(pane.key)) next = removePane(next, pane.key)
    }
    if (next !== current.current) update(next)
    for (const key of keys) {
      if (terminalPanes(current.current.root).some(p => p.key === key)) continue
      const where = request.current
      add(where?.target ?? taskKey, where?.axis ?? 'x', key, !!where)
      request.current = undefined
    }
    if (request.current && request.current.token !== shared?.token) request.current = undefined
  }, [taskKey, signature, shared?.token])

  const perform = async (action: () => Promise<void>) => {
    if (pending) return
    setMessage('')
    setPending(true)
    try { await action() }
    catch (error) { setMessage((error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')) }
    finally { setPending(false) }
  }
  const split = (target: string, axis: SplitAxis) => {
    if (!remote) return void perform(async () => add(target, axis, await api.openTerminalPane(taskKey)))
    if (!shared || request.current) return
    void perform(async () => {
      const action = { target, axis, token: shared.token }
      request.current = action
      try {
        await api.reachAct(remote.device, { what: 'change-pane', token: shared.token, task: taskKey })
        setTimeout(() => {
          if (request.current === action) {
            request.current = undefined
            setMessage('The host hasn’t confirmed the new terminal. Check the session before adding another.')
          }
        }, 10000)
      } catch (error) { request.current = undefined; throw error }
    })
  }
  const close = (pane: TerminalPane) => {
    if (pane.primary) return
    void perform(async () => {
      if (remote) {
        if (!shared?.keys.includes(pane.key)) return
        await api.reachAct(remote.device, { what: 'change-pane', task: taskKey, token: shared.token, close: pane.key })
      } else await api.closeTerminalPane(taskKey, pane.key)
      update(removePane(current.current, pane.key))
    })
  }
  const tool = (name: keyof typeof symbols, label: string, action: () => void) =>
    <button type="button" aria-label={label} title={label} disabled={pending} onClick={action}><Glyph name={name}/></button>
  const expanded = state.expanded
  return <div className="term-layout" data-expanded={expanded} ref={host} onKeyDownCapture={event => {
    if (event.key !== 'Escape' || !expanded) return
    event.preventDefault()
    event.stopPropagation()
    update({ ...state, expanded: false })
  }}>
    {panes.map(({ pane, box }) => {
      const selected = state.active === pane.key
      const hidden = expanded && !selected
      const zoom = () => update({ ...state, active: pane.key, expanded: !expanded })
      const select = () => { if (!selected) update({ ...current.current, active: pane.key }) }
      const name = pane.primary ? title : pane.title
      return <section className="term-pane" key={pane.key} style={expanded && selected ? { inset: 0 } : bounds(box)}
        data-primary={!!pane.primary} data-active={selected} aria-label={name} hidden={hidden}
        tabIndex={0} onFocus={select} onPointerDown={select}>
        <header onDoubleClick={event => { if (!(event.target as Element).closest('button')) zoom() }}>
          <Glyph name="terminal"/><span title={name}>{name}</span>
          {selected && <div className="term-tools">
            {!expanded && (!remote || shared) && panes.length < MAX_TERMINAL_PANES && <>
              {tool('x', 'Split vertically', () => split(pane.key, 'x'))}
              {tool('y', 'Split horizontally', () => split(pane.key, 'y'))}
            </>}
            {expanded ? tool('restore', 'Restore panes', zoom) : tool('expand', 'Maximize pane', zoom)}
            {!pane.primary && tool('close', 'Close pane', () => close(pane))}
          </div>}
        </header>
        {children(pane, active && selected, active && !hidden)}
      </section>
    })}
    {!expanded && dividers.map(({ split, id, box }) => {
      const row = split.axis === 'x'
      const resize = (n: number) => update({ ...state, root: resizeSplit(state.root, split, n) })
      const style = row ? { ...bounds(box), left: percent(box.x + box.w * split.ratio), width: 6 }
        : { ...bounds(box), top: percent(box.y + box.h * split.ratio), height: 6 }
      return <div key={id} className={'term-divider axis-' + split.axis} style={style} role="separator"
        aria-label={row ? 'Resize columns' : 'Resize rows'} aria-orientation={row ? 'vertical' : 'horizontal'}
        aria-valuenow={Math.round(split.ratio * 100)} aria-valuemin={15} aria-valuemax={85} tabIndex={0}
        onPointerDown={event => { event.currentTarget.setPointerCapture(event.pointerId); event.preventDefault() }}
        onPointerMove={event => {
          if (!event.currentTarget.hasPointerCapture(event.pointerId) || !host.current) return
          const rect = host.current.getBoundingClientRect()
          resize(row ? ((event.clientX - rect.left) / rect.width - box.x) / box.w : ((event.clientY - rect.top) / rect.height - box.y) / box.h)
        }}
        onDoubleClick={() => resize(.5)} onKeyDown={event => {
          const delta: Record<string, number | undefined> = row ? { ArrowLeft: -.05, ArrowRight: .05 } : { ArrowUp: -.05, ArrowDown: .05 }
          const step = delta[event.key]
          if (step) { event.preventDefault(); resize(split.ratio + step) }
        }}/>
    })}
    {message && <div className="terminal-notices"><div className="task-banner" role="alert">{message}
      <button className="small" onClick={() => setMessage('')}>Dismiss</button></div></div>}
  </div>
}
