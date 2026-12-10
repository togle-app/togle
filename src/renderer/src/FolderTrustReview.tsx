import { lazy, Suspense } from 'react'

const ReviewTerminal = lazy(async () => ({ default: (await import('./TerminalView')).TerminalView }))

export function FolderTrustReview({ reviewKey, folder, folderPath, host, continuing = false, startsOnApproval = false, problem, busy, ready, cancel }: {
  reviewKey: string
  folder: string
  folderPath?: string
  host?: { device: string; name?: string; online: boolean }
  continuing?: boolean
  startsOnApproval?: boolean
  problem?: string
  busy: boolean
  ready: boolean
  cancel(): void
}) {
  return (
    <>
      <strong className="taskbox-review-title" title={folderPath ?? folder}>
        Review folder trust for {folder}{host?.name ? ` on ${host.name}` : ''}
      </strong>
      <p className="taskbox-context">
        {continuing ? 'Approve the folder in Claude Code, then continue this conversation.' : startsOnApproval
          ? 'Approve the folder in Claude Code to start your saved draft.' : 'Approve the folder in Claude Code, then start your saved draft.'}
      </p>
      <div className="taskbox-trust-terminal">
        <Suspense fallback={<p className="taskbox-context" role="status">Opening Claude Code…</p>}>
          <ReviewTerminal taskKey={reviewKey} remoteDevice={host?.device} folderReview={!!host} remoteOnline={host?.online ?? true} />
        </Suspense>
      </div>
      {problem && <p className="taskbox-error" role="alert">{problem}</p>}
      <div className="taskbox-trust-actions">
        <button type="button" className="small" disabled={busy} onClick={cancel}>{continuing ? 'Cancel' : 'Back to draft'}</button>
        {!startsOnApproval && <button className="small primary" disabled={busy || !ready}>{continuing ? 'Continue session' : 'Start task'}</button>}
      </div>
    </>
  )
}
