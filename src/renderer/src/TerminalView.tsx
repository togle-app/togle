import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Terminal, type ITheme } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import { WebLinksAddon } from '@xterm/addon-web-links'
import '@xterm/xterm/css/xterm.css'
import { caughtOnEnter, CLEAR_LINE, isLeftArrow, leftLeaves, LEFT_NOTE, noteFor, promptIsEmpty, TypedLine } from '@shared/screen-guard'
import { TERMINAL_DISCONNECTED, TERMINAL_INPUT, TERMINAL_INPUT_WINDOW, TERMINAL_TIMED_OUT, type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalSize } from '@shared/remote-terminal'
import type { DeviceTasks } from '@shared/reach'
import { DARK_TERMINAL, LIGHT_TERMINAL } from '@shared/terminal-colors'
import { showClipboardContent } from '@shared/pasted-pictures'
import { externalUrl } from '@shared/links'
import { codexLoopbackLogin } from '@shared/codex-login'
import { Icon } from './Icon'
import { TerminalLayout, prunePaneLayouts } from './TerminalLayout'
import { WaitLine } from './kept'
import { AttachButton, diskPath, fileDrop, pathWords, readSelectedAttachments, type Attached } from './ReplyPictures'

const api = window.togle

/** How long the note about a kept command stays, in milliseconds, unless it is put away. */
const NOTE_MS = 15_000
const OUTPUT_RECEIPT_DELAY_MS = 60

/** The kinds of picture a paste can hold that go into a screen as a file (a screenshot is a PNG; a bitmap is kept as one). */
const PICTURE = /^image\/(png|jpeg|gif|webp|bmp)$/
/** A path as it goes into a screen: in quotes when it has a space, as a terminal puts a file dropped on it. */
const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')

/** The rows of the screen as it is drawn now, as text. */
const visibleRows = (term: Terminal): string[] => {
  const buffer = term.buffer.active
  return Array.from({ length: term.rows }, (_, i) => buffer.getLine(buffer.viewportY + i)?.translateToString(true) ?? '')
}

/** Whether the cell at a row and column of the screen is drawn dim: how the programs draw a prompt's placeholder. */
const isDim = (term: Terminal, row: number, column: number): boolean => {
  const buffer = term.buffer.active
  return !!buffer.getLine(buffer.viewportY + row)?.getCell(column)?.isDim()
}

/**
 * How the agent's screen is coloured: in the window's own colors, in the theme the window has (Appearance in Settings: Light, Dark, or the
 * system's), so that the screen sits in the window as one piece. What an agent draws in the terminal's own colors (its text and its background,
 * the sixteen named colors) follows the theme the moment it changes. What it draws in colors of its own (Claude Code's, in its dark theme) does not,
 * so on a light screen the terminal keeps every letter readable: a color too close to the background is moved away from it (`minimumContrastRatio`).
 */
const DARK: ITheme = {
  background: DARK_TERMINAL.background, foreground: DARK_TERMINAL.foreground, cursor: DARK_TERMINAL.cursor, selectionBackground: DARK_TERMINAL.selection
}
const NAMED = ['black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white',
  'brightBlack', 'brightRed', 'brightGreen', 'brightYellow', 'brightBlue', 'brightMagenta', 'brightCyan', 'brightWhite'] as const
const LIGHT: ITheme = {
  background: LIGHT_TERMINAL.background,
  foreground: LIGHT_TERMINAL.foreground,
  cursor: LIGHT_TERMINAL.cursor,
  cursorAccent: LIGHT_TERMINAL.background,
  selectionBackground: LIGHT_TERMINAL.selection,
  selectionInactiveBackground: '#d9dcf5',
  scrollbarSliderBackground: 'rgba(22, 26, 36, 0.22)',
  scrollbarSliderHoverBackground: 'rgba(22, 26, 36, 0.36)',
  scrollbarSliderActiveBackground: 'rgba(22, 26, 36, 0.5)',
  // The sixteen named colors of a light screen, the same as on phones (src/shared/terminal-colors.ts).
  ...Object.fromEntries(NAMED.map((name, index) => [name, LIGHT_TERMINAL.named?.[index]]))
}
/** The least contrast a letter keeps with its background on a light screen (WCAG's 4.5:1 for text); a dark screen is left as the agent drew it. */
const LIGHT_CONTRAST = LIGHT_TERMINAL.contrast
const LIGHT_WINDOW = '(prefers-color-scheme: light)'

// The terminals shown here before: what they printed then had its questions to the terminal answered.
const shownBefore = new Set<string>()
// How many lines above its foot a screen was scrolled when the person left it (a plain terminal, which keeps its lines: a program that draws
// its own screen, as Claude Code and Codex do, keeps its own place, and what it drew is drawn again whole).
const scrolledUp = new Map<string, number>()

type SavedScreen = { data: string; stream?: string; end: number }
const savedScreens = new Map<string, SavedScreen>()
const screenKey = (device: string, task: string) => JSON.stringify([device, task])
let sharedScreens = new Set<string>()

export function pruneRemoteScreens(devices: DeviceTasks[]): void {
  prunePaneLayouts(devices)
  sharedScreens = new Set(devices.flatMap(device => device.tasks
    .filter(task => task.remoteTerminal).flatMap(task =>
      [task.key, ...task.panes?.keys ?? []].map(key => screenKey(device.device, key)))))
  for (const key of savedScreens.keys()) if (!sharedScreens.has(key)) savedScreens.delete(key)
}

/**
 * The terminal a task runs in, inside Togle: what the agent prints, and the person's keys sent to it, as in any terminal.
 * It starts from what was printed so far, then follows; a part it already has is not written twice. A task that opens a
 * new screen each time (one in the background) names it with `screenId`: what another screen prints is not taken.
 *
 * `guard` names the agent whose own screen this is (Claude Code, Codex, Hermes): /resume and /exit are not run on it. When Enter is
 * pressed with one of them on the line (see screen-guard.ts), Enter is not sent, the line is emptied, and a note says what to do.
 */
interface TerminalProps {
  taskKey: string; screenId?: string; guard?: string; active?: boolean; remoteDevice?: string; remoteOnline?: boolean
  folderTerminal?: boolean; shellEnded?: boolean; managedCodexLogin?: boolean; folderReview?: boolean; hermesSetup?: boolean; canUpload?: boolean; children?: ReactNode
}

export function TerminalView({ title, remote, paneKeys, waiting, ...props }: TerminalProps & { title?: string; remote?: DeviceTasks; paneKeys?: string[]; waiting?: boolean }) {
  if (!title || props.folderReview || props.hermesSetup) return <TerminalSurface {...props}/>
  return <div className="task-terminal">
    {props.children}
    <TerminalLayout key={screenKey(props.remoteDevice ?? '', props.taskKey)} title={title}
      taskKey={props.taskKey} active={props.active !== false} remote={remote} paneKeys={paneKeys} waiting={waiting}>
      {(pane, focused, visible) => {
        if (pane.primary) return <TerminalSurface {...props} children={undefined} active={visible} focused={focused}/>
        if (!remote) return <TerminalSurface taskKey={pane.key} active={visible} focused={focused} shell/>
        const task = remote.tasks.find(t => t.key === props.taskKey && t.remoteTerminal && t.panes?.keys.includes(pane.key))
        if (!task) return null
        return <TerminalSurface taskKey={pane.key} owner={props.taskKey} shell pane={pane.slot}
          active={visible} focused={focused} remoteDevice={remote.device} remoteOnline={props.remoteOnline}
          canUpload={props.canUpload}/>
      }}
    </TerminalLayout>
  </div>
}

function TerminalSurface({ taskKey, screenId, guard, active = true, focused = active, remoteDevice, remoteOnline = true,
  managedCodexLogin = false, folderReview = false, hermesSetup = false, canUpload = false, children, pane, shell, folderTerminal, shellEnded, owner
}: TerminalProps & { focused?: boolean; pane?: number; shell?: boolean; owner?: string }) {
  const host = useRef<HTMLDivElement>(null)
  // Keep the drawn screen in the page while Chat is shown. A remote terminal only holds the keyboard and streams output in Terminal view.
  const screen = useRef<Terminal | null>(null)
  const inView = useRef(active)
  inView.current = active
  const hasCodexLogin = useRef(managedCodexLogin)
  hasCodexLogin.current = managedCodexLogin
  const commandGuard = useRef(guard)
  commandGuard.current = guard
  useEffect(() => {
    if (active && focused) screen.current?.focus()
  }, [active, focused])
  const [note, setNote] = useState<{ title: string; body: string; openAnyway?: () => void } | null>(null)
  // Until what the screen printed so far has come: a quiet sign that it is on its way, instead of a black screen.
  const [drawn, setDrawn] = useState(false)
  const [remoteError, setRemoteError] = useState('')
  const [reconnect, setReconnect] = useState(0)
  const reachable = useRef(remoteOnline)
  const updateRemote = useRef<() => void>(undefined)
  const upload = useRef<((files: Attached[], words?: string) => Promise<void>) | undefined>(undefined)
  const canUploadNow = useRef(canUpload)
  canUploadNow.current = canUpload
  reachable.current = remoteOnline
  useEffect(() => {
    updateRemote.current?.()
  }, [active, remoteOnline, reconnect])
  useEffect(() => {
    if (!note) return
    const timer = setTimeout(() => setNote(null), NOTE_MS)
    return () => clearTimeout(timer)
  }, [note])
  // Another screen starts with no note.
  useEffect(() => setNote(null), [taskKey, screenId, guard, remoteDevice, remoteOnline])
  useEffect(() => {
    const element = host.current
    if (!element) return
    // The window's theme, now and when it changes: the screen is painted again at once, with no new screen and nothing typed.
    const windowTheme = window.matchMedia(LIGHT_WINDOW)
    const openLink = (event: MouseEvent, value: string): void => {
      const url = /^https?:\/\//i.test(value) && externalUrl(value)
      if (!url) return
      event.preventDefault()
      if (remoteDevice && codexLoopbackLogin(url)) {
        setNote({
          title: 'Sign in to Codex on the server.',
          body: hasCodexLogin.current
            ? 'Press Esc to cancel the terminal login, then choose Sign in with ChatGPT above.'
            : 'Press Esc and choose Sign in with Device Code. This browser link needs port forwarding.',
          openAnyway: hasCodexLogin.current ? undefined : () => { setNote(null); api.openExternal(url) }
        })
        return
      }
      api.openExternal(url)
    }
    const term = new Terminal({
      fontFamily: "'Cascadia Mono', Consolas, ui-monospace, monospace",
      fontSize: 13,
      cursorBlink: true,
      disableStdin: !!remoteDevice,
      linkHandler: { activate: openLink },
      scrollback: 5000,
      theme: windowTheme.matches ? LIGHT : DARK,
      minimumContrastRatio: windowTheme.matches ? LIGHT_CONTRAST : 1
    })
    const recolor = (): void => {
      term.options.theme = windowTheme.matches ? LIGHT : DARK
      term.options.minimumContrastRatio = windowTheme.matches ? LIGHT_CONTRAST : 1
    }
    windowTheme.addEventListener('change', recolor)
    screen.current = term
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.loadAddon(new WebLinksAddon(openLink))
    term.open(element)
    let end = -1
    let appliedEnd = -1
    const early: { at: number; data: string }[] = []
    const write = (at: number, data: string): void => {
      if (at + data.length <= end) return
      term.write(at < end ? data.slice(end - at) : data)
      end = at + data.length
    }
    const stop = remoteDevice ? () => undefined : api.onTerminalData((chunk) => {
      if (chunk.key !== taskKey) return
      if (screenId && chunk.screen && chunk.screen !== screenId) return
      if (end < 0) early.push(chunk)
      else write(chunk.at, chunk.data)
    })
    let alive = true
    let generation = 0
    let opening = false
    let lease: string | undefined
    let sequence = 0
    let replayUntil: number | undefined
    let keys = ''
    let dimensions: TerminalSize | undefined
    let lastSize: typeof dimensions
    let pollTimer: ReturnType<typeof setTimeout> | undefined
    let receiptTimer: ReturnType<typeof setTimeout> | undefined
    let failed = false
    let reading = false
    let sending = 0
    let inputWindow = 1
    let independentRead = false
    let streaming = false
    let outputReceipts = false
    let queuedOutput = 0
    let watchOnSync = false
    let watching = false
    let hostEnd = 0
    let lastInputAt = 0
    const release = (id: string) => {
      if (remoteDevice) void api.reachTerminal(remoteDevice, { op: 'close', lease: id }).catch(() => undefined)
    }
    const sendKeys = (input: string): void => {
      if (!remoteDevice) {
        void api.terminalWrite(taskKey, input).catch(() => undefined)
      } else if (lease && inView.current && reachable.current) {
        if (keys.length + input.length <= 65_536) {
          keys += input
          lastInputAt = Date.now()
          queueMicrotask(flushKeys)
        }
        else setNote({ title: 'The paste is too large.', body: 'Paste a smaller amount of text.' })
      }
    }
    // An agent asks the terminal things as it prints (where the cursor is, what kind of terminal it is), and the terminal
    // answers as keys. Shown again, what it printed is not answered again: those answers would reach it as typed keys.
    // Shown the first time, it is: the agent may still wait for them.
    const shown = `${remoteDevice ?? ''}:${taskKey}#${screenId ?? ''}`
    const again = shownBefore.has(shown)
    shownBefore.add(shown)
    let replaying = false
    const key = remoteDevice && !folderReview && !hermesSetup ? screenKey(remoteDevice, taskKey) : undefined
    let resume: string | undefined
    let canResume = true
    const saved = key ? savedScreens.get(key) : undefined
    let savedData = saved?.data ?? ''
    let stream = saved?.stream
    let saveable = true
    let restoreScroll = !!remoteDevice
    setDrawn(false)
    setRemoteError('')
    let drawing = Promise.resolve()
    const draw = (data: string): Promise<void> => new Promise(resolve => term.write(data, resolve))
    const restorePlace = (): void => {
      if (!restoreScroll) return
      restoreScroll = false
      const up = scrolledUp.get(shown)
      if (up && term.buffer.active.type === 'normal') term.scrollToLine(Math.max(0, term.buffer.active.baseY - up))
    }
    if (saved) {
      end = saved.end
      replaying = true
      drawing = draw(saved.data).then(() => {
        appliedEnd = saved.end
        replaying = false
        if (alive) { restorePlace(); setDrawn(true) }
      })
    }
    const renderFrame = (frame: RemoteTerminalFrame, opening: boolean, attempt = generation): Promise<void> => {
      drawing = drawing.then(async () => {
        if (!alive || failed || attempt !== generation) return
        hostEnd = Math.max(hostEnd, frame.end)
        if (!opening && frame.next <= end) return
        if (!opening && !frame.reset && frame.next - frame.data.length > end) {
          if (streaming) void watchOutput()
          return
        }
        if (frame.reset) {
          term.reset()
          savedData = ''
          saveable = true
          restoreScroll = opening && end < 0
          replayUntil = frame.reply ? undefined : frame.end
          if (frame.reply) term.options.disableStdin = false
        }
        const data = frame.reset ? frame.data : frame.data.slice(Math.max(0, end - (frame.next - frame.data.length)))
        end = frame.next
        if (data) {
          replaying = replayUntil !== undefined
          await draw(data)
          replaying = false
        }
        appliedEnd = frame.next
        if (!alive) return
        if (key && saveable && sharedScreens.has(key)) {
          if (savedData.length + data.length <= 1_048_576) {
            savedData += data
            savedScreens.delete(key)
            savedScreens.set(key, { data: savedData, stream, end })
            while (savedScreens.size > 4) savedScreens.delete(savedScreens.keys().next().value!)
          } else {
            saveable = false
            savedScreens.delete(key)
          }
        }
        if (attempt === generation && end >= hostEnd) {
          replayUntil = undefined
          term.options.disableStdin = false
          restorePlace()
          setDrawn(true)
        }
      })
      return drawing
    }
    const stopRemote = (releaseLease = true): void => {
      generation++
      if (releaseLease && lease) release(lease)
      lease = undefined
      keys = ''
      clearTimeout(pollTimer)
      clearTimeout(receiptTimer)
      receiptTimer = undefined
      term.options.disableStdin = true
    }
    const disconnect = (error: unknown): void => {
      if (!alive || failed) return
      failed = true
      const reason = errorText(error)
      if (inView.current && reachable.current && canResume && reason === TERMINAL_TIMED_OUT && key && lease && !sending && !keys) {
        resume = lease
        stopRemote(false)
        setReconnect(value => value + 1)
      } else {
        stopRemote()
        setRemoteError(reachable.current ? reason : '')
      }
      setDrawn(true)
    }
    const current = (attempt: number): boolean => alive && attempt === generation && inView.current && reachable.current
    const exchange = async (request: RemoteTerminalRequest, attempt = generation, retry = true): Promise<void> => {
      if (!remoteDevice || failed || !current(attempt)) return
      try {
        const frame = await api.reachTerminal(remoteDevice, request)
        if (!current(attempt)) {
          if (request.op === 'open' && frame) release(frame.lease)
          return
        }
        if (!frame || (lease && frame.lease !== lease)) throw new Error(TERMINAL_DISCONNECTED)
        const opening = request.op === 'open'
        if (opening) {
          lease = frame.lease
          independentRead = frame.read === true
          streaming = frame.streaming === true
          outputReceipts = streaming && frame.outputReceipts === true
          watchOnSync = streaming && frame.watchOnSync === true
          if (frame.sized && request.size === dimensions) dimensions = undefined
          if (independentRead && frame.pipelined) inputWindow = TERMINAL_INPUT_WINDOW
          stream = frame.stream
        }
        if (request.op === 'keep' || request.op === 'read') canResume = true
        const inputOnly = outputReceipts && request.op === 'sync' && !frame.data && !frame.reset
        if (!inputOnly && request.op !== 'keep' && request.op !== 'watch') await renderFrame(frame, opening, attempt)
      } catch (error) {
        if (!current(attempt)) return
        // Reading or subscribing again is safe. A write could already have reached the agent.
        if (retry && (request.op === 'keep' || request.op === 'read' || request.op === 'watch') && errorText(error) === TERMINAL_DISCONNECTED)
          await exchange(request, attempt, false)
        else disconnect(error)
      }
    }
    const scheduleRead = (): void => {
      const attempt = generation
      if (!current(attempt) || failed || !lease || reading || watching) return
      clearTimeout(pollTimer)
      const delay = streaming ? 3_000 : end < hostEnd ? 0 : Date.now() - lastInputAt < 1_000 ? 80 : 350
      pollTimer = setTimeout(() => {
        if (!lease || !current(attempt) || watching) return
        if (!independentRead) { flushKeys(true); return }
        reading = true
        const request: RemoteTerminalRequest = streaming
          ? { op: 'keep', lease, from: outputReceipts ? appliedEnd : end, ...(outputReceipts && queuedOutput ? { queued: true } : {}) }
          : { op: 'read', lease, from: end }
        void exchange(request, attempt).finally(() => {
          if (!current(attempt)) return
          reading = false
          scheduleRead()
        })
      }, delay)
    }
    const watchOutput = async (): Promise<void> => {
      const attempt = generation
      if (!lease || watching || !current(attempt) || failed) return
      watching = true
      await exchange({ op: 'watch', lease, from: outputReceipts ? appliedEnd : end }, attempt)
      if (current(attempt)) {
        watching = false
        scheduleRead()
      }
    }
    const flushKeys = (force = false): void => {
      const attempt = generation
      const startWatch = watchOnSync && sequence === 0
      if (!lease || !current(attempt) || failed || sending >= inputWindow ||
        (outputReceipts && opening) ||
        (!keys && (sending > 0 || (!force && !dimensions && !startWatch)))) return
      if (!independentRead) clearTimeout(pollTimer)
      const pending = keys
      let count = Math.min(pending.length, TERMINAL_INPUT)
      const last = pending.charCodeAt(count - 1)
      if (count < pending.length && last >= 0xd800 && last <= 0xdbff) count--
      const input = pending.slice(0, count)
      const size = dimensions
      keys = pending.slice(count)
      dimensions = undefined
      if (startWatch) watching = true
      sending++
      void exchange({ op: 'sync', lease, sequence: ++sequence, from: outputReceipts ? appliedEnd : end,
        ...(input ? { input } : {}), ...(size ? { size } : {}),
        ...(startWatch ? { watch: true } : {}) }, attempt).finally(() => {
        if (!current(attempt)) return
        if (startWatch) watching = false
        sending--
        flushKeys()
        scheduleRead()
      })
    }
    const stopOutput = remoteDevice ? api.onReachTerminalOutput(({ device, frame }) => {
      const attempt = generation
      if (device === remoteDevice && lease && frame.lease === lease && current(attempt)) {
        const confirmsOutput = outputReceipts
        if (confirmsOutput) queuedOutput++
        void renderFrame(frame, false, attempt).then(() => {
          if (!confirmsOutput || !current(attempt) || receiptTimer !== undefined) return
          receiptTimer = setTimeout(() => {
            receiptTimer = undefined
            if (lease && appliedEnd >= 0 && current(attempt))
              void api.reachTerminal(device, { op: 'receipt', lease, from: appliedEnd }).catch(() => undefined)
          }, OUTPUT_RECEIPT_DELAY_MS)
        }).catch(error => { if (current(attempt)) disconnect(error) }).finally(() => {
          if (confirmsOutput && attempt === generation) queuedOutput--
        })
      }
    }) : () => undefined
    const openRemote = (): void => {
      if (!current(generation) || opening || lease) return
      const attempt = ++generation
      opening = true
      failed = false
      sequence = 0
      sending = 0
      reading = false
      watching = false
      streaming = false
      outputReceipts = false
      queuedOutput = 0
      watchOnSync = false
      independentRead = false
      inputWindow = 1
      hostEnd = 0
      replayUntil = undefined
      lastSize = dimensions = undefined
      setRemoteError('')
      if (end < 0) setDrawn(false)
      size()
      // An older transport may still have a draw queued. Reopen at the position the screen has actually reached.
      drawing = drawing.catch(() => undefined)
      void drawing.then(async () => {
        if (!current(attempt)) return
        const cursor = stream && end >= 0 ? { stream, from: end } : undefined
        const request: RemoteTerminalRequest = hermesSetup ? { op: 'open', setup: 'hermes', token: taskKey, outputReceipts: true }
          : folderReview ? { op: 'open', review: taskKey, outputReceipts: true }
          : { op: 'open', task: owner ?? taskKey, ...(owner ? { shell: taskKey } : {}), ...(pane ? { pane } : {}), outputReceipts: true, ...(cursor ? { cursor } : {}), ...(resume ? { resume } : {}),
            ...(dimensions ? { size: dimensions } : {}) }
        canResume = !resume
        resume = undefined
        await exchange(request, attempt)
      }).then(async () => {
        opening = false
        if (!current(attempt)) {
          if (!failed || resume) openRemote()
          return
        }
        if (streaming && !watchOnSync) await watchOutput()
        if (!current(attempt)) return
        flushKeys()
        scheduleRead()
      })
    }
    async function readScreen() {
      if (folderTerminal && !shellEnded) await api.openSessionShell(taskKey)
      return api.terminalRead(taskKey)
    }
    if (!remoteDevice) void readScreen().then(
      (printed) => {
        if (!alive) return
        replaying = again
        term.write(printed.text, () => {
          replaying = false
          // Back on a screen that was read higher up: it goes back to where it was read.
          const up = scrolledUp.get(shown)
          if (alive && up && term.buffer.active.type === 'normal') term.scrollToLine(Math.max(0, term.buffer.active.baseY - up))
        })
        end = printed.end
        for (const chunk of early.splice(0)) write(chunk.at, chunk.data)
        setDrawn(true)
      },
      error => {
        if (!alive) return
        setDrawn(true)
        setRemoteError(errorText(error))
      }
    )
    term.attachCustomKeyEventHandler(event => {
      if (event.type !== 'keydown' || event.altKey || (api.platform === 'darwin' ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey)) return true
      if (event.key.toLowerCase() === 'c' && term.hasSelection()) {
        event.preventDefault()
        void api.copyTerminal(term.getSelection()).catch(error => setNote({ title: 'Couldn’t copy selection.', body: errorText(error) }))
        return false
      }
      if (event.key.toLowerCase() === 'v' && (remoteDevice || api.platform !== 'linux' || event.shiftKey)) {
        event.preventDefault()
        if (!term.options.disableStdin) void api.pasteTerminal().catch(error => setNote({ title: 'Couldn’t paste.', body: errorText(error) }))
        return false
      }
      return true
    })
    let uploading = false
    if (remoteDevice) upload.current = async (files, words = '') => {
      if (!files.length || uploading) return
      if (!canUploadNow.current || !lease || failed || !reachable.current || term.options.disableStdin) {
        setNote({ title: 'Couldn’t attach files.', body: !canUploadNow.current ? 'Update the receiving device to attach in Terminal.' : 'Wait for the terminal to reconnect.' })
        return
      }
      uploading = true
      const notice = { title: 'Uploading files…', body: 'The file paths will appear at the prompt.' }
      setNote(notice)
      const attachedTo = lease
      try {
        const paths = await api.reachTerminalFiles(remoteDevice, owner ?? taskKey, await readSelectedAttachments(files))
        if (!alive || !inView.current) return
        if (failed || lease !== attachedTo || !reachable.current || term.options.disableStdin) throw new Error('The terminal disconnected before the paths could be pasted.')
        term.paste([words.replace(/[\x00-\x1f\x7f-\x9f]+/g, ' ').trim(), ...paths.map(pathWords)].filter(Boolean).join(' ') + ' ')
        term.focus()
        setNote(current => current === notice ? null : current)
      } catch (error) {
        if (alive) setNote({ title: 'Couldn’t attach files.', body: errorText(error) })
      } finally { uploading = false }
    }
    // What is pasted. A picture with no words (a screenshot) is kept as a file, and its path goes in: Claude Code and Codex
    // attach it as a picture, and any other agent can open it. Words go in as they are when the screen takes a paste as one
    // (Claude Code, Codex and Hermes do), and as one line when it does not, since a line break would press Enter there.
    const pasted = (event: ClipboardEvent): void => {
      const data = event.clipboardData
      if (!data) return
      if (replaying || term.options.disableStdin || (remoteDevice && !lease)) {
        event.preventDefault()
        event.stopImmediatePropagation()
        return
      }
      const text = data.getData('text/plain')
      const screenshot = remoteDevice ? showClipboardContent(text) : undefined
      const picture = text && !screenshot ? null : (Array.from(data.items).find((item) => item.kind === 'file' && PICTURE.test(item.type))?.getAsFile() ?? null)
      if (remoteDevice && (picture || screenshot)) {
        event.preventDefault()
        event.stopImmediatePropagation()
        const path = screenshot?.file ?? ''
        const name = path.split(/[\\/]/).pop() || picture?.name || 'Screenshot.png'
        void upload.current?.([{ path, name, ...(picture ? { file: picture } : {}) }], screenshot?.words)
        return
      }
      if (picture) {
        event.preventDefault()
        event.stopImmediatePropagation()
        void picture
          .arrayBuffer()
          .then((bytes) => api.savePastedPicture(new Uint8Array(bytes), picture.type))
          .then(
            (file) => {
              if (alive) term.paste(pathWords(file))
            },
            (error: unknown) => {
              if (alive) setNote({ title: 'The picture was not pasted.', body: errorText(error) })
            }
          )
        return
      }
      if (text) {
        event.preventDefault()
        event.stopImmediatePropagation()
        const printable = text.replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, '')
        term.paste(term.modes.bracketedPasteMode ? printable : printable.replace(/\r\n|\r|\n/g, ' '))
      }
    }
    element.addEventListener('paste', pasted, true)
    const line = new TypedLine()
    const typed = term.onData((data) => {
      if (replaying) return
      const guard = commandGuard.current
      // The Left arrow at an empty prompt takes Claude Code's and Codex's screens to their list of every session, as /exit does:
      // not sent. With text in the prompt it only moves the cursor, and goes through.
      if (guard && leftLeaves(guard) && isLeftArrow(data) && promptIsEmpty(visibleRows(term), (row, column) => isDim(term, row, column)) === true) {
        setNote(LEFT_NOTE)
        return
      }
      // Enter with /resume or /exit on the line (or highlighted in the agent's command list): not sent. The line is emptied, so
      // that the next Enter does not send it either, and the note says what to do instead.
      if (guard && data === '\r') {
        const caught = caughtOnEnter(guard, visibleRows(term), line.text())
        if (caught) {
          line.feed('\x15')
          setNote(noteFor(caught))
          sendKeys(CLEAR_LINE)
          return
        }
      }
      line.feed(data)
      sendKeys(data)
    })
    const size = (): void => {
      if ((remoteDevice && !inView.current) || !element.clientWidth || !element.clientHeight) return
      try {
        fit.fit()
      } catch {
        return
      }
      if (remoteDevice) {
        const cols = Math.min(500, Math.max(2, term.cols))
        const rows = Math.min(500, Math.max(2, term.rows))
        if (cols === lastSize?.cols && rows === lastSize.rows) return
        lastSize = dimensions = { cols, rows }
        flushKeys()
      }
      else void api.terminalResize(taskKey, term.cols, term.rows).catch(() => undefined)
    }
    let fitFrame = 0
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(fitFrame)
      fitFrame = requestAnimationFrame(size)
    })
    observer.observe(element)
    if (remoteDevice) {
      updateRemote.current = () => {
        if (inView.current && reachable.current) openRemote()
        else {
          if (resume) release(resume)
          resume = undefined
          stopRemote()
          failed = false
          setRemoteError('')
          if (!reachable.current) setDrawn(true)
        }
      }
      updateRemote.current()
    } else size()
    if (inView.current && focused) term.focus()
    return () => {
      alive = false
      updateRemote.current = undefined
      upload.current = undefined
      if (remoteDevice) stopRemote()
      stop()
      stopOutput()
      windowTheme.removeEventListener('change', recolor)
      element.removeEventListener('paste', pasted, true)
      typed.dispose()
      cancelAnimationFrame(fitFrame)
      observer.disconnect()
      if (screen.current === term) screen.current = null
      const buffer = term.buffer.active
      const up = buffer.type === 'normal' ? buffer.baseY - buffer.viewportY : 0
      if (up > 0) scrolledUp.set(shown, up)
      else scrolledUp.delete(shown)
      term.dispose()
    }
  }, [taskKey, screenId, remoteDevice, folderReview, hermesSetup, pane, folderTerminal, owner, remoteDevice ? 0 : reconnect])
  const attachFiles = (files: File[]): void => {
    if (remoteDevice) {
      void upload.current?.(files.map(file => ({ path: '', name: file.name, file })))
      return
    }
    try {
      const paths = files.map(file => {
        const path = diskPath(file)
        if (!path) throw new Error('Choose a file from a folder on your computer.')
        return pathWords(path)
      })
      if (paths.length && screen.current) {
        screen.current.paste(paths.join(' ') + ' ')
        screen.current.focus()
      }
    } catch (error) { setNote({ title: 'Couldn’t attach the file.', body: errorText(error) }) }
  }
  const showReconnect = remoteOnline && !!remoteError
  return (
    <div className="task-terminal">
      {children}
      <WaitLine waiting={!drawn} label="Opening the screen" words="Opening the screen…" />
      <div className="terminal-view" ref={host} role="group" aria-label={shell || folderTerminal ? 'Project shell' : "The agent's terminal"} {...(!remoteDevice || canUpload ? fileDrop(attachFiles) : {})} />
      {(!remoteDevice || canUpload) && <AttachButton onFiles={attachFiles} disabled={!!remoteDevice && !remoteOnline} />}
      {(showReconnect || note || shellEnded) && (
        <div className="terminal-notices">
          {shellEnded ? <div className="task-banner terminal-reconnect" role="status">
            <span>{remoteError || 'Shell ended.'}</span>
            <button type="button" className="small" onClick={() => {
              void api.openSessionShell(taskKey).catch(error => setRemoteError(errorText(error)))
            }}>Restart shell</button>
          </div> : showReconnect && <div className="task-banner terminal-reconnect" role="status">
            <span>{remoteError}</span>
            <button type="button" className="small" onClick={() => setReconnect(value => value + 1)}>Reconnect</button>
          </div>}
          {note && <div className="terminal-note" role="status">
            <span>
              <b>{note.title}</b> {note.body}
            </span>
            {note.openAnyway && <button type="button" className="small terminal-open-link" onClick={note.openAnyway}>Open anyway</button>}
            <button type="button" className="ghost small" aria-label="Put this note away" onClick={() => setNote(null)}>
              <Icon name="close" size={12} />
            </button>
          </div>}
        </div>
      )}
    </div>
  )
}
