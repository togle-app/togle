import { useEffect, useRef, type ButtonHTMLAttributes } from 'react'
import { CHAT_PREVIEW_WAIT_MS } from '@shared/reach-time'
import { taskAge, type TaskRecord } from '@shared/task-list'

export function StatusRing({kind}:{kind:TaskRecord['kind']}){
  return <span aria-hidden="true" className="tw-ring" data-kind={kind}>
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.7">
      <circle cx="10" cy="10" r="8" />
      {kind==='resolved' ? <path d="m6 10 2.7 2.7L14 7" strokeLinecap="round"/> :
        <circle cx="10" cy="10" r="8" strokeLinecap="round" transform="rotate(-90 10 10)"/>}
    </svg>
  </span>
}

/** A pass of the pointer or a Tab key shouldn't fetch a remote conversation. */
export function useChatPreview(read: (()=>void) | undefined, open:()=>void): ButtonHTMLAttributes<HTMLButtonElement> {
  const latest = useRef(read)
  latest.current = read
  const timer = useRef<number>(undefined)
  const enabled = !!read
  const cancel = () => window.clearTimeout(timer.current)
  useEffect(()=>{ if (enabled) return cancel },[enabled])
  if (!enabled) return {onClick:open}
  const schedule = () => {
    cancel()
    timer.current = window.setTimeout(()=>latest.current?.(),CHAT_PREVIEW_WAIT_MS)
  }
  return {
    onFocus:schedule, onBlur:cancel, onPointerEnter:event=>{ if (!event.buttons) schedule() },
    onPointerLeave:cancel, onPointerCancel:cancel, onClick:()=>{cancel();open()},
  }
}

export function TaskSessionRow({row,selected,now,open,preview}: {
  row:TaskRecord
  selected:boolean
  now:number
  open():void
  preview?():void
}) {
  const events = useChatPreview(selected ? undefined : preview,open)
  const age = taskAge(row.changed,now)
  return <div role="listitem">
    <button type="button" className="tw-row" data-kind={row.kind} aria-current={selected || undefined}
      title={row.item.text} {...events}>
      <StatusRing kind={row.kind}/>
      <strong dir="auto">{row.item.text}</strong>
      {age && <time title={new Date(row.changed).toLocaleString()}>{age}</time>}
      <span className="tw-caption">
        <b>{row.label}</b>
        {row.summary && row.summary!==row.label && <span dir="auto">· {row.summary}</span>}
      </span>
    </button>
  </div>
}
