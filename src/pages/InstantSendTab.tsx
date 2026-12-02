import { useEffect, useMemo, useRef, useState } from 'react';
import { useReminderStore } from '../state/useReminderStore';
import {
  countChars,
  createClientIdempotencyKey,
  describeChannel,
  formatDateTimeReadable,
  MAX_CONTENT_LENGTH,
  validateMessageContent,
} from '../utils/reminderUtils';

export function InstantSendTab() {
  const recipients = useReminderStore((s) => s.recipients);
  const settings = useReminderStore((s) => s.settings);
  const sendingInstant = useReminderStore((s) => s.sendingInstant);
  const lastInstantResult = useReminderStore((s) => s.lastInstantResult);
  const sendInstant = useReminderStore((s) => s.sendInstant);
  const clearInstantResult = useReminderStore((s) => s.clearInstantResult);
  const setActiveTab = useReminderStore((s) => s.setActiveTab);

  const activeRecipients = useMemo(
    () => recipients.filter((r) => r.status === 'active' && r.consentedAt !== null),
    [recipients],
  );

  const [recipientId, setRecipientId] = useState<string>('self');
  const [content, setContent] = useState('');
  // 同一草稿内容绑定固定幂等键，防止快速双击导致重复投递；内容修改或发送成功后才轮换
  const draftKeyRef = useRef<string>(createClientIdempotencyKey());

  useEffect(() => {
    if (
      activeRecipients.length > 0 &&
      !activeRecipients.some((r) => r.id === recipientId)
    ) {
      setRecipientId(activeRecipients[0].id);
    }
  }, [activeRecipients, recipientId]);

  const selectedRecipient = activeRecipients.find((r) => r.id === recipientId) ?? null;
  const channelMeta = selectedRecipient
    ? describeChannel(selectedRecipient.channelKind)
    : null;

  const charLen = countChars(content);
  const contentErr = content.length > 0 ? validateMessageContent(content) : null;

  const handleContentChange = (val: string) => {
    setContent(val);
    draftKeyRef.current = createClientIdempotencyKey();
    if (lastInstantResult) clearInstantResult();
  };

  const handleRecipientChange = (id: string) => {
    setRecipientId(id);
    draftKeyRef.current = createClientIdempotencyKey();
    if (lastInstantResult) clearInstantResult();
  };

  const handleSend = async (e: React.FormEvent) => {
    e.preventDefault();
    if (sendingInstant || !selectedRecipient || validateMessageContent(content)) {
      return;
    }
    const res = await sendInstant(
      selectedRecipient.id,
      content,
      draftKeyRef.current,
    );
    if (res?.outcome === 'sent') {
      setContent('');
      draftKeyRef.current = createClientIdempotencyKey();
    }
  };

  return (
    <form className="panel-stack" onSubmit={(e) => void handleSend(e)}>
      <div className="field">
        <div className="field-label-row">
          <label htmlFor="instant-recipient" className="field-label">
            接收对象
          </label>
          <button
            type="button"
            className="link-btn"
            onClick={() => setActiveTab('recipients')}
          >
            管理配对与渠道
          </button>
        </div>
        <select
          id="instant-recipient"
          className="select"
          value={recipientId}
          onChange={(e) => handleRecipientChange(e.target.value)}
        >
          {activeRecipients.map((r) => (
            <option key={r.id} value={r.id}>
              {r.name}（{describeChannel(r.channelKind).label}）
            </option>
          ))}
        </select>
      </div>

      <div className="field">
        <div className="field-label-row">
          <label htmlFor="instant-content" className="field-label">
            消息内容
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
          id="instant-content"
          className="textarea"
          rows={3}
          placeholder="写一句贴心提醒，立即推送给对方…"
          value={content}
          onChange={(e) => handleContentChange(e.target.value)}
        />
        {contentErr && <p className="field-error">{contentErr}</p>}
      </div>

      {/* 发送前预览卡片 */}
      <section className="send-preview-card" aria-label="发送前预览">
        <div className="preview-header">
          <span className="muted-caption">发送前预览</span>
          {channelMeta && (
            <span className={`pill-tag ${channelMeta.supportsOffline ? 'ok' : 'warn'}`}>
              {channelMeta.supportsOffline ? '支持离线送达' : '需接收端在线'}
            </span>
          )}
        </div>
        <div className="preview-recipient-line">
          发给：<strong>{selectedRecipient?.name ?? '未选择'}</strong> · 来自「
          {settings.senderName}」
        </div>
        <div className="preview-message-body">
          {content.trim() ? content.trim() : '（输入内容后在此预览对方将收到的提醒卡片）'}
        </div>
        {channelMeta && <div className="muted-caption">{channelMeta.offlineNote}</div>}
      </section>

      {/* 明确区分：发送成功 / 渠道未配置 / 发送失败 / 重复拦截 */}
      {lastInstantResult && (
        <div
          role="status"
          className={`callout ${
            lastInstantResult.outcome === 'sent'
              ? 'success'
              : lastInstantResult.outcome === 'channel_unconfigured'
                ? 'warn'
                : lastInstantResult.outcome === 'duplicate_ignored'
                  ? 'info'
                  : 'danger'
          }`}
        >
          <div className="compact-row">
            <strong>
              {lastInstantResult.outcome === 'sent' && '发送成功'}
              {lastInstantResult.outcome === 'channel_unconfigured' && '渠道未配置'}
              {lastInstantResult.outcome === 'failed' && '发送失败'}
              {lastInstantResult.outcome === 'duplicate_ignored' && '重复点击已保护'}
            </strong>
            <span className="muted-caption tabular">
              {formatDateTimeReadable(lastInstantResult.timestamp)}
            </span>
          </div>
          <span>{lastInstantResult.message}</span>
          {lastInstantResult.outcome === 'channel_unconfigured' && (
            <div style={{ marginTop: 4 }}>
              <button
                type="button"
                className="btn btn-xs"
                onClick={() => setActiveTab('recipients')}
              >
                前往配置推送渠道
              </button>
            </div>
          )}
        </div>
      )}

      <button
        type="submit"
        className="btn btn-primary btn-block"
        disabled={
          sendingInstant ||
          !selectedRecipient ||
          !content.trim() ||
          Boolean(contentErr)
        }
      >
        {sendingInstant ? '正在发送（防重保护中）…' : '立即发送消息'}
      </button>
    </form>
  );
}
