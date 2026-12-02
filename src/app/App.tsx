import { useEffect } from 'react';
import { BellIcon } from '../components/Icons';
import { InboxAlertBar } from '../components/InboxAlertBar';
import { ToastHost } from '../components/ToastHost';
import { InstantSendTab } from '../pages/InstantSendTab';
import { RecipientsTab } from '../pages/RecipientsTab';
import { ReminderListTab } from '../pages/ReminderListTab';
import { ScheduleTab } from '../pages/ScheduleTab';
import { SettingsTab } from '../pages/SettingsTab';
import { useReminderStore } from '../state/useReminderStore';

export function App() {
  const initialized = useReminderStore((s) => s.initialized);
  const init = useReminderStore((s) => s.init);
  const activeTab = useReminderStore((s) => s.activeTab);
  const setActiveTab = useReminderStore((s) => s.setActiveTab);
  const runtime = useReminderStore((s) => s.runtime);
  const reminders = useReminderStore((s) => s.reminders);
  const recipients = useReminderStore((s) => s.recipients);

  useEffect(() => {
    let cleanup: (() => void) | undefined;
    void init().then((fn) => {
      cleanup = fn;
    });
    return () => {
      if (cleanup) cleanup();
    };
  }, [init]);

  const activeCount = reminders.filter((r) => r.status === 'active').length;
  const pendingConsentCount = recipients.filter(
    (r) => r.status === 'pending_consent',
  ).length;

  return (
    <div className="popover-shell">
      <header className="popover-topbar">
        <div className="brand-bar">
          <div className="brand-left">
            <span className="brand-logo">
              <BellIcon size={17} />
            </span>
            <h1 className="brand-name">轻羽提醒</h1>
          </div>

          <div className="sub-nav-bar">
            <button
              type="button"
              className={`sub-nav-btn ${activeTab === 'recipients' ? 'active' : ''}`}
              onClick={() => setActiveTab('recipients')}
            >
              接收者与配对{pendingConsentCount > 0 ? ` (${pendingConsentCount})` : ''}
            </button>
            <button
              type="button"
              className={`sub-nav-btn ${activeTab === 'settings' ? 'active' : ''}`}
              onClick={() => setActiveTab('settings')}
            >
              渠道与设置
            </button>
          </div>
        </div>

        {/* 核心三大主标签：定时提醒 / 立即发送 / 已有提醒 */}
        <nav className="primary-tabs" role="tablist" aria-label="主要功能区域">
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'schedule'}
            className="tab-btn"
            onClick={() => setActiveTab('schedule')}
          >
            定时提醒
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'instant'}
            className="tab-btn"
            onClick={() => setActiveTab('instant')}
          >
            立即发送
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'list'}
            className="tab-btn"
            onClick={() => setActiveTab('list')}
          >
            已有提醒{activeCount > 0 ? ` (${activeCount})` : ''}
          </button>
        </nav>

        <div className="compact-row" style={{ paddingInline: 2 }}>
          <span className="muted-caption">常驻托盘调度 · 关窗仍准点触发</span>
          <span className="tz-pill tabular">
            {runtime.timezoneIana} ({runtime.timezoneOffset})
          </span>
        </div>
      </header>

      <main className="popover-body">
        <InboxAlertBar />

        {!initialized ? (
          <div className="empty-card">正在读取本地 SQLite 提醒数据…</div>
        ) : (
          <>
            {activeTab === 'schedule' && <ScheduleTab />}
            {activeTab === 'instant' && <InstantSendTab />}
            {activeTab === 'list' && <ReminderListTab />}
            {activeTab === 'recipients' && <RecipientsTab />}
            {activeTab === 'settings' && <SettingsTab />}
          </>
        )}
      </main>

      <ToastHost />
    </div>
  );
}
