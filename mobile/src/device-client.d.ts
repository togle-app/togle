import type { PhoneQuery, PhoneReport, PhoneSessionReport } from './phone-report';
import type { ChatFollowEvent } from '../../src/shared/phone-report';
import type { TasksReadyTiming } from '../../src/shared/task-readiness';
import type { PhoneAccessLevel, QueuedRemoteReply, RemoteReplyConfirmation, RemoteReplyResult } from '../../src/shared/reach';

export type { QueuedRemoteReply, RemoteReplyConfirmation } from '../../src/shared/reach';

export type Request = {
  id: string;
  kind: 'question' | 'command' | 'edit';
  question?: string;
  choices?: string[];
};

export type Task = {
  key: string;
  title: string;
  agent: string;
  folder: string;
  state: 'working' | 'waiting' | 'stopped' | 'idle' | 'failed';
  setup?: 'model-provider' | 'terminal-build';
  line: string;
  mine: boolean;
  canRead?: boolean;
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
  phoneReports?: boolean;
  agentUsage?: boolean;
  phoneAccessViaManager?: PhoneAccessLevel;
  chatFollow?: true;
  /** The device is online, but has not supplied this connection's first task list. */
  tasksPending?: boolean;
  tasks: Task[];
};

export type PhoneState = {
  standing: 'alone' | 'member' | 'removed';
  link: 'off' | 'connecting' | 'guest' | 'member' | 'refused';
  connection?: 'on' | 'needs-pro' | 'off';
  code?: { code: string; expiresAt: number; joined: boolean; problem?: string };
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
  | { what: 'send-message'; id: string; createdAt?: number; text: string }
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
  pair(): Promise<void>;
  joinInvitation(invitation: string): Promise<void>;
  cancelPair(): void;
  openInvite?(): Promise<void>;
  confirmAdd?(device: string): Promise<void>;
  cancelAdd?(): void;
  refreshSessions?(scheduled?: boolean): void;
  queuesReports?(device: string): boolean;
  readReport(device: string, query: PhoneQuery, recent?: PhoneSessionReport): Promise<PhoneReport>;
  readPicture?(device: string, task: string, picture: string, signal?: AbortSignal): Promise<string | null>;
  followChat?(device: string, task: string, recent: PhoneSessionReport | undefined, update: (event: ChatFollowEvent) => void): (() => void) | undefined;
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
  cloudflareOnly?: boolean;
  accessToken(): Promise<string | undefined>;
  store: DeviceStore;
  onChange(state: PhoneState): void;
  timing?(value: TasksReadyTiming): void;
}): PhoneClient;
