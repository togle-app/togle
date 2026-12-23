// What Codex keeps of a thread's conversation, for the Chat view: its turns as `thread/turns/list` tells them, made into the same
// entries the window shows for any task. The newest turns come with every step (commands with what they printed and how long they
// took, files changed, its thinking, its searches of the web, the tools of its connectors); older ones with only what was asked and
// the answer, which is all the server gives of them in one cheap call.
import type { LogEntry } from '@shared/runner'
import { chatReply, RECORD_WORDS_MOST as WORDS_MOST } from '@shared/chat'
import { codexQuestionReplies, type CodexQuestion } from '@shared/codex-questions'
import { withQuote } from '@shared/quote'
import { addedLines, fileKey } from './file-changes'
import { list, text } from './jsonrpc'
import { unwrapShell } from './process-tree'
import { codexUserMessage } from './codex-pictures'
import { codexFormat, codexReply } from './session-formats/codex'

type Json = Record<string, unknown>

const COMMAND_MOST = 2_000
const NAME_MOST = 300
// The most of what a command printed, or of a thought, kept to be opened: its end.
const DETAIL_MOST = 400_000
// The most files one run of looks names, and how long a thought with no words kept has to be to be told, in milliseconds.
const READS_MOST = 60
const THOUGHT_LEAST = 1_000

/** A file's whole text as a change that added all of it: each line marked "+". */

/** A number for an item that is the same each time it is read: the window keeps its place by it. */
function stable(value: string): number {
  let hash = 2166136261
  for (let i = 0; i < value.length; i++) {
    hash ^= value.charCodeAt(i)
    hash = Math.imul(hash, 16777619)
  }
  return hash >>> 0
}

/** Requests live in agent messages independently of blocking tool requests. A reply from any client settles
 * only the question IDs it actually answered. An older turn cannot reopen a prompt. */
export function pendingCodexQuestions(turns: unknown[], liveCount?: number): CodexQuestion[] {
  // A read-only app-server sees a running --no-daemon turn as interrupted.
  // Only the live editor may vouch for that turn, and only the newest one.
  const active = liveCount === undefined ? turns.map(codexFormat.read.turn).find(turn => turn.status === 'inProgress')
    : codexFormat.read.turn(turns[0])
  if (liveCount !== undefined && active?.status !== 'inProgress' && active?.status !== 'interrupted') return []
  const pending = new Map<string, CodexQuestion>()
  for (const item of list(active?.items).map(codexFormat.read.item)) {
    if (item.type === 'agentMessage' && text(item.id)) {
      list(item.questions).forEach((raw, index) => {
        const q = codexFormat.read.question(raw)
        const title = text(q.title).trim()
        if (!title) return
        const id = JSON.stringify(['request_user_input_async', item.id, index])
        pending.set(id, { id, title, options: list(q.options).map(text).filter(Boolean) })
      })
    } else if (item.type === 'userMessage') {
      const { words, images } = codexUserMessage(text(active?.id), item)
      const replies = !images.length && codexQuestionReplies(words)
      if (replies) for (const reply of replies) pending.delete(reply.questionItemId)
    }
  }
  return liveCount === undefined || liveCount === pending.size ? [...pending.values()] : []
}

/** The words of a thought: its summary and its text, each a list of words or of parts that hold words. */
function thoughtWords(item: Json): string {
  const words = (part: unknown): string => (typeof part === 'string' ? part : text(codexFormat.read.contentPart(part).text))
  return [...list(item.summary), ...list(item.content)].map(words).filter((part) => part.trim()).join('\n\n').trim()
}

/** How long an item took: what it says itself, else from its start to its end, when both are told and in order. */
function tookOf(item: Json): number | undefined {
  if (typeof item.durationMs === 'number' && item.durationMs >= 0) return Math.round(item.durationMs)
  const from = item.startedAtMs
  const to = item.completedAtMs
  return typeof from === 'number' && typeof to === 'number' && to >= from ? Math.round(to - from) : undefined
}

/**
 * The entries of turns, given oldest first: what was asked, what Codex answered, the commands it ran, the files it changed, and
 * what else it did. `details`, when given, is filled with what a step holds to be opened (what a command printed, the words of a
 * thought), by the key the step carries in `more`: the item's own id.
 */
export function codexEntries(turns: unknown[], details?: Map<string, string>, liveQuestions?: ReadonlySet<string>): LogEntry[] {
  const entries: LogEntry[] = []
  const last = (): LogEntry | undefined => entries[entries.length - 1]
  // Of what was printed its end is kept, of how a file changed its start.
  const keep = (key: string, words: string, start = false): string | undefined => {
    if (!details || !key || !words.trim()) return undefined
    details.set(key, start ? words.slice(0, DETAIL_MOST) : words.slice(-DETAIL_MOST))
    return key
  }
  for (const turn of turns.map(codexFormat.read.turn)) {
    const turnAt = typeof turn.startedAt === 'number' ? turn.startedAt * 1000 : 0
    list(turn.items).map(codexFormat.read.item).forEach((item, index) => {
      const key = text(item.id)
      const id = stable(key || `${text(turn.id)}:${index}`)
      const at = typeof item.startedAtMs === 'number' ? item.startedAtMs : turnAt
      const took = tookOf(item)
      const timed = took !== undefined ? { took } : {}
      switch (text(item.type)) {
        case 'userMessage': {
          const { words, images } = codexUserMessage(text(turn.id), item)
          const replies = !images.length && codexQuestionReplies(words)
          if (replies) {
            replies.forEach((reply, i) => entries.push({ id: i ? stable(`${id}:reply:${i}`) : id, at, kind: 'you', text: withQuote(reply.question, reply.answer).slice(0, WORDS_MOST) }))
          } else if (words || images.length) entries.push({ id, at, kind: 'you', text: words.slice(0, WORDS_MOST), ...(images.length ? { images } : {}) })
          break
        }
        case 'agentMessage': {
          let words = codexReply(item)
          // The CLI also renders structured questions as markdown. Suppress
          // only the exact generated copy while its answer card is on screen.
          if (liveQuestions?.size && list(item.questions).length) {
            const blocks = list(item.questions).map(codexFormat.read.question).map(q =>
              [text(q.title), ...list(q.options).map(option => '- ' + text(option))].join('\n'))
            if (words === blocks.join('\n\n')) {
              words = blocks.filter((_, i) => !liveQuestions.has(JSON.stringify(['request_user_input_async', key, i]))).join('\n\n')
            }
          }
          if (words) entries.push({ id, at, kind: 'agent', text: chatReply(words),
            ...(item.phase === 'progress' && !list(item.questions).length ? { phase: 'progress' as const } : {}) })
          break
        }
        case 'commandExecution': {
          const command = unwrapShell(text(item.command)).slice(0, COMMAND_MOST)
          if (!command) break
          const status = text(item.status)
          const more = keep(key, text(item.aggregatedOutput))
          entries.push({ id, at, kind: 'command', text: command, status: status === 'inProgress' ? 'running' : status === 'declined' ? 'declined' : status === 'failed' ? 'failed' : 'finished', ...timed, ...(more ? { more } : {}) })
          break
        }
        case 'fileChange': {
          // Each file with how it changed, kept by its place among the files that have a path (the list the window shows).
          const changes = list(item.changes).map(codexFormat.read.change).filter((change) => text(change.path))
          if (!changes.length || text(item.status) !== 'completed') break
          const paths = changes.map((change) => text(change.path)).slice(0, 200)
          let opens = false
          paths.forEach((_, index) => {
            const change = changes[index]
            const raw = text(change.diff)
            const how = text(change.how)
            // A file made or removed is told as its whole text, without the marks of a change: each line is added, or taken out.
            const marked = /^(?:@@|---|diff )/.test(raw) || !raw ? raw : how === 'add' ? addedLines(raw) : how === 'delete' ? raw.replace(/\n$/, '').split('\n').map((line) => `-${line}`).join('\n') : raw
            if (keep(fileKey(key, index), marked, true)) opens = true
          })
          entries.push({ id, at, kind: 'files', text: `Changed ${paths.length} file${paths.length === 1 ? '' : 's'}: ${paths.join(', ').slice(0, 160)}`, paths, ...(opens ? { more: key } : {}) })
          break
        }
        case 'reasoning': {
          // Thoughts one after another are one step, with their times added up. A short one with no words kept is not told.
          const words = thoughtWords(item)
          const before = last()
          if (before?.kind === 'step' && before.step === 'think' && !(words && before.more)) {
            if (took) before.took = (before.took ?? 0) + took
            const more = keep(key, words)
            if (more) before.more = more
            break
          }
          if (!words && (took ?? 0) < THOUGHT_LEAST) break
          const more = keep(key, words)
          entries.push({ id, at, kind: 'step', step: 'think', text: '', ...(took ? { took } : {}), ...(more ? { more } : {}) })
          break
        }
        case 'webSearch': {
          const action = codexFormat.read.commandAction(item.action)
          const what = text(item.query).trim() || text(action.url).trim() || text(action.query).trim()
          if (what) entries.push({ id, at, kind: 'step', step: 'web', text: what.slice(0, NAME_MOST), ...timed })
          break
        }
        case 'mcpToolCall': {
          const name = [text(item.server), text(item.tool)].filter(Boolean).join(': ')
          if (!name) break
          const status = text(item.status)
          entries.push({ id, at, kind: 'step', step: 'tool', text: name.slice(0, NAME_MOST), ...(status === 'inProgress' ? { status: 'running' as const } : status === 'failed' || item.error ? { status: 'failed' as const } : {}), ...timed })
          break
        }
        case 'imageView': {
          // A picture it looked at: a file read. Several looks one after another are one step that names them all.
          const file = text(item.path)
          if (!file) break
          const before = last()
          if (before?.kind === 'step' && before.step === 'read' && before.paths && before.paths.length < READS_MOST) {
            if (!before.paths.includes(file)) before.paths.push(file)
          } else entries.push({ id, at, kind: 'step', step: 'read', text: file.slice(0, NAME_MOST), paths: [file] })
          break
        }
        default:
      }
    })
  }
  return entries
}
