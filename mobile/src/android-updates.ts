import { releaseCandidates, releaseFeed, UPDATE_MANIFEST } from '../../src/shared/update-release';

export type AndroidUpdateState = {
  current: string;
  automatic: boolean;
  phase: 'none' | 'checking' | 'available' | 'downloading' | 'ready' | 'failed';
  tag?: string;
  progress?: { received: number; total: number };
  message?: string;
};

export interface AndroidUpdateBridge {
  supported: boolean;
  current: string;
  autoDownload(): Promise<boolean>;
  setAutoDownload(on: boolean): Promise<void>;
  verifyRelease(tag: string, key: string): Promise<'available' | 'ready'>;
  download(tag: string): Promise<void>;
  install(tag: string): Promise<'permission' | 'prompt'>;
}

const CHECK_INTERVAL_MS = 6 * 60 * 60_000;

export class AndroidUpdates {
  private state: AndroidUpdateState;
  private pending?: Promise<void>;
  private lastCheck = -Infinity;

  constructor(private readonly bridge: AndroidUpdateBridge, private readonly publicKey: string,
    private readonly changed: (state: AndroidUpdateState) => void, private readonly read = fetch) {
    this.state = { current: bridge.current, automatic: false, phase: 'none' };
  }

  status(): AndroidUpdateState { return this.state; }

  private set(next: Partial<AndroidUpdateState>) {
    this.state = { ...this.state, ...next };
    this.changed(this.state);
  }

  async start(): Promise<void> {
    const automatic = await this.bridge.autoDownload().catch(() => false);
    this.set({ automatic });
    await this.checkIfDue();
  }

  checkIfDue(): Promise<void> {
    return Date.now() - this.lastCheck >= CHECK_INTERVAL_MS ? this.check() : Promise.resolve();
  }

  check(): Promise<void> {
    if (this.pending) return this.pending;
    this.lastCheck = Date.now();
    this.set({ phase: 'checking', tag: undefined, progress: undefined, message: undefined });
    this.pending = this.findRelease().finally(() => { this.pending = undefined; });
    return this.pending;
  }

  private async findRelease() {
    const abort = new AbortController();
    const timeout = setTimeout(() => abort.abort(), 20_000);
    try {
      const response = await this.read(releaseFeed('beta'), {
        signal: abort.signal, headers: { Accept: 'application/vnd.github+json' },
      });
      if (!response.ok) throw new Error('Could not check for updates.');
      const releases = releaseCandidates(await response.json(), 'beta', this.state.current);
      const selected = releases.find(({ tag_name, assets }) => {
        const names = new Set(assets.map(asset => asset?.name));
        return names.has(`Togle-Android-${tag_name.slice(1)}.apk`) && names.has(UPDATE_MANIFEST) && names.has(UPDATE_MANIFEST + '.sig');
      });
      if (!selected) { this.set({ phase: 'none' }); return; }
      const tag = selected.tag_name;
      const phase = await this.bridge.verifyRelease(tag, this.publicKey);
      this.set({ tag, phase });
      if (phase === 'available' && this.state.automatic) await this.stage(tag);
    } catch (error) {
      this.set({ phase: 'failed', message: (error as Error).message || 'Could not check for updates.' });
    } finally { clearTimeout(timeout); }
  }

  async automatic(on: boolean): Promise<void> {
    try {
      await this.bridge.setAutoDownload(on);
      this.set({ automatic: on });
      if (on) await this.download();
    } catch { this.set({ message: 'Could not save your update preference.' }); }
  }

  download(): Promise<void> {
    if (this.pending) return this.pending;
    if (this.state.phase !== 'available' || !this.state.tag) return Promise.resolve();
    this.pending = this.stage(this.state.tag).finally(() => { this.pending = undefined; });
    return this.pending;
  }

  private async stage(tag: string) {
    this.set({ phase: 'downloading', progress: undefined, message: undefined });
    try {
      await this.bridge.download(tag);
      this.set({ phase: 'ready', progress: undefined });
    } catch (error) {
      this.set({ phase: 'available', progress: undefined, message: (error as Error).message || 'The download failed. Try again.' });
    }
  }

  progress(tag: string, received: number, total: number): void {
    if (this.state.phase !== 'downloading' || this.state.tag !== tag || !Number.isFinite(total) || !Number.isFinite(received) ||
      total <= 0 || received < 0 || received > total) return;
    this.set({ progress: { received, total } });
  }

  install(): Promise<void> {
    if (this.pending) return this.pending;
    if (this.state.phase !== 'ready' || !this.state.tag) return Promise.resolve();
    this.pending = this.bridge.install(this.state.tag).then(result => {
      this.set({ message: result === 'permission' ? 'Allow installs from Togle in Android Settings, then tap Install update again.' : undefined });
    }, error => {
      this.set({ phase: 'available', message: (error as Error).message || 'Could not open the Android installer.' });
    }).finally(() => { this.pending = undefined; });
    return this.pending;
  }
}
