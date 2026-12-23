import type { Terminal } from '@xterm/headless'
import { promptIsEmpty } from '@shared/screen-guard'
import { claudeFormat } from './session-formats/claude'
import { formatPattern } from './session-formats/reader'

const divider = formatPattern(claudeFormat.editor.divider)
const titledDivider = formatPattern(claudeFormat.editor.titledDivider)
const prompt = formatPattern(claudeFormat.editor.prompt)
const status = formatPattern(claudeFormat.editor.idleFooter)
const choice = formatPattern(claudeFormat.editor.choiceFooter)
export const pasteLabel = formatPattern(claudeFormat.editor.pasteLabel)

/** Only the framed composer at the foot of Claude's screen can prove that a draft is still there.
 * Old messages start with ❯ too. A picker, partial redraw, unfamiliar footer or dim suggestion
 * must never be taken as evidence that another Enter is safe. */
export function claudeEditor(screen: Terminal): string | null | undefined {
  const buffer = screen.buffer.active
  const line = (at: number) => buffer.getLine(buffer.baseY + at)
  const row = (at: number) => line(at)?.translateToString(true, 0, screen.cols) ?? ''
  let last = screen.rows - 1
  while (last > 0 && !row(last).trim()) last--
  if (choice.test(row(last))) return null
  if (!status.test(row(last).trim())) return undefined
  const bottom = last - 1
  const lower = row(bottom)
  if (!divider.test(lower.trim())) return undefined
  let top = bottom - 1
  while (top >= 0 && !divider.test(row(top).trim()) && !titledDivider.test(row(top).trim())) top--
  if (top < 0 || top + 1 >= bottom) return undefined
  if (row(top).trim() !== lower.trim()) {
    // A session title can contain wide characters. Check the divider's end in terminal columns.
    const upper = line(top)
    if (!titledDivider.test(row(top).trim()) || upper?.getCell(lower.length - 1)?.getChars() !== '─' ||
        upper.translateToString(true, lower.length).trim()) return undefined
  }
  const first = row(top + 1)
  const marker = prompt.exec(first)
  if (!marker) return undefined
  const empty = promptIsEmpty([first], (_, col) => !!line(top + 1)?.getCell(col)?.isDim())
  if (empty) return top + 2 === bottom ? '' : undefined
  let draft = first.slice(marker[0].length)
  for (let i = top + 2; i < bottom; i++) {
    const next = row(i)
    if (line(i)?.isWrapped) draft += next
    else if (!next || next.startsWith('  ')) draft += '\n' + next.slice(2)
    else return undefined
  }
  return draft
}
