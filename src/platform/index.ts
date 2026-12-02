/**
 * 前端跨平台适配层（隔离 Tauri 原生 IPC 与系统通知权限 API）。
 * 业务组件与状态管理只依赖本接口，并在浏览器预览/单元测试环境提供完整内存回退实现。
 */

import type {
  AppSettings,
  BootstrapSnapshot,
  ChannelKind,
  InstantSendInput,
  InstantSendResult,
  PairingInviteCreated,
  PlatformOs,
  Recipient,
  RecipientStatus,
  Reminder,
  ReminderStatus,
  RepeatMode,
  UpsertReminderInput,
} from '../types';
import {
  computeLocalNextTriggerPreview,
  isHighEntropyTopic,
  normalizeDailySlots,
  validateMessageContent,
} from '../utils/reminderUtils';
import { macosPlatformNotes } from './macos';
import { windowsPlatformNotes } from './windows';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function getPlatformNotes(os: PlatformOs) {
  if (os === 'macos') return macosPlatformNotes;
  if (os === 'windows') return windowsPlatformNotes;
  return {
    osLabel: '桌面预览环境',
    trayName: '系统托盘图标',
    keychainName: '系统安全凭据存储',
    notificationHelp: '请在系统或浏览器设置中允许通知权限。',
  };
}

export type Unsubscribe = () => void;

export interface ReminderPlatformBridge {
  isNative(): boolean;
  bootstrap(): Promise<BootstrapSnapshot>;
  onStateChanged(cb: () => void): Promise<Unsubscribe>;
  previewNextTrigger(
    repeatMode: RepeatMode,
    onceLocal: string | null,
    dailyTimes: string[],
  ): Promise<number | null>;

  // 提醒管理
  upsertReminder(input: UpsertReminderInput): Promise<Reminder>;
  setReminderStatus(id: string, status: ReminderStatus): Promise<Reminder>;
  deleteReminder(id: string): Promise<void>;

  // 立即发送与测试提醒
  sendInstantMessage(input: InstantSendInput): Promise<InstantSendResult>;
  sendTestReminder(recipientId: string): Promise<InstantSendResult>;

  // 配对与接收者管理
  generateHighEntropyTopic(prefix?: string): Promise<string>;
  createPairingInvite(
    inviterName: string,
    ntfyServer: string,
    explicitConsent: boolean,
  ): Promise<PairingInviteCreated>;
  acceptPairingInvite(
    inviteLink: string,
    oneTimeCode: string,
    recipientConsented: boolean,
  ): Promise<Recipient>;
  confirmRecipientConsent(id: string): Promise<Recipient>;
  setRecipientStatus(id: string, status: RecipientStatus): Promise<Recipient>;
  updateRecipientChannel(params: {
    id: string;
    name: string;
    channelKind: ChannelKind;
    ntfyServer: string;
    ntfyTopic: string;
  }): Promise<Recipient>;

  // 接收端操作：「知道了」与「稍后提醒」
  acknowledgeInbox(id: string): Promise<void>;
  snoozeInbox(id: string, minutes?: number): Promise<number>;

  // 系统通知权限、凭证与设置
  requestNotificationPermission(): Promise<boolean>;
  openSystemSettings(section: 'notifications'): Promise<void>;
  saveSettings(settings: AppSettings): Promise<AppSettings>;
  setSecret(name: string, value: string): Promise<void>;
  deleteSecret(name: string): Promise<void>;

  // 数据导出、撤销配对与清空
  exportData(fileName: string): Promise<boolean>;
  revokeAllPairings(): Promise<number>;
  wipeAllData(): Promise<void>;
  quitApp(): Promise<void>;
}

function createTauriBridge(): ReminderPlatformBridge {
  const invokeCmd = async <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<T>(cmd, args);
  };

  return {
    isNative: () => true,
    bootstrap: () => invokeCmd<BootstrapSnapshot>('app_bootstrap'),
    async onStateChanged(cb) {
      const { listen } = await import('@tauri-apps/api/event');
      const unlisten = await listen('app://state-changed', () => cb());
      return () => {
        void unlisten();
      };
    },
    previewNextTrigger: (repeatMode, onceLocal, dailyTimes) =>
      invokeCmd<number | null>('preview_next_trigger', {
        repeatMode,
        onceLocal,
        dailyTimes,
      }),
    upsertReminder: (input) => invokeCmd<Reminder>('reminder_upsert', { input }),
    setReminderStatus: (id, status) =>
      invokeCmd<Reminder>('reminder_set_status', { id, status }),
    deleteReminder: (id) => invokeCmd<void>('reminder_delete', { id }),
    sendInstantMessage: (input) =>
      invokeCmd<InstantSendResult>('message_send_instant', { input }),
    sendTestReminder: (recipientId) =>
      invokeCmd<InstantSendResult>('reminder_send_test', { recipientId }),
    generateHighEntropyTopic: (prefix) =>
      invokeCmd<string>('pairing_generate_topic', { prefix }),
    createPairingInvite: (inviterName, ntfyServer, explicitConsent) =>
      invokeCmd<PairingInviteCreated>('pairing_create_invite', {
        inviterName,
        ntfyServer,
        explicitConsent,
      }),
    acceptPairingInvite: (inviteLink, oneTimeCode, recipientConsented) =>
      invokeCmd<Recipient>('pairing_accept_invite', {
        inviteLink,
        oneTimeCode,
        recipientConsented,
      }),
    confirmRecipientConsent: (id) =>
      invokeCmd<Recipient>('recipient_confirm_consent', { id }),
    setRecipientStatus: (id, status) =>
      invokeCmd<Recipient>('recipient_set_status', { id, status }),
    updateRecipientChannel: (params) =>
      invokeCmd<Recipient>('recipient_update_channel', params),
    acknowledgeInbox: (id) => invokeCmd<void>('inbox_acknowledge', { id }),
    snoozeInbox: (id, minutes) =>
      invokeCmd<number>('inbox_snooze', { id, minutes }),
    async requestNotificationPermission() {
      const { isPermissionGranted, requestPermission } = await import(
        '@tauri-apps/plugin-notification'
      );
      if (await isPermissionGranted()) return true;
      const res = await requestPermission();
      return res === 'granted';
    },
    openSystemSettings: (section) =>
      invokeCmd<void>('open_system_settings', { section }),
    saveSettings: (settings) => invokeCmd<AppSettings>('settings_save', { settings }),
    setSecret: (name, value) => invokeCmd<void>('secret_set', { name, value }),
    deleteSecret: (name) => invokeCmd<void>('secret_delete', { name }),
    exportData: (fileName) => invokeCmd<boolean>('data_export', { fileName }),
    revokeAllPairings: () => invokeCmd<number>('data_revoke_all_pairings'),
    wipeAllData: () => invokeCmd<void>('data_wipe_all'),
    quitApp: () => invokeCmd<void>('quit_app'),
  };
}

/** 供浏览器预览模式（npm run dev）与测试使用的内存实现。 */
export function createInMemoryPreviewBridge(): ReminderPlatformBridge {
  const randomTopic = (prefix = 'cr_push') => {
    const chars = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';
    let s = `${prefix}_`;
    for (let i = 0; i < 24; i += 1) {
      s += chars[Math.floor(Math.random() * chars.length)];
    }
    return s;
  };

  let settings: AppSettings = {
    senderName: '我',
    defaultSnoozeMinutes: 10,
    quietHoursEnabled: true,
    quietStart: '22:00',
    quietEnd: '08:00',
    dailyReceiveLimit: 30,
    hourlySendLimit: 20,
    missedPolicy: 'fire_now',
    autostartEnabled: false,
    receiveNtfyEnabled: false,
    receiveNtfyServer: 'https://ntfy.sh',
    receiveNtfyTopic: randomTopic('cr_inbox'),
    hasDefaultNtfyToken: false,
    hasWecomWebhookKey: false,
  };

  const now0 = Date.now();
  let recipients: Recipient[] = [
    {
      id: 'self',
      name: '我自己（本机与个人推送）',
      isSelf: true,
      status: 'active',
      consentedAt: now0,
      channelKind: 'desktop',
      ntfyServer: 'https://ntfy.sh',
      ntfyTopic: '',
      hasSecret: false,
      supportsOffline: false,
      pairedViaCode: null,
      createdAt: now0,
      updatedAt: now0,
    },
  ];
  let reminders: Reminder[] = [];
  let inbox: BootstrapSnapshot['inbox'] = [];
  const usedIdempotency = new Set<string>();
  const redeemedCodes = new Set<string>();
  const secrets = new Map<string, string>();
  const listeners = new Set<() => void>();
  const notify = () => listeners.forEach((fn) => fn());

  const tzIana = Intl.DateTimeFormat().resolvedOptions().timeZone || 'Local';
  const offsetMin = -new Date().getTimezoneOffset();
  const sign = offsetMin >= 0 ? '+' : '-';
  const absMin = Math.abs(offsetMin);
  const tzOffset = `UTC${sign}${String(Math.floor(absMin / 60)).padStart(2, '0')}:${String(
    absMin % 60,
  ).padStart(2, '0')}`;

  return {
    isNative: () => false,
    async bootstrap() {
      return {
        runtime: {
          os: 'other',
          version: '0.2.0-preview',
          timezoneIana: tzIana,
          timezoneOffset: tzOffset,
          autostartEnabled: settings.autostartEnabled,
        },
        settings: {
          ...settings,
          hasDefaultNtfyToken: secrets.has('ntfy_default_token'),
          hasWecomWebhookKey: secrets.has('wecom_webhook_key'),
        },
        recipients: recipients.map((r) => ({
          ...r,
          hasSecret: secrets.has(`recipient:${r.id}`),
        })),
        reminders: [...reminders],
        inbox: [...inbox],
        recentJobs: [],
      };
    },
    async onStateChanged(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    async previewNextTrigger(repeatMode, onceLocal, dailyTimes) {
      return computeLocalNextTriggerPreview(repeatMode, onceLocal, dailyTimes);
    },
    async upsertReminder(input) {
      const err = validateMessageContent(input.content);
      if (err) throw new Error(err);
      const rec = recipients.find((r) => r.id === input.recipientId);
      if (!rec || rec.status !== 'active' || !rec.consentedAt) {
        throw new Error('所选接收对象未同意或已取消配对');
      }
      const now = Date.now();
      const normalizedDaily = input.repeatMode === 'daily' ? normalizeDailySlots(input.dailyTimes) : [];
      const nextTriggerAt = computeLocalNextTriggerPreview(
        input.repeatMode,
        input.onceLocal,
        normalizedDaily,
        now,
      );
      if (!nextTriggerAt) {
        throw new Error('请选择未来的有效触发时间');
      }
      const item: Reminder = {
        id: input.id || `rem_${now}_${Math.random().toString(36).slice(2, 6)}`,
        content: input.content.trim(),
        recipientId: rec.id,
        recipientName: rec.name,
        repeatMode: input.repeatMode,
        onceLocal: input.repeatMode === 'once' ? input.onceLocal : null,
        dailyTimes: normalizedDaily,
        timezone: `${tzIana} (${tzOffset})`,
        status: 'active',
        nextTriggerAt,
        lastTriggeredAt: null,
        lastResultStatus: null,
        lastResultMessage: null,
        createdAt: now,
        updatedAt: now,
      };
      const idx = reminders.findIndex((r) => r.id === item.id);
      if (idx >= 0) reminders[idx] = item;
      else reminders.unshift(item);
      notify();
      return item;
    },
    async setReminderStatus(id, status) {
      const rem = reminders.find((r) => r.id === id);
      if (!rem) throw new Error('未找到该提醒');
      rem.status = status;
      rem.updatedAt = Date.now();
      if (status === 'active') {
        rem.nextTriggerAt = computeLocalNextTriggerPreview(
          rem.repeatMode,
          rem.onceLocal,
          rem.dailyTimes,
        );
      }
      notify();
      return { ...rem };
    },
    async deleteReminder(id) {
      reminders = reminders.filter((r) => r.id !== id);
      notify();
    },
    async sendInstantMessage(input) {
      const now = Date.now();
      const err = validateMessageContent(input.content);
      if (err) throw new Error(err);
      if (usedIdempotency.has(input.idempotencyKey)) {
        return {
          outcome: 'duplicate_ignored',
          jobId: null,
          channelKind: 'desktop',
          message: '已拦截重复点击，不会重复发送',
          timestamp: now,
        };
      }
      const rec = recipients.find((r) => r.id === input.recipientId);
      if (!rec || rec.status !== 'active' || !rec.consentedAt) {
        return {
          outcome: 'failed',
          jobId: null,
          channelKind: rec?.channelKind ?? 'desktop',
          message: '接收者未确认同意或已取消配对，无法投递',
          timestamp: now,
        };
      }
      usedIdempotency.add(input.idempotencyKey);

      if (rec.channelKind === 'ntfy' && !isHighEntropyTopic(rec.ntfyTopic)) {
        return {
          outcome: 'channel_unconfigured',
          jobId: null,
          channelKind: 'ntfy',
          message: '尚未配置高熵随机 ntfy Topic',
          timestamp: now,
        };
      }
      if (
        rec.channelKind === 'wecom_bot' &&
        !secrets.has(`recipient:${rec.id}`) &&
        !secrets.has('wecom_webhook_key')
      ) {
        return {
          outcome: 'channel_unconfigured',
          jobId: null,
          channelKind: 'wecom_bot',
          message: '尚未在安全存储中配置企业微信官方机器人 Webhook Key',
          timestamp: now,
        };
      }

      if (rec.isSelf) {
        inbox.unshift({
          id: `inb_${now}`,
          dedupKey: input.idempotencyKey,
          senderName: settings.senderName,
          senderId: 'self',
          content: input.content.trim(),
          receivedAt: now,
          status: 'unread',
          snoozeUntil: null,
          acknowledgedAt: null,
        });
      }
      notify();
      return {
        outcome: 'sent',
        jobId: `job_${now}`,
        channelKind: rec.channelKind,
        message: '预览模式：已模拟发送成功（桌面版使用真实系统通知与 HTTPS 推送）',
        timestamp: now,
      };
    },
    async sendTestReminder(recipientId) {
      return this.sendInstantMessage({
        recipientId,
        content: '这是一条测试提醒：系统通知与推送通道工作正常。',
        idempotencyKey: `test_${Date.now()}_${Math.random()}`,
      });
    },
    async generateHighEntropyTopic(prefix) {
      return randomTopic(prefix || 'cr_push');
    },
    async createPairingInvite(inviterName, ntfyServer, explicitConsent) {
      if (!explicitConsent) {
        throw new Error('生成接收邀请前必须勾选明确同意接收提醒');
      }
      const oneTimeCode = `PAIR-${Math.random().toString(36).slice(2, 6).toUpperCase()}-${Math.random()
        .toString(36)
        .slice(2, 6)
        .toUpperCase()}-9K2M`;
      const ntfyTopic = randomTopic('cr_inbox');
      const expiresAt = Date.now() + 86_400_000;
      const payload = btoa(
        unescape(
          encodeURIComponent(
            JSON.stringify({
              v: 1,
              inviterName,
              code: oneTimeCode,
              channelKind: 'ntfy',
              ntfyServer,
              ntfyTopic,
              expiresAt,
            }),
          ),
        ),
      )
        .replace(/\+/g, '-')
        .replace(/\//g, '_')
        .replace(/=+$/, '');
      return {
        inviteId: `inv_${Date.now()}`,
        oneTimeCode,
        inviteLink: `remindpair://v1/${payload}`,
        ntfyServer,
        ntfyTopic,
        expiresAt,
      };
    },
    async acceptPairingInvite(inviteLink, oneTimeCode, recipientConsented) {
      const encoded = inviteLink.trim().replace(/^remindpair:\/\/v1\//, '');
      const padded = encoded.replace(/-/g, '+').replace(/_/g, '/');
      const decoded = JSON.parse(decodeURIComponent(escape(atob(padded)))) as {
        inviterName: string;
        code: string;
        ntfyServer: string;
        ntfyTopic: string;
        expiresAt: number;
      };
      if (decoded.code.toUpperCase() !== oneTimeCode.trim().toUpperCase()) {
        throw new Error('一次性配对码与邀请链接不匹配');
      }
      if (redeemedCodes.has(decoded.code.toUpperCase())) {
        throw new Error('该一次性配对码已被使用过，不可重复绑定');
      }
      redeemedCodes.add(decoded.code.toUpperCase());
      const now = Date.now();
      const rec: Recipient = {
        id: `rec_${now}`,
        name: decoded.inviterName,
        isSelf: false,
        status: recipientConsented ? 'active' : 'pending_consent',
        consentedAt: recipientConsented ? now : null,
        channelKind: 'ntfy',
        ntfyServer: decoded.ntfyServer,
        ntfyTopic: decoded.ntfyTopic,
        hasSecret: false,
        supportsOffline: true,
        pairedViaCode: decoded.code.toUpperCase(),
        createdAt: now,
        updatedAt: now,
      };
      recipients.push(rec);
      notify();
      return rec;
    },
    async confirmRecipientConsent(id) {
      const rec = recipients.find((r) => r.id === id);
      if (!rec) throw new Error('未找到该接收者');
      rec.status = 'active';
      rec.consentedAt = Date.now();
      notify();
      return { ...rec };
    },
    async setRecipientStatus(id, status) {
      const rec = recipients.find((r) => r.id === id);
      if (!rec) throw new Error('未找到该接收者');
      rec.status = status;
      rec.updatedAt = Date.now();
      notify();
      return { ...rec };
    },
    async updateRecipientChannel({ id, name, channelKind, ntfyServer, ntfyTopic }) {
      const rec = recipients.find((r) => r.id === id);
      if (!rec) throw new Error('未找到该接收者');
      if (channelKind === 'ntfy' && !isHighEntropyTopic(ntfyTopic)) {
        throw new Error('ntfy Topic 必须使用至少 16 位的高熵随机值');
      }
      rec.name = name.trim();
      rec.channelKind = channelKind;
      rec.ntfyServer = ntfyServer.trim();
      rec.ntfyTopic = ntfyTopic.trim();
      rec.supportsOffline = channelKind !== 'desktop';
      rec.updatedAt = Date.now();
      notify();
      return { ...rec };
    },
    async acknowledgeInbox(id) {
      const m = inbox.find((x) => x.id === id);
      if (m) {
        m.status = 'acknowledged';
        m.acknowledgedAt = Date.now();
        notify();
      }
    },
    async snoozeInbox(id, minutes) {
      const m = inbox.find((x) => x.id === id);
      const due = Date.now() + (minutes ?? settings.defaultSnoozeMinutes) * 60_000;
      if (m) {
        m.status = 'snoozed';
        m.snoozeUntil = due;
        notify();
      }
      return due;
    },
    async requestNotificationPermission() {
      return true;
    },
    async openSystemSettings() {
      throw new Error('预览模式下无法跳转系统设置，请在桌面客户端中使用');
    },
    async saveSettings(next) {
      settings = { ...next };
      notify();
      return { ...settings };
    },
    async setSecret(name, value) {
      secrets.set(name, value.trim());
      notify();
    },
    async deleteSecret(name) {
      secrets.delete(name);
      notify();
    },
    async exportData() {
      return true;
    },
    async revokeAllPairings() {
      let n = 0;
      recipients.forEach((r) => {
        if (!r.isSelf && r.status !== 'revoked') {
          r.status = 'revoked';
          n += 1;
        }
      });
      notify();
      return n;
    },
    async wipeAllData() {
      reminders = [];
      inbox = [];
      recipients = recipients.filter((r) => r.isSelf);
      secrets.clear();
      notify();
    },
    async quitApp() {},
  };
}

let activeBridge: ReminderPlatformBridge | null = null;

export function getReminderBridge(): ReminderPlatformBridge {
  if (!activeBridge) {
    activeBridge = isTauriRuntime() ? createTauriBridge() : createInMemoryPreviewBridge();
  }
  return activeBridge;
}

export function setReminderBridgeForTesting(bridge: ReminderPlatformBridge | null): void {
  activeBridge = bridge;
}
