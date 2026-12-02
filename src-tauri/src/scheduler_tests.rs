//! 提醒调度、SQLite 恢复、夏令时边界、幂等防重、配对撤销与有限重试完整测试集。

use crate::channels::{
    build_http_client, validate_https_url, DeliveryError, DeliveryPayload, DeliveryTransport,
    RealDeliveryTransport,
};
use crate::db::{validate_high_entropy_topic, Database};
use crate::models::{
    AppSettings, ChannelKind, InstantSendInput, InstantSendOutcome, MissedPolicy, Recipient,
    RecipientStatus, ReminderStatus, RepeatMode, UpsertReminderInput,
};
use crate::platform::RecordingNotifier;
use crate::scheduler::{SchedulerEngine, MISSED_GRACE_MS};
use crate::time_calc::{
    compute_next_trigger_in_tz, is_within_quiet_hours_in_tz, normalize_daily_times,
    parse_once_local_in_tz,
};
use chrono::{FixedOffset, Local, TimeZone};
use chrono_tz::America::New_York;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct CountingTransport {
    calls: AtomicUsize,
    mode: Mutex<TransportMode>,
}

#[derive(Clone)]
enum TransportMode {
    AlwaysOk,
    TransientThenOk { fail_times: usize },
    AlwaysTransient(String),
}

impl CountingTransport {
    fn new(mode: TransportMode) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            mode: Mutex::new(mode),
        })
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl DeliveryTransport for CountingTransport {
    fn deliver(
        &self,
        _channel: ChannelKind,
        _payload: &DeliveryPayload<'_>,
        _recipient: &Recipient,
        _settings: &AppSettings,
    ) -> Result<String, DeliveryError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let mode = self.mode.lock().unwrap().clone();
        match mode {
            TransportMode::AlwaysOk => Ok("模拟渠道投递成功".into()),
            TransportMode::TransientThenOk { fail_times } => {
                if n <= fail_times {
                    Err(DeliveryError::Transient("模拟临时网络超时".into()))
                } else {
                    Ok("重试后成功送达".into())
                }
            }
            TransportMode::AlwaysTransient(msg) => Err(DeliveryError::Transient(msg)),
        }
    }
}

#[test]
fn once_reminder_triggers_once_and_marks_completed() {
    let db = Database::open_in_memory().unwrap();
    let transport = CountingTransport::new(TransportMode::AlwaysOk);
    let scheduler = SchedulerEngine::new(db.clone(), transport.clone());

    let base_dt = Local::now() + chrono::Duration::hours(2);
    let target_str = base_dt.format("%Y-%m-%dT%H:%M").to_string();
    let target_ms = parse_once_local_in_tz(&Local, &target_str).unwrap();
    let create_now = target_ms - 3600_000;

    let rem = db
        .upsert_reminder(
            UpsertReminderInput {
                id: None,
                content: "下午三点记得交周报".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Once,
                once_local: Some(target_str),
                daily_times: vec![],
            },
            "Local",
            create_now,
        )
        .unwrap();

    // 到点前不会触发
    scheduler.tick(target_ms - 1_000).unwrap();
    assert_eq!(transport.call_count(), 0);

    // 准点触发：发送 1 次并转为 Completed
    scheduler.tick(target_ms + 500).unwrap();
    assert_eq!(transport.call_count(), 1);

    let updated = db.get_reminder(&rem.id).unwrap().unwrap();
    assert_eq!(updated.status, ReminderStatus::Completed);
    assert_eq!(updated.last_result_status.as_deref(), Some("sent"));
    assert!(updated.next_trigger_at.is_none());

    // 后续再次 tick 不会重复触发
    scheduler.tick(target_ms + 60_000).unwrap();
    assert_eq!(transport.call_count(), 1);
}

#[test]
fn daily_multi_time_reminder_triggers_all_slots_in_order() {
    let db = Database::open_in_memory().unwrap();
    let transport = CountingTransport::new(TransportMode::AlwaysOk);
    let scheduler = SchedulerEngine::new(db.clone(), transport.clone());

    let slots = normalize_daily_times(&[
        "20:30".to_string(),
        "08:00".to_string(),
        "12:30".to_string(),
        "08:00".to_string(), // 重复项应被自动去重
    ])
    .unwrap();
    assert_eq!(slots, vec!["08:00", "12:30", "20:30"]);

    let morning_07 = Local
        .with_ymd_and_hms(2027, 5, 10, 7, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    let rem = db
        .upsert_reminder(
            UpsertReminderInput {
                id: None,
                content: "按时喝水与拉伸".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Daily,
                once_local: None,
                daily_times: slots,
            },
            "Local",
            morning_07,
        )
        .unwrap();

    let t_0800 = Local
        .with_ymd_and_hms(2027, 5, 10, 8, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let t_1230 = Local
        .with_ymd_and_hms(2027, 5, 10, 12, 30, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let t_2030 = Local
        .with_ymd_and_hms(2027, 5, 10, 20, 30, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let next_day_0800 = Local
        .with_ymd_and_hms(2027, 5, 11, 8, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    assert_eq!(rem.next_trigger_at, Some(t_0800));

    // 触发 08:00 -> 下一次自动指向当天 12:30
    scheduler.tick(t_0800 + 1_000).unwrap();
    assert_eq!(transport.call_count(), 1);
    assert_eq!(
        db.get_reminder(&rem.id).unwrap().unwrap().next_trigger_at,
        Some(t_1230)
    );

    // 触发 12:30 -> 下一次自动指向当天 20:30
    scheduler.tick(t_1230 + 1_000).unwrap();
    assert_eq!(transport.call_count(), 2);
    assert_eq!(
        db.get_reminder(&rem.id).unwrap().unwrap().next_trigger_at,
        Some(t_2030)
    );

    // 触发 20:30 -> 下一次自动指向次日 08:00
    scheduler.tick(t_2030 + 1_000).unwrap();
    assert_eq!(transport.call_count(), 3);
    assert_eq!(
        db.get_reminder(&rem.id).unwrap().unwrap().next_trigger_at,
        Some(next_day_0800)
    );
}

#[test]
fn pause_resume_edit_and_delete_reminder_lifecycle() {
    let db = Database::open_in_memory().unwrap();
    let transport = CountingTransport::new(TransportMode::AlwaysOk);
    let scheduler = SchedulerEngine::new(db.clone(), transport.clone());

    let start_ms = Local
        .with_ymd_and_hms(2027, 6, 1, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let slot_10 = Local
        .with_ymd_and_hms(2027, 6, 1, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    let rem = db
        .upsert_reminder(
            UpsertReminderInput {
                id: None,
                content: "原始提醒文案".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Daily,
                once_local: None,
                daily_times: vec!["10:00".into()],
            },
            "Local",
            start_ms,
        )
        .unwrap();

    // 1. 暂停后即使到达 10:00 也不触发
    db.set_reminder_status(&rem.id, ReminderStatus::Paused, start_ms + 1_000)
        .unwrap();
    scheduler.tick(slot_10 + 5_000).unwrap();
    assert_eq!(transport.call_count(), 0);

    // 2. 编辑提醒内容与时间（改为 11:30）并自动恢复启用
    let edited = db
        .upsert_reminder(
            UpsertReminderInput {
                id: Some(rem.id.clone()),
                content: "修改后的提醒文案".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Daily,
                once_local: None,
                daily_times: vec!["11:30".into()],
            },
            "Local",
            slot_10 + 10_000,
        )
        .unwrap();
    assert_eq!(edited.content, "修改后的提醒文案");
    assert_eq!(edited.status, ReminderStatus::Active);

    // 3. 测试暂停后再恢复（验证 set_reminder_status Active 重新计算未来触发点）
    db.set_reminder_status(&rem.id, ReminderStatus::Paused, slot_10 + 20_000)
        .unwrap();
    // 注意 set_reminder_status 使用真实当前时间重算，只要是 Daily 必定成功恢复为 Active
    let resumed = db
        .set_reminder_status(&rem.id, ReminderStatus::Active, slot_10 + 30_000)
        .unwrap();
    assert_eq!(resumed.status, ReminderStatus::Active);

    // 4. 删除提醒后列表为空
    db.delete_reminder(&rem.id).unwrap();
    assert!(db.get_reminder(&rem.id).unwrap().is_none());
}

#[test]
fn app_restart_recovers_tasks_from_sqlite_and_honors_missed_policies() {
    let temp_dir = std::env::temp_dir().join(format!(
        "cr_sqlite_test_{}",
        uuid::Uuid::new_v4().simple()
    ));
    let db_path = temp_dir.join("reminders.sqlite3");

    let t0 = Local
        .with_ymd_and_hms(2027, 7, 1, 8, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let due_0900 = Local
        .with_ymd_and_hms(2027, 7, 1, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    let rem1_id: String;
    {
        // 第一次进程生命周期：写入磁盘 SQLite 并设为「错过时跳过」
        let db1 = Database::open(&db_path).unwrap();
        let mut s = db1.get_settings().unwrap();
        s.missed_policy = MissedPolicy::Skip;
        db1.save_settings(s).unwrap();

        let rem = db1
            .upsert_reminder(
                UpsertReminderInput {
                    id: None,
                    content: "晨间提醒".into(),
                    recipient_id: "self".into(),
                    repeat_mode: RepeatMode::Once,
                    once_local: Some("2027-07-01T09:00".into()),
                    daily_times: vec![],
                },
                "Local",
                t0,
            )
            .unwrap();
        rem1_id = rem.id;
    }

    // 模拟 App 退出错过 30 分钟后重新打开同一个 SQLite 文件（策略 = Skip）
    let wake_late = due_0900 + MISSED_GRACE_MS + 30 * 60_000;
    {
        let db2 = Database::open(&db_path).unwrap();
        let transport = CountingTransport::new(TransportMode::AlwaysOk);
        let scheduler = SchedulerEngine::new(db2.clone(), transport.clone());

        scheduler.tick(wake_late).unwrap();
        assert_eq!(transport.call_count(), 0, "Skip 策略下不应补发");
        let after = db2.get_reminder(&rem1_id).unwrap().unwrap();
        assert_eq!(after.status, ReminderStatus::Completed);
        assert_eq!(after.last_result_status.as_deref(), Some("skipped_missed"));

        // 再测试「错过后立即补发（FireNow）」策略
        let mut s = db2.get_settings().unwrap();
        s.missed_policy = MissedPolicy::FireNow;
        db2.save_settings(s).unwrap();

        let rem2 = db2
            .upsert_reminder(
                UpsertReminderInput {
                    id: None,
                    content: "需要补发的重要提醒".into(),
                    recipient_id: "self".into(),
                    repeat_mode: RepeatMode::Once,
                    once_local: Some("2027-07-01T10:00".into()),
                    daily_times: vec![],
                },
                "Local",
                t0,
            )
            .unwrap();

        let due_1000 = Local
            .with_ymd_and_hms(2027, 7, 1, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        scheduler.tick(due_1000 + MISSED_GRACE_MS + 600_000).unwrap();
        assert_eq!(transport.call_count(), 1, "FireNow 策略应立即补发一次");
        assert_eq!(
            db2.get_reminder(&rem2.id)
                .unwrap()
                .unwrap()
                .last_result_status
                .as_deref(),
            Some("sent")
        );
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn timezone_and_dst_spring_forward_and_fall_back_boundaries() {
    // 1. 纽约时区 2026-03-08 夏令时春进（Spring Forward）：02:00 直接跳到 03:00，02:30 不存在
    let before_spring = New_York
        .with_ymd_and_hms(2026, 3, 8, 1, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let expected_0300_edt = New_York
        .with_ymd_and_hms(2026, 3, 8, 3, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    let spring_next = compute_next_trigger_in_tz(
        &New_York,
        RepeatMode::Daily,
        None,
        &["02:30".to_string()],
        before_spring,
    )
    .unwrap()
    .expect("夏令时跳变日不应丢失提醒");
    assert_eq!(
        spring_next, expected_0300_edt,
        "不存在的 02:30 应安全顺延到跳变后的首个有效时刻 03:00 EDT"
    );

    // 2. 纽约时区 2026-11-01 夏令时回拨（Fall Back）：01:30 出现两次（EDT 与 EST）
    let before_fall = New_York
        .with_ymd_and_hms(2026, 11, 1, 0, 30, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let first_0130 = New_York
        .with_ymd_and_hms(2026, 11, 1, 1, 30, 0)
        .earliest()
        .unwrap()
        .timestamp_millis();
    let next_day_0130 = New_York
        .with_ymd_and_hms(2026, 11, 2, 1, 30, 0)
        .single()
        .unwrap()
        .timestamp_millis();

    let fall_first = compute_next_trigger_in_tz(
        &New_York,
        RepeatMode::Daily,
        None,
        &["01:30".to_string()],
        before_fall,
    )
    .unwrap()
    .unwrap();
    assert_eq!(fall_first, first_0130);

    // 触发过第一次 01:30 后，下一次应为次日 01:30，而不会在同一天回拨的第二个 01:30 重复响铃
    let fall_after_trigger = compute_next_trigger_in_tz(
        &New_York,
        RepeatMode::Daily,
        None,
        &["01:30".to_string()],
        fall_first,
    )
    .unwrap()
    .unwrap();
    assert_eq!(fall_after_trigger, next_day_0130);

    // 3. 不同固定时区偏移与跨午夜免打扰（22:00–08:00）验证
    let tz_plus8 = FixedOffset::east_opt(8 * 3600).unwrap();
    let night_23 = tz_plus8
        .with_ymd_and_hms(2026, 8, 1, 23, 15, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let noon_12 = tz_plus8
        .with_ymd_and_hms(2026, 8, 1, 12, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    assert!(is_within_quiet_hours_in_tz(&tz_plus8, night_23, true, "22:00", "08:00"));
    assert!(!is_within_quiet_hours_in_tz(&tz_plus8, noon_12, true, "22:00", "08:00"));
}

#[test]
fn duplicate_click_idempotency_key_prevents_double_send() {
    let db = Database::open_in_memory().unwrap();
    let transport = CountingTransport::new(TransportMode::AlwaysOk);
    let scheduler = SchedulerEngine::new(db, transport.clone());

    let now = 1_780_000_000_000;
    let first = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: "self".into(),
                content: "出门记得带伞".into(),
                idempotency_key: "click_token_abc123".into(),
            },
            now,
        )
        .unwrap();
    assert_eq!(first.outcome, InstantSendOutcome::Sent);
    assert_eq!(transport.call_count(), 1);

    // 模拟双击或网络重传携带相同幂等键
    let second = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: "self".into(),
                content: "出门记得带伞".into(),
                idempotency_key: "click_token_abc123".into(),
            },
            now + 120,
        )
        .unwrap();
    assert_eq!(second.outcome, InstantSendOutcome::DuplicateIgnored);
    assert_eq!(transport.call_count(), 1, "底层渠道绝不能被调用第二次");
}

#[test]
fn one_time_pairing_consent_and_unpair_blocks_delivery() {
    let db = Database::open_in_memory().unwrap();
    let transport = CountingTransport::new(TransportMode::AlwaysOk);
    let scheduler = SchedulerEngine::new(db.clone(), transport.clone());
    let now = 1_780_000_000_000;

    // 未勾选明确同意时拒绝生成邀请
    assert!(db
        .create_pairing_invite("小夏", "https://ntfy.sh", false)
        .is_err());

    let invite = db
        .create_pairing_invite("小夏", "https://ntfy.sh", true)
        .unwrap();

    // 导入邀请但尚未确认同意（recipient_consented = false）
    let pending = db
        .accept_invite_link(&invite.invite_link, &invite.one_time_code, false, now)
        .unwrap();
    assert_eq!(pending.status, RecipientStatus::PendingConsent);

    // 同一个一次性配对码绝不能被第二次兑换
    assert!(db
        .accept_invite_link(&invite.invite_link, &invite.one_time_code, true, now + 10)
        .is_err());

    // 未同意状态下尝试发送必须被拦截
    let blocked_res = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: pending.id.clone(),
                content: "未同意前发消息".into(),
                idempotency_key: "idem_unconsented".into(),
            },
            now + 20,
        )
        .unwrap();
    assert_eq!(blocked_res.outcome, InstantSendOutcome::Failed);
    assert_eq!(transport.call_count(), 0);

    // 明确确认同意后允许发送
    db.confirm_recipient_consent(&pending.id, now + 30).unwrap();
    let ok_res = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: pending.id.clone(),
                content: "已同意后发消息".into(),
                idempotency_key: "idem_consented".into(),
            },
            now + 40,
        )
        .unwrap();
    assert_eq!(ok_res.outcome, InstantSendOutcome::Sent);
    assert_eq!(transport.call_count(), 1);

    // 接收者取消配对（Revoked）后，立即发送与定时提醒均无法再投递
    db.update_recipient_status(&pending.id, RecipientStatus::Revoked, now + 50)
        .unwrap();
    let after_revoke = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: pending.id.clone(),
                content: "取消配对后再发".into(),
                idempotency_key: "idem_after_revoke".into(),
            },
            now + 60,
        )
        .unwrap();
    assert_eq!(after_revoke.outcome, InstantSendOutcome::Failed);
    assert_eq!(transport.call_count(), 1);
}

#[test]
fn channel_unconfigured_and_transient_errors_retry_safely_with_upper_bound() {
    // 1. 渠道未配置时明确返回 ChannelUnconfigured 且不盲目重试
    let db1 = Database::open_in_memory().unwrap();
    let notifier = Arc::new(RecordingNotifier::default());
    let real_transport = Arc::new(RealDeliveryTransport::with_secret_reader(
        db1.clone(),
        notifier.clone(),
        build_http_client(),
        Arc::new(|_| Ok(None)),
    ));
    let sched_real = SchedulerEngine::new(db1.clone(), real_transport);

    db1.update_recipient_channel(
        "self",
        "我自己",
        ChannelKind::WecomBot,
        "https://ntfy.sh",
        "",
        1_000,
    )
    .unwrap();
    let unconf = sched_real
        .send_instant(
            InstantSendInput {
                recipient_id: "self".into(),
                content: "测试未配置企业微信 Key".into(),
                idempotency_key: "idem_wecom_missing".into(),
            },
            2_000,
        )
        .unwrap();
    assert_eq!(unconf.outcome, InstantSendOutcome::ChannelUnconfigured);

    // 2. 临时网络错误最多重试 3 次（15s -> 45s 退避），绝不无限刷屏
    let db2 = Database::open_in_memory().unwrap();
    let failing = CountingTransport::new(TransportMode::AlwaysTransient("网关 503 超时".into()));
    let sched_retry = SchedulerEngine::new(db2.clone(), failing.clone());

    let t_future = Local::now() + chrono::Duration::hours(1);
    let once_str = t_future.format("%Y-%m-%dT%H:%M").to_string();
    let due_ms = parse_once_local_in_tz(&Local, &once_str).unwrap();

    let rem = db2
        .upsert_reminder(
            UpsertReminderInput {
                id: None,
                content: "测试重试上限".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Once,
                once_local: Some(once_str),
                daily_times: vec![],
            },
            "Local",
            due_ms - 60_000,
        )
        .unwrap();

    // 第 1 次尝试（t = due_ms）
    sched_retry.tick(due_ms).unwrap();
    assert_eq!(failing.call_count(), 1);
    assert_eq!(
        db2.get_reminder(&rem.id).unwrap().unwrap().last_result_status.as_deref(),
        Some("retrying")
    );

    // 5 秒后尚未到达 15s 退避窗口：不提前刷屏
    sched_retry.tick(due_ms + 5_000).unwrap();
    assert_eq!(failing.call_count(), 1);

    // 第 2 次尝试（t = due_ms + 15s）
    sched_retry.tick(due_ms + 15_000).unwrap();
    assert_eq!(failing.call_count(), 2);

    // 第 3 次尝试（t = due_ms + 15s + 45s = +60s）-> 达到上限标记 failed
    sched_retry.tick(due_ms + 60_000).unwrap();
    assert_eq!(failing.call_count(), 3);
    let final_rem = db2.get_reminder(&rem.id).unwrap().unwrap();
    assert_eq!(final_rem.last_result_status.as_deref(), Some("failed"));

    // 之后无论再过多久都不会继续无限重试
    sched_retry.tick(due_ms + 600_000).unwrap();
    assert_eq!(failing.call_count(), 3);

    // 3. 临时失败 1 次后恢复正常，第 2 次退避重试（+15s）成功送达
    let db3 = Database::open_in_memory().unwrap();
    let flaky = CountingTransport::new(TransportMode::TransientThenOk { fail_times: 1 });
    let sched_flaky = SchedulerEngine::new(db3.clone(), flaky.clone());
    let rem_flaky = db3
        .upsert_reminder(
            UpsertReminderInput {
                id: None,
                content: "网络恢复后重试成功".into(),
                recipient_id: "self".into(),
                repeat_mode: RepeatMode::Once,
                once_local: Some(t_future.format("%Y-%m-%dT%H:%M").to_string()),
                daily_times: vec![],
            },
            "Local",
            due_ms - 60_000,
        )
        .unwrap();
    sched_flaky.tick(due_ms).unwrap();
    assert_eq!(flaky.call_count(), 1);
    sched_flaky.tick(due_ms + 15_000).unwrap();
    assert_eq!(flaky.call_count(), 2);
    assert_eq!(
        db3.get_reminder(&rem_flaky.id).unwrap().unwrap().last_result_status.as_deref(),
        Some("sent")
    );
}

#[test]
fn receiver_inbox_supports_acknowledge_snooze_and_security_validators() {
    assert!(validate_high_entropy_topic("simple").is_err());
    assert!(validate_high_entropy_topic("aaaaaaaaaaaaaaaaaaaa").is_err());
    assert!(validate_high_entropy_topic("cr_push_8Km2Qx9Vp4Lz7Nw3Rt6Yb").is_ok());
    assert!(validate_https_url("https://ntfy.sh").is_ok());
    assert!(validate_https_url("http://insecure.example.com").is_err());

    let db = Database::open_in_memory().unwrap();
    // 关闭免打扰以确保任意时刻测试收件状态均为 unread
    let mut s = db.get_settings().unwrap();
    s.quiet_hours_enabled = false;
    db.save_settings(s).unwrap();

    let notifier = Arc::new(RecordingNotifier::default());
    let transport = Arc::new(RealDeliveryTransport::with_secret_reader(
        db.clone(),
        notifier.clone(),
        build_http_client(),
        Arc::new(|_| Ok(None)),
    ));
    let scheduler = SchedulerEngine::new(db.clone(), transport);

    let t0 = 1_780_000_000_000;
    let res = scheduler
        .send_instant(
            InstantSendInput {
                recipient_id: "self".into(),
                content: "起来活动一下手腕".into(),
                idempotency_key: "inbox_flow_1".into(),
            },
            t0,
        )
        .unwrap();
    assert_eq!(res.outcome, InstantSendOutcome::Sent);
    assert_eq!(notifier.sent.lock().unwrap().len(), 1);

    let inbox = db.list_inbox(10).unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].status, "unread");

    // 选择「稍后提醒」（默认 10 分钟）
    let snooze_due = db.snooze_inbox(&inbox[0].id, None, t0 + 1_000).unwrap();
    assert_eq!(snooze_due, t0 + 1_000 + 10 * 60_000);

    // 10 分钟到达后，Rust 调度器自动再次弹出桌面提醒
    scheduler.tick(snooze_due + 500).unwrap();
    assert_eq!(notifier.sent.lock().unwrap().len(), 2);

    // 用户点击「知道了」
    db.acknowledge_inbox(&inbox[0].id, snooze_due + 2_000).unwrap();
    let updated_inbox = db.list_inbox(10).unwrap();
    assert!(updated_inbox.iter().any(|m| m.status == "acknowledged"));
}
