export type PairingApprovalNote =
  | { kind: 'pair-approval'; room: string; candidate: unknown }
  | { kind: 'pair-decision'; room: string; welcome?: unknown; error?: string }

type Decision = Extract<PairingApprovalNote, { kind: 'pair-decision' }>

/** The managing computer answers on the existing encrypted device connection. */
export class PairingApproval {
  private pending?: { room: string; finish: (decision?: Decision, error?: Error) => void }

  request(room: string, send: () => Promise<void>): Promise<unknown> {
    this.cancel()
    return new Promise((resolve, reject) => {
      const finish = (decision?: Decision, error?: Error): void => {
        if (this.pending?.finish !== finish) return
        this.pending = undefined
        clearTimeout(timer)
        if (error) reject(error)
        else if (decision?.welcome) resolve(decision.welcome)
        else reject(new Error(decision?.error || 'The managing computer could not finish pairing. Try a new invitation.'))
      }
      const timer = setTimeout(() => finish(undefined, new Error('Keep Togle open and up to date on your managing computer, then try again.')), 20_000)
      this.pending = { room, finish }
      void send().catch(error => finish(undefined, error))
    })
  }

  receive(decision: Decision): void {
    if (decision.room === this.pending?.room) this.pending.finish(decision)
  }

  cancel(): void {
    this.pending?.finish(undefined, new Error('The invitation closed.'))
  }
}
