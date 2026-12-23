import type { IBufferCell, IBufferLine, IMarker, Terminal } from '@xterm/headless'
import type { TerminalSize } from '@shared/remote-terminal'
import { TERMINAL_CHUNK } from '@shared/remote-terminal'
import type { TerminalModes } from './terminal-modes'
import type { TerminalScreen } from './terminal-screen'
import type { TerminalSnapshot } from './types'

// A shell or a single-client CLI has one real PTY. Its cursor addresses refer to
// the desktop grid. Fold its *rendered cells*, never the raw control sequences.
// Start at the first visible source row. Keep newly scrolled output for this
// viewer without sending the host's earlier scrollback.
type Row = { text: string; source: number; left: number }
type Display = { rows: Row[]; cursor: string; modes: string }
const escape = '\x1b['
const reset = escape + '0m'

function style(cell: IBufferCell): string {
  let codes = ''
  if (cell.isBold()) codes += ';1'
  if (cell.isDim()) codes += ';2'
  if (cell.isItalic()) codes += ';3'
  if (cell.isUnderline()) codes += ';4'
  if (cell.isInverse()) codes += ';7'
  if (cell.isInvisible()) codes += ';8'
  if (cell.isStrikethrough()) codes += ';9'
  if (cell.isFgPalette()) codes += ';38;5;' + cell.getFgColor()
  else if (cell.isFgRGB()) codes += ';38;2;' + rgb(cell.getFgColor())
  if (cell.isBgPalette()) codes += ';48;5;' + cell.getBgColor()
  else if (cell.isBgRGB()) codes += ';48;2;' + rgb(cell.getBgColor())
  return codes ? escape + '0' + codes + 'm' : reset
}

const rgb = (value: number) => [value >> 16 & 255, value >> 8 & 255, value & 255].join(';')

// Codex paints a full-width TUI. ConPTY marks the next physical line as
// wrapped even when it begins a separate control, such as the input editor.
// Work in source cell coordinates so styles, wide glyphs and wheel events
// remain attached to their characters after reflow.
type Piece = [from: number, to: number, indent?: number]
function codexRows(line: IBufferLine, end: number, cursor: number, cols: number, footer: boolean): Piece[] {
  const length = Math.max(end, cursor + 1)
  if (length <= cols) return [[0, length]]
  const text = line.translateToString(true, 0, length)
  if (cursor < 0 && /^([─━═])\1+\s*$/u.test(text)) return [[0, cols]]
  const parts: Piece[] = []
  // Continuations of prose and list items line up with the first word.
  // Leave the editor, code blocks and the status bar in their own columns.
  const inset = cursor < 0 && !footer && cols >= 16
    ? /^(?:  )?(?:[•›-] )?(?=\S)/u.exec(text)?.[0].length ?? 0 : 0
  const blank = (i: number) => {
    const cell = line.getCell(i)
    return cell?.getWidth() === 1 && !cell.getChars().trim()
  }
  let from = 0
  while (from < length) {
    const indent = from ? inset : 0
    let to = Math.min(length, from + cols - indent)
    if (to < length) {
      if (line.getCell(to)?.getWidth() === 0) to--
      // Prefer an entire word. A long path or a single unbroken token still
      // uses the full width. Preserve every cell of a draft under the cursor.
      let boundary = 0
      for (let i = to; i > from + Math.floor(cols / 3); i--) {
        if (blank(i) && !blank(i - 1)) { boundary = i; break }
        if (!boundary && /[\\/]/.test(line.getCell(i - 1)?.getChars() ?? '')) boundary = i
      }
      if (boundary) to = boundary
    }
    // Wide desktop footers are padded between left and right status text.
    // Never let their alignment spaces consume rows on a small phone.
    if (footer && cursor < 0) {
      for (let i = from + 1; i + 4 < length && i < to; i++) {
        if (!blank(i - 1) && blank(i) && blank(i + 1) && blank(i + 2) && blank(i + 3) && blank(i + 4)) {
          to = i
          break
        }
      }
    }
    if (to <= from) to = from + 1
    parts.push([from, to, indent])
    from = to
    if (footer && cursor < 0) while (from < length && blank(from)) from++
    else if (from < length && blank(from) && from !== cursor && !blank(from + 1)) from++
  }
  return parts
}

function fold(screen: Terminal, size: TerminalSize, modes: string, visible: boolean, history: number, codex: boolean): Display {
  const buffer = screen.buffer.active
  const cell = buffer.getNullCell()
  const rows: Row[] = []
  let footer = false
  let x = 0, y = 0, width = 0, current = reset
  const next = (source: number, left: number): Row => {
    width = 0
    current = reset
    const row = { text: '', source, left }
    rows.push(row)
    return row
  }
  for (let source = -history; source < screen.rows; source++) {
    const line = buffer.getLine(buffer.baseY + source)
    if (!line) break
    let end = screen.cols
    // Padding to the right of a prompt must not turn into extra blank lines.
    while (end && !line.getCell(end - 1, cell)?.getChars().trim()) end--
    const cursor = source === buffer.cursorY ? Math.min(screen.cols - 1, buffer.cursorX) : -1
    if (codex && source > buffer.cursorY && /^─{4,}\s*$/u.test(line.translateToString(true, 0, screen.cols))) footer = true
    // Codex pins the progress line and editor to the desktop bottom. Keep a
    // single spacer there without removing blank lines from a draft or reply.
    if (codex && end && source >= Math.max(0, buffer.cursorY - 8) && source < buffer.cursorY &&
        /^(?:─{4,}|.*\besc to interrupt\))\s*$/iu.test(line.translateToString(true, 0, screen.cols))) {
      let first = rows.length
      while (first && !rows[first - 1].text) first--
      if (rows.length - first > 2) rows.length = first + 1
    }
    const parts: Piece[] = codex ? codexRows(line, end, cursor, size.cols, footer)
      : [[0, Math.max(end, cursor + 1)]]
    for (const [from, to, indent = 0] of parts) {
      let row = !codex && line.isWrapped && rows.length ? rows[rows.length - 1] : next(source, from - indent)
      if (indent) { row.text = ' '.repeat(indent); width = indent }
      for (let col = from; col < to; col++) {
        if (!line.getCell(col, cell)) continue
        const count = cell.getWidth()
        if (!count) continue
        if (width + count > size.cols) row = next(source, col)
        if (cursor >= col && cursor < col + count) { y = rows.length - 1; x = width }
        if (col >= end) { width += count; continue }
        const color = style(cell)
        if (color !== current) { row.text += color; current = color }
        row.text += cell.getChars() || ' '
        width += count
      }
    }
  }
  while (rows.length > y + 1 && !rows[rows.length - 1].text) rows.pop()
  const first = Math.min(y, Math.max(0, rows.length - size.rows))
  const cursor = escape + (y - first + 1) + ';' + (x + 1) + 'H' + escape + (visible ? '?25h' : '?25l')
  return { rows: rows.slice(first, first + size.rows), cursor, modes }
}

function paint(next: Display, before?: Display): string {
  // A mode transition can change buffers. Reset the virtual display once in
  // that case. Ordinary edits only touch changed rows and keep scroll position.
  if (before?.modes !== next.modes) before = undefined
  let output = before ? '' : '\x1bc' + next.modes
  for (let i = 0; i < Math.max(next.rows.length, before?.rows.length ?? 0); i++) {
    const text = next.rows[i]?.text ?? ''
    if (text === (before?.rows[i]?.text ?? '')) continue
    output += escape + (i + 1) + ';1H' + reset + escape + '2K' + text
  }
  return output || next.cursor !== before?.cursor ? output + reset + next.cursor : ''
}

/** A short-lived, phone-sized stream. It owns no process or input capability. */
export class PhoneDisplay {
  private readonly grid: TerminalSize
  private readonly listeners = new Set<() => void>()
  private previous?: Display
  private recent = ''
  private end = 1
  private timer?: ReturnType<typeof setTimeout>
  private off?: () => void
  private releaseHistory?: () => void
  private firstRow?: IMarker
  private closed = false

  constructor(private readonly source: TerminalScreen, private readonly modes: TerminalModes, size: TerminalSize,
    private readonly codex = false) {
    // The native viewport follows the cursor and scrolls vertically over the
    // used rows. Keep a stable grid even as the desktop splits or maximizes.
    this.grid = { cols: Math.min(180, size.cols), rows: Math.min(160, Math.max(80, size.rows * 3)) }
  }

  async open(subscribe: (change: () => void) => () => void): Promise<this> {
    this.releaseHistory = this.source.retainHistory()
    this.off = subscribe(() => {
      if (!this.timer && !this.closed) this.timer = setTimeout(() => {
        this.timer = undefined
        void this.redraw()
      }, 45)
    })
    await this.redraw()
    if (!this.previous) {
      this.close()
      throw new Error('The terminal is closed on the computer.')
    }
    return this
  }

  private async redraw(): Promise<void> {
    const modes = this.modes.restore()
    const visible = this.modes.cursorVisible
    const next = await this.source.inspect(screen => {
      if (this.closed) return
      const buffer = screen.buffer.active
      let history = 0
      if (buffer.type === 'normal') {
        this.firstRow ??= screen.registerMarker(-buffer.cursorY)
        // The marker moves with the original visible row and expires once
        // that row falls off the bounded buffer. Each viewer has its own.
        const first = Math.max(0, this.firstRow?.line ?? buffer.baseY)
        history = Math.min(this.grid.rows, Math.max(0, buffer.baseY - first))
      }
      return fold(screen, this.grid, modes, visible, history, this.codex)
    })
    if (this.closed || !next) return
    const data = paint(next, this.previous)
    this.previous = next
    if (!data) return
    this.end += data.length
    this.recent = (this.recent + data).slice(-4 * TERMINAL_CHUNK)
    for (const change of this.listeners) change()
  }

  size(): TerminalSize { return this.grid }
  read() { return { text: this.recent, end: this.end, start: this.end - this.recent.length } }
  async snapshot(): Promise<TerminalSnapshot | undefined> {
    return this.previous && { text: paint(this.previous), end: this.end, size: this.grid }
  }
  onOutput(change: () => void): () => void {
    this.listeners.add(change)
    return () => this.listeners.delete(change)
  }

  // A wheel event belongs to the original row of the program under the finger.
  keys(data: string): string {
    return data.replace(/\x1b\[<(64|65);(\d+);(\d+)M/g, (_, key, x, y) => {
      const rows = this.previous?.rows
      const row = rows?.[Number(y) - 1] ?? rows?.at(-1)
      return row && row.source >= 0 ? escape + '<' + key + ';' + (Number(x) + row.left) + ';' + (row.source + 1) + 'M' : ''
    })
  }

  close(): void {
    if (this.closed) return
    this.closed = true
    clearTimeout(this.timer)
    this.off?.()
    this.firstRow?.dispose()
    this.releaseHistory?.()
    this.listeners.clear()
  }
}
