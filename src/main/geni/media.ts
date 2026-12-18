import { desktopCapturer, screen } from 'electron'
import type { GeniPrompt } from '@shared/geni'
import type { MeetingMedia, MeetingMediaResult, MeetingScreen } from '@shared/geni-media'
import type { GeniHost } from './host'
import type { LiveContext } from './brain'
import { isPng, type ShowWindow } from '../show-window'
import { MeetingClips } from './clips'
import { newId } from './workspace'
import { requireThat } from './validation'

type Options = {
  owner(): Pick<GeniHost, 'requireActive' | 'shareImage'>
  live(): LiveContext | undefined
  show: Pick<ShowWindow, 'show' | 'cancel'>
  shortcut(): string
  reset(): void
}
type Picture = { id: string; call: string; bytes: Buffer; at: number; screen: string }
const dimensions = (display: Electron.Display) => ({
  width: Math.round(display.size.width * display.scaleFactor), height: Math.round(display.size.height * display.scaleFactor)
})

export function exactSource<T extends { display_id: string }>(sources: T[], id: string, displays: number): T | undefined {
  return sources.find(item => item.display_id === id) ??
    (sources.length === 1 && !sources[0].display_id && displays === 1 ? sources[0] : undefined)
}

export class MeetingMediaHost {
  readonly clips = new MeetingClips()
  private monitor?: { call: string; display: MeetingScreen; epoch: string }
  private shot?: Picture
  private generation = 0
  private selecting = false
  private expiry?: NodeJS.Timeout
  constructor(private readonly options: Options) {}

  get selected(): string | undefined { return this.monitor?.display.id }
  get drawing(): boolean { return this.selecting }

  private clearShot(): void {
    clearTimeout(this.expiry)
    this.shot = undefined
  }

  reset(): void {
    this.monitor = undefined
    this.clearShot()
    ++this.generation
    if (this.selecting) this.options.show.cancel()
    this.options.reset()
  }

  async end(): Promise<void> {
    this.reset()
    await this.clips.finish()
  }

  disconnected(id: number): void {
    if (this.selected === String(id)) this.reset()
  }

  private current(call: string): LiveContext {
    const live = this.options.live()
    requireThat(live && call && live.call === call, 'This meeting is no longer live.')
    return live
  }

  async screens(preview: boolean): Promise<MeetingScreen[]> {
    const displays = screen.getAllDisplays()
    const sources = preview ? await desktopCapturer.getSources({ types: ['screen'], thumbnailSize: { width: 260, height: 150 } })
      .catch(() => []) : []
    return displays.map((d, i) => {
      const id = String(d.id)
      const thumbnail = exactSource(sources, id, displays.length)?.thumbnail
      return { id, name: d.label || 'Display ' + (i + 1), ...dimensions(d),
        preview: thumbnail && !thumbnail.isEmpty() ? thumbnail.toDataURL() : undefined }
    })
  }

  private async frame(display: MeetingScreen, size: number): Promise<Electron.NativeImage> {
    const ratio = Math.min(1, size / Math.max(display.width, display.height))
    const thumbnailSize = { width: Math.round(display.width * ratio), height: Math.round(display.height * ratio) }
    const sources = await desktopCapturer.getSources({ types: ['screen'], thumbnailSize })
    const displays = screen.getAllDisplays()
    const source = exactSource(sources, display.id, displays.length)
    requireThat(source && !source.thumbnail.isEmpty() && displays.some(d => String(d.id) === display.id),
      'That screen is unavailable. Choose a screen again or allow screen capture in system settings.')
    return source.thumbnail
  }

  private picture(id: string, call: string): Picture {
    const shot = this.shot
    requireThat(shot && shot.id === id && shot.call === call && Date.now() - shot.at < 600_000,
      'That screenshot expired. Take a new one to continue.')
    return shot
  }

  /** A selected display is sampled only on an actual request or final question.
   * Never save the frame, send it to a phone, or select a replacement display. */
  async context(prompt: GeniPrompt, passive = false): Promise<LiveContext> {
    const live = this.current(prompt.live!)
    if (prompt.image) {
      const picture = this.picture(prompt.image, live.call)
      live.image = { url: 'data:image/png;base64,' + picture.bytes.toString('base64'), label: 'Reviewed screenshot' }
    } else if (!passive && this.monitor?.call === live.call) {
      const monitor = this.monitor
      this.options.owner().requireActive(monitor.epoch)
      const image = await this.frame(monitor.display, 1440)
      this.options.owner().requireActive(monitor.epoch)
      requireThat(monitor === this.monitor, 'The selected display changed.')
      live.image = { url: 'data:image/jpeg;base64,' + image.toJPEG(80).toString('base64'), label: 'Current view of the selected display' }
    }
    if (prompt.turn) requireThat(this.current(live.call).transcript.at(-1)?.id === prompt.turn, 'The conversation moved on.')
    return live
  }

  async request(request: MeetingMedia): Promise<MeetingMediaResult> {
    requireThat(request && typeof request === 'object')
    switch (request.op) {
      case 'screens': return { screens: await this.screens(request.preview === true), monitor: this.monitor?.display }
      case 'monitor': {
        this.current(request.call)
        const generation = ++this.generation
        this.monitor = undefined
        if (!request.screen) return {}
        this.options.owner().requireActive(request.epoch)
        const display = (await this.screens(false)).find(d => d.id === request.screen)
        requireThat(generation === this.generation, 'Selection cancelled.')
        requireThat(display, 'Choose a connected display.')
        await this.frame(display, 260)
        this.current(request.call)
        this.options.owner().requireActive(request.epoch)
        requireThat(generation === this.generation, 'Selection cancelled.')
        this.monitor = { call: request.call, display, epoch: request.epoch }
        return { monitor: display }
      }
      case 'picture': {
        this.current(request.call)
        const generation = this.generation
        const screenId = request.screen || this.selected
        const display = (await this.screens(false)).find(d => d.id === screenId)
        if (generation !== this.generation) return {}
        requireThat(display || request.area && !screenId, 'Select a screen to capture.')
        requireThat(!this.selecting, 'Finish the current screenshot first.')
        let bytes: Buffer | null
        if (request.area === true) {
          this.selecting = true
          try { bytes = await this.options.show.show(Promise.resolve(), this.options.shortcut(), display?.id) }
          finally { this.selecting = false }
        } else bytes = (await this.frame(display!, 2560)).toPNG()
        if (!bytes || generation !== this.generation) return {}
        this.current(request.call)
        requireThat(isPng(bytes) && bytes.length <= 16 * 1024 * 1024, 'Select a smaller area.')
        this.clearShot()
        const shot = this.shot = { id: newId(), call: request.call, at: Date.now(), screen: display?.name || 'Selected area', bytes }
        this.expiry = setTimeout(() => this.clearShot(), 600_000)
        this.expiry.unref()
        return { picture: { id: shot.id, screen: shot.screen, at: shot.at, preview: 'data:image/png;base64,' + bytes.toString('base64') } }
      }
      case 'discard':
        if (this.shot?.id === request.id) this.clearShot()
        return {}
      case 'send': {
        this.current(request.call)
        requireThat(typeof request.text === 'string' && request.text.length <= 4000 && request.target && typeof request.target.id === 'string')
        const shot = this.picture(request.picture, request.call)
        this.clearShot()
        return { message: await this.options.owner().shareImage(request.epoch, request.call, request.target, shot.bytes, request.text) }
      }
      case 'clips': return { clips: await this.clips.list(request.call) }
      case 'record': {
        const live = this.current(request.call)
        requireThat(request.consent === true, 'Confirm that everyone agreed to recording.')
        const recording = await this.clips.begin(live.call, live.title || 'Meeting')
        if (this.options.live()?.call !== live.call) {
          await this.clips.finish(recording)
          throw new Error('The meeting ended before recording started.')
        }
        return { recording }
      }
      case 'append':
        await this.clips.append(request.id, request.data)
        return {}
      case 'stop':
        await this.clips.finish(request.id)
        return { clips: await this.clips.list() }
      case 'audio': return { audio: await this.clips.audio(request.id) }
      case 'delete':
        await this.clips.remove({ id: request.id })
        return { clips: await this.clips.list() }
      default: throw new Error('That meeting control is unavailable.')
    }
  }
}
