import type { GeniBadge, GeniQuery, GeniResponse } from '../../src/shared/geni';
import type { PhoneQuery, PhoneReport, PhoneSessionReport } from './phone-report';
import type { ChatFollowEvent } from '../../src/shared/phone-report';
import type { TasksReadyTiming } from '../../src/shared/task-readiness';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import type { TerminalViewer } from '../device-core/terminal-watch';
import type { PhoneAccessLevel, QueuedRemoteReply, RemoteReplyConfirmation, RemoteReplyResult, RemoteRequest, RemoteTask } from '../../src/shared/reach';

export type { QueuedRemoteReply, RemoteReplyConfirmation } from '../../src/shared/reach';

export type Request = RemoteRequest;

export type Task = Pick<RemoteTask, 'state' | 'setup' | 'turnOver' | 'waitingOn' | 'waitingFor' | 'background' | 'panes' | 'yolo'> & {
  key: string;
  title: string;
  agent: string;
  folder: string;
  line: string;
  mine: boolean;
  canRead?: boolean;
  /** This phone may look at the agent's own screen. */
  remoteTerminal?: boolean;
  handoff?: { kind: 'saved'; token: string };
  canSend?: boolean;
  canStop?: boolean;
  updatedAt?: number;
  pending: Request[];
};

export type Device = {
  device: string;
  name: string;
  role: 'computer' | 'server';
  online: boolean;
  updateRequired?: boolean;
  canAct: boolean;
  geni?: { allowed: boolean; revision: number; badge?: GeniBadge };
  phoneReports?: boolean;
  agentUsage?: boolean;
  phoneAccessViaManager?: PhoneAccessLevel;
  phoneManager?: { device: string; name: string };
  chatFollow?: true;
  moreSessions?: true;
  /** The device is online, but has not supplied this connection's first task list. */
  tasksPending?: boolean;
  tasks: Task[];
};

export type PhoneState = {
  standing: 'alone' | 'member' | 'removed';
  link: 'off' | 'connecting' | 'guest' | 'member' | 'refused';
  connection?: 'on' | 'needs-pro' | 'off';
  invitation?: 'waiting';
  needsInvitation?: boolean;
  waitingForRecovery?: boolean;
  canPairDevices?: boolean;
  outgoingInvite?: NonNullable<import('../../src/shared/reach').ReachState['invite']>;
  adding?: NonNullable<import('../../src/shared/reach').ReachState['adding']>;
  problem?: string;
  devices: Device[];
  queuedReplies?: QueuedRemoteReply[];
  replyConfirmations?: RemoteReplyConfirmation[];
};

export type DeviceStore = {
  read<T>(key: string): Promise<T | null>;
  write(key: string, value: unknown): Promise<void>;
};

export type PhoneChatAction =
  | { what: 'send-message'; id: string; createdAt?: number; text: string; quote?: string }
  | { what: 'allow-once' | 'refuse-approval'; request: string; token: string }
  | { what: 'set-yolo'; token: string; enabled: boolean }
  | { what: 'change-pane'; token: string; close?: string }
  | { what: 'take-over'; token: string }
  | {
      what: 'manage-queue';
      revision: string;
      action: 'send' | 'remove';
      index?: number;
    }
  | { what: 'stop' };

export type PhoneReply = Extract<PhoneChatAction, { what: 'send-message' }>;
export type PhoneChatResult = RemoteReplyResult | undefined;

export type PhoneClient = {
  ready: Promise<void>;
  joinInvitation(invitation: string): Promise<void>;
  cancelPair(): void;
  openInvite?(): Promise<void>;
  confirmAdd?(device: string): Promise<void>;
  cancelAdd?(): void;
  refreshSessions?(scheduled?: boolean): void;
  refreshGeni?(device: string): void;
  queryGeni?(device: string, query: GeniQuery): Promise<GeniResponse>;
  queuesReports?(device: string): boolean;
  readReport(device: string, query: PhoneQuery, recent?: PhoneSessionReport): Promise<PhoneReport>;
  loadMoreSessions?(device: string): Promise<void>;
  readPicture?(device: string, task: string, picture: string, signal?: AbortSignal, maxBytes?: number): Promise<string | null>;
  followChat?(device: string, task: string, recent: PhoneSessionReport | undefined, update: (event: ChatFollowEvent) => void): (() => void) | undefined;
  /** Shows an agent's screen until the returned function is called. A screen that is closed on the computer opens in `size`. */
  watchTerminal?(device: string, task: string, size: TerminalSize, viewer: TerminalViewer, pane?: string): (() => void) | undefined;
  canQueueReply?(device: string, task: string): boolean;
  queueReply?(device: string, task: string, message: PhoneReply): Promise<void>;
  cancelQueuedReply?(device: string, id: string): Promise<void>;
  chat(
    device: string,
    task: string,
    action: PhoneChatAction,
  ): Promise<PhoneChatResult>;
  answer(
    device: string,
    task: string,
    request: string,
    choice: number,
  ): Promise<void>;
  close(): void;
};

export function createPhoneClient(options: {
  relay: string;
  name: string;
  email: string;
  userId?: string;
  accessToken(): Promise<string | undefined>;
  store: DeviceStore;
  onChange(state: PhoneState): void;
  timing?(value: TasksReadyTiming): void;
}): PhoneClient;
