import headless, { type Terminal } from '@xterm/headless'
import serializers from '@xterm/addon-serialize'

/** Keep the visible cells so a viewer can recover even when the PTY only updates a few rows. */
export class TerminalScreen {
  private readonly screen: Terminal
  private readonly serializer = new serializers.SerializeAddon()
  private readonly pending = new Set<(text: string | undefined) => void>()
  private closed = false

  constructor(cols: number, rows: number) {
    this.screen = new headless.Terminal({ cols, rows, allowProposedApi: true, scrollback: 0 })
    this.screen.loadAddon(this.serializer)
  }

  write(data: string): void {
    this.enqueue(data)
  }

  resize(cols: number, rows: number): void {
    this.enqueue('', () => this.screen.resize(cols, rows))
  }

  read(): Promise<string | undefined> {
    if (this.closed) return Promise.resolve(undefined)
    return new Promise(resolve => {
      this.pending.add(resolve)
      // This callback runs after the bytes and resizes already queued at the requested cursor.
      this.enqueue('', () => {
        try { resolve(this.serializer.serialize({ scrollback: 0 })) }
        catch { resolve(undefined) }
        this.pending.delete(resolve)
      })
    })
  }

  private enqueue(data: string, after?: () => void): void {
    if (this.closed) return
    try { this.screen.write(data, after && (() => { if (!this.closed) after() })) }
    catch { this.close() }
  }

  close(): void {
    if (this.closed) return
    this.closed = true
    for (const resolve of this.pending) resolve(undefined)
    this.pending.clear()
    this.screen.dispose()
  }
}
