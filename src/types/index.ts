/**
 * 定时提醒与消息推送器 · 前端领域类型。
 * 严格遵循最小化数据原则：仅包含提醒、配对关系、收件状态与渠道设置。
 */

export type PlatformOs = 'macos' | 'windows' | 'other';

export type TabKey = 'schedule' | 'instant' | 'list' | 'recipients' | 'settings';

export type ChannelKind = 'desktop' | 'ntfy' | 'wecom_bot';

export type RecipientStatus =
  | 'pending_consent'
  | 'active'
  | 'paused'
  | 'revoked'
  | 'blocked';

export type RepeatMode = 'once' | 'daily';

export type ReminderStatus = 'active' | 'paused' | 'completed';

export type MissedPolicy = 'skip' | 'fire_now' | 'desktop_only';

export type InstantSendOutcome =
  | 'sent'
  | 'duplicate_ignored'
  | 'channel_unconfigured'
  | 'failed';

export interface RuntimeInfo {
  os: PlatformOs;
  version: string;
  timezoneIana: string;
  timezoneOffset: string;
  autostartEnabled: boolean;
}

export interface Recipient {
  id: string;
  name: string;
  isSelf: boolean;
  status: RecipientStatus;
  consentedAt: number | null;
  channelKind: ChannelKind;
  ntfyServer: string;
  ntfyTopic: string;
  hasSecret: boolean;
  supportsOffline: boolean;
  pairedViaCode: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface PairingInviteCreated {
  inviteId: string;
  oneTimeCode: string;
  inviteLink: string;
  ntfyServer: string;
  ntfyTopic: string;
  expiresAt: number;
}

export interface Reminder {
  id: string;
  content: string;
  recipientId: string;
  recipientName: string;
  repeatMode: RepeatMode;
  onceLocal: string | null;
  dailyTimes: string[];
  timezone: string;
  status: ReminderStatus;
  nextTriggerAt: number | null;
  lastTriggeredAt: number | null;
  lastResultStatus: string | null;
  lastResultMessage: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface UpsertReminderInput {
  id?: string | null;
  content: string;
  recipientId: string;
  repeatMode: RepeatMode;
  onceLocal: string | null;
  dailyTimes: string[];
}

export interface InstantSendInput {
  recipientId: string;
  content: string;
  idempotencyKey: string;
}

export interface InstantSendResult {
  outcome: InstantSendOutcome;
  jobId: string | null;
  channelKind: ChannelKind;
  message: string;
  timestamp: number;
}

export interface DeliveryJob {
  id: string;
  idempotencyKey: string;
  sourceKind: string;
  reminderId: string | null;
  recipientId: string;
  content: string;
  channelKind: ChannelKind;
  deliveryMode: string;
  scheduledFor: number;
  status: string;
  attemptCount: number;
  maxAttempts: number;
  nextAttemptAt: number;
  lastError: string | null;
  sentAt: number | null;
  createdAt: number;
}

export interface InboxMessage {
  id: string;
  dedupKey: string;
  senderName: string;
  senderId: string | null;
  content: string;
  receivedAt: number;
  status: 'unread' | 'acknowledged' | 'snoozed' | 'muted_quiet_hours' | 'suppressed_limit';
  snoozeUntil: number | null;
  acknowledgedAt: number | null;
}

export interface AppSettings {
  senderName: string;
  defaultSnoozeMinutes: number;
  quietHoursEnabled: boolean;
  quietStart: string;
  quietEnd: string;
  dailyReceiveLimit: number;
  hourlySendLimit: number;
  missedPolicy: MissedPolicy;
  autostartEnabled: boolean;
  receiveNtfyEnabled: boolean;
  receiveNtfyServer: string;
  receiveNtfyTopic: string;
  hasDefaultNtfyToken: boolean;
  hasWecomWebhookKey: boolean;
}

export interface BootstrapSnapshot {
  runtime: RuntimeInfo;
  settings: AppSettings;
  recipients: Recipient[];
  reminders: Reminder[];
  inbox: InboxMessage[];
  recentJobs: DeliveryJob[];
}
