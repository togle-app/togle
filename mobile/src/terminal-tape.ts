/** What a program printed, piece by piece, with the milliseconds since it started. */
export type Frames = [at: number, text: string][];

export type TapeAnswer = 'allow' | 'refuse';

export type Recording = {
  /** The terminal it was made in. */
  cols: number;
  rows?: number;
  play: Frames;
  /** The recording stops at a question, and this is what follows each answer. */
  answers?: Record<TapeAnswer, Frames>;
  /** Where the program's own text box starts after each answer, counted from 1. */
  box?: Record<TapeAnswer, [row: number, col: number]>;
};

/** A recorded terminal. It goes on whether or not anyone looks, as a terminal on a computer does. */
export class Tape {
  state: 'working' | 'waiting' | 'idle' = 'working';
  private printed = '';
  private frames: Frames = [];
  private next = 0;
  private began = 0;
  private answered?: TapeAnswer;
  private timer?: ReturnType<typeof setTimeout>;
  private readonly watchers = new Set<(text: string) => void>();

  constructor(
    readonly recording: Recording,
    private readonly changed: () => void,
  ) {}

  /** The program's text box, once the recording is over and the program would take a message. */
  get box() {
    return this.state === 'idle' && this.answered
      ? this.recording.box?.[this.answered]
      : undefined;
  }

  play() {
    this.run(this.recording.play, Date.now());
  }

  /** Goes on where another tape is now: the same terminal, recorded at another size. */
  takeOver(other: Tape) {
    other.stop();
    if (!other.answered) {
      this.run(this.recording.play, other.began);
      return;
    }
    this.print(this.recording.play.map(([, text]) => text).join(''));
    this.follow(other.answered, other.began);
  }

  answer(answer: TapeAnswer) {
    if (this.state === 'waiting') this.follow(answer, Date.now());
  }

  /** All that was printed so far at once, then each piece as it comes. */
  watch(watcher: (text: string) => void) {
    if (this.printed) watcher(this.printed);
    this.watchers.add(watcher);
    return () => {
      this.watchers.delete(watcher);
    };
  }

  print(text: string) {
    this.printed += text;
    this.watchers.forEach(watcher => watcher(text));
  }

  stop() {
    clearTimeout(this.timer);
  }

  private follow(answer: TapeAnswer, began: number) {
    this.answered = answer;
    this.run(this.recording.answers?.[answer] ?? [], began);
  }

  private run(frames: Frames, began: number) {
    this.stop();
    this.frames = frames;
    this.next = 0;
    this.began = began;
    this.become('working');
    this.advance();
  }

  private advance = () => {
    const now = Date.now() - this.began;
    let text = '';
    while (this.next < this.frames.length && this.frames[this.next][0] <= now)
      text += this.frames[this.next++][1];
    if (text) this.print(text);
    if (this.next < this.frames.length)
      this.timer = setTimeout(this.advance, this.frames[this.next][0] - now);
    else
      this.become(
        this.recording.answers && !this.answered ? 'waiting' : 'idle',
      );
  };

  private become(state: Tape['state']) {
    if (this.state === state) return;
    this.state = state;
    this.changed();
  }
}
