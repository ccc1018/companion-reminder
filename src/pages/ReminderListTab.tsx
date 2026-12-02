import { useMemo, useState } from 'react';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { PauseIcon, PlayIcon, TrashIcon } from '../components/Icons';
import { useReminderStore } from '../state/useReminderStore';
import type { ReminderStatus } from '../types';
import { describeLastResult, formatDateTimeReadable } from '../utils/reminderUtils';

type FilterMode = 'all' | ReminderStatus;

export function ReminderListTab() {
  const reminders = useReminderStore((s) => s.reminders);
  const startEditReminder = useReminderStore((s) => s.startEditReminder);
  const setReminderStatus = useReminderStore((s) => s.setReminderStatus);
  const removeReminder = useReminderStore((s) => s.removeReminder);
  const setActiveTab = useReminderStore((s) => s.setActiveTab);

  const [filter, setFilter] = useState<FilterMode>('all');
  const [deletingId, setDeletingId] = useState<string | null>(null);

  const counts = useMemo(() => {
    const active = reminders.filter((r) => r.status === 'active').length;
    const paused = reminders.filter((r) => r.status === 'paused').length;
    const completed = reminders.filter((r) => r.status === 'completed').length;
    return { all: reminders.length, active, paused, completed };
  }, [reminders]);

  const filtered = useMemo(
    () => (filter === 'all' ? reminders : reminders.filter((r) => r.status === filter)),
    [reminders, filter],
  );

  return (
    <div className="panel-stack">
      <div className="filter-pills" role="tablist" aria-label="提醒状态筛选">
        {(
          [
            ['all', `全部 (${counts.all})`],
            ['active', `已启用 (${counts.active})`],
            ['paused', `已暂停 (${counts.paused})`],
            ['completed', `已完成 (${counts.completed})`],
          ] as const
        ).map(([key, label]) => (
          <button
            key={key}
            type="button"
            role="tab"
            aria-selected={filter === key}
            className={`filter-pill ${filter === key ? 'active' : ''}`}
            onClick={() => setFilter(key)}
          >
            {label}
          </button>
        ))}
      </div>

      {filtered.length === 0 ? (
        <div className="empty-card">
          <p style={{ margin: '0 0 10px' }}>当前分类下还没有提醒计划。</p>
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={() => setActiveTab('schedule')}
          >
            去创建第一条定时提醒
          </button>
        </div>
      ) : (
        <div className="reminder-cards">
          {filtered.map((rem) => {
            const lastInfo = describeLastResult(
              rem.lastResultStatus,
              rem.lastResultMessage,
            );
            return (
              <article key={rem.id} className={`rem-card ${rem.status}`}>
                <div className="rem-card-top">
                  <span className={`status-tag ${rem.status}`}>
                    {rem.status === 'active'
                      ? '已启用'
                      : rem.status === 'paused'
                        ? '已暂停'
                        : '已完成'}
                  </span>
                  <span className="muted-caption">
                    发给 <strong>{rem.recipientName}</strong>
                  </span>
                </div>

                <p className="rem-content">{rem.content}</p>

                <div className="rem-meta-grid tabular">
                  <div>
                    <span className="muted-caption">重复规则：</span>
                    {rem.repeatMode === 'once'
                      ? `单次（${rem.onceLocal?.replace('T', ' ') ?? ''}）`
                      : `每天 ${rem.dailyTimes.join(' · ')}`}
                  </div>
                  <div>
                    <span className="muted-caption">下次触发：</span>
                    <strong>
                      {rem.status === 'active'
                        ? formatDateTimeReadable(rem.nextTriggerAt)
                        : '—'}
                    </strong>
                  </div>
                  <div>
                    <span className="muted-caption">最近结果：</span>
                    <span className={`result-text ${lastInfo.tone}`}>{lastInfo.label}</span>
                  </div>
                </div>

                <div className="rem-actions">
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => startEditReminder(rem)}
                  >
                    编辑
                  </button>

                  {rem.status === 'active' ? (
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => void setReminderStatus(rem.id, 'paused')}
                    >
                      <PauseIcon size={12} />
                      暂停
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => void setReminderStatus(rem.id, 'active')}
                    >
                      <PlayIcon size={12} />
                      恢复
                    </button>
                  )}

                  <button
                    type="button"
                    className="btn btn-ghost btn-xs danger-text"
                    aria-label="删除此提醒"
                    onClick={() => setDeletingId(rem.id)}
                  >
                    <TrashIcon size={13} />
                    删除
                  </button>
                </div>
              </article>
            );
          })}
        </div>
      )}

      <ConfirmDialog
        open={deletingId !== null}
        title="确认删除这条提醒？"
        description="删除后该定时任务及尚未发出的队列消息将一并移除。"
        confirmLabel="确认删除"
        onConfirm={() => {
          if (deletingId) void removeReminder(deletingId);
        }}
        onCancel={() => setDeletingId(null)}
      />
    </div>
  );
}
