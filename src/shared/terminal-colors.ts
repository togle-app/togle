/**
 * A terminal's colours in each theme, the same on the computer and on phones. A light screen has its own sixteen named
 * colours, each with 4.5:1 or more on its background, because the usual ones are made for a dark screen.
 */
export type TerminalColors = {
  background: string
  foreground: string
  cursor: string
  selection: string
  /** Black, red, green, yellow, blue, magenta, cyan and white, then the bright ones in the same order. */
  named?: readonly string[]
  /** The least contrast a letter keeps with its background, as WCAG counts it. 1 leaves what the program drew. */
  contrast: number
}

export const DARK_TERMINAL: TerminalColors = { background: '#0f1217', foreground: '#e6e8ee', cursor: '#e6e8ee', selection: '#3b4a6b', contrast: 1 }

export const LIGHT_TERMINAL: TerminalColors = {
  background: '#eef0f5',
  foreground: '#161a24',
  cursor: '#161a24',
  selection: '#c5ccf8',
  named: ['#161a24', '#b92d2d', '#08735c', '#8a5604', '#2f43c9', '#a02ca0', '#0a7083', '#586076',
    '#5f6781', '#c03333', '#0a7a62', '#8f5a05', '#4350cf', '#b03db0', '#087489', '#0b0e15'],
  // WCAG's 4.5:1 for text. A program's own colours (Claude Code's, for one) are for a dark screen, and here they could vanish.
  contrast: 4.5
}
