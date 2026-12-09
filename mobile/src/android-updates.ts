import { findUpdateRelease, UPDATE_MANIFEST } from '../../src/shared/update-release';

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
const CHECK_RETRY_MS = 5 * 60_000;
const DOWNLOAD_RETRY_MS = 60_000;

export class AndroidUpdates {
  private state: AndroidUpdateState;
  private pending?: Promise<void>;
  private lastCheck = -Infinity;
  private retryDownloadAt = Infinity;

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
    const now = Date.now();
    const interval = this.state.automatic && this.state.phase === 'failed' ? CHECK_RETRY_MS : CHECK_INTERVAL_MS;
    if (now - this.lastCheck >= interval) return this.check();
    if (this.state.automatic && now >= this.retryDownloadAt) return this.download();
    return Promise.resolve();
  }

  check(): Promise<void> {
    if (this.pending) return this.pending;
    this.lastCheck = Date.now();
    this.retryDownloadAt = Infinity;
    this.set({ phase: 'checking', tag: undefined, progress: undefined, message: undefined });
    this.pending = this.findRelease().finally(() => { this.pending = undefined; });
    return this.pending;
  }

  private async findRelease() {
    try {
      const { update: tag } = await findUpdateRelease(this.read, 'beta', this.state.current, ({ tag_name, assets }) => {
        const names = new Set(assets.map(asset => asset?.name));
        if (names.has(`Togle-Android-${tag_name.slice(1)}.apk`) && names.has(UPDATE_MANIFEST) && names.has(UPDATE_MANIFEST + '.sig')) return tag_name;
      });
      if (!tag) { this.set({ phase: 'none' }); return; }
      const phase = await this.bridge.verifyRelease(tag, this.publicKey);
      this.set({ tag, phase });
      if (phase === 'available' && this.state.automatic) await this.stage(tag);
    } catch (error) {
      this.set({ phase: 'failed', message: (error as Error).message || 'Could not check for updates.' });
    }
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
    this.retryDownloadAt = Infinity;
    this.set({ phase: 'downloading', progress: undefined, message: undefined });
    try {
      await this.bridge.download(tag);
      this.set({ phase: 'ready', progress: undefined });
    } catch (error) {
      const failure = error as { code?: string; message?: string } | undefined;
      if (failure?.code === 'update-interrupted') this.retryDownloadAt = Date.now() + DOWNLOAD_RETRY_MS;
      this.set({ phase: 'available', progress: undefined, message: failure?.message || 'The download failed. Try again.' });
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
