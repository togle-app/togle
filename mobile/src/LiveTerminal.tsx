import React, {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useState,
} from 'react';
import { useWindowDimensions } from 'react-native';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import { sessionStatus } from '../../src/shared/session-status';
import type { TerminalViewer } from '../device-core/terminal-watch';
import { ApprovalCard, useApproval } from './Approval';
import type { Device, PhoneChatAction, Task } from './device-client';
import { agentName } from './icons';
import { TerminalPage, type TerminalScreen } from './TerminalPage';
import { useLate } from './ui';

/** Opens the terminal for a viewer, until the returned function is called. */
type Watch = (
  size: TerminalSize,
  viewer: TerminalViewer,
) => (() => void) | undefined;

const CLOSED = 'This terminal is closed.';
// How many columns the width holds: in readable text, and at each step of a pinch.
const READABLE_COLUMN = 8;
const FEWEST_READABLE = 52;
const STEPS = [24, 32, 40, 52, 64, 80, 100, 120, 160, 200];

/**
 * An agent's own screen, live from its computer, as large as it is there. This phone only looks: what it may decide is
 * asked in the card, and everything else is said in Chat.
 */
export function LiveTerminal({
  host,
  task,
  agent,
  watch,
  onDecide,
  onClose,
}: {
  host: Device;
  /** Missing while the computer is away, and once the session is no longer shared. */
  task: Task | undefined;
  agent: string;
  watch: Watch;
  /** Takes a decision to the computer. Missing where this phone may not decide. */
  onDecide?(action: PhoneChatAction): Promise<unknown>;
  onClose(): void;
}) {
  const { width } = useWindowDimensions();
  const readable = Math.max(
    FEWEST_READABLE,
    Math.floor(width / READABLE_COLUMN),
  );
  const { feed, link, again } = useLiveScreen(watch, readable);
  const [chosen, setChosen] = useState<number>();
  const across = Math.min(feed.cols, chosen ?? readable);
  const approval = useApproval(host, task, onDecide);
  // While the computer is away it lists no sessions. The title stays.
  const [folder] = useState(task?.folder);
  const slow = useLate(link === 'opening' || link === 'waiting', 700);

  function changeTextSize(step: 1 | -1) {
    // Larger text is fewer columns.
    const steps = [...STEPS.filter(cols => cols < feed.cols), feed.cols];
    const next =
      step > 0
        ? steps.filter(cols => cols < across).pop()
        : steps.find(cols => cols > across);
    if (next) setChosen(next);
  }

  const name = agentName(agent);
  const { state, label } = sessionStatus(task, host.online);
  const waits = task?.state === 'waiting' && !approval.review;
  return (
    <TerminalPage
      tabs={[
        {
          id: 'agent',
          label: 'agent',
          agent,
          title: folder ? `${name} · ${folder}` : name,
          state: state === 'watching' ? 'working' : state,
          note: `${label} · ${host.name}`,
        },
      ]}
      open="agent"
      feed={feed}
      across={across}
      card={
        approval.request && (
          <ApprovalCard
            host={host}
            request={approval.request}
            decision={approval.decision}
            busy={approval.busy}
            onDecide={approval.decide}
          />
        )
      }
      notice={
        typeof link === 'object'
          ? { text: link.ended, action: { title: 'Try again', run: again } }
          : slow
          ? {
              text:
                link === 'opening'
                  ? `Opening the terminal on ${host.name}…`
                  : `Reconnecting to ${host.name}…`,
            }
          : waits
          ? {
              text: `${name} is waiting for an answer.`,
              action: { title: 'Open Chat', run: onClose },
            }
          : undefined
      }
      onOpen={() => {}}
      onChat={onClose}
      onClose={onClose}
      onTextSize={changeTextSize}
    />
  );
}

/** Joins what the computer sends to the view that shows it. */
function useLiveScreen(watch: Watch, cols: number) {
  // Nobody knows the terminal's size yet, so the view first takes as many rows as fit. A screen that is closed on the
  // computer opens in that size. Any other size is another screen here.
  const [screen, setScreen] = useState<{
    turn: number;
    cols: number;
    rows?: number;
  }>({ turn: 0, cols });
  const [room, setRoom] = useState<TerminalSize>();
  const [link, setLink] = useState<
    'opening' | 'live' | 'waiting' | { ended: string }
  >('opening');
  const [attempt, again] = useReducer((count: number) => count + 1, 0);
  const view = useRef<{ screen: TerminalScreen; grid: TerminalSize }>(
    undefined,
  );
  const laidOut = useRef<() => void>(undefined);

  useEffect(() => {
    if (!room) return;
    setLink('opening');
    const stop = watch(room, {
      async draw({ data, compressed, reset, size }) {
        const grid = view.current?.grid;
        if (size && grid?.cols === size.cols && grid.rows === size.rows)
          setScreen(now => ({ ...now, ...size }));
        else if (size)
          await new Promise<void>(resolve => {
            laidOut.current = resolve;
            setScreen(now => ({ turn: now.turn + 1, ...size }));
          });
        const shown = view.current?.screen;
        if (!shown) throw new Error(CLOSED);
        await (reset ? shown.show(data, !!compressed) : shown.write(data));
        setLink('live');
      },
      waiting: () => setLink('waiting'),
      ended: message => setLink({ ended: message }),
    });
    if (!stop) setLink({ ended: CLOSED });
    return stop;
  }, [watch, room, attempt]);

  const attach = useCallback((shown: TerminalScreen, grid: TerminalSize) => {
    view.current = { screen: shown, grid };
    setRoom(now => now ?? grid);
    laidOut.current?.();
    return () => {
      if (view.current?.screen === shown) view.current = undefined;
    };
  }, []);

  return {
    feed: {
      key: String(screen.turn),
      cols: screen.cols,
      rows: screen.rows,
      watch: attach,
    },
    link,
    again,
  };
}
