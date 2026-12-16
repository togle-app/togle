import { createContext, useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { assistantStatus } from '@shared/geni-presence'
import { GeniClient, displayState, type GeniPage } from '@shared/geni-client'
import { geniError, geniRequestId, type GeniSession } from '@shared/geni'
import type { MeetingPicture, MeetingScreen } from '@shared/geni-media'
import type { TaskDestination } from '../Tasks'
import type { CallView } from '../useCall'
import { openSettings, type SettingsPart } from '../open-settings'

export type StartOptions = { event?: string; replies: boolean; screen?: string }
type Navigation = {
  visible: import('@shared/geni-navigation').GeniPlace
  openTask(id: string, destination?: TaskDestination): void
  openCall(id: string): void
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
    const { nav } = interaction.current
    if (nav.inMeetings && client.get().mode !== 'meeting') client.mode('meeting')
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
    if (!open) return
    return client.connectNavigation((place, id) => {
      client.home()
      if (place === 'accounts') { client.push({ page: 'profiles' }); return }
      if (place === 'session' && id) { openTask(id); return }
      if (window.innerWidth < 1160) setOpen(false)
      if (place === 'agents') nav.openTask('', { view: 'list' })
      else if (place === 'todo') nav.openTodo()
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
  const reset = useCallback(() => {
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
    if (!call.listening || !view) return
    setProblem('')
    try {
      const result = await api.meetingMedia({ op: 'monitor', call: call.callKey, screen, epoch: view.epoch })
      const latest = interaction.current
      if (call.callKey === latest.call.callKey && latest.call.listening && view.epoch === latest.view?.epoch) {
        setMonitor(result.monitor)
        remember({ screen: result.monitor?.id })
      }
    } catch (error) { setMonitor(undefined); setProblem(geniError(error)) }
  }, [remember])
  const capture = useCallback(async (area: boolean, screen?: string) => {
    const { call, nav } = interaction.current
    if (!call.listening) return
    setDialog(undefined)
    nav.showLive()
    setProblem('')
    try {
      const result = await api.meetingMedia({ op: 'picture', call: call.callKey, area, screen })
      if (result.picture && call.callKey === interaction.current.call.callKey && interaction.current.call.listening) {
        setAttached(undefined)
        setPicture(result.picture)
        setDialog('picture')
      }
    } catch (error) { setProblem(geniError(error)) }
  }, [])
  const discard = useCallback(() => {
    const id = (attached ?? picture)?.id
    if (id) void api.meetingMedia({ op: 'discard', id }).catch(() => {})
    setPicture(undefined)
    setAttached(undefined)
    setDialog(undefined)
  }, [attached, picture])
  const attach = useCallback(() => {
    if (!picture) return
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
      api.onGeniReset(reset), api.onMeetingPicture(() => void capture(true))
    ]
    return () => { for (const off of subs) off() }
  }, [client, reset, capture])

  useEffect(() => {
    if (!call.listening || !call.callKey || !view || state.live === call.callKey) return
    const plan = selected.current
    selected.current = undefined
    const linked = view.events.find(e => e.id === plan?.event || e.call === call.callKey)
    client.startLive(call.callKey, linked?.id)
    began.current = call.since || Date.now()
    before.current = new Map(view.sessions.map(s => [s.id, s.version]))
    setSummary(undefined)
    setBrief('')
    choices.current = { replies: !!plan?.replies && status === 'online', screen: undefined }
    if (plan?.screen && status === 'online') void setScreen(plan.screen)
    else if (plan) remember({ replies: plan.replies })
    if (linked) {
      void api.geni({ op: 'history', event: linked.id, context: view.context }).then(answer => {
        if (answer.op === 'history' && call.callKey === interaction.current.call.callKey && view.context === interaction.current.view?.context)
          setBrief(answer.data.findLast(m => m.role === 'assistant' && (!m.work || m.work.kind === 'prep'))?.text || '')
      }).catch(() => {})
    }
    setReplies(!!plan?.replies && status === 'online', false)
    if (linked || plan?.replies) setOpen(true)
  }, [call.listening, call.callKey, client, view, state.live, setReplies, setScreen, status, remember])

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

  const context = useRef(view?.context)
  useEffect(() => {
    if (context.current && context.current !== view?.context) {
      setBrief('')
      setSummary(undefined)
      selected.current = undefined
      before.current.clear()
      reset()
    }
    context.current = view?.context
  }, [view?.context, reset])

  const [links, setLinks] = useState<{ call: string; ids: string[] }>()
  const [endedTitle, setEndedTitle] = useState('')
  const current = state.live ?? state.after
  useEffect(() => {
    if (!current || !view?.enabled) { setLinks(undefined); return }
    let mounted = true
    let revision = 0
    const off = api.onCallAgents(({ id, agents }) => {
      if (id === current) {
        revision++
        setLinks({ call: id, ids: agents.keys })
      }
    })
    void api.callAgents(current).then(row => {
      if (mounted && !revision && row) setLinks({ call: current, ids: row.keys })
    }, () => {})
    return () => { mounted = false; off() }
  }, [current, view?.enabled])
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
  const sources = [...new Set([...(view?.events.find(e => e.id === state.event)?.sources ?? []),
    ...(links?.call === current && links ? links.ids : [])])]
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
  return { state, view, status, now, client, open, show, setOpen, toggle, nav, openTask, settings, call, summary, sources, endedTitle,
    dismissSummary: () => setSummary(undefined), brief, auto, setReplies, reply, next, suggesting,
    editReply: (text: string) => setReply(value => value && { ...value, text, edited: true }),
    dismissReply: () => { setReply(next); setNext(undefined) },
    picture, attached, discard, capture, attach, dialog, setDialog, monitor, setScreen, problem, setProblem,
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
