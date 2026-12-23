import { createContext, useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { assistantStatus } from '@shared/geni-presence'
import { GeniClient, displayState, noticeCount, otherNotices, type GeniPage } from '@shared/geni-client'
import { geniError, geniRequestId, type GeniSession } from '@shared/geni'
import type { MeetingPicture, MeetingScreen } from '@shared/geni-media'
import type { TaskDestination } from '../Tasks'
import type { CallView } from '../useCall'
import { openSettings, type SettingsPart } from '../open-settings'

export type StartOptions = { event?: string; epoch?: string; replies: boolean; screen?: string; selected?: import('@shared/geni').GeniTarget[] }
type Navigation = {
  visible: import('@shared/geni-navigation').GeniPlace
  openTask(id: string, destination?: TaskDestination): void
  openCall(id: string): void
  work?: import('@shared/work').WorkDestination
  follow(destination: import('@shared/work').WorkDestination): void
  connectAI(reveal: boolean): void
  guided?: boolean
  openTodo(): void
  meetingList(): void
  showLive(): void
  start(event?: string): void
  inMeetings: boolean
  viewingLive: boolean
}
type ReplyDraft = { text: string; question: string; edited?: boolean; at: number; model?: string }
type FollowUp = { call: string; changes: GeniSession[] }
type Dialog = 'monitor' | 'record' | 'picture' | 'capture'
const api = window.togle

/** Only completed questions addressed by the other side are candidates. */
export const isQuestion = (words: string) =>
  words.trim().length > 2 && (/[?？؟]\s*["”'’)]*$/.test(words.trim()) ||
    /^(?:who|what|where|when|why|how|which|can|could|would|will|do|does|did|is|are|should|have|has|may|any thoughts|tell us|please explain|walk (?:us|me) through)\b/i.test(words.trim()))

export function useDesktopGeni(call: CallView, nav: Navigation) {
  const [client] = useState(() => new GeniClient(query => api.geni(query)))
  const state = useSyncExternalStore(client.subscribe, client.get)
  const { view } = state
  const status = displayState(view)
  const [open, setOpen] = useState(false)
  useEffect(() => open ? client.watchProgress() : undefined, [client, open])
  const [auto, setAuto] = useState(false)
  const [reply, setReply] = useState<ReplyDraft>()
  const [next, setNext] = useState<ReplyDraft>()
  const [suggesting, setSuggesting] = useState(false)
  const [dialog, setDialog] = useState<Dialog>()
  const [picture, setPicture] = useState<MeetingPicture>()
  const [attached, setAttached] = useState<MeetingPicture>()
  const [monitor, setMonitor] = useState<MeetingScreen>()
  const [problem, setProblem] = useState('')
  const [summary, setSummary] = useState<FollowUp>()
  const [brief, setBrief] = useState('')
  const selected = useRef<StartOptions | undefined>(undefined)
  const began = useRef(0)
  const before = useRef(new Map<string, string>())
  const lastQuestion = useRef('')
  const pending = useRef(0)
  const interaction = useRef({ call, nav, status, view })
  interaction.current = { call, nav, status, view }

  useEffect(() => client.connectCalendar(route => {
    setOpen(false)
    client.home()
    interaction.current.nav.follow({page:'meeting',event:route.event,route})
  }),[client])

  const show = useCallback((page?: GeniPage) => {
    if (page) client.push(page)
    setOpen(true)
    void client.refresh()
    void client.loadHistory()
  }, [client])
  useEffect(() => {
    const manage = () => client.push({ page: 'profiles' })
    const preferences = () => client.push({ page: 'settings' })
    window.addEventListener('togle:assistant-settings', preferences)
    window.addEventListener('togle:profiles', manage)
    return () => {
      window.removeEventListener('togle:profiles', manage)
      window.removeEventListener('togle:assistant-settings', preferences)
    }
  }, [client])
  const toggle = useCallback(() => {
    if (open) { setOpen(false); return }
    const { nav, view, call } = interaction.current
    const review = !call.listening && (noticeCount(view) + otherNotices(view) > 0)
    if (review && !client.get().live) {
      client.home()
      if (client.get().mode !== 'agents') client.mode('agents')
    } else if (nav.inMeetings && client.get().mode !== 'meeting') client.mode('meeting')
    show()
  }, [client, open, show])
  const openTask = useCallback((key: string, destination?: TaskDestination) => {
    if (window.innerWidth < 1160) setOpen(false)
    client.home()
    nav.openTask(key, destination)
  }, [client, nav.openTask])
  const settings = useCallback((at?: SettingsPart) => {
    if (at !== 'connections' || client.page.page !== 'space') client.home()
    setOpen(false)
    openSettings(at)
  }, [client])
  useEffect(() => {
    if (!open && !nav.inMeetings) return
    return client.connectNavigation((place, id) => {
      client.home()
      if (place === 'accounts') { client.push({ page: 'profiles' }); return }
      if (place === 'session' && id) { openTask(id); return }
      if (window.innerWidth < 1160) setOpen(false)
      if (place === 'agents') nav.openTask('', { view: 'session' })
      else if (place === 'inbox') nav.follow({page:'inbox',member:id})
      else if (place === 'todo') nav.follow({page:'tasks',workId:id})
      else if (place === 'meetings') nav.meetingList()
      else if (place !== 'session') openSettings(place === 'agentSettings' ? 'agents' : place === 'preferences' ? undefined : place)
    }, nav.visible)
  }, [client, open, openTask, nav])
  // Record only deliberate choices. A call ending, Geni being paused, or
  // a failed screen request must never train a new default. A correction
  // replaces the previous sample for this call. No image or audio goes here.
  const choices = useRef({ replies: false, screen: undefined as string | undefined })
  const remember = useCallback((patch: Partial<typeof choices.current>) => {
    choices.current = { ...choices.current, ...patch }
    const { call, view, status } = interaction.current
    if (!call.listening || !view?.memory?.enabled || status !== 'online') return
    void api.geni({ op: 'change', request: { id: geniRequestId(), epoch: view.epoch,
      change: { op: 'meeting-setup', call: call.callKey, ...choices.current } } }).catch(() => {})
  }, [])
  const setReplies = useCallback((enabled: boolean, manual = true) => {
    client.cancelPrivateReply()
    ++pending.current
    lastQuestion.current = interaction.current.call.transcript.at(-1)?.id ?? ''
    setSuggesting(false)
    setAuto(enabled)
    if (manual) remember({ replies: enabled })
    if (!enabled) { setReply(undefined); setNext(undefined) }
  }, [client, remember])
  // A capture IPC reply can arrive after consent was revoked, even if
  // the same call has already been enabled again.
  const mediaGeneration = useRef(0)
  const reset = useCallback(() => {
    ++mediaGeneration.current
    choices.current = { replies: false, screen: undefined }
    setReplies(false, false)
    setMonitor(undefined)
    setAttached(undefined)
    setPicture(undefined)
    setDialog(current => current === 'record' ? current : undefined)
    setProblem('')
  }, [setReplies])
  const setScreen = useCallback(async (screen?: string) => {
    const { call, view } = interaction.current
    if (!call.listening || !view || client.get().live !== call.callKey) return
    const generation = mediaGeneration.current
    const current = () => generation === mediaGeneration.current && client.get().live === call.callKey
    setProblem('')
    try {
      const result = await api.meetingMedia({ op: 'monitor', call: call.callKey, screen, epoch: view.epoch })
      const latest = interaction.current
      if (current() && call.callKey === latest.call.callKey && latest.call.listening && view.epoch === latest.view?.epoch) {
        setMonitor(result.monitor)
        remember({ screen: result.monitor?.id })
      }
    } catch (error) {
      if (current()) { setMonitor(undefined); setProblem(geniError(error)) }
    }
  }, [remember, client])
  const capture = useCallback(async (area: boolean, screen?: string) => {
    const { call, nav } = interaction.current
    if (!call.listening || client.get().live !== call.callKey) return
    const generation = mediaGeneration.current
    const current = () => generation === mediaGeneration.current && client.get().live === call.callKey
    setDialog(undefined)
    nav.showLive()
    setProblem('')
    try {
      const result = await api.meetingMedia({ op: 'picture', call: call.callKey, area, screen })
      if (current() && result.picture && call.callKey === interaction.current.call.callKey && interaction.current.call.listening) {
        setAttached(undefined)
        setPicture(result.picture)
        setDialog('picture')
      }
    } catch (error) { if (current()) setProblem(geniError(error)) }
  }, [client])
  const discard = useCallback(() => {
    const id = (attached ?? picture)?.id
    if (id) void api.meetingMedia({ op: 'discard', id }).catch(() => {})
    setPicture(undefined)
    setAttached(undefined)
    setDialog(undefined)
  }, [attached, picture])
  const attach = useCallback(() => {
    if (!picture || !client.get().live) return
    setAttached(picture)
    setPicture(undefined)
    setDialog(undefined)
    client.mode('meeting')
    show()
  }, [picture, client, show])

  useEffect(() => {
    void client.refresh()
    const subs = [
      api.onGeniChanged(() => void client.refresh()), api.onGeniText(client.stream),
      api.onGeniReset(() => { selected.current = undefined; client.endLive(); reset() }), api.onMeetingPicture(() => void capture(true))
    ]
    return () => { for (const off of subs) off() }
  }, [client, reset, capture])

  const disableLive = useCallback(async () => {
    const { call, view } = interaction.current
    const id = client.get().live
    if (!view || !id || id !== call.callKey) return
    client.stop()
    client.cancelPrivateReply()
    try {
      await api.geni({op:'change',request:{id:geniRequestId(),epoch:view.epoch,change:{op:'disable-live',call:id}}})
      if (interaction.current.call.callKey !== id || interaction.current.view?.epoch !== view.epoch) return
      // A native reset may also arrive before the IPC reply.
      if (client.get().live === id) client.endLive()
      reset()
      setOpen(false)
    } catch (error) {
      if (interaction.current.call.callKey === id) client.error(geniError(error))
    }
  }, [client, reset])

  const enableLive = useCallback(async (plan: StartOptions) => {
    const { call, view, status } = interaction.current
    if (!call.listening || !call.callKey || !view || status !== 'online' || !plan.epoch || client.get().live) return
    const id = call.callKey
    const current = () => interaction.current.call.callKey === id && interaction.current.call.listening &&
      interaction.current.status === 'online' && interaction.current.view?.epoch === plan.epoch
    try {
      if (!current()) throw new Error('The AI connection changed. Confirm live help again.')
      await api.geni({op:'change',request:{id:geniRequestId(),epoch:plan.epoch,change:{op:'enable-live',call:id}}})
      if (!current()) return
      await client.refresh()
      if (!current() || client.get().view?.epoch !== plan.epoch || client.get().offline) return
      const linked = client.get().view?.events.find(e => e.call === id)
      if (plan.event && linked?.id !== plan.event) throw new Error('The meeting link changed. Review this call before enabling Geni.')
      client.startLive(id, linked?.id, plan.selected ?? [])
      began.current = call.since || Date.now()
      before.current = new Map(view.sessions.map(s => [s.id, s.version]))
      setSummary(undefined)
      setBrief('')
      choices.current = { replies: plan.replies, screen: undefined }
      if (plan.screen) void setScreen(plan.screen)
      else remember({ replies: plan.replies })
      if (linked?.brief && !linked.brief.stale && plan.selected?.length &&
        plan.selected.length === linked.approved?.length && plan.selected.every(t =>
          linked.approved?.some(row => row.id === t.id && row.version === t.version))) setBrief(linked.brief.text)
      setReplies(plan.replies, false)
      setOpen(true)
    } catch (error) {
      if (interaction.current.call.callKey === id) setProblem(geniError(error))
    }
  }, [client, setReplies, setScreen, remember])

  useEffect(() => {
    if (!call.listening || !call.callKey) return
    const plan = selected.current
    selected.current = undefined
    if (plan?.epoch) void enableLive(plan)
    else if (plan) setOpen(false)
  }, [call.listening, call.callKey, enableLive])

  useEffect(() => {
    if (call.listening || !state.live || call.starting) return
    const id = state.live
    const original = before.current
    const start = began.current
    client.endLive(true)
    reset()
    void client.refresh().then(() => {
      const changed = (client.get().view?.sessions ?? []).filter(s => s.online && original.get(s.id) !== s.version &&
        (original.has(s.id) || s.at >= start))
      if (!interaction.current.call.listening) setSummary({ call: id, changes: changed })
    })
  }, [call.listening, call.starting, call.since, client, reset, state.live])

  useEffect(() => {
    if (!state.live || status === 'online' && !state.offline) return
    client.endLive()
    reset()
  }, [status, state.live, state.offline, client, reset])

  const context = useRef(view?.context)
  useEffect(() => {
    if (context.current && context.current !== view?.context) {
      setBrief('')
      setSummary(undefined)
      selected.current = undefined
      before.current.clear()
      client.endLive()
      reset()
    }
    context.current = view?.context
  }, [view?.context, client, reset])

  const [endedTitle, setEndedTitle] = useState('')
  useEffect(() => {
    const id = state.after
    setEndedTitle('')
    if (!id) return
    let latest = 0
    const refresh = (deleted = false) => {
      const revision = ++latest
      void api.callSession(id).then(row => {
        if (revision !== latest) return
        if (row) setEndedTitle(row.title)
        else if (deleted && id !== call.temporary?.id) client.forgetMeeting(id)
      }, () => {})
    }
    const off = api.onCallSessions(change => { if (!change.id || change.id === id) refresh(true) })
    refresh()
    return () => { latest++; off() }
  }, [state.after, client, call.temporary?.id])
  const last = call.transcript.at(-1)
  const edited = useRef(false)
  edited.current = !!reply?.edited
  useEffect(() => {
    if (!auto || !last || !call.listening || status !== 'online' || last.id === lastQuestion.current) return
    client.cancelPrivateReply()
    const request = ++pending.current
    setSuggesting(false)
    if (last.speaker !== 'them' || !isQuestion(last.text)) return
    let waiting = 0
    const suggest = () => {
      if (request !== pending.current) return
      if (call.speaking()) {
        if (waiting++ < 8) timer = setTimeout(suggest, 350)
        return
      }
      setSuggesting(true)
      lastQuestion.current = last.id
      void client.privateReply(last.id).then(message => {
        if (!message?.text || request !== pending.current || interaction.current.call.transcript.at(-1)?.id !== last.id) return
        const draft = { text: message.text, question: last.text, at: message.at, model: message.work?.model }
        if (edited.current) setNext(draft)
        else { setReply(draft); setNext(undefined) }
      }).catch(error => {
        if (request === pending.current && !/moved on|stopped/i.test(geniError(error))) setProblem(geniError(error))
      }).finally(() => { if (request === pending.current) setSuggesting(false) })
    }
    let timer = setTimeout(suggest, 900)
    return () => clearTimeout(timer)
  }, [auto, last?.id, last?.text, last?.speaker, call.speaking, call.listening, status, client])

  const now = view && !state.offline ? assistantStatus(view, state.live && auto && status === 'online' ?
    { screen: !!monitor, suggesting } : undefined) : undefined
  return { state, view, status, now, client, open, show, setOpen, toggle, nav, openTask, settings, call, summary, endedTitle,
    dismissSummary: () => setSummary(undefined), brief, auto, setReplies, reply, next, suggesting,
    editReply: (text: string) => setReply(value => value && { ...value, text, edited: true }),
    dismissReply: () => { setReply(next); setNext(undefined) },
    picture, attached, discard, capture, attach, dialog, setDialog, monitor, setScreen, problem, setProblem,
    enableLive, disableLive,
    plan: (plan: StartOptions) => { selected.current = plan }
  }
}

export type DesktopGeni = ReturnType<typeof useDesktopGeni>
export const GeniContext = createContext<DesktopGeni | null>(null)
export function useGeni(): DesktopGeni {
  const state = useContext(GeniContext)
  if (!state) throw new Error('Geni needs the Togle workspace.')
  return state
}
