import headless, { type Terminal } from '@xterm/headless'
import serializers from '@xterm/addon-serialize'

/** Keep the visible cells so a viewer can recover even when the PTY only updates a few rows. */
export class TerminalScreen {
  private readonly screen: Terminal
  private readonly serializer = new serializers.SerializeAddon()
  private readonly pending = new Set<() => void>()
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

  /** The visible cells as terminal output, and the size they were drawn for. */
  read(): Promise<{ text: string; size: { cols: number; rows: number } } | undefined> {
    return this.inspect(({ cols, rows }) => ({ text: this.serializer.serialize({ scrollback: 0 }), size: { cols, rows } }))
  }

  /** Read the rendered cells after all bytes and resizes already queued for this screen. */
  inspect<T>(read: (screen: Terminal) => T): Promise<T | undefined> {
    if (this.closed) return Promise.resolve(undefined)
    return new Promise(resolve => {
      const cancel = () => resolve(undefined)
      this.pending.add(cancel)
      this.enqueue('', () => {
        try { resolve(read(this.screen)) }
        catch { resolve(undefined) }
        this.pending.delete(cancel)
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
    for (const cancel of this.pending) cancel()
    this.pending.clear()
    this.screen.dispose()
  }
}
