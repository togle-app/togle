import React, {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useState,
} from 'react';
import { useWindowDimensions } from 'react-native';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import { MAX_TERMINAL_PANES } from '../../src/shared/terminal-layout';
import { sessionStatus } from '../../src/shared/session-status';
import type { TerminalViewer } from '../device-core/terminal-watch';
import { ApprovalCard, useApproval } from './Approval';
import type { Device, PhoneChatAction, Task } from './device-client';
import { agentName } from './icons';
import { TerminalPage, type TerminalScreen, type TerminalTab } from './TerminalPage';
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

/** The session owns the header. Only the selected pane receives terminal data. */
export function LiveTerminal({
  host,
  task,
  agent,
  watch,
  onDecide,
  onClose,
  navigation,
}: {
  host: Device;
  /** Missing while the computer is away, and once the session is no longer shared. */
  task: Task | undefined;
  agent: string;
  watch: Watch;
  /** Takes a decision to the computer. Missing where this phone may not decide. */
  onDecide?(action: PhoneChatAction): Promise<unknown>;
  onClose(): void;
  navigation?: {
    active: string;
    onOpen(key: string): void;
  };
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
  const panes = task?.panes;
  const open = navigation?.active ?? task?.key ?? 'agent';
  const tabs: TerminalTab[] = [{
    id: task?.key ?? 'agent', label: panes?.mainShell ? 'Shell' : name,
    agent: panes?.mainShell ? undefined : agent,
    title: folder ? name + ' · ' + folder : name,
    state: state === 'watching' ? 'working' : state, note: label + ' · ' + host.name,
  }, ...(panes?.keys ?? []).map((id, index): TerminalTab => ({
    id, label: 'Terminal ' + (index + 2), title: 'Terminal ' + (index + 2) + ' · ' + (folder ?? name), state: 'idle', note: host.name,
  }))];
  const [change, setChange] = useState<{token:string; keys:string[]; close?:string}>();
  const [problem, setProblem] = useState('');
  const edit = (close?: string) => {
    if (!panes || !onDecide || !navigation || change) return;
    setProblem('');
    setChange({...panes, close});
    void onDecide({what:'change-pane', token:panes.token, ...(close ? { close } : {})}).catch(error => {
      setProblem(error.message || 'Check the open terminals and try again.');
      setChange(undefined);
    });
  };
  const focusAdded = React.useEffectEvent((previous: string[]) => {
    const added = panes?.keys.find(id => !previous.includes(id));
    if (added) navigation?.onOpen(added);
  });
  useEffect(() => {
    if (!change) return;
    if (panes?.token !== change.token) {
      if (!change.close) focusAdded(change.keys);
      setChange(undefined);
      return;
    }
    const timer = setTimeout(() => {
      setProblem('No confirmation yet. Check the open terminals before trying again.');
      setChange(undefined);
    }, 15000);
    return () => clearTimeout(timer);
  }, [change, panes?.token]);
  const editable = !!onDecide && !!panes && !change && !!navigation && host.online;
  return (
    <TerminalPage
      embedded={!!navigation}
      tabs={tabs}
      open={open}
      onAdd={editable && tabs.length < MAX_TERMINAL_PANES ? () => edit() : undefined}
      onRemove={editable && panes?.keys.includes(open) ? () => edit(open) : undefined}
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
        problem ? { text: problem, action: { title: 'Dismiss', run: () => setProblem('') } }
          : change ? { text: change.close ? 'Closing terminal…' : 'Opening terminal…' }
          : typeof link === 'object'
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
      onOpen={navigation?.onOpen ?? (() => {})}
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
  const [input, setInput] = useState<((text: string) => void)>();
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
      input: writer => setInput(() => writer),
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
      input: link === 'live' ? input : undefined,
    },
    link,
    again,
  };
}
