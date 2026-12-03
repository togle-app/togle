import type { ReachStore } from './reach'

export const START_RECEIPTS_FILE = 'reach-start-receipts'

export class RemoteStartUnconfirmed extends Error {
  constructor() { super('The host did not confirm the new task. Check its tasks before starting again.') }
}

export type StartReceipt = { request: string; scope: string; until: number; task?: string }

const digest = (value: unknown): value is string => typeof value === 'string' && /^[A-Za-z0-9_-]{43}$/.test(value)
export const startedTaskKey = (value: unknown): value is string => typeof value === 'string' && /^[^\s<>]{1,240}$/.test(value)

export class StartReceipts {
  private saving: Promise<void> = Promise.resolve()

  constructor(private readonly store: ReachStore, private readonly now: () => number) {}

  async find(key: string): Promise<StartReceipt | undefined> {
    await this.saving
    return (await this.read()).get(key)
  }

  reserve(key: string, receipt: StartReceipt): Promise<StartReceipt | undefined> {
    return this.update(async receipts => {
      const previous = receipts.get(key)
      if (previous) return previous
      if (receipts.size >= 2_048) throw new Error('This host has received too many task requests. Try again later.')
      receipts.set(key, receipt)
      await this.store.write(START_RECEIPTS_FILE, [...receipts])
    })
  }

  finish(key: string, receipt: StartReceipt, task?: string): Promise<void> {
    return this.update(async receipts => {
      const previous = receipts.get(key)
      if (previous?.request !== receipt.request || previous.scope !== receipt.scope || previous.until !== receipt.until || previous.task)
        throw new RemoteStartUnconfirmed()
      if (task === undefined) receipts.delete(key)
      else {
        if (!startedTaskKey(task)) throw new RemoteStartUnconfirmed()
        receipts.set(key, { ...receipt, task })
      }
      await this.store.write(START_RECEIPTS_FILE, [...receipts])
    })
  }

  private update<T>(apply: (receipts: Map<string, StartReceipt>) => Promise<T>): Promise<T> {
    const result = this.saving.then(async () => apply(await this.read()))
    this.saving = result.then(() => undefined, () => undefined)
    return result
  }

  private async read(): Promise<Map<string, StartReceipt>> {
    const saved = await this.store.read<[string, StartReceipt][]>(START_RECEIPTS_FILE)
    if (saved === null) return new Map()
    if (!Array.isArray(saved) || !saved.every(row => Array.isArray(row) && row.length === 2 &&
      typeof row[0] === 'string' && digest(row[1]?.request) && digest(row[1].scope) && Number.isSafeInteger(row[1].until) &&
      (row[1].task === undefined || startedTaskKey(row[1].task))))
      throw new Error('This host could not read its task start receipts.')
    const now = this.now()
    return new Map(saved.filter(([, receipt]) => receipt.until > now))
  }
}
