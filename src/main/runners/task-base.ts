// What every running task has in common: its state, who is listening, and what it waits for. A backend adds how its
// agent is spoken to; this keeps the questions in one place so each is answered once and the state follows them.
import { randomUUID } from 'node:crypto'
import type { Decision, PendingRequest, RunnerKind, SessionYolo, TaskEvent, TaskState } from '@shared/runner'
import { declineOnly, declineRequest } from '@shared/connector-signin'
import type { TaskHandle } from './types'

/** What the person answered a waiting request with, as the backend hears it. */
export type Answer = { kind: 'decision'; decision: Decision } | { kind: 'text'; text: string } | { kind: 'cancelled' }

/** The adapter decides which actions YOLO can approve and which requests can be reviewed on another device. */
export interface ApprovalPolicy {
  autoApprove?: boolean
  reviewRemotely?: boolean
}

interface Wait {
  request: PendingRequest
  canAutoApprove: boolean
  settle: (answer: Answer) => void
}

export abstract class TaskBase implements TaskHandle {
  abstract readonly runner: RunnerKind
  id: string | null = null
  title = ''
  folder = ''
  /** A request shown only in the agent's own window. */
  waitingFor?: string
  private base: TaskState = 'idle'
  private shown: TaskState = 'idle'
  private readonly listeners = new Set<(event: TaskEvent) => void>()
  private readonly waits = new Map<string, Wait>()
  protected readonly supportsYolo: boolean = false
  private yoloVersion?: string
  private autoApprove?: () => boolean
  /** What happened so far, so that someone who starts listening late still hears all of it. */
  private readonly past: TaskEvent[] = []

  /** `waiting` whenever a request is open, whatever the agent last said of itself. */
  get state(): TaskState {
    return this.waits.size && this.base !== 'stopped' && this.base !== 'failed' ? 'waiting' : this.base
  }

  get pending(): readonly PendingRequest[] {
    return [...this.waits.values()].map((wait) => wait.request)
  }

  get yolo(): SessionYolo | undefined {
    if (!this.supportsYolo) return
    if (this.autoApprove && !this.autoApprove()) this.setYolo()
    this.yoloVersion ??= randomUUID()
    return { enabled: !!this.autoApprove, version: this.yoloVersion }
  }

  setYolo(allowed?: () => boolean): void {
    if (!this.supportsYolo) return
    if (allowed && (this.base === 'stopped' || this.base === 'failed')) throw new Error('Continue this session before enabling YOLO.')
    this.autoApprove = allowed
    this.yoloVersion = randomUUID()
    if (!allowed) return
    for (const { request, canAutoApprove } of [...this.waits.values()]) {
      if (canAutoApprove && this.yolo?.enabled) this.answer(request.id, 'allow-once', true)
    }
  }

  on(listener: (event: TaskEvent) => void): () => void {
    for (const event of [...this.past]) {
      try {
        listener(event)
      } catch {
        // A listener that fails does not stop the task.
      }
    }
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  protected emit(event: TaskEvent): void {
    // Live previews must never displace actual events in the replay buffer.
    if (event.type !== 'progress') {
      this.past.push(event)
      if (this.past.length > 500) this.past.shift()
    }
    for (const listener of [...this.listeners]) {
      try {
        listener(event)
      } catch {
        // A listener that fails does not stop the task.
      }
    }
  }

  /** What the agent says of itself changed. */
  protected setBase(next: TaskState): void {
    this.base = next
    if (next === 'stopped' || next === 'failed') {
      if (this.autoApprove) this.setYolo()
      this.waitingFor = undefined
      this.cancelRequests()
    }
    this.announce()
  }

  private announce(): void {
    const now = this.state
    if (now === this.shown) return
    this.shown = now
    this.emit({ type: 'state', state: now })
  }

  protected setTitle(title: string): void {
    if (!title || title === this.title) return
    this.title = title
    this.emit({ type: 'title', title })
  }

  /** The agent asks the person. Resolves with the answer, or `cancelled` when the task ends first. */
  protected ask(request: PendingRequest, { autoApprove = false, reviewRemotely = false }: ApprovalPolicy = {}): Promise<Answer> {
    if (this.base === 'stopped' || this.base === 'failed') return Promise.resolve({ kind: 'cancelled' })
    const eligible = autoApprove && request.kind !== 'question'
    if (eligible && this.yolo?.enabled) {
      // Keep the activity in the log without publishing a pending approval to listeners.
      this.emit({ type: 'request', request })
      this.emit({ type: 'request-ended', id: request.id, outcome: 'allowed', automatic: true })
      return Promise.resolve({ kind: 'decision', decision: 'allow-once' })
    }
    const pending = reviewRemotely ? { ...request, remoteApprovalId: randomUUID() } : request
    return new Promise<Answer>((resolve) => {
      this.waits.set(pending.id, { request: pending, canAutoApprove: eligible, settle: resolve })
      this.emit({ type: 'request', request: pending })
      this.announce()
    })
  }

  /** The request was dealt with elsewhere (in the agent's own app, or by the agent giving up). */
  protected dropRequest(id: string, outcome: 'allowed' | 'refused' | 'answered' | 'cancelled'): void {
    const wait = this.waits.get(id)
    if (!wait) return
    this.waits.delete(id)
    wait.settle({ kind: 'cancelled' })
    this.emit({ type: 'request-ended', id, outcome })
    this.announce()
  }

  /** Every open request ends: the task was stopped or closed, and nothing may be allowed afterwards. */
  protected cancelRequests(): void {
    const ended = [...this.waits.values()]
    this.waits.clear()
    for (const { request, settle } of ended) {
      settle({ kind: 'cancelled' })
      this.emit({ type: 'request-ended', id: request.id, outcome: 'cancelled' })
    }
    this.announce()
  }

  answer(requestId: string, decision: Decision, automatic = false): void {
    const wait = this.waits.get(requestId)
    if (!wait || wait.request.kind === 'question') return
    this.waits.delete(requestId)
    wait.settle({ kind: 'decision', decision })
    this.emit({ type: 'request-ended', id: requestId, outcome: decision === 'refuse' ? 'refused' : decision === 'allow-always' ? 'always' : 'allowed', ...(automatic ? { automatic: true } : {}) })
    this.announce()
  }

  reply(requestId: string, text: string): void {
    const wait = this.waits.get(requestId)
    if (!wait || wait.request.kind !== 'question') return
    if (wait.request.appSignIn && !wait.request.questions?.[0]?.options.includes(text))
      throw new Error('Use the sign-in choices in this session.')
    const question = wait.request.questions?.[0]
    if (wait.request.codexInputId && question && !question.free && declineOnly(question.options) && text !== declineRequest)
      throw new Error('Use the decline button for this request.')
    this.waits.delete(requestId)
    wait.settle({ kind: 'text', text })
    this.emit({ type: 'request-ended', id: requestId, outcome: 'answered' })
    this.announce()
  }

  abstract send(text: string): Promise<void>
  abstract stop(): Promise<void>
  abstract endCommands(): Promise<number>
  abstract close(): Promise<void>
}
