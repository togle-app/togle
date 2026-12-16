import React, { useEffect, useReducer, useRef, useState } from 'react';
import { ApprovalCard } from './Approval';
import { recordedTerminals } from './terminal';
import { Tape, type Recording } from './terminal-tape';
import {
  TerminalPage,
  type TerminalFeed,
  type TerminalTab,
} from './TerminalPage';

const HOST = { name: 'Studio PC', role: 'computer' } as const;
const FOLDER = 'website';
const ASKED = {
  id: 'trial',
  kind: 'command',
  folder: FOLDER,
  command: 'npm run migrate',
} as const;
// How many columns a phone's width holds in readable text.
const USUAL_COLS = 52;
const PROMPT = `\x1b[38;2;85;211;182m${FOLDER}\x1b[0m $ `;
const NOTHING_RUNS = '\x1b[2mThis is a trial. Nothing runs here.\x1b[0m';

const RECORDED = [
  {
    id: 'agent',
    label: 'agent',
    agent: 'claudecode',
    title: `Claude Code · ${FOLDER}`,
  },
  { id: 'test', label: 'test', title: `npm test · ${FOLDER}` },
  { id: 'dev', label: 'dev', title: `npm run dev · ${FOLDER}` },
];

/** One terminal of the trial, and what was typed in it since the last Enter. */
type Opened = { tape: Tape; typed: string };

/**
 * Recorded terminals in the real page, to judge the view before a computer can share its own. Development builds only.
 * Each one is a real program's output. Nothing in the trial reaches a computer.
 */
export function TerminalTrial({ onClose }: { onClose(): void }) {
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const [sizes] = useState(recordedSizes);
  const [cols, setCols] = useState(() => nearest(sizes, USUAL_COLS));
  const [open, setOpen] = useState('agent');
  const [shells, setShells] = useState<string[]>([]);
  // The terminal just opened with +. It starts with the keyboard up.
  const [fresh, setFresh] = useState<string>();
  const terminals = useRef(new Map<string, Opened>());
  const wanted = useRef(0);

  // A recorded terminal starts when it is first looked at. At another text size it goes on from the same moment.
  useEffect(() => {
    if (shells.includes(open)) return;
    const turn = ++wanted.current;
    const now = terminals.current.get(open);
    if (now?.tape.recording.cols === cols) return;
    recordedTerminals?.recording(`${open}-${cols}`).then(text => {
      if (turn !== wanted.current) return;
      const tape = new Tape(JSON.parse(text) as Recording, redraw);
      const before = terminals.current.get(open);
      terminals.current.set(open, { tape, typed: '' });
      if (before) tape.takeOver(before.tape);
      else tape.play();
      redraw();
    });
  }, [open, cols, shells]);
  useEffect(() => {
    const opened = terminals.current;
    return () => opened.forEach(({ tape }) => tape.stop());
  }, []);

  function show(id: string) {
    setFresh(undefined);
    setOpen(id);
  }
  function addShell() {
    const id = `shell-${shells.length + 1}`;
    const tape = new Tape({ cols, play: [[0, PROMPT]] }, redraw);
    terminals.current.set(id, { tape, typed: '' });
    tape.play();
    setShells(list => [...list, id]);
    setFresh(id);
    setOpen(id);
  }
  function playAgain() {
    const current = terminals.current.get(open);
    if (!current) return;
    current.tape.stop();
    const tape = new Tape(current.tape.recording, redraw);
    terminals.current.set(open, { tape, typed: '' });
    tape.play();
    redraw();
  }
  function changeTextSize(step: 1 | -1) {
    // Larger text is fewer columns.
    const next = sizes[sizes.indexOf(cols) - step];
    if (next) setCols(next);
  }

  const opened = terminals.current.get(open);
  const tabs: TerminalTab[] = [
    ...RECORDED.map(item => {
      const tape = terminals.current.get(item.id)?.tape;
      // A server runs on after the last line of its recording.
      const state =
        tape && item.id === 'dev' ? 'working' : tape?.state ?? 'idle';
      return { ...item, state, note: noteOf(item.id, state) };
    }),
    ...shells.map((id, index) => ({
      id,
      label: shells.length > 1 ? `shell ${index + 1}` : 'shell',
      title: `Terminal · ${FOLDER}`,
      state: 'idle' as const,
      note: 'Trial · nothing runs here',
    })),
  ];
  const shell = shells.includes(open);
  const feed: TerminalFeed | undefined = opened && {
    key: `${open}:${keyOf(opened.tape)}`,
    cols: shell ? cols : opened.tape.recording.cols,
    rows: opened.tape.recording.rows,
    watch: view =>
      opened.tape.watch(text => {
        view.write(text).catch(() => {});
      }),
    input: text =>
      shell ? typeInShell(opened, text) : typeInRecording(opened, text),
  };
  return (
    <TerminalPage
      tabs={tabs}
      open={open}
      feed={feed}
      card={
        opened?.tape.state === 'waiting' && (
          <ApprovalCard
            host={HOST}
            request={ASKED}
            onDecide={choice =>
              opened.tape.answer(choice === 'allow-once' ? 'allow' : 'refuse')
            }
          />
        )
      }
      onOpen={show}
      onAdd={addShell}
      onChat={onClose}
      onClose={onClose}
      onTextSize={changeTextSize}
      actions={shell ? undefined : [{ title: 'Play again', run: playAgain }]}
      typeAtOnce={fresh === open}
    />
  );
}

function recordedSizes() {
  const sizes = (recordedTerminals?.recordings ?? [])
    .filter(name => name.startsWith('agent-'))
    .map(name => Number(name.slice('agent-'.length)));
  return sizes.sort((a, b) => a - b);
}

function nearest(sizes: number[], wanted: number) {
  return sizes.reduce(
    (best, size) =>
      Math.abs(size - wanted) < Math.abs(best - wanted) ? size : best,
    sizes[0] ?? wanted,
  );
}

function noteOf(id: string, state: Tape['state']) {
  if (state === 'waiting') return 'Waiting for you · recorded';
  if (id !== 'agent')
    return state === 'working' ? 'Running · recorded' : 'Finished · recorded';
  return state === 'working' ? 'Working · recorded' : 'Idle · recorded';
}

// Each tape is its own screen: a new one, for another size or from the start, must not be written over the last.
const keys = new WeakMap<Tape, number>();
let lastKey = 0;
function keyOf(tape: Tape) {
  if (!keys.has(tape)) keys.set(tape, ++lastKey);
  return keys.get(tape);
}

const isKeyCode = (character: string) => character < ' ';

/** A shell that only echoes, the way a terminal shows its keys: letters as they are, other keys by their codes. */
function typeInShell(opened: Opened, text: string) {
  const { tape } = opened;
  if (text === '\r') {
    tape.print(`\r\n${opened.typed ? `${NOTHING_RUNS}\r\n` : ''}${PROMPT}`);
    opened.typed = '';
  } else if (text === '\x03') {
    tape.print(`^C\r\n${PROMPT}`);
    opened.typed = '';
  } else if (text === '\x7f') {
    if (!opened.typed) return;
    opened.typed = opened.typed.slice(0, -1);
    tape.print('\b \b');
  } else {
    const shown = [...text]
      .map(item =>
        isKeyCode(item)
          ? `^${String.fromCharCode(item.charCodeAt(0) + 64)}`
          : item,
      )
      .join('');
    opened.typed += shown;
    tape.print(shown);
  }
}

/** Keys in a recorded terminal: they answer its question, and afterwards they show in the program's own text box. */
function typeInRecording(opened: Opened, text: string) {
  const { tape } = opened;
  if (tape.state === 'waiting') {
    if (text === '\r' || text === '1') tape.answer('allow');
    else if (text === '\x1b' || text === '4') tape.answer('refuse');
    return;
  }
  if (!tape.box) return;
  const [row, col] = tape.box;
  const room = tape.recording.cols - col - 1;
  let shown: string;
  if (text === '\r') {
    shown = opened.typed
      ? `\x1b[2m${'Nothing is sent: a recording.'.slice(0, room)}\x1b[0m`
      : '\x1b[7m \x1b[0m';
    opened.typed = '';
  } else {
    if (text === '\x7f') opened.typed = opened.typed.slice(0, -1);
    else if (text === '\x03' || text === '\x1b') opened.typed = '';
    else if (![...text].some(isKeyCode)) opened.typed += text;
    shown = `${opened.typed.slice(-room)}\x1b[7m \x1b[0m`;
  }
  tape.print(`\x1b7\x1b[${row};${col}H\x1b[K${shown}\x1b8`);
}
