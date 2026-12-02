import { create } from 'zustand';
import { getReminderBridge, type Unsubscribe } from '../platform';
import type {
  AppSettings,
  ChannelKind,
  DeliveryJob,
  InboxMessage,
  InstantSendResult,
  PairingInviteCreated,
  Recipient,
  RecipientStatus,
  Reminder,
  ReminderStatus,
  RuntimeInfo,
  TabKey,
  UpsertReminderInput,
} from '../types';

export interface ToastItem {
  id: string;
  tone: 'info' | 'success' | 'error';
  text: string;
}

export interface ReminderStoreState {
  initialized: boolean;
  activeTab: TabKey;
  editingReminder: Reminder | null;
  runtime: RuntimeInfo;
  settings: AppSettings;
  recipients: Recipient[];
  reminders: Reminder[];
  inbox: InboxMessage[];
  recentJobs: DeliveryJob[];
  lastInstantResult: InstantSendResult | null;
  sendingInstant: boolean;
  testingChannel: boolean;
  toasts: ToastItem[];

  setActiveTab: (tab: TabKey) => void;
  startEditReminder: (rem: Reminder) => void;
  cancelEditReminder: () => void;
  clearInstantResult: () => void;
  pushToast: (tone: ToastItem['tone'], text: string) => void;
  dismissToast: (id: string) => void;

  init: () => Promise<Unsubscribe>;
  refresh: () => Promise<void>;

  // 提醒操作
  saveReminder: (input: UpsertReminderInput) => Promise<boolean>;
  setReminderStatus: (id: string, status: ReminderStatus) => Promise<void>;
  removeReminder: (id: string) => Promise<void>;

  // 立即发送与测试
  sendInstant: (recipientId: string, content: string, idempotencyKey: string) => Promise<InstantSendResult | null>;
  triggerTestReminder: (recipientId: string) => Promise<void>;

  // 配对与接收者管理
  createInvite: (inviterName: string, ntfyServer: string, consent: boolean) => Promise<PairingInviteCreated | null>;
  acceptInvite: (inviteLink: string, code: string, consent: boolean) => Promise<boolean>;
  confirmConsent: (id: string) => Promise<void>;
  changeRecipientStatus: (id: string, status: RecipientStatus) => Promise<void>;
  saveRecipientChannel: (params: {
    id: string;
    name: string;
    channelKind: ChannelKind;
    ntfyServer: string;
    ntfyTopic: string;
  }) => Promise<boolean>;
  generateRandomTopic: (prefix?: string) => Promise<string>;

  // 收件箱操作：「知道了」与「稍后提醒」
  acknowledgeMessage: (id: string) => Promise<void>;
  snoozeMessage: (id: string, minutes?: number) => Promise<void>;

  // 设置与安全凭证
  saveAppSettings: (next: AppSettings) => Promise<boolean>;
  saveSecret: (slotName: string, secretValue: string) => Promise<boolean>;
  removeSecret: (slotName: string) => Promise<void>;
  requestSystemNotificationPermission: () => Promise<void>;
  openNotificationSystemSettings: () => Promise<void>;
  exportAllData: () => Promise<void>;
  revokeAllPairings: () => Promise<void>;
  wipeAllLocalData: () => Promise<void>;
}

let initPromise: Promise<Unsubscribe> | null = null;

export const useReminderStore = create<ReminderStoreState>((set, get) => ({
  initialized: false,
  activeTab: 'schedule',
  editingReminder: null,
  runtime: {
    os: 'other',
    version: '0.2.0',
    timezoneIana: Intl.DateTimeFormat().resolvedOptions().timeZone || 'Local',
    timezoneOffset: 'UTC+08:00',
    autostartEnabled: false,
  },
  settings: {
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
    receiveNtfyTopic: '',
    hasDefaultNtfyToken: false,
    hasWecomWebhookKey: false,
  },
  recipients: [],
  reminders: [],
  inbox: [],
  recentJobs: [],
  lastInstantResult: null,
  sendingInstant: false,
  testingChannel: false,
  toasts: [],

  setActiveTab: (tab) => set({ activeTab: tab }),
  startEditReminder: (rem) => set({ editingReminder: rem, activeTab: 'schedule' }),
  cancelEditReminder: () => set({ editingReminder: null }),
  clearInstantResult: () => set({ lastInstantResult: null }),

  pushToast: (tone, text) => {
    const id = `t_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`;
    set((s) => ({ toasts: [...s.toasts.slice(-2), { id, tone, text }] }));
    setTimeout(() => {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    }, 3800);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  refresh: async () => {
    const snap = await getReminderBridge().bootstrap();
    set({
      initialized: true,
      runtime: snap.runtime,
      settings: snap.settings,
      recipients: snap.recipients,
      reminders: snap.reminders,
      inbox: snap.inbox,
      recentJobs: snap.recentJobs,
    });
  },

  init: () => {
    if (initPromise) return initPromise;
    initPromise = (async () => {
      const bridge = getReminderBridge();
      await get().refresh();
      const unsub = await bridge.onStateChanged(() => {
        void get().refresh();
      });
      return unsub;
    })();
    return initPromise;
  },

  saveReminder: async (input) => {
    try {
      await getReminderBridge().upsertReminder(input);
      await get().refresh();
      set({ editingReminder: null, activeTab: 'list' });
      get().pushToast('success', input.id ? '提醒修改已保存' : '定时提醒已创建并启用');
      return true;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return false;
    }
  },

  setReminderStatus: async (id, status) => {
    try {
      await getReminderBridge().setReminderStatus(id, status);
      await get().refresh();
      get().pushToast(
        'info',
        status === 'paused' ? '提醒已暂停' : status === 'active' ? '提醒已恢复' : '已标记完成',
      );
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  removeReminder: async (id) => {
    try {
      await getReminderBridge().deleteReminder(id);
      if (get().editingReminder?.id === id) {
        set({ editingReminder: null });
      }
      await get().refresh();
      get().pushToast('info', '已删除该提醒');
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  sendInstant: async (recipientId, content, idempotencyKey) => {
    if (get().sendingInstant) return null;
    set({ sendingInstant: true });
    try {
      const res = await getReminderBridge().sendInstantMessage({
        recipientId,
        content,
        idempotencyKey,
      });
      set({ lastInstantResult: res });
      await get().refresh();
      return res;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      get().pushToast('error', msg);
      return null;
    } finally {
      set({ sendingInstant: false });
    }
  },

  triggerTestReminder: async (recipientId) => {
    set({ testingChannel: true });
    try {
      const res = await getReminderBridge().sendTestReminder(recipientId);
      await get().refresh();
      if (res.outcome === 'sent') {
        get().pushToast('success', `测试发送成功：${res.message}`);
      } else {
        get().pushToast('error', `${res.outcome === 'channel_unconfigured' ? '渠道未配置' : '测试失败'}：${res.message}`);
      }
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    } finally {
      set({ testingChannel: false });
    }
  },

  createInvite: async (inviterName, ntfyServer, consent) => {
    try {
      const created = await getReminderBridge().createPairingInvite(
        inviterName,
        ntfyServer,
        consent,
      );
      await get().refresh();
      get().pushToast('success', '已生成一次性配对码与邀请链接（24 小时内单次有效）');
      return created;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return null;
    }
  },

  acceptInvite: async (inviteLink, code, consent) => {
    try {
      await getReminderBridge().acceptPairingInvite(inviteLink, code, consent);
      await get().refresh();
      get().pushToast(
        'success',
        consent ? '配对成功并已确认同意接收' : '已导入接收者，请在确认同意后启用',
      );
      return true;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return false;
    }
  },

  confirmConsent: async (id) => {
    try {
      await getReminderBridge().confirmRecipientConsent(id);
      await get().refresh();
      get().pushToast('success', '已确认同意，现在可以正常收发提醒');
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  changeRecipientStatus: async (id, status) => {
    try {
      await getReminderBridge().setRecipientStatus(id, status);
      await get().refresh();
      const map: Record<RecipientStatus, string> = {
        active: '已恢复接收者配对',
        paused: '已暂停向该对象收发消息',
        revoked: '已取消配对，后续将不再投递任何消息',
        blocked: '已屏蔽该发送者',
        pending_consent: '等待确认同意',
      };
      get().pushToast('info', map[status]);
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  saveRecipientChannel: async (params) => {
    try {
      await getReminderBridge().updateRecipientChannel(params);
      await get().refresh();
      get().pushToast('success', '接收者渠道配置已更新');
      return true;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return false;
    }
  },

  generateRandomTopic: (prefix) => getReminderBridge().generateHighEntropyTopic(prefix),

  acknowledgeMessage: async (id) => {
    await getReminderBridge().acknowledgeInbox(id);
    await get().refresh();
    get().pushToast('info', '已标记「知道了」');
  },

  snoozeMessage: async (id, minutes) => {
    const due = await getReminderBridge().snoozeInbox(id, minutes);
    await get().refresh();
    const mins = minutes ?? get().settings.defaultSnoozeMinutes;
    const dt = new Date(due);
    const hhmm = `${String(dt.getHours()).padStart(2, '0')}:${String(dt.getMinutes()).padStart(2, '0')}`;
    get().pushToast('success', `已推迟 ${mins} 分钟，将在 ${hhmm} 再次提醒你`);
  },

  saveAppSettings: async (next) => {
    try {
      await getReminderBridge().saveSettings(next);
      await get().refresh();
      get().pushToast('success', '偏好设置已保存');
      return true;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return false;
    }
  },

  saveSecret: async (slotName, secretValue) => {
    try {
      await getReminderBridge().setSecret(slotName, secretValue);
      await get().refresh();
      get().pushToast('success', '凭证已安全存入系统钥匙串 / 凭据管理器');
      return true;
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
      return false;
    }
  },

  removeSecret: async (slotName) => {
    try {
      await getReminderBridge().deleteSecret(slotName);
      await get().refresh();
      get().pushToast('info', '已从系统安全存储移除凭证');
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  requestSystemNotificationPermission: async () => {
    const ok = await getReminderBridge().requestNotificationPermission();
    get().pushToast(
      ok ? 'success' : 'info',
      ok ? '系统通知权限已就绪' : '尚未开启通知权限，请前往系统通知设置授权',
    );
  },

  openNotificationSystemSettings: async () => {
    try {
      await getReminderBridge().openSystemSettings('notifications');
    } catch (err) {
      get().pushToast('info', err instanceof Error ? err.message : String(err));
    }
  },

  exportAllData: async () => {
    try {
      const d = new Date().toISOString().slice(0, 10);
      const ok = await getReminderBridge().exportData(`reminders-export-${d}.json`);
      if (ok) get().pushToast('success', '数据已成功导出');
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  revokeAllPairings: async () => {
    try {
      const cnt = await getReminderBridge().revokeAllPairings();
      await get().refresh();
      get().pushToast('info', `已撤销全部外部配对（共 ${cnt} 位）`);
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },

  wipeAllLocalData: async () => {
    try {
      await getReminderBridge().wipeAllData();
      await get().refresh();
      get().pushToast('success', '已删除全部本地数据库记录与安全凭证');
    } catch (err) {
      get().pushToast('error', err instanceof Error ? err.message : String(err));
    }
  },
}));
