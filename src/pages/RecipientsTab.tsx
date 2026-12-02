import { useState } from 'react';
import { RefreshIcon, ShieldIcon } from '../components/Icons';
import { useReminderStore } from '../state/useReminderStore';
import type { ChannelKind, PairingInviteCreated, Recipient } from '../types';
import { describeChannel, isHighEntropyTopic } from '../utils/reminderUtils';

export function RecipientsTab() {
  const recipients = useReminderStore((s) => s.recipients);
  const settings = useReminderStore((s) => s.settings);
  const testingChannel = useReminderStore((s) => s.testingChannel);
  const createInvite = useReminderStore((s) => s.createInvite);
  const acceptInvite = useReminderStore((s) => s.acceptInvite);
  const confirmConsent = useReminderStore((s) => s.confirmConsent);
  const changeRecipientStatus = useReminderStore((s) => s.changeRecipientStatus);
  const saveRecipientChannel = useReminderStore((s) => s.saveRecipientChannel);
  const generateRandomTopic = useReminderStore((s) => s.generateRandomTopic);
  const saveSecret = useReminderStore((s) => s.saveSecret);
  const triggerTestReminder = useReminderStore((s) => s.triggerTestReminder);
  const pushToast = useReminderStore((s) => s.pushToast);

  // 生成接收邀请
  const [myInviteName, setMyInviteName] = useState(settings.senderName || '我');
  const [inviteServer, setInviteServer] = useState(
    settings.receiveNtfyServer || 'https://ntfy.sh',
  );
  const [inviteConsent, setInviteConsent] = useState(false);
  const [createdInvite, setCreatedInvite] = useState<PairingInviteCreated | null>(null);

  // 导入对方一次性邀请链接
  const [importLink, setImportLink] = useState('');
  const [importCode, setImportCode] = useState('');
  const [importConsent, setImportConsent] = useState(false);

  // 编辑接收者渠道弹窗状态
  const [editingRec, setEditingRec] = useState<Recipient | null>(null);
  const [editName, setEditName] = useState('');
  const [editChannel, setEditChannel] = useState<ChannelKind>('desktop');
  const [editServer, setEditServer] = useState('https://ntfy.sh');
  const [editTopic, setEditTopic] = useState('');
  const [editSecret, setEditSecret] = useState('');

  const openChannelEditor = (r: Recipient) => {
    setEditingRec(r);
    setEditName(r.name);
    setEditChannel(r.channelKind);
    setEditServer(r.ntfyServer || 'https://ntfy.sh');
    setEditTopic(r.ntfyTopic || '');
    setEditSecret('');
  };

  const handleSaveChannel = async () => {
    if (!editingRec) return;
    const ok = await saveRecipientChannel({
      id: editingRec.id,
      name: editName,
      channelKind: editChannel,
      ntfyServer: editServer,
      ntfyTopic: editTopic,
    });
    if (ok && editSecret.trim()) {
      await saveSecret(`recipient:${editingRec.id}`, editSecret.trim());
    }
    if (ok) {
      setEditingRec(null);
    }
  };

  const handleCreateInvite = async (e: React.FormEvent) => {
    e.preventDefault();
    const inv = await createInvite(myInviteName, inviteServer, inviteConsent);
    if (inv) setCreatedInvite(inv);
  };

  const handleAcceptInvite = async (e: React.FormEvent) => {
    e.preventDefault();
    const ok = await acceptInvite(importLink, importCode, importConsent);
    if (ok) {
      setImportLink('');
      setImportCode('');
      setImportConsent(false);
    }
  };

  const copyText = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      pushToast('success', `已复制${label}`);
    } catch {
      pushToast('info', '请手动全选复制');
    }
  };

  return (
    <div className="panel-stack">
      <div className="callout info">
        <strong style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
          <ShieldIcon size={15} /> 双向同意与反骚扰设计
        </strong>
        <span>
          不支持通过猜测用户名或公开标识向陌生人发消息。添加接收者必须使用<strong>一次性邀请链接 + 配对码</strong>并经明确同意，且接收者可随时暂停、取消配对或屏蔽。
        </span>
      </div>

      {/* 已配对接收者列表 */}
      <section className="sub-card">
        <h3 className="sub-card-title">已配对接收对象</h3>
        <div className="recipient-list">
          {recipients.map((r) => {
            const ch = describeChannel(r.channelKind);
            return (
              <div key={r.id} className="recipient-item">
                <div className="compact-row">
                  <strong>
                    {r.name}
                    {r.isSelf ? '（本机）' : ''}
                  </strong>
                  <span className={`status-tag ${r.status}`}>
                    {r.status === 'active' && '已同意启用'}
                    {r.status === 'pending_consent' && '待确认同意'}
                    {r.status === 'paused' && '已暂停'}
                    {r.status === 'revoked' && '已取消配对'}
                    {r.status === 'blocked' && '已屏蔽'}
                  </span>
                </div>

                <div className="muted-caption">
                  渠道：{ch.label} · {ch.supportsOffline ? '离线可达' : '需客户端在线'}
                </div>

                <div className="rem-actions" style={{ marginTop: 6 }}>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => openChannelEditor(r)}
                  >
                    配置渠道
                  </button>

                  {r.status === 'active' && (
                    <button
                      type="button"
                      className="btn btn-xs"
                      disabled={testingChannel}
                      onClick={() => void triggerTestReminder(r.id)}
                    >
                      测试发送
                    </button>
                  )}

                  {r.status === 'pending_consent' && (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs"
                      onClick={() => void confirmConsent(r.id)}
                    >
                      确认同意接收
                    </button>
                  )}

                  {r.status === 'active' && (
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => void changeRecipientStatus(r.id, 'paused')}
                    >
                      暂停
                    </button>
                  )}

                  {r.status === 'paused' && (
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => void changeRecipientStatus(r.id, 'active')}
                    >
                      恢复
                    </button>
                  )}

                  {!r.isSelf && r.status !== 'revoked' && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs danger-text"
                      onClick={() => void changeRecipientStatus(r.id, 'revoked')}
                    >
                      取消配对
                    </button>
                  )}

                  {!r.isSelf && r.status !== 'blocked' && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs danger-text"
                      onClick={() => void changeRecipientStatus(r.id, 'blocked')}
                    >
                      屏蔽发送者
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* 编辑接收者渠道浮层 */}
      {editingRec && (
        <section className="sub-card highlight-border">
          <div className="compact-row">
            <h3 className="sub-card-title" style={{ margin: 0 }}>
              配置「{editingRec.name}」的投递渠道
            </h3>
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              onClick={() => setEditingRec(null)}
            >
              收起
            </button>
          </div>

          <div className="panel-stack" style={{ marginTop: 10 }}>
            <div className="field">
              <label htmlFor="rec-edit-name" className="field-label">
                备注名称
              </label>
              <input
                id="rec-edit-name"
                type="text"
                className="input input-sm"
                value={editName}
                onChange={(e) => setEditName(e.target.value)}
              />
            </div>

            <div className="field">
              <label htmlFor="rec-edit-channel" className="field-label">
                发送渠道（统一 DeliveryProvider）
              </label>
              <select
                id="rec-edit-channel"
                className="select select-sm"
                value={editChannel}
                onChange={(e) => setEditChannel(e.target.value as ChannelKind)}
              >
                {editingRec.isSelf && (
                  <option value="desktop">App 内与桌面系统通知（需客户端在线）</option>
                )}
                <option value="ntfy">ntfy 手机推送（支持离线送达）</option>
                <option value="wecom_bot">企业微信官方群机器人 Webhook（支持离线送达）</option>
              </select>
            </div>

            {editChannel === 'ntfy' && (
              <>
                <div className="field">
                  <label htmlFor="rec-ntfy-server" className="field-label">
                    ntfy 服务器地址（HTTPS）
                  </label>
                  <input
                    id="rec-ntfy-server"
                    type="url"
                    className="input input-sm"
                    value={editServer}
                    placeholder="https://ntfy.sh"
                    onChange={(e) => setEditServer(e.target.value)}
                  />
                </div>

                <div className="field">
                  <label htmlFor="rec-ntfy-topic" className="field-label">
                    高熵随机 Topic（禁止简单可猜名称）
                  </label>
                  <div className="inline-add-row">
                    <input
                      id="rec-ntfy-topic"
                      type="text"
                      className="input input-sm mono"
                      value={editTopic}
                      placeholder="点击右侧生成 24 位随机 Topic"
                      onChange={(e) => setEditTopic(e.target.value)}
                    />
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => {
                        void generateRandomTopic('cr_push').then(setEditTopic);
                      }}
                    >
                      <RefreshIcon size={13} />
                      随机生成
                    </button>
                  </div>
                  {editTopic && !isHighEntropyTopic(editTopic) && (
                    <p className="field-error">
                      Topic 长度需 ≥ 16 位且包含大小写字母与数字，不可使用简单单词
                    </p>
                  )}
                  <p className="field-hint">
                    安全提醒：公共 ntfy.sh 的 Topic 名称即订阅凭证，知道名称的人均可查看；高敏感场景请使用自托管服务并配置下方访问令牌。
                  </p>
                </div>

                <div className="field">
                  <label htmlFor="rec-ntfy-token" className="field-label">
                    可选认证令牌（存入系统钥匙串 / 凭据管理器）
                  </label>
                  <input
                    id="rec-ntfy-token"
                    type="password"
                    className="input input-sm"
                    placeholder={
                      editingRec.hasSecret ? '● 已安全存储（输入可覆盖）' : 'tk_...（可选）'
                    }
                    value={editSecret}
                    onChange={(e) => setEditSecret(e.target.value)}
                  />
                </div>
              </>
            )}

            {editChannel === 'wecom_bot' && (
              <div className="field">
                <label htmlFor="rec-wecom-key" className="field-label">
                  企业微信官方群机器人 Key（存入系统安全存储）
                </label>
                <input
                  id="rec-wecom-key"
                  type="password"
                  className="input input-sm"
                  placeholder={
                    editingRec.hasSecret
                      ? '● 已保存机器人 Key（输入可更新）'
                      : '粘贴企业微信官方机器人 key 参数'
                  }
                  value={editSecret}
                  onChange={(e) => setEditSecret(e.target.value)}
                />
                <p className="field-hint">
                  合规说明：个人微信好友无官方自动发消息 API。本工具严禁使用非官方协议、Hook 或模拟点击，绝不伪装“已发送到个人微信”；请使用企业微信官方机器人或 ntfy 手机推送。
                </p>
              </div>
            )}

            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={() => void handleSaveChannel()}
            >
              保存渠道设置
            </button>
          </div>
        </section>
      )}

      {/* 通过一次性邀请链接添加接收者 */}
      <form className="sub-card panel-stack" onSubmit={(e) => void handleAcceptInvite(e)}>
        <h3 className="sub-card-title">1. 输入对方的一次性邀请链接与配对码</h3>
        <div className="field">
          <label htmlFor="import-link" className="field-label">
            邀请链接（remindpair://v1/...）
          </label>
          <input
            id="import-link"
            type="text"
            className="input input-sm mono"
            placeholder="remindpair://v1/..."
            value={importLink}
            onChange={(e) => setImportLink(e.target.value)}
          />
        </div>
        <div className="field">
          <label htmlFor="import-code" className="field-label">
            一次性配对码
          </label>
          <input
            id="import-code"
            type="text"
            className="input input-sm mono"
            placeholder="PAIR-XXXX-XXXX-XXXX"
            value={importCode}
            onChange={(e) => setImportCode(e.target.value)}
          />
        </div>
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={importConsent}
            onChange={(e) => setImportConsent(e.target.checked)}
          />
          <span>我已确认对方本人知情并同意接收我发送的提醒消息</span>
        </label>
        <button
          type="submit"
          className="btn btn-sm btn-primary"
          disabled={!importLink.trim() || !importCode.trim()}
        >
          验证一次性配对码并添加
        </button>
      </form>

      {/* 生成我作为接收者的一次性邀请码 */}
      <form className="sub-card panel-stack" onSubmit={(e) => void handleCreateInvite(e)}>
        <h3 className="sub-card-title">2. 生成「允许对方提醒我」的一次性邀请码</h3>
        <div className="grid-2-compact">
          <div className="field">
            <label htmlFor="my-invite-name" className="field-label">
              我的展示昵称
            </label>
            <input
              id="my-invite-name"
              type="text"
              className="input input-sm"
              value={myInviteName}
              onChange={(e) => setMyInviteName(e.target.value)}
            />
          </div>
          <div className="field">
            <label htmlFor="my-invite-server" className="field-label">
              中继 ntfy 服务器
            </label>
            <input
              id="my-invite-server"
              type="url"
              className="input input-sm"
              value={inviteServer}
              onChange={(e) => setInviteServer(e.target.value)}
            />
          </div>
        </div>

        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={inviteConsent}
            onChange={(e) => setInviteConsent(e.target.checked)}
          />
          <span>我明确同意持有此一次性配对码的人向我发送提醒（我可随时暂停或取消配对）</span>
        </label>

        <button type="submit" className="btn btn-sm" disabled={!inviteConsent}>
          生成单次有效邀请链接与配对码
        </button>

        {createdInvite && (
          <div className="invite-result-box">
            <div className="compact-row">
              <span>
                一次性配对码：<strong className="mono">{createdInvite.oneTimeCode}</strong>
              </span>
              <button
                type="button"
                className="btn btn-xs"
                onClick={() => void copyText(createdInvite.oneTimeCode, '配对码')}
              >
                复制配对码
              </button>
            </div>
            <div className="mono invite-link-preview">{createdInvite.inviteLink}</div>
            <button
              type="button"
              className="btn btn-xs btn-primary"
              onClick={() => void copyText(createdInvite.inviteLink, '邀请链接')}
            >
              复制完整邀请链接发给信任的人
            </button>
          </div>
        )}
      </form>
    </div>
  );
}
