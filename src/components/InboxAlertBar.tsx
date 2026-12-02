import { useState } from 'react';
import { useReminderStore } from '../state/useReminderStore';
import { formatDateTimeReadable } from '../utils/reminderUtils';
import { BellIcon } from './Icons';

const SNOOZE_OPTIONS = [5, 10, 15, 30, 60];

export function InboxAlertBar() {
  const inbox = useReminderStore((s) => s.inbox);
  const defaultSnooze = useReminderStore((s) => s.settings.defaultSnoozeMinutes);
  const acknowledgeMessage = useReminderStore((s) => s.acknowledgeMessage);
  const snoozeMessage = useReminderStore((s) => s.snoozeMessage);

  const [customSnooze, setCustomSnooze] = useState<number | null>(null);

  const unreadList = inbox.filter((m) => m.status === 'unread');
  if (unreadList.length === 0) return null;

  const latest = unreadList[0];
  const effectiveSnooze = customSnooze ?? defaultSnooze;

  return (
    <section className="inbox-banner" aria-label="收到的新提醒">
      <div className="inbox-banner-header">
        <span className="inbox-badge">
          <BellIcon size={14} />
          来自 {latest.senderName} · {formatDateTimeReadable(latest.receivedAt)}
        </span>
        {unreadList.length > 1 && (
          <span className="muted-caption tabular">还有 {unreadList.length - 1} 条待读</span>
        )}
      </div>

      <p className="inbox-content">{latest.content}</p>

      <div className="inbox-actions">
        <button
          type="button"
          className="btn btn-primary btn-sm"
          onClick={() => void acknowledgeMessage(latest.id)}
        >
          知道了
        </button>

        <div className="snooze-group">
          <select
            aria-label="选择稍后提醒间隔"
            className="select select-sm tabular"
            value={effectiveSnooze}
            onChange={(e) => setCustomSnooze(Number(e.target.value))}
          >
            {Array.from(new Set([...SNOOZE_OPTIONS, defaultSnooze]))
              .sort((a, b) => a - b)
              .map((m) => (
                <option key={m} value={m}>
                  {m} 分钟后
                </option>
              ))}
          </select>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => void snoozeMessage(latest.id, effectiveSnooze)}
          >
            稍后提醒
          </button>
        </div>
      </div>
    </section>
  );
}
