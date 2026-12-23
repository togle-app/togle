import type { Terminal } from '@xterm/headless'
import { promptIsEmpty } from '@shared/screen-guard'

type CodexEditor = {
  draft?: 'empty' | 'filled'
  waiting?: 'an answer' | 'approval'
  working?: boolean
  queued?: number
  locked?: true
}

// Only inspect the live controls at the bottom. Historical prompts, tool output
// and a slash-command picker must never authorize a Chat write or an Enter.
export function codexEditor(screen: Terminal): CodexEditor {
  const buffer = screen.buffer.active
  const line = (y: number) => buffer.getLine(buffer.baseY + y)
  // A split can leave the old wider cells in xterm's backing rows. A hidden
  // fragment of the old footer must not turn a visible divider into a draft.
  const row = (y: number) => line(y)?.translateToString(true, 0, screen.cols).trimEnd() ?? ''
  const divider = (y: number) => /^\s*─{4,}\s*$/u.test(row(y))
  let last = screen.rows - 1
  while (last > 0 && !row(last)) last--
  const footer = [row(last - 1), row(last)].join(' ')
  if (/\br retry\b.*\bf fork\b/i.test(footer)) return { locked: true }
  if (/\benter submit\s+ctrl\+\] skip\b/i.test(footer)) return { waiting: 'an answer' }
  if (/\benter to (?:submit (?:your )?answers?|submit notes)\b/i.test(footer)) return { waiting: 'an answer' }
  if (/\benter to (?:confirm|select)\b.*\besc to (?:cancel|deny|reject)\b/i.test(footer)) return { waiting: 'approval' }

  let bottom = last
  while (bottom >= Math.max(0, last - 6) && !divider(bottom)) bottom--
  const cursor = buffer.cursorY
  let top = cursor - 1
  const bordered = bottom > cursor && divider(bottom)
  if (bordered) {
    while (top >= 0 && !divider(top)) top--
  } else {
    // Codex 0.179 can use blank padding instead of rules. The cursor must be
    // inside its bold prompt, directly above the status area. In split panes
    // the model and folder can wrap onto another line above the shortcut row.
    bottom = screen.rows - 3
    while (bottom > cursor && bottom > screen.rows - 5 && row(bottom).startsWith('  ')) bottom--
    if (cursor >= bottom || buffer.cursorX < 2 || row(bottom)) return {}
    const status = row(bottom + 1)
    const shortcuts = row(screen.rows - 1)
    if (!/^  \S.* · /u.test(status) && !/\? for shortcuts$/u.test(shortcuts)) return {}
    while (top >= 0 && !/^›(?:\s|$)/u.test(row(top + 1))) {
      if (row(top + 1) && !row(top + 1).startsWith('  ')) return {}
      top--
    }
    if (top < 0 || row(top) || !line(top + 1)?.getCell(0)?.isBold()) return {}
  }
  if (top < 0 || !/^\s*›(?:\s|$)/u.test(row(top + 1))) return {}
  const empty = promptIsEmpty([row(top + 1)], (_, col) => !!line(top + 1)?.getCell(col)?.isDim())
  if (!bordered && empty && top + 2 === bottom && buffer.cursorX !== 2) return {}
  // Older CLIs may not publish a status title. Match only their live progress
  // line immediately above this editor, never an arbitrary mention in history.
  // The TUI can keep working with an unanswered follow-up in its queue.
  // Ordinary queued messages have a different shortcut and no question count.
  let hint = top - 1
  while (hint > 0 && hint >= top - 3 && !row(hint)) hint--
  const queued = /^\s*shift\+← to answer$/iu.test(row(hint)) && /^\s*• Queued follow-up inputs$/u.test(row(hint - 2))
    ? Number(/^\s*\? (\d+) questions?$/u.exec(row(hint - 1))?.[1]) : 0
  let working = false
  const start = queued ? hint - 3 : top - 1
  for (let y = start; y >= Math.max(0, start - 3); y--) {
    if (/^\s*[•·⠁-⣿]\s+.+\([^)]*\besc to interrupt\)\s*$/iu.test(row(y))) working = true
  }
  return { draft: empty && top + 2 === bottom ? 'empty' : 'filled', working, ...(queued ? { queued } : {}) }
}
