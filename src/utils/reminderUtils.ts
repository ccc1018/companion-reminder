import type { ChannelKind, RepeatMode } from '../types';

export const MAX_CONTENT_LENGTH = 280;
export const MAX_DAILY_SLOTS = 12;

export function countChars(text: string): number {
  return Array.from(text).length;
}

export function validateMessageContent(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return '请输入提醒或消息内容';
  const len = countChars(trimmed);
  if (len > MAX_CONTENT_LENGTH) {
    return `内容不能超过 ${MAX_CONTENT_LENGTH} 字（当前 ${len} 字）`;
  }
  return null;
}

export function isValidHHMM(value: string): boolean {
  return /^([01]\d|2[0-3]):([0-5]\d)$/.test(value.trim());
}

/** 添加或归一化每日提醒时间列表（自动去重并按升序排列）。 */
export function normalizeDailySlots(slots: string[]): string[] {
  const clean = slots.map((s) => s.trim()).filter(isValidHHMM);
  return Array.from(new Set(clean)).sort().slice(0, MAX_DAILY_SLOTS);
}

export function addDailySlot(slots: string[], candidate: string): string[] {
  if (!isValidHHMM(candidate)) return slots;
  return normalizeDailySlots([...slots, candidate.trim()]);
}

export function updateDailySlot(slots: string[], index: number, nextValue: string): string[] {
  if (!isValidHHMM(nextValue)) return slots;
  const copy = slots.slice();
  if (index >= 0 && index < copy.length) {
    copy[index] = nextValue.trim();
  }
  return normalizeDailySlots(copy);
}

export function removeDailySlot(slots: string[], index: number): string[] {
  if (slots.length <= 1) return slots;
  return slots.filter((_, idx) => idx !== index);
}

/** 生成默认晚于当前时间 30 分钟的 YYYY-MM-DDTHH:MM 字符串。 */
export function defaultFutureOnceLocal(nowMs = Date.now()): string {
  const dt = new Date(nowMs + 30 * 60_000);
  dt.setSeconds(0, 0);
  const y = dt.getFullYear();
  const m = String(dt.getMonth() + 1).padStart(2, '0');
  const d = String(dt.getDate()).padStart(2, '0');
  const hh = String(dt.getHours()).padStart(2, '0');
  const mm = String(dt.getMinutes()).padStart(2, '0');
  return `${y}-${m}-${d}T${hh}:${mm}`;
}

/** 前端本地快速计算下一次触发时间戳（毫秒），与 Rust 端时区引擎保持一致。 */
export function computeLocalNextTriggerPreview(
  repeatMode: RepeatMode,
  onceLocal: string | null,
  dailyTimes: string[],
  nowMs = Date.now(),
): number | null {
  if (repeatMode === 'once') {
    if (!onceLocal) return null;
    const dt = new Date(onceLocal);
    const ms = dt.getTime();
    if (!Number.isFinite(ms) || ms <= nowMs) return null;
    return ms;
  }

  const normalized = normalizeDailySlots(dailyTimes);
  if (normalized.length === 0) return null;

  const ref = new Date(nowMs);
  for (let dayOffset = 0; dayOffset <= 2; dayOffset += 1) {
    for (const slot of normalized) {
      const [hStr, mStr] = slot.split(':');
      const candidate = new Date(
        ref.getFullYear(),
        ref.getMonth(),
        ref.getDate() + dayOffset,
        Number(hStr),
        Number(mStr),
        0,
        0,
      );
      const ms = candidate.getTime();
      if (ms > nowMs) {
        return ms;
      }
    }
  }
  return null;
}

export function formatDateTimeReadable(tsMs: number | null | undefined): string {
  if (!tsMs) return '暂无计划';
  const d = new Date(tsMs);
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  const datePart = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  const todayPart = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  const tomorrowPart = `${tomorrow.getFullYear()}-${pad(tomorrow.getMonth() + 1)}-${pad(tomorrow.getDate())}`;
  const timePart = `${pad(d.getHours())}:${pad(d.getMinutes())}`;

  if (datePart === todayPart) return `今天 ${timePart}`;
  if (datePart === tomorrowPart) return `明天 ${timePart}`;
  return `${datePart} ${timePart}`;
}

/** 校验 ntfy topic 是否具备高熵特征（长度 >= 16，包含至少 2 种字符类别且不重复单调）。 */
export function isHighEntropyTopic(topic: string): boolean {
  const t = topic.trim();
  if (t.length < 16 || t.length > 64) return false;
  if (!/^[A-Za-z0-9_-]+$/.test(t)) return false;
  const hasUpper = /[A-Z]/.test(t);
  const hasLower = /[a-z]/.test(t);
  const hasDigit = /\d/.test(t);
  const classes = [hasUpper, hasLower, hasDigit].filter(Boolean).length;
  const uniqueChars = new Set(t).size;
  return classes >= 2 && uniqueChars >= 8;
}

export function createClientIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}

export function describeChannel(kind: ChannelKind): {
  label: string;
  offlineNote: string;
  supportsOffline: boolean;
} {
  switch (kind) {
    case 'desktop':
      return {
        label: 'App 内与桌面系统通知',
        offlineNote: '需接收端 App 在线运行（常驻托盘即可）',
        supportsOffline: false,
      };
    case 'ntfy':
      return {
        label: 'ntfy 手机推送',
        offlineNote: '支持离线推送：接收端桌面 App 未运行时仍可通过手机收到',
        supportsOffline: true,
      };
    case 'wecom_bot':
      return {
        label: '企业微信官方机器人',
        offlineNote: '支持离线推送：通过企业微信官方授权 Webhook 送达',
        supportsOffline: true,
      };
  }
}

export function describeLastResult(
  status: string | null,
  message: string | null,
): { label: string; tone: 'success' | 'warn' | 'danger' | 'neutral' } {
  if (!status) return { label: '尚未触发', tone: 'neutral' };
  switch (status) {
    case 'sent':
      return { label: message || '发送成功', tone: 'success' };
    case 'channel_unconfigured':
      return { label: `渠道未配置：${message || '请完善推送配置'}`, tone: 'warn' };
    case 'retrying':
      return { label: message || '发送失败，排队重试中', tone: 'warn' };
    case 'skipped_missed':
      return { label: message || '错过时间已跳过', tone: 'neutral' };
    case 'desktop_missed':
      return { label: message || '已转为桌面通知补发', tone: 'info' as 'neutral' };
    case 'blocked_unpaired':
      return { label: message || '接收者未同意或已取消配对', tone: 'danger' };
    case 'failed':
      return { label: `发送失败：${message || '请检查网络与凭证'}`, tone: 'danger' };
    default:
      return { label: message || status, tone: 'neutral' };
  }
}
