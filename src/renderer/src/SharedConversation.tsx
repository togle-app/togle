import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import type { PhoneActivity, PhoneSessionReport, PhoneUsage } from '@shared/phone-report'
import type { DeviceTasks, RemoteTask } from '@shared/reach'
import { reachTime } from '@shared/reach-timing'
import type { LogEntry, TaskState } from '@shared/runner'
import { SharedUsageValue, UsageLimits } from './AgentUsage'
import { Icon } from './Icon'
import { QuoteFloat, useQuoteSpot } from './Quote'
import { promptsOf, Thread, type Sending } from './TaskThread'
import { ThreadRail } from './ThreadRail'

type Reading = {
  report?: PhoneSessionReport
  recent?: PhoneSessionReport
  revision?: number
  readAt?: number
  pending?: Promise<PhoneSessionReport>
  timing?: { receivedAt: number; rendererAt: number }
  expanded?: boolean
  scroll?: { top: number; latest: boolean }
}
const readings = new Map<string, Reading>()
const readingKey = (device: string, task: string) => JSON.stringify([device, task])

const sameHistory = (a: PhoneSessionReport['history'], b: PhoneSessionReport['history']): boolean =>
  !!a && !!b && a.session === b.session && a.recorded === b.recorded

function fillRecentReport(report: PhoneSessionReport, recent?: PhoneSessionReport): PhoneSessionReport {
  const history = report.history
  if (!history?.delta) return report
  const cursor = recent?.history?.cursor
  if (!recent || !cursor || !history.cursor || !sameHistory(recent.history, history)) throw new Error('The conversation is unavailable.')
  const cached = new Map(cursor.map((entry, index) => [entry, recent.activity[index]]))
  let next = 0
  const activity = history.cursor.map(entry => cached.get(entry) ?? report.activity[next++])
  if (next !== report.activity.length || activity.some(entry => !entry)) throw new Error('The conversation is unavailable.')
  return { ...report, activity, history: { ...history, delta: undefined } }
}

export const sharesConversation = (device: DeviceTasks, task: RemoteTask): boolean =>
  device.desktopReports === true && (task.mine || (device.role === 'server' && task.canRead === true))

/** Keep private conversations in memory only, and drop them when the device stops sharing them. */
export function pruneSharedConversations(devices: DeviceTasks[]): void {
  const shared = new Set(devices.flatMap(device => device.tasks
    .filter(task => sharesConversation(device, task)).map(task => readingKey(device.device, task.key))))
  for (const key of readings.keys()) if (!shared.has(key)) readings.delete(key)
}

function readConversation(device: string, task: string, revision: number, maxAge: number): Promise<PhoneSessionReport> {
  const key = readingKey(device, task)
  const reading = readings.get(key) ?? {}
  readings.delete(key)
  readings.set(key, reading)
  while (readings.size > 24) readings.delete(readings.keys().next().value!)
  if (reading.pending) return reading.pending
  if (reading.report && reading.revision === revision && Date.now() - (reading.readAt ?? 0) < maxAge)
    return Promise.resolve(reading.report)
  const recent = reading.recent
  const cached = recent?.history
  const since = cached?.cursor ? { session: cached.session, recorded: cached.recorded, entries: cached.cursor } : null
  reading.pending = window.togle.reachSession(device, task, undefined, since).then(({ report: reply, receivedAt }) => {
    const timing = receivedAt === undefined ? undefined : { receivedAt, rendererAt: reachTime() }
    if (readings.get(key) !== reading) throw new Error('The conversation is unavailable.')
    const report = fillRecentReport(reply, recent)
    const previous = reading.report
    reading.timing = previous ? undefined : timing
    // A short live log may be available while the agent's saved record is being reopened or written.
    const usage = report.usage.measured?.kind === 'unavailable' && report.usage.measured.reason === 'temporary' && previous?.usage
      ? { ...previous.usage, limits: report.usage.limits.length ? report.usage.limits : previous.usage.limits } : report.usage
    const keepRecorded = previous?.history?.recorded && report.history?.recorded === false && previous.history.session === report.history.session
    if (!keepRecorded) reading.recent = report.history?.cursor ? report : undefined
    reading.report = keepRecorded
      ? { ...report, usage, history: previous.history, activity: previous.activity }
      : { ...report, usage }
    if (reading.expanded && previous && sameHistory(previous.history, report.history)) {
      const first = report.activity[0]
      const overlap = first?.id === undefined ? -1 : previous.activity.findIndex(entry =>
        entry.id === first.id && entry.kind === first.kind && entry.at === first.at)
      if (overlap >= 0) reading.report = { ...reading.report, activity: [...previous.activity.slice(0, overlap), ...report.activity],
        history: { ...report.history!, earlier: previous.history!.earlier } }
      else reading.expanded = false
    } else if (!sameHistory(previous?.history, reading.report.history)) reading.expanded = false
    reading.revision = revision
    reading.readAt = Date.now()
    return reading.report
  }).finally(() => { reading.pending = undefined })
  return reading.pending
}

async function readEarlier(device: string, task: string): Promise<void> {
  const key = readingKey(device, task)
  const reading = readings.get(key)
  if (reading?.pending) await reading.pending.catch(() => undefined)
  const current = reading?.report
  const history = current?.history
  if (!reading || readings.get(key) !== reading || !current || !history?.earlier) return
  const before = history.earlier
  reading.pending = window.togle.reachSession(device, task, { session: history.session, recorded: history.recorded, before }).then(({ report: page }) => {
    if (readings.get(key) !== reading || !sameHistory(history, page.history) || page.history?.before !== before)
      throw new Error('Earlier messages are unavailable.')
    reading.expanded = true
    reading.timing = undefined
    return reading.report = { ...current, activity: [...page.activity, ...current.activity], history: { ...history, earlier: page.history.earlier } }
  }).finally(() => { reading.pending = undefined })
  await reading.pending
}

export function warmSharedConversation(device: DeviceTasks, task: RemoteTask): void {
  if (document.hidden || !device.online || !sharesConversation(device, task)) return
  if ([...readings.values()].filter(reading => reading.pending).length >= 3) return
  void readConversation(device.device, task.key, task.updatedAt, 30_000).catch(() => undefined)
}

/** Keep a few recently viewed sessions warm when their device reports a new revision. */
export function refreshCachedConversations(devices: DeviceTasks[]): void {
  const candidates = devices.flatMap(device => device.tasks.flatMap(task => {
    const reading = readings.get(readingKey(device.device, task.key))
    return reading?.report && reading.revision !== task.updatedAt && Date.now() - (reading.readAt ?? 0) > 2_000
      ? [{ device, task, readAt: reading.readAt ?? 0 }] : []
  }))
  candidates.sort((left, right) => right.readAt - left.readAt)
  for (const { device, task } of candidates.slice(0, 2)) warmSharedConversation(device, task)
}

/** Render the last reading first. Refresh it while this session is open or its summary changes. */
export function useSharedConversation(device: string, task: string, revision: number, shared: boolean, online: boolean, visible: boolean) {
  const key = readingKey(device, task)
  const [, draw] = useState(0)
  const [unavailable, setUnavailable] = useState(false)
  const request = useRef<() => void>(undefined)
  const openedAt = useRef(0)
  const revisionNow = useRef(revision)
  revisionNow.current = revision
  useEffect(() => {
    setUnavailable(false)
    if (!shared || !online) return
    let active = true
    let pending = false
    let refreshAgain = false
    const refresh = async (maxAge = 0) => {
      if (!active || document.hidden) return
      if (pending) {
        refreshAgain = true
        return
      }
      pending = true
      refreshAgain = false
      try {
        const revision = revisionNow.current
        await readConversation(device, task, revision, maxAge)
        if (active) {
          draw(value => value + 1)
          setUnavailable(false)
          if (readings.get(key)?.revision !== revisionNow.current) refreshAgain = true
        }
      } catch {
        if (active) setUnavailable(true)
      } finally {
        pending = false
        if (refreshAgain) void refresh()
      }
    }
    const read = () => { void refresh() }
    request.current = read
    void refresh(1_000)
    const timer = window.setInterval(read, 60_000)
    document.addEventListener('visibilitychange', read)
    return () => {
      active = false
      request.current = undefined
      window.clearInterval(timer)
      document.removeEventListener('visibilitychange', read)
    }
  }, [device, task, key, shared, online])
  useEffect(() => {
    if (readings.get(key)?.revision !== revision && !readings.get(key)?.pending) request.current?.()
  }, [key, revision])
  const report = shared ? readings.get(key)?.report ?? (unavailable ? null : undefined) : undefined
  useLayoutEffect(() => { openedAt.current = reachTime() }, [key, visible])
  useLayoutEffect(() => {
    const reading = readings.get(key)
    const timing = reading?.timing
    if (!visible || !reading || !report || reading.report !== report || !timing || timing.rendererAt < openedAt.current || document.hidden) return
    const committedAt = reachTime()
    let nextFrame: number | undefined
    // The second animation frame runs after the browser has had a chance to paint this commit.
    const frame = requestAnimationFrame(() => {
      nextFrame = requestAnimationFrame(() => {
        if (document.hidden || reading.report !== report || reading.timing !== timing) return
        reading.timing = undefined
        void window.togle.reachConversationTiming({
          receivedToRendererMs: Math.max(0, Math.round(timing.rendererAt - timing.receivedAt)),
          rendererToCommitMs: Math.round(committedAt - timing.rendererAt),
          commitToFrameMs: Math.round(reachTime() - committedAt)
        }).catch(() => undefined)
      })
    })
    return () => {
      cancelAnimationFrame(frame)
      if (nextFrame !== undefined) cancelAnimationFrame(nextFrame)
    }
  }, [key, report, visible])
  return { report, retry: () => request.current?.(), loadEarlier: online && report?.history?.earlier ? async () => {
    await readEarlier(device, task)
    draw(value => value + 1)
  } : undefined }
}

export function SharedUsage({ usage, runner, now }: { usage: PhoneUsage; runner: string; now: number }) {
  return (
    <span className="task-agent-usage" role="group" aria-label="Agent usage">
      <span className="usage-session">
        <span className="usage-caption"><Icon name="usage" size={13} />This session</span>
        <SharedUsageValue usage={usage} runner={runner} />
      </span>
      <UsageLimits windows={usage.limits} now={now} />
    </span>
  )
}

export function sharedEntries(activity: readonly PhoneActivity[]): LogEntry[] {
  const used = new Set(activity.flatMap(entry => entry.id === undefined ? [] : [entry.id]))
  const shown = new Set<number>()
  let fallback = Number.MAX_SAFE_INTEGER
  return activity.map(entry => {
    let id = entry.id
    if (id === undefined || id < 0 || shown.has(id)) {
      while (used.has(fallback)) fallback--
      id = fallback--
    }
    shown.add(id)
    return { ...entry, id, at: entry.at ?? 0, kind: entry.kind === 'work' ? 'note' : entry.kind }
  })
}

export function followSharedConversation(device: string, task: string): void {
  const reading = readings.get(readingKey(device, task))
  if (reading) reading.scroll = { top: 0, latest: true }
}

export function SharedConversation({ device, task, taskKey, entries, confirmedEntries, state, active, sending, status, dock, onQuote, online, hasEarlier, onEarlier }: {
  device: string
  task: string
  taskKey: string
  entries: LogEntry[]
  confirmedEntries: readonly LogEntry[]
  state: TaskState
  active: boolean
  sending: ReadonlyMap<number, Sending>
  status?: ReactNode
  dock?: ReactNode
  onQuote?: (text: string) => void
  online: boolean
  hasEarlier?: boolean
  onEarlier?: () => Promise<void>
}) {
  const key = readingKey(device, task)
  const readPicture = useCallback((picture: string) => online ? window.togle.reachPicture(device, task, picture) : Promise.resolve(null), [device, task, online])
  const log = useRef<HTMLDivElement>(null)
  const thread = useRef<HTMLDivElement>(null)
  const dockRef = useRef<HTMLDivElement>(null)
  const [dockHeight, setDockHeight] = useState(0)
  const [away, setAway] = useState(false)
  const [earlierState, setEarlierState] = useState<'reading' | 'failed' | undefined>()
  const earlierInFlight = useRef(false)
  const priorPosition = useRef<{ top: number; height: number; entries: LogEntry[] } | undefined>(undefined)
  const prompts = useMemo(() => promptsOf(entries), [entries])
  const spot = useQuoteSpot(thread, !!onQuote)
  const hasDock = !!dock
  useLayoutEffect(() => {
    const node = dockRef.current
    if (!hasDock || !node) { setDockHeight(0); return }
    const measure = () => setDockHeight(node.offsetHeight)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [hasDock])
  useLayoutEffect(() => {
    const box = log.current
    if (!box) return
    const prior = priorPosition.current
    if (prior && prior.entries !== entries) {
      priorPosition.current = undefined
      box.scrollTop = prior.top + box.scrollHeight - prior.height
      const reading = readings.get(key)
      if (reading) reading.scroll = { top: box.scrollTop, latest: false }
      return
    }
    const place = readings.get(key)?.scroll
    box.scrollTop = place?.latest === false ? place.top : box.scrollHeight
  }, [entries, key, dockHeight, state, active])
  const showEarlier = async (): Promise<void> => {
    const box = log.current
    if (!box || !onEarlier || earlierInFlight.current) return
    earlierInFlight.current = true
    setEarlierState('reading')
    try {
      priorPosition.current = { top: box.scrollTop, height: box.scrollHeight, entries }
      await onEarlier()
      setEarlierState(undefined)
    } catch {
      priorPosition.current = undefined
      setEarlierState('failed')
    } finally { earlierInFlight.current = false }
  }
  const rail = prompts.length >= 3
  return (
    <div ref={thread} className="thread-place" style={{ '--dock-h': hasDock ? `${dockHeight + 12}px` : '0px' } as CSSProperties}>
      <div ref={log} className={`task-log thread${rail ? ' has-rail' : ''}`} role="log" aria-label="Conversation" aria-live="off" tabIndex={0}
        onScroll={({ currentTarget: box }) => {
          const left = box.scrollHeight - box.clientHeight - box.scrollTop
          const reading = readings.get(key)
          if (reading) reading.scroll = { top: box.scrollTop, latest: left < 48 }
          setAway(left > 160)
        }}>
        {status}
        {hasEarlier && <button type="button" className="link task-earlier-turns" disabled={!onEarlier || earlierState === 'reading'}
          onClick={() => void showEarlier()}>{earlierState === 'reading' ? 'Reading earlier messages…' : 'Show earlier'}</button>}
        {hasEarlier && earlierState === 'failed' && <p className="hint" role="status">Earlier messages are unavailable. Try again.</p>}
        <Thread entries={entries} confirmedEntries={confirmedEntries} taskKey={taskKey} state={state} active={active} sending={sending} remote readPicture={readPicture} />
      </div>
      {spot && onQuote && <QuoteFloat spot={spot} onQuote={() => onQuote(spot.text)} />}
      {rail && <ThreadRail prompts={prompts} log={log} onLeaveEnd={() => {
        const reading = readings.get(key)
        if (reading?.scroll) reading.scroll.latest = false
      }} />}
      {away && <button type="button" className="thread-jump" aria-label="Go to the latest" onClick={() => {
        followSharedConversation(device, task)
        log.current?.scrollTo({ top: log.current.scrollHeight })
      }}><Icon name="down" size={13} />Latest</button>}
      {hasDock && <div className="task-dock" ref={dockRef}>{dock}</div>}
    </div>
  )
}
