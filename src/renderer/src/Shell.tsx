import { destination } from '@shared/geni-destination'
import { desktopProduct, releaseChannel } from '@shared/product'
import { devCodexSessions } from './dev-codex-sessions'
import { lazy, Suspense } from 'react'
import { GeniButton, GeniPanel } from './geni/Geni'
import { GeniContext, useDesktopGeni, type StartOptions } from './geni/desktop'
import { MeetingDialogs } from './geni/Live'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react'
import type { SettingsPatch } from '@shared/api'
import type { AuthStatus, Settings as SettingsData, SttStatus } from '@shared/types'
import { needsYou } from '@shared/runner'
import { taskBadges } from '@shared/task-list'
import { remoteTaskKey } from '@shared/reach'
import { MANAGE_USAGE_URL } from '@shared/plan'
import { quitQuestion, type CloseWarning } from '@shared/close-warning'
import type { TogleMicrophoneStatus } from '@shared/microphone'
import { Icon } from './Icon'
import { openUpdates, type WorkDestination } from '@shared/work'
import { Inbox } from './Inbox'
import { NAV_COLLAPSE_BELOW, NAV_DEFAULT, NAV_ICONS, NAV_MAX, NAV_WORDS_FROM, navPx, setPanes, usePanes } from './panes'
import { ResizeHandle } from './ResizeHandle'
import { BrandMark, WindowButtons } from './WindowBar'
import { FirstMinute } from './FirstMinute'
import { LiveCall } from './LiveCall'
import { MeetingsPage } from './MeetingsPage'
import { onOpenSettings, openSettings, type SettingsPart } from './open-settings'
import { onOpenTaskFrom } from './open-task'
import { SettingsPage } from './SettingsPage'
import { withPatch } from './settings-patch'
import { keepAnswer, TASKS_LISTED } from './kept'
import { Tasks, useTaskCatalog, type TaskDestination, type TaskFocus } from './Tasks'
import { useCall } from './useCall'
import { MeetingConsent } from './TellOthers'

const api = window.togle

const WorkspaceAction = lazy(() => import('./geni/WorkspaceAction').then(m => ({default:m.WorkspaceAction})))

type View = 'todo' | 'agents' | 'inbox' | 'meetings' | 'settings'

/**
 * Where the window was when its page last loaded: a page that loads again (it crashed, or a key reloaded it) comes back to the same
 * place, not to To-do. A new run starts at To-do.
 */
const PLACE = 'togle.place'
function placeBefore(): View {
  try {
    const place = sessionStorage.getItem(PLACE)
    return place === 'agents' || place === 'inbox' || place === 'meetings' || place === 'settings' ? place : 'todo'
  } catch {
    return 'todo'
  }
}
/**
 * Where each place was scrolled to when the window left it. The window shows one place at a time, so a place drawn again is where it was left:
 * what it keeps itself (what is open, what is typed) comes back from kept.tsx, and how far it was scrolled from here.
 */
const placeScrolls = new Map<View, number>()
/** What the person does with a place once it is shown: they take over its scrolling from the moment they do any of it. */
const TAKES_OVER = ['wheel', 'pointerdown', 'keydown', 'touchstart'] as const
const productName = desktopProduct.name

const PLACES: { id: View; label: string; icon: string; title: string }[] = [
  { id: 'todo', label: 'Tasks', icon: 'todo', title: 'Tasks and conversations across your devices' },
  { id: 'agents', label: 'Agents', icon: 'bot', title: 'Terminals, devices and agent usage' },
  { id: 'inbox', label: 'Inbox', icon: 'inbox', title: 'Background agents and their updates' },
  { id: 'meetings', label: 'Meetings', icon: 'calendar', title: 'Calendar, preparation and notes' }
]

/**
 * Tasks, Agents, Inbox, Meetings and Settings. Tasks is home. A call being written down shows in
 * Meetings, and the title bar says so from anywhere.
 */
export function Shell() {
  useEffect(() => { document.title = productName }, [])
  const [settings, setSettings] = useState<SettingsData | null>(null)
  const [auth, setAuth] = useState<AuthStatus>({ signedIn: false })
  const [stt, setStt] = useState<SttStatus>({ state: 'starting' } as SttStatus)
  const [microphone, setMicrophone] = useState<TogleMicrophoneStatus>()
  const [view, setView] = useState<View>(placeBefore)
  // In Meetings: the call being written down, or the list (with a call opened from elsewhere).
  const [live, setLive] = useState(false)
  const [consent, setConsent] = useState<{ meeting?: string | false; event?: string; quick?: boolean }>()
  const [meetingFocus, setMeetingFocus] = useState<{ id: string; seq: number }>()
  const [meetingId, setMeetingId] = useState<string>()
  const [taskFocus, setTaskFocus] = useState<TaskFocus>({ key: '', seq: 0 })
  const [resultKeys, setResultKeys] = useState<string[]>([])
  const [settingsAt, setSettingsAt] = useState<SettingsPart>()
  const [confirmClose, setConfirmClose] = useState<CloseWarning | null>(null)
  const [pendingKeys,setPendingKeys] = useState<string[]>([])
  const catalog = useTaskCatalog()
  const keepGoing = useRef<HTMLButtonElement>(null)
  const call = useCall(settings)
  useEffect(() => {
    try {
      sessionStorage.setItem(PLACE, view)
    } catch {
      /* kept for this run only */
    }
  }, [view])
  // A place is shown scrolled to where it was left. One that reads before it has its whole length (a list that fills in) is gone back to as it
  // grows, for a couple of seconds or until the person scrolls it themselves; what it holds while that goes on is not taken for a place left.
  const content = useRef<HTMLElement>(null)
  const restoring = useRef(false)
  useLayoutEffect(() => {
    const box = content.current
    if (!box) return
    const want = placeScrolls.get(view) ?? 0
    box.scrollTop = want
    if (want <= 0 || box.scrollTop >= want - 1) return
    restoring.current = true
    let tries = 0
    const stop = (): void => {
      restoring.current = false
      clearInterval(timer)
      for (const name of TAKES_OVER) box.removeEventListener(name, stop)
    }
    const timer = setInterval(() => {
      box.scrollTop = want
      if (box.scrollTop >= want - 1 || ++tries > 25) stop()
    }, 80)
    for (const name of TAKES_OVER) box.addEventListener(name, stop, { passive: true })
    return stop
  }, [view])

  // Settings as main last sent them, with the changes asked for and not saved yet laid over them: a switch moves when it is
  // pressed, and word from main about something else does not move it back. A change main refuses is gone again, and the
  // promise fails with why.
  const fromMain = useRef<SettingsData | null>(null)
  const unsaved = useRef<{ patch: SettingsPatch }[]>([])
  const take = useCallback((value: SettingsData) => {
    fromMain.current = value
    setSettings(unsaved.current.reduce((laid, change) => withPatch(laid, change.patch), value))
  }, [])
  const changeSettings = useCallback(async (patch: SettingsPatch): Promise<void> => {
    const change = { patch }
    unsaved.current = [...unsaved.current, change]
    if (fromMain.current) take(fromMain.current)
    try {
      const saved = await api.updateSettings(patch)
      unsaved.current = unsaved.current.filter((one) => one !== change)
      take(saved)
    } catch (error) {
      unsaved.current = unsaved.current.filter((one) => one !== change)
      const now = await api.getSettings().catch(() => fromMain.current)
      if (now) take(now)
      throw error
    }
  }, [take])
  const openMeeting = useCallback((id: string) => {
    // Open the notes in this render. Mounting the agenda first can select an
    // earlier meeting and discard the just-ended call's private sources.
    setLive(false)
    setMeetingId(id)
    setMeetingFocus(previous => ({ id, seq: (previous?.seq ?? 0) + 1 }))
    setView('meetings')
  }, [])
  // Explicit terminal requests go to Agents. Tasks resolves other links
  // against the current checklist before a conversation is shown.
  const openTask = useCallback((key: string, destination?: TaskDestination) => {
    setResultKeys([])
    setTaskFocus(previous => ({key, seq: previous.seq + 1, destination}))
    setView(destination?.view === 'session' ? 'agents' : 'todo')
  }, [])
  const shortcutView = useRef(settings?.tasks.view)
  shortcutView.current = settings?.tasks.view
  const showTasks = useCallback(() => {
    openTask('', window.matchMedia('(max-width: 760px)').matches ? {view:'list'} : undefined)
  }, [openTask])
  const showLive = useCallback(() => { setLive(true); setView('meetings') }, [])
  const showMeetingList = useCallback(() => { setMeetingId(undefined); setLive(false); setView('meetings') }, [])

  // Writing a call down needs speech recognition on this computer; without it, Settings shows how to get it.
  const writeDown = useCallback((meeting?: string | false, event?: string, quick?: boolean) => {
    if (call.listening) { showLive(); return }
    if (call.starting) return
    if (stt.state === 'missing') { openSettings('speech'); return }
    setConsent({ meeting, event, quick })
  }, [call.listening, call.starting, stt.state, showLive])
  const [work, setWork] = useState<WorkDestination>()
  const [setup, setSetup] = useState<{from:View;at?:SettingsPart}>()
  const follow = useCallback((to: WorkDestination) => {
    setWork(to)
    if (to.page === 'session') openTask(to.id)
    else if (to.page === 'meeting') showMeetingList()
    else if (to.page === 'tasks') showTasks()
    else setView('inbox')
  }, [openTask,showMeetingList,showTasks])
  const manager = useDesktopGeni(call, {
    work, follow, guided: !!setup,
    connectAI(reveal) {
      setSetup({from:view,at:settingsAt})
      setSettingsAt(reveal ? 'connections' : 'ai')
      setView('settings')
      if (window.innerWidth < 1160) manager.setOpen(false)
    },
    visible: view !== 'settings' ? view : settingsAt === 'agents' ? 'agentSettings' :
      settingsAt === 'ai' ? 'connections' : settingsAt ?? 'preferences',
    openTask, openCall: openMeeting, openTodo: showTasks, meetingList: showMeetingList, showLive,
    start: event => writeDown(undefined, event), inMeetings: view === 'meetings', viewingLive: view === 'meetings' && live
  })
  const finishSetup = useCallback(() => {
    if (!setup) return
    setSetup(undefined)
    setSettingsAt(setup.at)
    setView(setup.from)
    manager.show()
  },[setup,manager.show])
  useEffect(() => {
    if (!setup) return
    if (view !== 'settings') { setSetup(undefined); return }
    if (manager.status === 'online' && !manager.state.offline) { finishSetup(); return }
    const refresh = () => void manager.client.refresh()
    const cancel = (event:KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('.form-backdrop,dialog[open],.ai-plan .note')) {
        event.preventDefault()
        finishSetup()
      }
    }
    const accounts = api.onAccountsChanged(refresh)
    const keys = api.onApiConnectionsChanged(refresh)
    document.addEventListener('keydown',cancel)
    return () => {
      accounts()
      keys()
      document.removeEventListener('keydown',cancel)
    }
  },[setup,view,finishSetup,manager.client,manager.status,manager.state.offline])
  const inboxCount = openUpdates(manager.view)
  useEffect(() => setWork(undefined),[manager.view?.context])
  const action = manager.client.page
  const target = destination(action)
  const detail = target === view && action.page !== 'calls'
  const connections = detail && action.page === 'space' && settingsAt === 'connections'
  useLayoutEffect(() => {
    if (!target) return
    setSettingsAt(undefined)
    setView(target)
    if (window.innerWidth < 1000) manager.setOpen(false)
    if (content.current) content.current.scrollTop = 0
  }, [action,target,manager.setOpen])
  const chooseTab = (tab: View) => {
    // Reselect a tab to return to its list on narrow windows, or leave Usage.
    if ((tab === 'todo' || tab === 'agents') && view === tab && (tab === 'agents' || settings?.firstMinute?.done || taskFocus.seq)) {
      setTaskFocus(previous => ({key:'', seq:previous.seq+1,
        destination:window.matchMedia('(max-width: 760px)').matches ? {view:'list'} : undefined}))
    }
    setSetup(undefined)
    setWork(undefined)
    // A new Geni stack cancels pending navigation. Reselecting the current
    // tab from general chat leaves the same conversation in the foreground.
    if (tab !== view || action.page !== 'home') manager.client.home()
    if (!manager.state.pending && manager.state.mode !== (tab === 'meetings' ? 'meeting' : 'agents'))
      manager.client.mode(tab === 'meetings' ? 'meeting' : 'agents')
    setView(tab)
  }
  const startNotes = (options: StartOptions) => {
    if (!consent) return
    setConsent(undefined)
    setWork(undefined)
    showLive()
    void call.start(consent.meeting, options.event, () => manager.plan(options), consent.quick)
  }

  useEffect(() => {
    void api.getSettings().then(take)
    void api.authStatus().then(setAuth)
    void api.sttStatus().then(setStt)
    void api.microphoneStatus().then(setMicrophone, () => undefined)
    const subs = [
      api.onSettingsChanged(take),
      api.onAuthChanged(setAuth),
      api.onSttStatus(setStt),
      api.onMicrophone(setMicrophone),
      api.onConfirmClose((warning) => setConfirmClose(warning)),
      // From a notice or the tray: Togle opens on the task that waits.
      api.onShowTask(key => openTask(key, key && shortcutView.current === 'session' ? {view:'session'} : {view:'cards'})),
      api.onNoticeOpen(destination => {
        if ('page' in destination) {
          if (destination.page === 'meetings') showMeetingList()
          if (destination.page === 'devices') { setSettingsAt('devices'); setView('settings') }
          if (destination.page === 'account') { setSettingsAt('ai'); setView('settings') }
          return
        }
        openTask(destination.keys[0] ?? '')
        if (destination.keys.length > 1) setResultKeys(destination.keys)
      }),
      // Hidden or minimized, nothing on the page moves (design.css).
      api.onAway((away) => document.documentElement.toggleAttribute('data-away', away))
    ]
    return () => { for (const stop of subs) stop() }
  }, [])
  // Voice typing follows the settings of the one agent the call part keeps.
  useEffect(() => { if (settings?.activeAgentId) void api.setDictationAgent(settings.activeAgentId).catch(() => undefined) }, [settings?.activeAgentId])
  useEffect(() => onOpenSettings((at) => { setSettingsAt(at); setView('settings') }), [])
  // A task asked for from elsewhere in the window: the answer to a question put to it on a call.
  useEffect(() => onOpenTaskFrom((key) => openTask(key)), [openTask])
  useEffect(() => api.onHotkey((action) => {
    if (action === 'speech-settings') openSettings('speech')
    if (action === 'dictation-settings') openSettings('dictation')
    // "Change keys" on the one-time offer when a key was pressed in a code editor.
    if (action === 'keys-settings') openSettings('keys')
    // The call shortcut and a call reminder both open the permission prompt.
    if (action === 'toggle-listening') void (call.listening ? call.stop() : writeDown())
    if (action === 'start-call-unseen' && !call.listening) void writeDown(false)
    if (action === 'stop-call' && call.listening) void call.stop()
    if (action === 'stop-recording' && call.listening) void call.endClip()
  }), [call.listening, call.stop, call.endClip, writeDown])
  useEffect(() => api.onDetectedMeeting(writeDown), [writeDown])
  useEffect(() => api.onMeetingDeparted(id => setConsent(current => current?.meeting === id ? undefined : current)), [])
  // A call that ends opens on its notes, and on who spoke when names wait.
  const wasListening = useRef(false)
  useEffect(() => {
    if (wasListening.current && !call.listening && call.callKey) {
      const { view, event, live, after } = manager.client.get()
      const meeting = view?.events.find(row => row.call === call.callKey ||
        row.id === event && (live === call.callKey || after === call.callKey))
      if (meeting && !meeting.cancelled && !(meeting.calendar === 'local' ? view?.localHidden :
        view?.calendars.find(c => c.id === meeting.calendar)?.hidden)) {
        manager.setOpen(false)
        follow({page:'meeting',event:meeting.id})
      } else openMeeting(call.callKey)
    }
    wasListening.current = call.listening
  }, [call.listening, call.callKey, openMeeting, manager.client, manager.setOpen, follow])
  const remoteWaiting = catalog.reach?.connection==='on' ? catalog.listedRemote?.flatMap(device=>
    !device.online || device.updateRequired ? [] : device.tasks.filter(task=>!task.background && needsYou(task))
      .map(task=>remoteTaskKey(device.device,task.key))) : undefined
  const {waiting,agentWaiting} = taskBadges([...pendingKeys,...remoteWaiting ?? []],
    catalog.checklist.list?.items ?? [],manager.view?.work?.links)
  // Keep the task count and the next view of the session list current.
  useEffect(() => {
    const sessions = releaseChannel === 'dev' ? devCodexSessions(localStorage, key => api.openRunnerTask(key)) : undefined
    let revision = 0
    const count = (): void => {
      const current = ++revision
      void api.runnerTasks().then((tasks) => {
        if (current !== revision) return
        const list = Array.isArray(tasks) ? tasks : []
        sessions?.(list)
        keepAnswer(TASKS_LISTED, list)
        setPendingKeys(list.filter(task=>!task.background && needsYou(task)).map(task=>task.key))
      }, () => undefined)
    }
    count()
    const stop = api.onRunnersChanged(count)
    const timer = setInterval(count, 4000)
    return () => { revision++; stop(); clearInterval(timer) }
  }, [])
  // Asked whether to quit: Keep going has the keys (Enter keeps going), and Escape is Keep going too.
  useEffect(() => {
    if (!confirmClose) return
    keepGoing.current?.focus()
    const keep = (event: KeyboardEvent): void => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      event.preventDefault()
      setConfirmClose(null)
    }
    window.addEventListener('keydown', keep, true)
    return () => window.removeEventListener('keydown', keep, true)
  }, [confirmClose])

  // The navigation's width (its icons only when narrowed past its words), which the person drags or hides.
  const kept = usePanes()
  const nav = navPx(kept)
  const iconsOnly = nav <= NAV_ICONS
  return (
    <GeniContext.Provider value={manager}>
    <div className={`app shell ${call.listening ? 'in-call' : ''}`}>
      <header className="titlebar">
        {/* Its mark and its name, quiet. A call going on shows on Meetings in the rail. */}
        <div className="title">
          <span className="brand"><BrandMark /><span className="brand-name">{productName}</span></span>
        </div>
        <GeniButton />
        <WindowButtons closeTitle="Close to tray · Togle keeps running" closeLabel="Close to tray" onClose={() => api.close()} />
      </header>

      <MeetingDialogs />
      {consent && <MeetingConsent event={consent.event} onClose={() => setConsent(undefined)} onStart={startNotes} />}

      {/* Once, after the first sign-in with ChatGPT: what Togle uses counts toward the plan, and where to see it. */}
      {settings && auth.signedIn && !settings.chatgpt.planIntroSeen && (
        <div className="monitor-picker-backdrop plan-intro-backdrop">
          <div className="monitor-picker plan-intro" role="dialog" aria-modal="true" aria-labelledby="plan-intro-title">
            <h2 id="plan-intro-title">You're using your ChatGPT plan</h2>
            <p className="hint">Eligible usage in Togle uses your ChatGPT plan. Manage usage in your ChatGPT settings.</p>
            <div className="row">
              <button className="link" onClick={() => api.openExternal(MANAGE_USAGE_URL)}>Manage usage</button>
              <span className="spacer" />
              <button className="primary" autoFocus onClick={() => void changeSettings({ chatgpt: { planIntroSeen: true } })}>Got it</button>
            </div>
          </div>
        </div>
      )}

      <div className={`shell-layout${manager.open ? ' has-geni' : ''}${iconsOnly ? ' nav-icons' : ''}`} style={{ '--nav-width': `${nav}px` } as CSSProperties}>
        <nav className="shell-nav workspace-nav" aria-label="Places">
          {PLACES.map((place) => (
            <button key={place.id} aria-label={place.label} title={place.title} aria-current={view === place.id ? 'page' : undefined} onClick={() => { if (place.id === 'meetings' && view === 'meetings') { manager.client.home(); follow({page:'meeting'}); return } if (place.id === 'meetings') setLive(call.listening); chooseTab(place.id) }}>
              <Icon name={place.icon as 'todo'} size={16} /><span>{place.label}</span>
              {place.id === 'inbox' && inboxCount > 0 && <span className="nav-count inbox-count" aria-label={inboxCount+' open updates'}>{inboxCount}</span>}
              {place.id === 'todo' && waiting > 0 && <span className="nav-count" aria-label={`${waiting} waiting for you`}>{waiting}</span>}
              {place.id==='agents' && agentWaiting>0 && <span className="nav-count" aria-label={agentWaiting+' waiting in Agents'}>{agentWaiting}</span>}
              {place.id === 'meetings' && call.listening && <span className="dot live" role="img" aria-label="A call is being written down" />}
            </button>
          ))}
          <span className="spacer" />
          <button className="shell-settings" aria-label="Settings" aria-current={view === 'settings' ? 'page' : undefined} onClick={() => { setSettingsAt(undefined); chooseTab('settings') }}><Icon name="settings" size={16} /><span>Settings</span></button>
        </nav>
        <ResizeHandle
          label="Resize the navigation"
          className="nav-handle"
          at={nav}
          size={() => ({ width: nav, min: NAV_WORDS_FROM, max: NAV_MAX })}
          // Squeezed past what its words need it is its icons only, and dragged out again the words are back: it has no button for it.
          collapseBelow={NAV_COLLAPSE_BELOW}
          onSize={(width) => setPanes({ nav: width })}
          step={NAV_WORDS_FROM - NAV_ICONS}
          collapsed={iconsOnly}
          onCollapsed={(icons) => setPanes({ nav: icons ? NAV_ICONS : NAV_DEFAULT })}
        />
        <main className="shell-content" ref={content} onScroll={(event) => { if (!restoring.current) placeScrolls.set(view, event.currentTarget.scrollTop) }}>
          {confirmClose && (
            <div className="notice ask" role="alert" aria-label="Confirm quit Togle">
              <span>{quitQuestion(confirmClose)}</span>
              <div className="row">
                <button ref={keepGoing} className="ghost" onClick={() => setConfirmClose(null)}>Keep going</button>
                <button className="primary stop" onClick={() => api.close(true)}>Quit Togle</button>
              </div>
            </div>
          )}
          {settings?.keysOffer?.key && (
            <div className="notice ask" role="status" aria-label="Shortcut conflict">
              <span>{settings.keysOffer.key} is also a shortcut in {settings.keysOffer.editor}.</span>
              <div className="row">
                <button className="ghost" onClick={() => void changeSettings({ keysOffer: { key: '', editor: '' } })}>Keep {settings.keysOffer.key}</button>
                <button className="primary" onClick={() => { void changeSettings({ keysOffer: { key: '', editor: '' } }); openSettings('keys') }}>Change shortcut</button>
              </div>
            </div>
          )}
          {call.warning && (
            <div className="notice" role="alert"><span>{call.warning}</span><button className="dismiss" aria-label="Dismiss" title="Dismiss" onClick={call.clearWarning}><Icon name="close" size={12} /></button></div>
          )}
          {/* Once, on a Togle that has never run: the first minute, then the to-do list. */}
          {detail && <Suspense fallback={null}><WorkspaceAction hidden={connections} /></Suspense>}
          {connections && <button className="link" onClick={() => setSettingsAt(undefined)}>Back to workspace</button>}
          {(!detail || connections) && <>
          {view === 'todo' && !taskFocus.seq && settings && !settings.firstMinute?.done && <FirstMinute onOpenTask={openTask} onDone={() => void changeSettings({ firstMinute: { done: true } })} />}
          {(view === 'agents' || view === 'todo' && (settings?.firstMinute?.done || !!taskFocus.seq)) &&
            <Tasks catalog={catalog} section={view} onSection={chooseTab} focus={taskFocus} resultKeys={resultKeys}
              closeResults={() => setResultKeys([])} onOpenCall={openMeeting} />}
          {view === 'inbox' && <Inbox key={manager.view?.context} />}
          {view === 'meetings' && settings && (live && call.listening
            ? <LiveCall title={call.title || manager.view?.events.find(e => e.call === call.callKey)?.title || ''} since={call.since} transcript={call.transcript} flags={call.flags} inputs={call.inputs} levels={call.levels} speaking={call.speaking} onToggleMic={call.manualMic ? call.toggleMic : undefined} callKey={call.callKey}
                onBack={showMeetingList} onMark={() => void api.markCall().catch(() => undefined)} onStop={() => void call.stop()} onReconnect={() => void call.reconnect()} />
            : <div className="settings meetings-page"><MeetingsPage agents={[]} callKey={call.callKey}
                temporary={call.temporary && { ...call.temporary, transcript: call.transcript, marks: call.flags.marks }} liveId={call.listening ? call.callKey : undefined} onOpenLive={showLive} onWriteDown={() => void writeDown(undefined,undefined,true)} focus={meetingFocus} openId={meetingId} setOpenId={setMeetingId} noise={call.noise && !call.listening ? { callId: call.callKey, finding: call.noise } : undefined} microphone={microphone} /></div>)}
          {view === 'settings' && settings && <SettingsPage settings={settings} stt={stt} at={settingsAt} onSave={changeSettings}
            cancelSetup={setup ? finishSetup : undefined}/>}
          </>}
        </main>
        <GeniPanel />
      </div>
    </div>
    </GeniContext.Provider>
  )
}
