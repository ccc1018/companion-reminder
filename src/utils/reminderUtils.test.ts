import { describe, expect, it } from 'vitest';
import { createInMemoryPreviewBridge } from '../platform';
import {
  addDailySlot,
  computeLocalNextTriggerPreview,
  isHighEntropyTopic,
  MAX_CONTENT_LENGTH,
  normalizeDailySlots,
  removeDailySlot,
  updateDailySlot,
  validateMessageContent,
} from './reminderUtils';

describe('前端提醒表单、多时间槽位、配对与防重逻辑', () => {
  it('校验提醒内容必填与字数上限', () => {
    expect(validateMessageContent('   ')).not.toBeNull();
    expect(validateMessageContent('记得带钥匙')).toBeNull();
    expect(validateMessageContent('哈'.repeat(MAX_CONTENT_LENGTH + 1))).toContain('不能超过');
  });

  it('支持在同一天添加、修改、去重排序和删除多个提醒时间', () => {
    let slots = normalizeDailySlots(['21:00', '08:30', '21:00']);
    expect(slots).toEqual(['08:30', '21:00']);

    slots = addDailySlot(slots, '12:15');
    expect(slots).toEqual(['08:30', '12:15', '21:00']);

    slots = updateDailySlot(slots, 2, '07:45');
    expect(slots).toEqual(['07:45', '08:30', '12:15']);

    slots = removeDailySlot(slots, 1);
    expect(slots).toEqual(['07:45', '12:15']);
  });

  it('按本地时区计算单次与每日多时间提醒的下一次触发时刻', () => {
    const refNow = new Date(2027, 4, 10, 10, 0, 0, 0).getTime(); // 10:00
    const nextDaily = computeLocalNextTriggerPreview(
      'daily',
      null,
      ['08:00', '13:30', '20:00'],
      refNow,
    );
    expect(nextDaily).toBe(new Date(2027, 4, 10, 13, 30, 0, 0).getTime());

    // 过去时间的单次提醒返回 null
    expect(
      computeLocalNextTriggerPreview('once', '2020-01-01T09:00', [], refNow),
    ).toBeNull();
  });

  it('强制要求高熵随机 ntfy Topic，拒绝简单可猜名称', () => {
    expect(isHighEntropyTopic('my-topic')).toBe(false);
    expect(isHighEntropyTopic('12345678901234567890')).toBe(false);
    expect(isHighEntropyTopic('cr_push_9fK3xP7mQ2vR8nL4wZ6b')).toBe(true);
  });

  it('预览桥接验证一次性配对码同意流程、重复点击保护与取消配对阻断', async () => {
    const bridge = createInMemoryPreviewBridge();

    // 1. 生成一次性邀请并配对
    const inv = await bridge.createPairingInvite('阿林', 'https://ntfy.sh', true);
    const rec = await bridge.acceptPairingInvite(inv.inviteLink, inv.oneTimeCode, false);
    expect(rec.status).toBe('pending_consent');

    // 同一配对码二次导入报错
    await expect(
      bridge.acceptPairingInvite(inv.inviteLink, inv.oneTimeCode, true),
    ).rejects.toThrow(/已被使用/);

    // 未同意时无法发送
    const beforeConsent = await bridge.sendInstantMessage({
      recipientId: rec.id,
      content: '你好',
      idempotencyKey: 'k1',
    });
    expect(beforeConsent.outcome).toBe('failed');

    // 确认同意后发送成功，且相同幂等键第二次点击被拦截
    await bridge.confirmRecipientConsent(rec.id);
    const sent = await bridge.sendInstantMessage({
      recipientId: rec.id,
      content: '晚上一起吃饭',
      idempotencyKey: 'k_same',
    });
    expect(sent.outcome).toBe('sent');

    const dup = await bridge.sendInstantMessage({
      recipientId: rec.id,
      content: '晚上一起吃饭',
      idempotencyKey: 'k_same',
    });
    expect(dup.outcome).toBe('duplicate_ignored');

    // 取消配对后再次发送被阻断
    await bridge.setRecipientStatus(rec.id, 'revoked');
    const afterRevoke = await bridge.sendInstantMessage({
      recipientId: rec.id,
      content: '还能发吗',
      idempotencyKey: 'k_after_revoke',
    });
    expect(afterRevoke.outcome).toBe('failed');
  });
});
