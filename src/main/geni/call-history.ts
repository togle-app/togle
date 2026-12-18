import type { GeniMessage, GeniTarget } from '@shared/geni'
import type { EvidenceGrant } from './meeting-sources'
import { digest } from './workspace'

interface CallTurn {
  grant: EvidenceGrant
  question: GeniMessage
  answer: GeniMessage
}
interface CallThread {
  owner: string
  event?: string
  turns: CallTurn[]
  selection?: GeniTarget[]
  expires: number
}

/** Private Q&A stays only in the capturing desktop process. Its callers must
 * verify the current workspace, account, call and event before every access. */
export class CallHistory {
  private readonly calls = new Map<string, CallThread>()
  private revision = 0

  constructor(private readonly now: () => number) {}

  clear() { this.calls.clear(); ++this.revision }
  forget(call: string) { if (this.calls.delete(call)) ++this.revision }
  get version() { this.prune(); return this.revision }

  private prune() {
    for (const [id, row] of this.calls) if (row.expires <= this.now()) this.forget(id)
  }

  private current(call: string, owner: string, event?: string): CallThread | undefined {
    this.prune()
    const row = this.calls.get(call)
    return row?.owner === owner && row.event === event ? row : undefined
  }

  ended(call: string) {
    const thread = this.calls.get(call)
    if (thread) thread.expires = this.now() + 60 * 60_000
  }

  selection(call: string, owner: string, event?: string) {
    return this.current(call, owner, event)?.selection
  }

  read(call: string, owner: string, event?: string, grant?: EvidenceGrant): GeniMessage[] {
    const row = this.current(call,owner,event)
    if (!row) return []
    // The earlier exchange can only contribute when every excerpt it saw
    // is still approved with exactly the same version and profile.
    return row.turns.filter(t => !grant || !t.answer.checked && grant.binding === t.grant.binding && t.grant.rows.every(old =>
      grant.rows.some(source => digest(source) === digest(old)))).flatMap(t => [t.question,t.answer])
  }

  included(ids: string[], call: string, owner: string, event: string | undefined, grant: EvidenceGrant) {
    const row = this.current(call,owner,event)
    return (row?.turns ?? []).filter(t => t.answer.checked && ids.includes(t.answer.id) &&
      grant.binding === t.grant.binding && t.grant.rows.every(old => grant.rows.some(s => digest(s) === digest(old))))
      .map(t => ({ title:t.answer.author || 'Agent', summary:t.answer.text, at:t.answer.at }))
  }

  append(call: string, owner: string, event: string | undefined, grant: EvidenceGrant, live: boolean,
    question: GeniMessage, answer: GeniMessage) {
    const row = this.current(call,owner,event) ?? { owner, event, turns: [], expires: Infinity } as CallThread
    if (!live) row.expires = this.now() + 60 * 60_000
    if (!answer.checked) row.selection = grant.rows.map(({id,version}) => ({id,version}))
    if (!row.turns.some(t => t.question.id === question.id)) row.turns = [...row.turns.slice(-29), { question, answer, grant }]
    this.calls.set(call,row)
    if (this.calls.size > 20) this.calls.delete(this.calls.keys().next().value!)
    ++this.revision
  }
}
