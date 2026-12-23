import { randomBytes } from 'node:crypto'
import { isAbsolute, join } from 'node:path'
import { userInfo } from 'node:os'
import { MAX_TERMINAL_PANES } from '@shared/terminal-layout'
import { loadPty, openTerminal, TerminalTask, type TerminalChunk } from './terminal'
import type { TerminalSize } from '@shared/remote-terminal'
import type { ShellContext, TaskHandle } from './types'

interface Pane {
  owner: TaskHandle
  terminal: TerminalTask
  primary: boolean
  restartId?: string
}

class ShellTerminal extends TerminalTask {
  protected override exited(code: number, signal?: number): void {
    if (this.program !== null) this.printedMore('\r\n\x1b[0m[Shell ended' + (code ? ' · exit ' + code : '') + ']\r\n')
    super.exited(code, signal)
  }
}

/** Shells share a session’s lifetime. They are never agent messages, tasks or model inputs. */
export class ShellPanes {
  private readonly shells = new Map<string, Pane>()

  constructor(private readonly ended: (key: string) => void) {}

  primary(key: string, owner: TaskHandle) {
    const entry = this.shells.get(key)
    return entry?.owner === owner && entry.primary ? {
      ...(entry.terminal.program === null ? { shellEnded: true as const } : {}),
      ...(entry.restartId ? { screenId: entry.restartId } : {})
    } : {}
  }

  keys(owner: TaskHandle): string[] {
    return [...this.shells].filter(([, pane]) => pane.owner === owner && !pane.primary).map(([key]) => key)
  }

  get busy(): boolean {
    return [...this.shells.values()].some(({ terminal }) => terminal.program !== null)
  }

  get(key: string, owner?: TaskHandle): TerminalTask | undefined {
    const pane = this.shells.get(key)
    return pane && (!owner || pane.owner === owner) ? pane.terminal : undefined
  }

  has(owner: TaskHandle): boolean {
    return [...this.shells.values()].some(pane => pane.owner === owner && pane.terminal.program !== null)
  }

  async open(owner: TaskHandle, current: () => boolean, output: (chunk: TerminalChunk) => void,
    context: ShellContext, primaryKey?: string, size?: TerminalSize): Promise<string> {
    const folder = owner.folder
    const pty = await loadPty()
    if (!pty) throw new Error('Togle cannot open a local shell on this computer.')
    if (!current() || !folder || !isAbsolute(folder) || owner.folder !== folder)
      throw new Error('Open a session in a project folder first.')
    let restartId: string | undefined
    if (primaryKey) {
      if (owner.terminal || owner.screen) throw new Error('Use this agent’s own terminal.')
      const previous = this.shells.get(primaryKey)
      if (previous) {
        if (previous.owner !== owner || !previous.primary) throw new Error('Reopen this session.')
        if (previous.terminal.program !== null) return primaryKey
        restartId = randomBytes(16).toString('base64url')
      }
    }
    if ((!primaryKey && this.keys(owner).length >= MAX_TERMINAL_PANES - 1) || !restartId && this.shells.size >= 24)
      throw new Error('Close an extra shell before opening another one.')
    const windows = process.platform === 'win32'
    const preferred = windows ? '' : userInfo().shell
    const file = windows
      ? join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
      : preferred && isAbsolute(preferred) ? preferred : '/bin/sh'
    const env: Record<string, string> = {}
    for (const [name, value] of Object.entries(context.env ?? process.env)) {
      if (value && !/^(?:ELECTRON_|TOGLE_|NODE_OPTIONS$|NODE_EXTRA_CA_CERTS$)/i.test(name)) env[name] = value
    }
    env.TERM = 'xterm-256color'
    env.COLORTERM = 'truecolor'
    const command = windows ? [file, '-NoLogo', '-NoProfile'] : [file, '-i']
    const [program, ...args] = context.wrapCommand ? context.wrapCommand(command) : command
    if (!program) throw new Error('This session’s shell is unavailable.')
    const term = openTerminal(pty, program, args, folder, env, size)
    const key = primaryKey ?? 'pane/' + randomBytes(16).toString('base64url')
    // Only the main project shell has a restart surface. Splits disappear when
    // their process exits, whether it was ended from here or from a viewer.
    const Shell = primaryKey ? ShellTerminal : TerminalTask
    const terminal = new Shell(owner.runner, key, 'Shell', folder, 'Shell', term, undefined, chunk => {
      if (this.get(key, owner) === terminal) output({ ...chunk, key })
    }, () => {
      if (this.get(key, owner) !== terminal) return
      if (!primaryKey) this.shells.delete(key)
      this.ended(key)
    })
    this.shells.set(key, { owner, terminal, primary: !!primaryKey, restartId })
    return key
  }

  async close(owner: TaskHandle, key: string): Promise<void> {
    const pane = this.shells.get(key)
    if (!pane || pane.owner !== owner || pane.primary) throw new Error('Choose an extra terminal in this session.')
    this.shells.delete(key)
    await pane.terminal.close()
  }

  async release(owner?: TaskHandle): Promise<void> {
    await Promise.all([...this.shells].map(async ([key, pane]) => {
      if (owner && pane.owner !== owner) return
      this.shells.delete(key)
      await pane.terminal.close().catch(() => undefined)
    }))
  }
}
