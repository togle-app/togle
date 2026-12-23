import type { ChatNotice } from '@shared/geni-notices'

export function NoticeList({ rows, review }: { rows: ChatNotice[]; review(row: ChatNotice): void }) {
  return <div className="g-notices g-progress" aria-label="Needs your attention" aria-live="polite">
    {rows.map(row => <button key={row.id} onClick={() => review(row)} title={row.detail}>
      <span><b><i className="g-dot" data-state="waiting" />{row.title}</b><small>{row.detail}</small></span>
      <strong>{row.action}</strong>
    </button>)}
  </div>
}
