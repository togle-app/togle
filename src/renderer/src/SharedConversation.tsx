import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { fillRecentReport, requestChatUsageToken, sameHistory, shouldKeepCachedChatRows, type PhoneActivity, type PhoneSessionReport, type PhoneUsage } from '@shared/phone-report'
import type { DeviceTasks, RemoteTask } from '@shared/reach'
import { REQUEST_TIME_ERROR, coalesceChatReads, requestTimeMessage, startRefreshTimer } from '@shared/reach-time'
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

export const sharesConversation = (device: DeviceTasks, task: RemoteTask): boolean =>
  device.desktopReports === true && (task.mine || (device.role === 'server' && task.canRead === true))

/** Keep private conversations in memory only, and drop them when the device stops sharing them. */
export function pruneSharedConversations(devices: DeviceTasks[]): void {
  const shared = new Set(devices.flatMap(device => device.tasks
    .filter(task => sharesConversation(device, task)).map(task => readingKey(device.device, task.key))))
  for (const key of readings.keys()) if (!shared.has(key)) readings.delete(key)
}

function readingFor(key: string): Reading {
  const reading = readings.get(key) ?? {}
  readings.delete(key)
  readings.set(key, reading)
  while (readings.size > 24) readings.delete(readings.keys().next().value!)
  return reading
}

function applyConversation(reading: Reading, report: PhoneSessionReport, revision: number, receivedAt?: number): PhoneSessionReport {
  const previous = reading.report
  reading.timing = !previous && receivedAt !== undefined ? { receivedAt, rendererAt: reachTime() } : undefined
  // A short live log may be available while the agent's saved record is being reopened or written.
  const usage = report.usage.measured?.kind === 'unavailable' && report.usage.measured.reason === 'temporary' && previous?.usage
    ? { ...previous.usage, limits: report.usage.limits.length ? report.usage.limits : previous.usage.limits } : report.usage
  const keepRecorded = previous?.history?.recorded && report.history?.recorded === false && previous.history.session === report.history.session
  const keepRows = previous && (keepRecorded || shouldKeepCachedChatRows(report, previous))
  if (!keepRows || report.livePreview) reading.recent = report.history?.cursor ? report : undefined
  reading.report = keepRows
    ? { ...report, usage, history: previous.history, activity: previous.activity }
    : { ...report, usage }
  if (!keepRows && reading.expanded && previous && sameHistory(previous.history, report.history)) {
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
}

function readConversation(device: string, task: string, revision: number, maxAge: number): Promise<PhoneSessionReport> {
  const key = readingKey(device, task)
  const reading = readingFor(key)
  if (reading.pending) return reading.pending
  if (reading.report && reading.revision === revision && Date.now() - (reading.readAt ?? 0) < maxAge)
    return Promise.resolve(reading.report)
  const recent = reading.recent
  const cached = recent?.history
  const since = cached?.cursor ? { session: cached.session, recorded: cached.recorded, entries: cached.cursor, token: cached.token,
    usageToken: requestChatUsageToken(recent?.usage) } : null
  const previous = reading.report
  reading.pending = window.togle.reachSession(device, task, undefined, since).then(({ report: reply, receivedAt }) => {
    if (readings.get(key) !== reading) throw new Error('The conversation is unavailable.')
    if (reading.report && reading.report !== previous) return reading.report
    return applyConversation(reading, fillRecentReport(reply, recent), revision, receivedAt)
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
    const latest = reading.report
    if (readings.get(key) !== reading || !latest?.history || !sameHistory(history, latest.history) ||
      !sameHistory(history, page.history) || page.history?.before !== before)
      throw new Error('Earlier messages are unavailable.')
    // A live update may have moved the recent page while the earlier page was loading.
    const first = latest.activity[0]
    const overlap = latest === current ? 0 : first ? current.activity.findIndex(entry => entry.kind === first.kind &&
      entry.at === first.at && (first.id === undefined ? entry.text === first.text : entry.id === first.id)) : -1
    const keep = overlap < 0 ? current.activity : current.activity.slice(0, overlap)
    reading.expanded = true
    reading.timing = undefined
    return reading.report = { ...latest, activity: [...page.activity, ...keep, ...latest.activity],
      history: { ...latest.history, earlier: page.history.earlier } }
  }).finally(() => { reading.pending = undefined })
  await reading.pending
}

export function warmSharedConversation(device: DeviceTasks, task: RemoteTask): void {
  if (document.hidden || !device.online || device.chatFollow || !sharesConversation(device, task)) return
  if ([...readings.values()].filter(reading => reading.pending).length >= 3) return
  void readConversation(device.device, task.key, task.updatedAt, 30_000).catch(() => undefined)
}

/** Render the last reading first. Refresh it while this session is open or its summary changes. */
export function useSharedConversation(device: string, task: RemoteTask, shared: boolean, online: boolean, visible: boolean,
  confirmedReply?: string, live = false) {
  const { key: taskKey, updatedAt: revision } = task
  const key = readingKey(device, taskKey)
  const priority = JSON.stringify([task.state, task.pending.map(item => item.id)])
  const streaming = task.state === 'working' && task.pending.length === 0
  const [, draw] = useState(0)
  const [failure, setFailure] = useState<'unavailable' | 'request-time'>()
  const request = useRef<((coalesce?: boolean) => void)>(undefined)
  const summary = { key, revision, priority, confirmedReply }
  const latest = useRef(summary)
  latest.current = summary
  const previous = useRef(summary)
  const openedAt = useRef(0)
  useEffect(() => {
    setFailure(undefined)
    if (!shared || !online || !visible) return
    let active = true
    let following: string | undefined
    let follower: Reading | undefined
    let liveFailed = false
    let pending = false
    let refreshAgain: 'requested' | 'after-failure' | undefined
    const refresh = async (maxAge = 0, scheduled = false) => {
      if (!active || document.hidden || following) return
      if (pending) {
        refreshAgain = scheduled ? refreshAgain ?? 'after-failure' : 'requested'
        return
      }
      pending = true
      refreshAgain = undefined
      try {
        const requestedRevision = latest.current.revision
        const current = await readConversation(device, taskKey, requestedRevision, maxAge)
        if (active) {
          timer.reset()
          draw(value => value + 1)
          setFailure(undefined)
          if (current.livePreview || readings.get(key)?.revision !== requestedRevision) refreshAgain = 'requested'
          else if (refreshAgain === 'after-failure') refreshAgain = undefined
        }
      } catch (error) {
        if (active) setFailure(requestTimeMessage(error) ? 'request-time' : 'unavailable')
      } finally {
        pending = false
        if (refreshAgain) void refresh()
      }
    }
    const reads = coalesceChatReads(() => { void refresh() })
    request.current = coalesce => { if (!following) reads.request(coalesce) }
    const timer = startRefreshTimer(() => { void refresh(0, true) }, 60_000)
    function stopFollowing() {
      const token = following
      following = undefined
      follower = undefined
      if (token) void window.togle.reachUnfollowChat(token).catch(() => undefined)
    }
    function fallback(token: string) {
      if (!active || following !== token) return
      stopFollowing()
      liveFailed = true
      reads.request()
    }
    const stopUpdates = live ? window.togle.onReachChatUpdate(({ token, event }) => {
      if (!active || document.hidden || token !== following) return
      if (!('report' in event) || !follower || readings.get(key) !== follower) return fallback(token)
      applyConversation(follower, event.report, latest.current.revision, event.receivedAt)
      timer.reset()
      draw(value => value + 1)
      setFailure(undefined)
    }) : undefined
    function startFollowing(): boolean {
      if (!live || liveFailed || document.hidden) return false
      if (following) return true
      const token = following = crypto.randomUUID()
      follower = readingFor(key)
      void window.togle.reachFollowChat(token, device, taskKey, follower.recent).then(accept => {
        if (!accept) fallback(token)
        else if (following !== token) void window.togle.reachUnfollowChat(token).catch(() => undefined)
      }, () => fallback(token))
      return true
    }
    const visibility = () => {
      if (document.hidden) {
        stopFollowing()
        reads.cancel()
      } else if (!startFollowing()) reads.request()
    }
    previous.current = latest.current
    if (!startFollowing()) void refresh(latest.current.confirmedReply ? 0 : 1_000)
    document.addEventListener('visibilitychange', visibility)
    return () => {
      active = false
      stopFollowing()
      stopUpdates?.()
      request.current = undefined
      reads.cancel()
      timer.stop()
      document.removeEventListener('visibilitychange', visibility)
    }
  }, [device, taskKey, key, shared, online, visible, live])
  useEffect(() => {
    const before = previous.current
    previous.current = { key, revision, priority, confirmedReply }
    if (before.key !== key) return
    const urgent = before.priority !== priority
    const accepted = confirmedReply !== undefined && before.confirmedReply !== confirmedReply
    if (urgent || accepted || (before.revision !== revision && readings.get(key)?.revision !== revision))
      request.current?.(!urgent && (accepted || streaming))
  }, [key, priority, revision, streaming, confirmedReply])
  const report = shared ? readings.get(key)?.report ?? (failure ? null : undefined) : undefined
  const clockProblem = shared && online && visible && failure === 'request-time' ? REQUEST_TIME_ERROR : undefined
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
  return { report, clockProblem, retry: () => request.current?.(), loadEarlier: online && report?.history?.earlier ? async () => {
    await readEarlier(device, taskKey)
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
  const [earlierState, setEarlierState] = useState<'reading' | 'failed' | 'request-time'>()
  const earlierInFlight = useRef(false)
  const priorPosition = useRef<{ top: number; height: number; scrollable: boolean; entries: LogEntry[] } | undefined>(undefined)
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
    if (prior) {
      if (earlierState === 'reading') return
      priorPosition.current = undefined
      if (prior.entries !== entries) {
        box.scrollTop = prior.scrollable ? prior.top + box.scrollHeight - prior.height : 0
        const reading = readings.get(key)
        if (reading) reading.scroll = { top: box.scrollTop, latest: false }
        return
      }
    }
    const place = readings.get(key)?.scroll
    box.scrollTop = place?.latest === false ? place.top : box.scrollHeight
  }, [entries, key, dockHeight, state, active, earlierState])
  const showEarlier = async (): Promise<void> => {
    const box = log.current
    if (!box || !onEarlier || earlierInFlight.current) return
    earlierInFlight.current = true
    setEarlierState('reading')
    try {
      const height = box.scrollHeight
      priorPosition.current = { top: box.scrollTop, height, scrollable: height > box.clientHeight + 1, entries }
      await onEarlier()
      setEarlierState(undefined)
    } catch (error) {
      priorPosition.current = undefined
      setEarlierState(requestTimeMessage(error) ? 'request-time' : 'failed')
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
        {hasEarlier && (earlierState === 'failed' || earlierState === 'request-time') && <p className="hint" role="status">
          {earlierState === 'request-time' ? REQUEST_TIME_ERROR : 'Earlier messages are unavailable. Try again.'}
        </p>}
        <Thread entries={entries} confirmedEntries={confirmedEntries} taskKey={taskKey} state={state} active={active} sending={sending}
          remote readPicture={readPicture} showEarlier={readings.get(key)?.expanded} />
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
