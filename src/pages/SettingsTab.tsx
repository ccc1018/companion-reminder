import { useEffect, useState } from 'react';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { DownloadIcon, RefreshIcon, TrashIcon } from '../components/Icons';
import { ToggleSwitch } from '../components/ToggleSwitch';
import { getPlatformNotes } from '../platform';
import { useReminderStore } from '../state/useReminderStore';
import type { AppSettings, MissedPolicy } from '../types';

export function SettingsTab() {
  const settings = useReminderStore((s) => s.settings);
  const runtime = useReminderStore((s) => s.runtime);
  const testingChannel = useReminderStore((s) => s.testingChannel);
  const saveAppSettings = useReminderStore((s) => s.saveAppSettings);
  const saveSecret = useReminderStore((s) => s.saveSecret);
  const removeSecret = useReminderStore((s) => s.removeSecret);
  const generateRandomTopic = useReminderStore((s) => s.generateRandomTopic);
  const triggerTestReminder = useReminderStore((s) => s.triggerTestReminder);
  const requestSystemNotificationPermission = useReminderStore(
    (s) => s.requestSystemNotificationPermission,
  );
  const openNotificationSystemSettings = useReminderStore(
    (s) => s.openNotificationSystemSettings,
  );
  const exportAllData = useReminderStore((s) => s.exportAllData);
  const revokeAllPairings = useReminderStore((s) => s.revokeAllPairings);
  const wipeAllLocalData = useReminderStore((s) => s.wipeAllLocalData);

  const [draft, setDraft] = useState<AppSettings>(settings);
  const [ntfyTokenInput, setNtfyTokenInput] = useState('');
  const [wecomKeyInput, setWecomKeyInput] = useState('');
  const [confirmMode, setConfirmMode] = useState<null | 'revokeAll' | 'wipeAll'>(null);

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  const notes = getPlatformNotes(runtime.os);

  const patchAndSave = async (patch: Partial<AppSettings>) => {
    const merged = { ...draft, ...patch };
    setDraft(merged);
    await saveAppSettings(merged);
  };

  return (
    <div className="panel-stack">
      {/* 接收端体验、稍后提醒、免打扰与条数上限 */}
      <section className="sub-card panel-stack">
        <div className="compact-row">
          <h3 className="sub-card-title" style={{ margin: 0 }}>
            接收端体验与免打扰设置
          </h3>
          <button
            type="button"
            className="btn btn-xs btn-primary"
            disabled={testingChannel}
            onClick={() => void triggerTestReminder('self')}
          >
            {testingChannel ? '测试中…' : '发送本机测试提醒'}
          </button>
        </div>

        <div className="grid-2-compact">
          <div className="field">
            <label htmlFor="sender-name" className="field-label">
              我的发送者署名
            </label>
            <input
              id="sender-name"
              type="text"
              className="input input-sm"
              value={draft.senderName}
              onChange={(e) => setDraft({ ...draft, senderName: e.target.value })}
              onBlur={() => void saveAppSettings(draft)}
            />
          </div>

          <div className="field">
            <label htmlFor="default-snooze" className="field-label">
              「稍后提醒」默认间隔（分钟）
            </label>
            <input
              id="default-snooze"
              type="number"
              min={1}
              max={240}
              className="input input-sm tabular"
              value={draft.defaultSnoozeMinutes}
              onChange={(e) =>
                void patchAndSave({
                  defaultSnoozeMinutes: Math.max(1, Number(e.target.value) || 10),
                })
              }
            />
          </div>
        </div>

        <div className="toggle-line">
          <div>
            <div className="field-label">默认免打扰时段（22:00–08:00 可调）</div>
            <p className="field-hint">免打扰期间收到的消息静默存入收件箱，不弹系统打扰通知。</p>
          </div>
          <ToggleSwitch
            checked={draft.quietHoursEnabled}
            onChange={(quietHoursEnabled) => void patchAndSave({ quietHoursEnabled })}
            label="启用免打扰时段"
          />
        </div>

        {draft.quietHoursEnabled && (
          <div className="grid-2-compact">
            <div className="field">
              <label htmlFor="quiet-start" className="field-label">
                免打扰开始
              </label>
              <input
                id="quiet-start"
                type="time"
                className="input input-sm tabular"
                value={draft.quietStart}
                onChange={(e) => void patchAndSave({ quietStart: e.target.value })}
              />
            </div>
            <div className="field">
              <label htmlFor="quiet-end" className="field-label">
                免打扰结束
              </label>
              <input
                id="quiet-end"
                type="time"
                className="input input-sm tabular"
                value={draft.quietEnd}
                onChange={(e) => void patchAndSave({ quietEnd: e.target.value })}
              />
            </div>
          </div>
        )}

        <div className="grid-2-compact">
          <div className="field">
            <label htmlFor="daily-recv-limit" className="field-label">
              每天最多接收条数
            </label>
            <input
              id="daily-recv-limit"
              type="number"
              min={1}
              max={200}
              className="input input-sm tabular"
              value={draft.dailyReceiveLimit}
              onChange={(e) =>
                void patchAndSave({
                  dailyReceiveLimit: Math.max(1, Number(e.target.value) || 30),
                })
              }
            />
          </div>

          <div className="field">
            <label htmlFor="hourly-send-limit" className="field-label">
              每小时最多发送条数（防误触刷屏）
            </label>
            <input
              id="hourly-send-limit"
              type="number"
              min={1}
              max={120}
              className="input input-sm tabular"
              value={draft.hourlySendLimit}
              onChange={(e) =>
                void patchAndSave({
                  hourlySendLimit: Math.max(1, Number(e.target.value) || 20),
                })
              }
            />
          </div>
        </div>

        <div className="rem-actions">
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => void requestSystemNotificationPermission()}
          >
            检查系统通知权限
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => void openNotificationSystemSettings()}
          >
            打开系统通知设置
          </button>
        </div>
      </section>

      {/* 调度可靠性：常驻托盘、开机自启与错过提醒策略 */}
      <section className="sub-card panel-stack">
        <h3 className="sub-card-title">调度可靠性与睡眠恢复</h3>

        <div className="field">
          <label htmlFor="missed-policy" className="field-label">
            系统睡眠或离线期间错过提醒时的处理策略
          </label>
          <select
            id="missed-policy"
            className="select select-sm"
            value={draft.missedPolicy}
            onChange={(e) =>
              void patchAndSave({ missedPolicy: e.target.value as MissedPolicy })
            }
          >
            <option value="fire_now">立即补发（仅补发最近一次，不重复刷屏）</option>
            <option value="desktop_only">仅显示本机桌面通知（不向外部推送补发）</option>
            <option value="skip">直接跳过并等待下一周期触发</option>
          </select>
        </div>

        <div className="toggle-line">
          <div>
            <div className="field-label">开机自动静默启动至{notes.trayName}</div>
            <p className="field-hint">
              关闭窗口后程序常驻托盘，Rust 后台线程仍能准点触发 SQLite 定时任务。
            </p>
          </div>
          <ToggleSwitch
            checked={draft.autostartEnabled}
            onChange={(autostartEnabled) => void patchAndSave({ autostartEnabled })}
            label="开机自动启动"
          />
        </div>
      </section>

      {/* 外部推送凭证（Keychain / Credential Manager）与官方微信合规声明 */}
      <section className="sub-card panel-stack">
        <h3 className="sub-card-title">外部推送渠道与安全凭证（{notes.keychainName}）</h3>

        <div className="callout warn">
          <strong>关于个人微信的合规说明</strong>
          <span>
            个人微信好友消息没有官方开放发送接口。本应用严格遵守平台合规与安全原则，<strong>不使用任何个人微信非官方协议、Hook、逆向接口、浏览器自动化或模拟点击，也绝不会伪装成“已发送到微信”</strong>。跨设备离线触达请使用下方的 <strong>ntfy 手机推送</strong> 或 <strong>企业微信官方群机器人接口</strong>。
          </span>
        </div>

        <div className="toggle-line">
          <div>
            <div className="field-label">启用本机订阅外部 ntfy 消息接收</div>
            <p className="field-hint">开启后可实时拉取配对伙伴发往下方高熵 Topic 的提醒并弹出系统通知。</p>
          </div>
          <ToggleSwitch
            checked={draft.receiveNtfyEnabled}
            onChange={(receiveNtfyEnabled) => void patchAndSave({ receiveNtfyEnabled })}
            label="启用 ntfy 订阅接收"
          />
        </div>

        {draft.receiveNtfyEnabled && (
          <div className="panel-stack">
            <div className="field">
              <label htmlFor="recv-ntfy-server" className="field-label">
                本机接收 ntfy 服务器（HTTPS）
              </label>
              <input
                id="recv-ntfy-server"
                type="url"
                className="input input-sm"
                value={draft.receiveNtfyServer}
                onChange={(e) => setDraft({ ...draft, receiveNtfyServer: e.target.value })}
                onBlur={() => void saveAppSettings(draft)}
              />
            </div>
            <div className="field">
              <label htmlFor="recv-ntfy-topic" className="field-label">
                本机接收高熵随机 Topic
              </label>
              <div className="inline-add-row">
                <input
                  id="recv-ntfy-topic"
                  type="text"
                  className="input input-sm mono"
                  value={draft.receiveNtfyTopic}
                  onChange={(e) => setDraft({ ...draft, receiveNtfyTopic: e.target.value })}
                  onBlur={() => void saveAppSettings(draft)}
                />
                <button
                  type="button"
                  className="btn btn-xs"
                  onClick={() => {
                    void generateRandomTopic('cr_inbox').then((t) =>
                      patchAndSave({ receiveNtfyTopic: t }),
                    );
                  }}
                >
                  <RefreshIcon size={12} />
                  重置随机码
                </button>
              </div>
            </div>
          </div>
        )}

        <div className="field">
          <label htmlFor="global-ntfy-token" className="field-label">
            默认 ntfy 认证令牌（加密保存，不明文落盘）
          </label>
          <div className="inline-add-row">
            <input
              id="global-ntfy-token"
              type="password"
              className="input input-sm"
              placeholder={
                settings.hasDefaultNtfyToken ? '● 已保存在系统安全存储中' : 'tk_...（可选）'
              }
              value={ntfyTokenInput}
              onChange={(e) => setNtfyTokenInput(e.target.value)}
            />
            <button
              type="button"
              className="btn btn-xs btn-primary"
              disabled={!ntfyTokenInput.trim()}
              onClick={() => {
                void saveSecret('ntfy_default_token', ntfyTokenInput).then((ok) => {
                  if (ok) setNtfyTokenInput('');
                });
              }}
            >
              保存
            </button>
            {settings.hasDefaultNtfyToken && (
              <button
                type="button"
                className="btn btn-ghost btn-xs danger-text"
                onClick={() => void removeSecret('ntfy_default_token')}
              >
                清除
              </button>
            )}
          </div>
        </div>

        <div className="field">
          <label htmlFor="global-wecom-key" className="field-label">
            默认企业微信官方群机器人 Key
          </label>
          <div className="inline-add-row">
            <input
              id="global-wecom-key"
              type="password"
              className="input input-sm"
              placeholder={
                settings.hasWecomWebhookKey ? '● 已保存在系统安全存储中' : '企业微信机器人 key'
              }
              value={wecomKeyInput}
              onChange={(e) => setWecomKeyInput(e.target.value)}
            />
            <button
              type="button"
              className="btn btn-xs btn-primary"
              disabled={!wecomKeyInput.trim()}
              onClick={() => {
                void saveSecret('wecom_webhook_key', wecomKeyInput).then((ok) => {
                  if (ok) setWecomKeyInput('');
                });
              }}
            >
              保存
            </button>
            {settings.hasWecomWebhookKey && (
              <button
                type="button"
                className="btn btn-ghost btn-xs danger-text"
                onClick={() => void removeSecret('wecom_webhook_key')}
              >
                清除
              </button>
            )}
          </div>
        </div>
      </section>

      {/* 隐私承诺与数据管理 */}
      <section className="sub-card panel-stack">
        <h3 className="sub-card-title">隐私与数据掌控</h3>
        <p className="field-hint">
          本应用只保存你主动创建的提醒、接收者配对信息与投递状态，绝不采集前台应用、屏幕内容、聊天记录、键盘输入、通讯录或地理位置。
        </p>

        <div className="rem-actions">
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => void exportAllData()}
          >
            <DownloadIcon size={13} />
            导出数据（JSON）
          </button>
          <button
            type="button"
            className="btn btn-xs danger-text"
            onClick={() => setConfirmMode('revokeAll')}
          >
            撤销全部配对
          </button>
          <button
            type="button"
            className="btn btn-xs btn-danger"
            onClick={() => setConfirmMode('wipeAll')}
          >
            <TrashIcon size={13} />
            删除所有数据
          </button>
        </div>
      </section>

      <ConfirmDialog
        open={confirmMode === 'revokeAll'}
        title="确认撤销全部外部配对？"
        description="撤销后所有外部配对对象将立即失效，排队中的待发消息会被取消。"
        confirmLabel="确认撤销配对"
        onConfirm={() => void revokeAllPairings()}
        onCancel={() => setConfirmMode(null)}
      />

      <ConfirmDialog
        open={confirmMode === 'wipeAll'}
        title="确认删除所有本地数据与密钥？"
        description="将清空 SQLite 中的所有定时提醒、配对记录、收件历史，并删除系统钥匙串/凭据管理器中的推送凭证。"
        confirmLabel="确认删除全部"
        onConfirm={() => void wipeAllLocalData()}
        onCancel={() => setConfirmMode(null)}
      />
    </div>
  );
}
