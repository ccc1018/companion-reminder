import { useEffect, useMemo, useState } from 'react';
import { TrashIcon } from '../components/Icons';
import { useReminderStore } from '../state/useReminderStore';
import type { RepeatMode } from '../types';
import {
  addDailySlot,
  computeLocalNextTriggerPreview,
  countChars,
  defaultFutureOnceLocal,
  describeChannel,
  formatDateTimeReadable,
  MAX_CONTENT_LENGTH,
  MAX_DAILY_SLOTS,
  removeDailySlot,
  updateDailySlot,
  validateMessageContent,
} from '../utils/reminderUtils';

export function ScheduleTab() {
  const recipients = useReminderStore((s) => s.recipients);
  const runtime = useReminderStore((s) => s.runtime);
  const editingReminder = useReminderStore((s) => s.editingReminder);
  const saveReminder = useReminderStore((s) => s.saveReminder);
  const cancelEditReminder = useReminderStore((s) => s.cancelEditReminder);
  const setActiveTab = useReminderStore((s) => s.setActiveTab);

  const activeRecipients = useMemo(
    () => recipients.filter((r) => r.status === 'active' && r.consentedAt !== null),
    [recipients],
  );

  const [content, setContent] = useState('');
  const [recipientId, setRecipientId] = useState<string>('self');
  const [repeatMode, setRepeatMode] = useState<RepeatMode>('once');
  const [onceLocal, setOnceLocal] = useState<string>(() => defaultFutureOnceLocal());
  const [dailyTimes, setDailyTimes] = useState<string[]>(['09:00', '20:30']);
  const [newTimeCandidate, setNewTimeCandidate] = useState('14:00');
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (editingReminder) {
      setContent(editingReminder.content);
      setRecipientId(editingReminder.recipientId);
      setRepeatMode(editingReminder.repeatMode);
      setOnceLocal(editingReminder.onceLocal || defaultFutureOnceLocal());
      setDailyTimes(
        editingReminder.dailyTimes.length > 0 ? editingReminder.dailyTimes : ['09:00'],
      );
    }
  }, [editingReminder]);

  useEffect(() => {
    if (
      activeRecipients.length > 0 &&
      !activeRecipients.some((r) => r.id === recipientId)
    ) {
      setRecipientId(activeRecipients[0].id);
    }
  }, [activeRecipients, recipientId]);

  const charLen = countChars(content);
  const contentErr = content.length > 0 ? validateMessageContent(content) : null;

  const selectedRecipient = activeRecipients.find((r) => r.id === recipientId) ?? null;
  const channelInfo = selectedRecipient
    ? describeChannel(selectedRecipient.channelKind)
    : null;

  const nextTriggerMs = useMemo(
    () => computeLocalNextTriggerPreview(repeatMode, onceLocal, dailyTimes),
    [repeatMode, onceLocal, dailyTimes],
  );

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const err = validateMessageContent(content);
    if (err || !selectedRecipient || !nextTriggerMs || saving) return;

    setSaving(true);
    try {
      const ok = await saveReminder({
        id: editingReminder?.id ?? null,
        content,
        recipientId: selectedRecipient.id,
        repeatMode,
        onceLocal: repeatMode === 'once' ? onceLocal : null,
        dailyTimes: repeatMode === 'daily' ? dailyTimes : [],
      });
      if (ok && !editingReminder) {
        setContent('');
        setOnceLocal(defaultFutureOnceLocal());
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <form className="panel-stack" onSubmit={(e) => void handleSubmit(e)}>
      {editingReminder && (
        <div className="callout info compact-row">
          <span>正在编辑已有提醒</span>
          <button type="button" className="btn btn-xs" onClick={cancelEditReminder}>
            取消编辑
          </button>
        </div>
      )}

      {/* 提醒内容与字数统计 */}
      <div className="field">
        <div className="field-label-row">
          <label htmlFor="schedule-content" className="field-label">
            提醒内容 <span className="req-mark">*</span>
          </label>
          <span
            className={`char-counter tabular ${
              charLen > MAX_CONTENT_LENGTH ? 'over' : ''
            }`}
          >
            {charLen} / {MAX_CONTENT_LENGTH}
          </span>
        </div>
        <textarea
          id="schedule-content"
          className="textarea"
          rows={3}
          maxLength={MAX_CONTENT_LENGTH + 20}
          placeholder="例如：记得按时吃午饭，下午开会前喝杯温水…"
          value={content}
          onChange={(e) => setContent(e.target.value)}
        />
        {contentErr && <p className="field-error">{contentErr}</p>}
      </div>

      {/* 接收对象选择 */}
      <div className="field">
        <div className="field-label-row">
          <label htmlFor="schedule-recipient" className="field-label">
            接收对象
          </label>
          <button
            type="button"
            className="link-btn"
            onClick={() => setActiveTab('recipients')}
          >
            + 配对或管理接收者
          </button>
        </div>
        <select
          id="schedule-recipient"
          className="select"
          value={recipientId}
          onChange={(e) => setRecipientId(e.target.value)}
        >
          {activeRecipients.map((r) => (
            <option key={r.id} value={r.id}>
              {r.name}（{describeChannel(r.channelKind).label}）
            </option>
          ))}
        </select>
        {channelInfo && (
          <p className="field-hint">{channelInfo.offlineNote}</p>
        )}
      </div>

      {/* 重复方式 */}
      <div className="field">
        <span className="field-label">重复方式</span>
        <div className="segmented-two" role="radiogroup" aria-label="重复方式">
          <button
            type="button"
            role="radio"
            aria-checked={repeatMode === 'once'}
            className={`seg-option ${repeatMode === 'once' ? 'active' : ''}`}
            onClick={() => setRepeatMode('once')}
          >
            仅提醒一次
          </button>
          <button
            type="button"
            role="radio"
            aria-checked={repeatMode === 'daily'}
            className={`seg-option ${repeatMode === 'daily' ? 'active' : ''}`}
            onClick={() => setRepeatMode('daily')}
          >
            每天重复（支持多时间）
          </button>
        </div>
      </div>

      {/* 单次 vs 每日多时间 */}
      {repeatMode === 'once' ? (
        <div className="field">
          <label htmlFor="once-datetime" className="field-label">
            触发日期与时间
          </label>
          <input
            id="once-datetime"
            type="datetime-local"
            className="input tabular"
            value={onceLocal}
            onChange={(e) => setOnceLocal(e.target.value)}
          />
          {!nextTriggerMs && (
            <p className="field-error">单次提醒请选择晚于当前时刻的日期与时间</p>
          )}
        </div>
      ) : (
        <div className="field">
          <div className="field-label-row">
            <span className="field-label">
              每天触发时间点（已设 {dailyTimes.length}/{MAX_DAILY_SLOTS} 个）
            </span>
          </div>

          <div className="time-slots-grid">
            {dailyTimes.map((slot, idx) => (
              <div key={`${slot}-${idx}`} className="time-slot-chip">
                <input
                  type="time"
                  aria-label={`提醒时间 ${idx + 1}`}
                  className="time-inline-input tabular"
                  value={slot}
                  onChange={(e) =>
                    setDailyTimes(updateDailySlot(dailyTimes, idx, e.target.value))
                  }
                />
                {dailyTimes.length > 1 && (
                  <button
                    type="button"
                    className="slot-remove-btn"
                    aria-label={`删除时间 ${slot}`}
                    onClick={() => setDailyTimes(removeDailySlot(dailyTimes, idx))}
                  >
                    <TrashIcon size={13} />
                  </button>
                )}
              </div>
            ))}
          </div>

          {dailyTimes.length < MAX_DAILY_SLOTS && (
            <div className="inline-add-row">
              <input
                type="time"
                aria-label="新增每日提醒时间"
                className="input input-sm tabular"
                style={{ width: 132 }}
                value={newTimeCandidate}
                onChange={(e) => setNewTimeCandidate(e.target.value)}
              />
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setDailyTimes(addDailySlot(dailyTimes, newTimeCandidate))}
              >
                + 添加时间点
              </button>
            </div>
          )}
        </div>
      )}

      {/* 时区与下一次触发时间明确预览 */}
      <div className="preview-strip">
        <div className="preview-row">
          <span className="muted-caption">触发时区（本地时区）</span>
          <span className="tabular">{runtime.timezoneIana} · {runtime.timezoneOffset}</span>
        </div>
        <div className="preview-row">
          <span className="muted-caption">预计下一次触发</span>
          <strong className="tabular accent-text">
            {nextTriggerMs ? formatDateTimeReadable(nextTriggerMs) : '请选择有效的未来时间'}
          </strong>
        </div>
      </div>

      <button
        type="submit"
        className="btn btn-primary btn-block"
        disabled={
          saving ||
          !content.trim() ||
          Boolean(contentErr) ||
          !selectedRecipient ||
          !nextTriggerMs
        }
      >
        {saving
          ? '正在保存…'
          : editingReminder
            ? '保存修改并恢复启用'
            : '保存定时提醒'}
      </button>
    </form>
  );
}
