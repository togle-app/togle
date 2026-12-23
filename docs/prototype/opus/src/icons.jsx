import * as marks from './marks'

// Most shapes come from src/renderer/src/Icon.tsx, on the same 24-unit grid.
const SHAPES = {
  today: <><path d="M3 6.4 5.1 8.5 9 4.5M13 6.5h8M13 17h8" /><circle cx="6" cy="17" r="3" /></>,
  todo: <><path d="M3 6.4 5.1 8.5 9 4.5M13 6.5h8M13 17h6" /><circle cx="6" cy="17" r="3" /></>,
  inbox: <><path d="m3 13 3-9h12l3 9v6a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z" /><path d="M3 13h5l2 3h4l2-3h5" /></>,
  calendar: <><rect x="3" y="5" width="18" height="16" rx="3" /><path d="M3 10h18M8 3v4M16 3v4" /></>,
  email: <path d="M5 5h14q2 0 2 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 2-2ZM4 7l8 6 8-6" />,
  slack: <path d="M10 3 6 21M18 3l-4 18M4 8h17M3 16h17" />,
  jira: <path d="M12 3 21 10 12 17 3 10ZM5 16l7 5 7-5" />,
  github: <><circle cx="7" cy="6" r="3" /><circle cx="7" cy="18" r="3" /><circle cx="17" cy="6" r="3" /><path d="M7 9v6m10-6v2q0 6-7 6" /></>,
  bot: <path d="M12 7V3H9M7 7h10a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3ZM2 12v3m20-3v3M9 12v3m6-3v3" />,
  terminal: <path d="m5 7 5 5-5 5M12 18h7" />,
  chat: <path d="M5 4h14q2 0 2 2v10q0 2-2 2H9l-6 3V6q0-2 2-2zM7 9h10m-10 4h6" />,
  changes: <path d="M12 4v9M7.5 8.5h9M7.5 19h9" />,
  split: <><rect x="3" y="4" width="18" height="16" rx="3" /><path d="M12 4v16" /></>,
  monitor: <><rect x="2" y="3" width="20" height="14" rx="2" /><path d="M8 21h8M12 17v4" /></>,
  server: <><rect x="2" y="3" width="20" height="7" rx="2" /><rect x="2" y="14" width="20" height="7" rx="2" /><path d="M6 6.5h.01M6 17.5h.01" /></>,
  phone: <><rect x="6" y="2" width="12" height="20" rx="3" /><path d="M11 18h2" /></>,
  folder: <path d="M3 7q0-2 2-2h4l2 3h8q2 0 2 2v7q0 2-2 2H5q-2 0-2-2z" />,
  file: <path d="M6 3h8l5 5v11q0 2-2 2H6q-2 0-2-2V5q0-2 2-2zM14 3v5h5" />,
  settings: <><path d="M4 7h9M19 7h1M4 17h1M11 17h9" /><circle cx="16" cy="7" r="3" /><circle cx="8" cy="17" r="3" /></>,
  plus: <path d="M12 5v14M5 12h14" />,
  check: <path d="M20 6 9 17l-5-5" />,
  close: <path d="M18 6 6 18M6 6l12 12" />,
  minimize: <path d="M5 12h14" />,
  maximize: <rect x="5" y="5" width="14" height="14" rx="1.5" />,
  chevron: <path d="m9 6 6 6-6 6" />,
  down: <path d="m6 9 6 6 6-6" />,
  back: <path d="M19 12H5M12 19l-7-7 7-7" />,
  right: <path d="M4 12h16m-6-6 6 6-6 6" />,
  send: <path d="M12 19V5M5 12l7-7 7 7" />,
  mic: <><rect x="9" y="2" width="6" height="12" rx="3" /><path d="M5 10v2a7 7 0 0 0 14 0v-2M12 19v3M8 22h8" /></>,
  search: <><circle cx="10.5" cy="10.5" r="6.5" /><path d="m16 16 4 4" /></>,
  sidebar: <><rect x="3" y="3" width="18" height="18" rx="3" /><path d="M9 3v18" /></>,
  history: <><path d="M3 11a9 9 0 1 1 2.7 7M3 4v7h7" /><path d="M12 7v5l3 2" /></>,
  clock: <><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></>,
  people: <><circle cx="9" cy="8" r="3" /><path d="M3 21v-2a6 6 0 0 1 12 0v2M16 5a3 3 0 0 1 0 6M21 21v-2a6 6 0 0 0-4-5.65" /></>,
  warning: <path d="M12 3.5 22 20.5H2zM12 10v5M12 17.9v.1" />,
  undo: <path d="M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3" />,
  refresh: <path d="M20 11a8 8 0 1 0-2 6M20 5v6h-6" />,
  pause: <path d="M8 5v14m8-14v14" />,
  play: <path d="M7 4.5v15a1 1 0 0 0 1.5.860l12-7.5a1 1 0 0 0 0-1.72l-12-7.5A1 1 0 0 0 7 4.5z" />,
  sun: <><circle cx="12" cy="12" r="4" /><path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" /></>,
  moon: <path d="M20 14.5A8.5 8.5 0 1 1 9.5 4a7 7 0 0 0 10.5 10.5z" />,
  external: <path d="M6 18 18 6M8 6h10v10" />,
  move: <path d="M3 8h14m-4-4 4 4-4 4M21 16H7m4 4-4-4 4-4" />,
  spark: <path d="M10 4q-1 7-8 8 7 1 8 8 1-7 8-8-7-1-8-8ZM19 2v6m-3-3h6" />,
  lock: <path d="M7 11V8a5 5 0 0 1 10 0v3M6 11h12q1 0 1 1v8H5v-8q0-1 1-1Z" />,
  copy: <><rect x="9" y="9" width="12" height="12" rx="2" /><path d="M5 15H4q-1 0-1-1V4q0-1 1-1h10q1 0 1 1v1" /></>,
  bell: <path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4" />
}

export function Icon({ name, size = 16, label }) {
  return (
    <svg className="icon" width={size} height={size} viewBox="0 0 24 24" role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {SHAPES[name]}
    </svg>
  )
}

const AGENT_NAMES = { claude: 'Claude Code', codex: 'Codex' }
export const agentName = id => AGENT_NAMES[id]
export function Agent({ id, size = 14 }) {
  return <svg className="agent" width={size} height={size} viewBox="0 0 24 24" role="img" aria-label={AGENT_NAMES[id]}><title>{AGENT_NAMES[id]}</title><path d={marks[id]} /></svg>
}

/** Togle's own mark, from build/icon.svg. */
export function Logo({ size = 18 }) {
  return (
    <svg width={size} height={size} viewBox="48 48 928 928" aria-hidden="true">
      <rect x="48" y="48" width="928" height="928" rx="220" fill="#5563e8" />
      <rect x="434" y="352" width="156" height="414" rx="78" fill="#f8faff" />
      <rect x="232" y="250" width="560" height="156" rx="78" fill="#f8faff" />
      <circle cx="724" cy="328" r="94" fill="#91eed0" />
    </svg>
  )
}

/** Geni's orb. `busy` turns the rings while Geni looks something up. */
export function Geni({ size = 20, busy }) {
  return <span className="orb" data-busy={busy || undefined} style={{ width: size, height: size }} aria-hidden="true"><i /><i /><Icon name="spark" size={Math.round(size * .58)} /></span>
}

const STATE_WORDS = { working: 'Working', waiting: 'Waiting for you', review: 'Ready to review', done: 'Done', idle: 'Ready' }
export const stateWord = kind => STATE_WORDS[kind]
/** The shape says the state without its color: a turning ring, a dot, an open ring, a tick. */
export function Mark({ kind }) {
  return (
    <span className="mark" data-mark={kind} role="img" aria-label={STATE_WORDS[kind]}>
      {kind === 'working' && <svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" strokeDasharray=".1 3.565" /></svg>}
      {kind === 'review' && <svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" opacity=".25" /><circle cx="8" cy="8" r="7" strokeDasharray="37 7" transform="rotate(-90 8 8)" /></svg>}
      {kind === 'done' && <svg viewBox="0 0 14 14"><path d="m4.3 7.3 1.9 1.9 3.6-3.9" /></svg>}
    </span>
  )
}
