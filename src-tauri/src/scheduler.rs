//! Rust 后端核心提醒调度引擎与持久发送队列处理器。
//!
//! 特点：
//! - 独立于前端窗口生命周期运行（窗口隐藏到托盘仍按秒级精度触发）；
//! - 启动时自动从 SQLite 恢复任务，并对离线/系统睡眠期间错过的提醒应用用户策略（跳过 / 立即补发 / 仅桌面通知）；
//! - 基于 `idempotency_key` 唯一约束保证绝不重复投递；
//! - 渠道失败区分“渠道未配置 / 不可重试错误 / 临时网络波动”，最多有限重试 3 次，绝不无限刷屏。

use crate::channels::{poll_ntfy_incoming_once, DeliveryPayload, DeliveryTransport};
use crate::db::{now_ms, Database, EnqueueOutcome};
use crate::models::{
    ChannelKind, InstantSendInput, InstantSendOutcome, InstantSendResult, MissedPolicy,
    RecipientStatus, ReminderStatus,
};
use crate::platform::DesktopNotifier;
use crate::time_calc::{compute_next_trigger_in_tz, validate_content};
use chrono::Local;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// 超过预定触发时间 2 分钟以上判定为“错过的提醒”（如关机重启或系统睡眠唤醒）。
pub const MISSED_GRACE_MS: i64 = 2 * 60 * 1000;

#[derive(Clone)]
pub struct SchedulerEngine {
    db: Database,
    transport: Arc<dyn DeliveryTransport>,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
}

impl SchedulerEngine {
    pub fn new(db: Database, transport: Arc<dyn DeliveryTransport>) -> Self {
        Self {
            db,
            transport,
            wake_signal: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    pub fn notify_wake(&self) {
        self.wake_signal.1.notify_all();
    }

    pub fn shutdown(&self) {
        if let Ok(mut stop) = self.wake_signal.0.lock() {
            *stop = true;
        }
        self.wake_signal.1.notify_all();
    }

    /// 启动后台常驻调度线程与可选 ntfy 收件轮询（不依赖主窗口打开）。
    pub fn spawn_background_loop(
        &self,
        notifier: Arc<dyn DesktopNotifier>,
        http: reqwest::Client,
        on_state_change: Arc<dyn Fn() + Send + Sync>,
    ) {
        let engine = self.clone();
        let wake = self.wake_signal.clone();

        std::thread::Builder::new()
            .name("reminder-scheduler".into())
            .spawn(move || {
                // 启动首轮：立即执行 SQLite 恢复与错过提醒处理
                if engine.tick(now_ms()).unwrap_or(0) > 0 {
                    on_state_change();
                }

                let mut last_ntfy_poll_ms = 0i64;
                let mut ntfy_cursor = "30s".to_string();

                loop {
                    {
                        let guard = wake.0.lock().unwrap_or_else(|e| e.into_inner());
                        if *guard {
                            return;
                        }
                        let (guard_after, _) = wake
                            .1
                            .wait_timeout(guard, Duration::from_secs(2))
                            .unwrap_or_else(|e| e.into_inner());
                        if *guard_after {
                            return;
                        }
                    }

                    let now = now_ms();
                    if let Ok(changed) = engine.tick(now) {
                        if changed > 0 {
                            on_state_change();
                        }
                    }

                    // 每 12 秒温和轮询一次外部 ntfy 收件订阅（若用户已启用）
                    if now - last_ntfy_poll_ms >= 12_000 {
                        last_ntfy_poll_ms = now;
                        if let Ok((accepted, latest_id)) = poll_ntfy_incoming_once(
                            &engine.db,
                            notifier.as_ref(),
                            &http,
                            &ntfy_cursor,
                        ) {
                            if let Some(id) = latest_id {
                                ntfy_cursor = id;
                            }
                            if accepted > 0 {
                                on_state_change();
                            }
                        }
                    }
                }
            })
            .expect("failed to spawn reminder scheduler thread");
    }

    /// 单步执行一次调度扫描与发送队列消费（返回产生状态变更的条数，便于在单测中确定性驱动任意时间点）。
    pub fn tick(&self, now: i64) -> Result<usize, String> {
        let mut mutations = 0usize;
        mutations += self.evaluate_due_reminders(now)?;
        mutations += self.process_due_jobs(now)?;
        Ok(mutations)
    }

    fn evaluate_due_reminders(&self, now: i64) -> Result<usize, String> {
        let settings = self.db.get_settings()?;
        let reminders = self.db.list_reminders()?;
        let mut changed = 0usize;

        for rem in reminders {
            if rem.status != ReminderStatus::Active {
                continue;
            }
            let Some(due_ms) = rem.next_trigger_at else {
                continue;
            };
            if due_ms > now {
                continue;
            }

            changed += 1;
            let is_missed = now - due_ms > MISSED_GRACE_MS;

            // 计算下一个严格晚于当前时刻（或原触发点）的未来触发时间
            let anchor = now.max(due_ms);
            let next_future = compute_next_trigger_in_tz(
                &Local,
                rem.repeat_mode,
                rem.once_local.as_deref(),
                &rem.daily_times,
                anchor,
            )?;
            let next_status = if next_future.is_some() {
                ReminderStatus::Active
            } else {
                ReminderStatus::Completed
            };

            let Some(recipient) = self.db.get_recipient(&rem.recipient_id)? else {
                self.db.record_reminder_schedule_advance(
                    &rem.id,
                    ReminderStatus::Paused,
                    next_future,
                    now,
                    "blocked_unpaired",
                    "接收者不存在，已自动暂停该提醒",
                )?;
                continue;
            };

            if recipient.status != RecipientStatus::Active || recipient.consented_at.is_none() {
                self.db.record_reminder_schedule_advance(
                    &rem.id,
                    next_status,
                    next_future,
                    now,
                    "blocked_unpaired",
                    "接收者尚未同意或已暂停/取消配对，本次未发送",
                )?;
                continue;
            }

            let idem_key = format!("sched:{}:{}", rem.id, due_ms);

            if is_missed {
                match settings.missed_policy {
                    MissedPolicy::Skip => {
                        self.db.record_reminder_schedule_advance(
                            &rem.id,
                            next_status,
                            next_future,
                            now,
                            "skipped_missed",
                            "离线或系统睡眠期间错过原定时间，已按策略跳过",
                        )?;
                    }
                    MissedPolicy::FireNow => {
                        self.db.record_reminder_schedule_advance(
                            &rem.id,
                            next_status,
                            next_future,
                            now,
                            "queued",
                            "检测到错过的提醒，正在立即补发",
                        )?;
                        self.db.enqueue_job(
                            &idem_key,
                            "missed_recovery",
                            Some(&rem.id),
                            &recipient.id,
                            &rem.content,
                            recipient.channel_kind,
                            "normal",
                            due_ms,
                            3,
                            now,
                        )?;
                    }
                    MissedPolicy::DesktopOnly => {
                        self.db.record_reminder_schedule_advance(
                            &rem.id,
                            next_status,
                            next_future,
                            now,
                            "desktop_missed",
                            "错过原定时间，已转为仅本机桌面通知",
                        )?;
                        let note = format!("【错过的提醒 · 原定发给 {}】{}", recipient.name, rem.content);
                        self.db.enqueue_job(
                            &idem_key,
                            "missed_recovery",
                            Some(&rem.id),
                            "self",
                            &note,
                            ChannelKind::Desktop,
                            "desktop_only",
                            due_ms,
                            1,
                            now,
                        )?;
                    }
                }
            } else {
                self.db.record_reminder_schedule_advance(
                    &rem.id,
                    next_status,
                    next_future,
                    now,
                    "queued",
                    "已到点进入发送队列",
                )?;
                self.db.enqueue_job(
                    &idem_key,
                    "scheduled",
                    Some(&rem.id),
                    &recipient.id,
                    &rem.content,
                    recipient.channel_kind,
                    "normal",
                    due_ms,
                    3,
                    now,
                )?;
            }
        }

        Ok(changed)
    }

    fn process_due_jobs(&self, now: i64) -> Result<usize, String> {
        let settings = self.db.get_settings()?;
        let jobs = self.db.fetch_due_jobs(now, 25)?;
        if jobs.is_empty() {
            return Ok(0);
        }

        for job in jobs {
            let target_recipient = if job.delivery_mode == "desktop_only" {
                self.db.get_recipient("self")?
            } else {
                self.db.get_recipient(&job.recipient_id)?
            };

            let Some(recipient) = target_recipient else {
                let (msg, _) = self.db.record_job_failure(&job, false, "接收者已被移除", now)?;
                if let Some(rem_id) = &job.reminder_id {
                    let _ = self.db.update_reminder_last_result(rem_id, "blocked_unpaired", &msg, now);
                }
                continue;
            };

            if job.delivery_mode != "desktop_only"
                && (recipient.status != RecipientStatus::Active || recipient.consented_at.is_none())
            {
                let (msg, _) = self.db.record_job_failure(
                    &job,
                    false,
                    "接收者已取消配对、暂停或未确认同意，已中止投递",
                    now,
                )?;
                if let Some(rem_id) = &job.reminder_id {
                    let _ = self.db.update_reminder_last_result(rem_id, "blocked_unpaired", &msg, now);
                }
                continue;
            }

            let effective_channel = if job.delivery_mode == "desktop_only" {
                ChannelKind::Desktop
            } else {
                recipient.channel_kind
            };

            let payload = DeliveryPayload {
                dedup_key: &job.idempotency_key,
                sender_name: &settings.sender_name,
                content: &job.content,
                timestamp_ms: now,
            };

            match self
                .transport
                .deliver(effective_channel, &payload, &recipient, &settings)
            {
                Ok(receipt) => {
                    self.db.mark_job_sent(&job.id, now)?;
                    if let Some(rem_id) = &job.reminder_id {
                        let status_code = if job.delivery_mode == "desktop_only" {
                            "desktop_missed"
                        } else {
                            "sent"
                        };
                        self.db
                            .update_reminder_last_result(rem_id, status_code, &receipt, now)?;
                    }
                }
                Err(err) => {
                    let (final_msg, will_retry) = self.db.record_job_failure(
                        &job,
                        err.is_retryable(),
                        err.message(),
                        now,
                    )?;
                    if let Some(rem_id) = &job.reminder_id {
                        let status_code = if err.is_unconfigured() {
                            "channel_unconfigured"
                        } else if will_retry {
                            "retrying"
                        } else {
                            "failed"
                        };
                        self.db
                            .update_reminder_last_result(rem_id, status_code, &final_msg, now)?;
                    }
                }
            }
        }

        Ok(1)
    }

    /// 立即向指定已同意接收者发送消息（带幂等键去重、配对校验、频率上限保护与明确状态区分）。
    pub fn send_instant(&self, input: InstantSendInput, now: i64) -> Result<InstantSendResult, String> {
        let content = validate_content(&input.content)?;
        let idem_raw = input.idempotency_key.trim();
        if idem_raw.is_empty() {
            return Err("缺少防重幂等键".into());
        }
        let idem_key = format!("instant:{idem_raw}");

        let recipient = self
            .db
            .get_recipient(&input.recipient_id)?
            .ok_or_else(|| "未找到指定的接收者".to_string())?;

        if let Some(existing) = self.db.get_job_by_idempotency(&idem_key)? {
            return Ok(InstantSendResult {
                outcome: InstantSendOutcome::DuplicateIgnored,
                job_id: Some(existing.id),
                channel_kind: recipient.channel_kind,
                message: "已拦截重复提交，消息不会重复发送".into(),
                timestamp: now,
            });
        }

        if recipient.status != RecipientStatus::Active || recipient.consented_at.is_none() {
            return Ok(InstantSendResult {
                outcome: InstantSendOutcome::Failed,
                job_id: None,
                channel_kind: recipient.channel_kind,
                message: "接收者尚未确认同意，或已暂停 / 取消配对，无法投递".into(),
                timestamp: now,
            });
        }

        let settings = self.db.get_settings()?;
        let sent_last_hour = self.db.count_outgoing_since(now - 3_600_000)?;
        if sent_last_hour >= settings.hourly_send_limit {
            return Ok(InstantSendResult {
                outcome: InstantSendOutcome::Failed,
                job_id: None,
                channel_kind: recipient.channel_kind,
                message: format!(
                    "已达到每小时发送频率上限（{} 条/小时），请稍后再发以免打扰对方",
                    settings.hourly_send_limit
                ),
                timestamp: now,
            });
        }

        let job = match self.db.enqueue_job(
            &idem_key,
            "instant",
            None,
            &recipient.id,
            &content,
            recipient.channel_kind,
            "normal",
            now,
            3,
            now,
        )? {
            EnqueueOutcome::Duplicate(existing) => {
                return Ok(InstantSendResult {
                    outcome: InstantSendOutcome::DuplicateIgnored,
                    job_id: Some(existing.id),
                    channel_kind: recipient.channel_kind,
                    message: "已拦截重复提交，消息不会重复发送".into(),
                    timestamp: now,
                });
            }
            EnqueueOutcome::Enqueued(j) => j,
        };

        let payload = DeliveryPayload {
            dedup_key: &job.idempotency_key,
            sender_name: &settings.sender_name,
            content: &content,
            timestamp_ms: now,
        };

        match self
            .transport
            .deliver(recipient.channel_kind, &payload, &recipient, &settings)
        {
            Ok(receipt) => {
                self.db.mark_job_sent(&job.id, now)?;
                Ok(InstantSendResult {
                    outcome: InstantSendOutcome::Sent,
                    job_id: Some(job.id),
                    channel_kind: recipient.channel_kind,
                    message: receipt,
                    timestamp: now,
                })
            }
            Err(err) => {
                let (final_msg, _) = self.db.record_job_failure(
                    &job,
                    err.is_retryable(),
                    err.message(),
                    now,
                )?;
                let outcome = if err.is_unconfigured() {
                    InstantSendOutcome::ChannelUnconfigured
                } else {
                    InstantSendOutcome::Failed
                };
                Ok(InstantSendResult {
                    outcome,
                    job_id: Some(job.id),
                    channel_kind: recipient.channel_kind,
                    message: final_msg,
                    timestamp: now,
                })
            }
        }
    }

    /// 发送测试提醒（可指定接收对象以测试本机通知、ntfy 手机推送或企业微信官方机器人）。
    pub fn send_test_reminder(
        &self,
        recipient_id: &str,
        now: i64,
    ) -> Result<InstantSendResult, String> {
        let test_input = InstantSendInput {
            recipient_id: recipient_id.to_string(),
            content: "这是一条测试提醒：系统通知与推送通道工作正常。".into(),
            idempotency_key: format!("test_{}", uuid::Uuid::new_v4().simple()),
        };
        self.send_instant(test_input, now)
    }
}
