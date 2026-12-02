//! SQLite 本地存储引擎。
//!
//! 只存储用户主动创建的定时提醒、已配对接收者信息、一次性配对码哈希与投递/收件状态。
//! 严禁存储任何明文 API 密钥、访问令牌或无关设备监控信息。

use crate::models::{
    AppSettings, ChannelKind, DeliveryJob, InboxMessage, PairingInviteCreated,
    Recipient, RecipientStatus, Reminder, ReminderStatus, RepeatMode, UpsertReminderInput,
};
use crate::time_calc::{
    compute_next_trigger_in_tz, is_within_quiet_hours_in_tz, local_date_key_in_tz,
    normalize_daily_times, parse_hhmm, parse_once_local_in_tz, validate_content,
};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{Local, TimeZone};
use rand::RngExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};

const TOPIC_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
const CODE_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InviteTokenPayload {
    pub v: u8,
    pub inviter_name: String,
    pub code: String,
    pub channel_kind: ChannelKind,
    pub ntfy_server: String,
    pub ntfy_topic: String,
    pub expires_at: i64,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.trim().as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn generate_high_entropy_topic(prefix: &str) -> String {
    let clean_prefix: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(12)
        .collect();
    let p = if clean_prefix.is_empty() {
        "cr_push"
    } else {
        clean_prefix.as_str()
    };
    let mut rng = rand::rng();
    let suffix: String = (0..24)
        .map(|_| {
            let idx = rng.random_range(0..TOPIC_CHARS.len());
            TOPIC_CHARS[idx] as char
        })
        .collect();
    format!("{p}_{suffix}")
}

pub fn generate_one_time_code() -> String {
    let mut rng = rand::rng();
    let mut groups = Vec::with_capacity(3);
    for _ in 0..3 {
        let seg: String = (0..4)
            .map(|_| {
                let idx = rng.random_range(0..CODE_CHARS.len());
                CODE_CHARS[idx] as char
            })
            .collect();
        groups.push(seg);
    }
    format!("PAIR-{}", groups.join("-"))
}

/// 强制校验 ntfy topic 高熵随机性，禁止使用简单易被陌生人猜到的名称。
pub fn validate_high_entropy_topic(topic: &str) -> Result<String, String> {
    let t = topic.trim();
    if t.len() < 16 || t.len() > 64 {
        return Err("出于安全要求，ntfy topic 长度须在 16–64 位之间，请点击「生成高熵随机 Topic」".into());
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("ntfy topic 仅允许包含字母、数字、连字符（-）和下划线（_）".into());
    }
    let has_upper = t.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = t.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = t.chars().any(|c| c.is_ascii_digit());
    let unique_chars: std::collections::HashSet<char> = t.chars().collect();
    let class_count = [has_upper, has_lower, has_digit]
        .into_iter()
        .filter(|b| *b)
        .count();
    if unique_chars.len() < 8 || class_count < 2 {
        return Err(
            "当前 topic 过于简单且容易被猜测，请使用「生成高熵随机 Topic」生成包含大小写字母与数字的随机串"
                .into(),
        );
    }
    Ok(t.to_string())
}

pub enum EnqueueOutcome {
    Enqueued(DeliveryJob),
    Duplicate(DeliveryJob),
}

#[derive(Debug, Clone)]
pub enum IncomingGateOutcome {
    Accepted { inbox: InboxMessage, notify_desktop: bool },
    IgnoredDuplicate,
    BlockedOrUnpaired(String),
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败：{e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("打开 SQLite 数据库失败：{e}"))?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.lock();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS app_settings (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS recipients (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                is_self INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                consented_at INTEGER,
                channel_kind TEXT NOT NULL,
                ntfy_server TEXT NOT NULL DEFAULT 'https://ntfy.sh',
                ntfy_topic TEXT NOT NULL DEFAULT '',
                paired_via_code TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS pairing_invites (
                id TEXT PRIMARY KEY,
                code_hash TEXT NOT NULL UNIQUE,
                inviter_name TEXT NOT NULL,
                channel_kind TEXT NOT NULL,
                ntfy_server TEXT NOT NULL,
                ntfy_topic TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                used_at INTEGER,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS redeemed_codes (
                code_hash TEXT PRIMARY KEY,
                redeemed_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS reminders (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                recipient_id TEXT NOT NULL,
                repeat_mode TEXT NOT NULL,
                once_local TEXT,
                daily_times_json TEXT NOT NULL,
                timezone TEXT NOT NULL,
                status TEXT NOT NULL,
                next_trigger_at INTEGER,
                last_triggered_at INTEGER,
                last_result_status TEXT,
                last_result_message TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                FOREIGN KEY (recipient_id) REFERENCES recipients(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS delivery_jobs (
                id TEXT PRIMARY KEY,
                idempotency_key TEXT NOT NULL UNIQUE,
                source_kind TEXT NOT NULL,
                reminder_id TEXT,
                recipient_id TEXT NOT NULL,
                content TEXT NOT NULL,
                channel_kind TEXT NOT NULL,
                delivery_mode TEXT NOT NULL DEFAULT 'normal',
                scheduled_for INTEGER NOT NULL,
                status TEXT NOT NULL,
                attempt_count INTEGER NOT NULL DEFAULT 0,
                max_attempts INTEGER NOT NULL DEFAULT 3,
                next_attempt_at INTEGER NOT NULL,
                last_error TEXT,
                sent_at INTEGER,
                created_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_jobs_status_due
                ON delivery_jobs(status, next_attempt_at);

            CREATE TABLE IF NOT EXISTS inbox_messages (
                id TEXT PRIMARY KEY,
                dedup_key TEXT NOT NULL UNIQUE,
                sender_name TEXT NOT NULL,
                sender_id TEXT,
                content TEXT NOT NULL,
                received_at INTEGER NOT NULL,
                status TEXT NOT NULL,
                snooze_until INTEGER,
                acknowledged_at INTEGER
            );
            "#,
        )
        .map_err(|e| format!("初始化 SQLite 表结构失败：{e}"))?;

        drop(conn);
        self.ensure_defaults()?;
        Ok(())
    }

    fn ensure_defaults(&self) -> Result<(), String> {
        let now = now_ms();
        let conn = self.lock();

        let has_settings: Option<i64> = conn
            .query_row("SELECT id FROM app_settings WHERE id = 1", [], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if has_settings.is_none() {
            let mut def = AppSettings::default();
            def.receive_ntfy_topic = generate_high_entropy_topic("cr_inbox");
            let raw = serde_json::to_string(&def).map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO app_settings (id, json) VALUES (1, ?1)",
                params![raw],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_self: Option<String> = conn
            .query_row("SELECT id FROM recipients WHERE id = 'self'", [], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if has_self.is_none() {
            conn.execute(
                r#"
                INSERT INTO recipients (
                    id, name, is_self, status, consented_at, channel_kind,
                    ntfy_server, ntfy_topic, paired_via_code, created_at, updated_at
                ) VALUES ('self', '我自己（本机与个人推送）', 1, 'active', ?1, 'desktop', 'https://ntfy.sh', '', NULL, ?1, ?1)
                "#,
                params![now],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // ---------------- Settings ----------------

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.lock();
        let raw: String = conn
            .query_row("SELECT json FROM app_settings WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| format!("读取设置失败：{e}"))?;
        let mut settings: AppSettings =
            serde_json::from_str(&raw).unwrap_or_else(|_| AppSettings::default());
        if settings.receive_ntfy_topic.trim().is_empty() {
            settings.receive_ntfy_topic = generate_high_entropy_topic("cr_inbox");
        }
        Ok(settings)
    }

    pub fn save_settings(&self, mut next: AppSettings) -> Result<AppSettings, String> {
        parse_hhmm(&next.quiet_start)?;
        parse_hhmm(&next.quiet_end)?;
        next.sender_name = next.sender_name.trim().chars().take(32).collect();
        if next.sender_name.is_empty() {
            next.sender_name = "我".into();
        }
        next.default_snooze_minutes = next.default_snooze_minutes.clamp(1, 240);
        next.daily_receive_limit = next.daily_receive_limit.clamp(1, 200);
        next.hourly_send_limit = next.hourly_send_limit.clamp(1, 120);
        if next.receive_ntfy_enabled {
            next.receive_ntfy_topic = validate_high_entropy_topic(&next.receive_ntfy_topic)?;
        }
        let raw = serde_json::to_string(&next).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "UPDATE app_settings SET json = ?1 WHERE id = 1",
            params![raw],
        )
        .map_err(|e| format!("保存设置失败：{e}"))?;
        Ok(next)
    }

    // ---------------- Recipients & Pairing ----------------

    pub fn list_recipients(
        &self,
        has_secret_fn: impl Fn(&str) -> bool,
    ) -> Result<Vec<Recipient>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                r#"
                SELECT id, name, is_self, status, consented_at, channel_kind,
                       ntfy_server, ntfy_topic, paired_via_code, created_at, updated_at
                FROM recipients
                ORDER BY is_self DESC, created_at ASC
                "#,
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |r| {
                let id: String = r.get(0)?;
                let channel_str: String = r.get(5)?;
                let channel_kind = ChannelKind::from_str(&channel_str);
                let status_str: String = r.get(3)?;
                Ok(Recipient {
                    has_secret: has_secret_fn(&id),
                    supports_offline: channel_kind.supports_offline(),
                    id,
                    name: r.get(1)?,
                    is_self: r.get::<_, i64>(2)? != 0,
                    status: RecipientStatus::from_str(&status_str),
                    consented_at: r.get(4)?,
                    channel_kind,
                    ntfy_server: r.get(6)?,
                    ntfy_topic: r.get(7)?,
                    paired_via_code: r.get(8)?,
                    created_at: r.get(9)?,
                    updated_at: r.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn get_recipient(&self, id: &str) -> Result<Option<Recipient>, String> {
        let conn = self.lock();
        conn.query_row(
            r#"
            SELECT id, name, is_self, status, consented_at, channel_kind,
                   ntfy_server, ntfy_topic, paired_via_code, created_at, updated_at
            FROM recipients WHERE id = ?1
            "#,
            params![id],
            |r| {
                let channel_kind = ChannelKind::from_str(&r.get::<_, String>(5)?);
                let status = RecipientStatus::from_str(&r.get::<_, String>(3)?);
                Ok(Recipient {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    is_self: r.get::<_, i64>(2)? != 0,
                    status,
                    consented_at: r.get(4)?,
                    channel_kind,
                    ntfy_server: r.get(6)?,
                    ntfy_topic: r.get(7)?,
                    has_secret: false,
                    supports_offline: channel_kind.supports_offline(),
                    paired_via_code: r.get(8)?,
                    created_at: r.get(9)?,
                    updated_at: r.get(10)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    /// 接收端生成一次性邀请链接与配对码（有效期 24 小时，仅可使用一次）。
    pub fn create_pairing_invite(
        &self,
        inviter_name: &str,
        ntfy_server: &str,
        explicit_consent: bool,
    ) -> Result<PairingInviteCreated, String> {
        if !explicit_consent {
            return Err("生成接收邀请前，必须明确勾选同意接收对方发来的提醒消息".into());
        }
        let name = inviter_name.trim();
        if name.is_empty() || name.chars().count() > 32 {
            return Err("请填写 1–32 字的展示昵称".into());
        }
        let server = ntfy_server.trim().trim_end_matches('/').to_string();
        if server.is_empty() {
            return Err("请填写有效的 ntfy 服务器地址".into());
        }

        let invite_id = uuid::Uuid::new_v4().to_string();
        let one_time_code = generate_one_time_code();
        let code_hash = sha256_hex(&one_time_code);
        let now = now_ms();
        let expires_at = now + 24 * 3600 * 1000;

        // 若本机已配置接收 topic 则复用，否则生成高熵专属 topic 并自动写入接收设置
        let mut settings = self.get_settings()?;
        let topic = if validate_high_entropy_topic(&settings.receive_ntfy_topic).is_ok() {
            settings.receive_ntfy_topic.clone()
        } else {
            let t = generate_high_entropy_topic("cr_inbox");
            settings.receive_ntfy_topic = t.clone();
            t
        };
        settings.receive_ntfy_server = server.clone();
        settings.receive_ntfy_enabled = true;
        self.save_settings(settings)?;

        let payload = InviteTokenPayload {
            v: 1,
            inviter_name: name.to_string(),
            code: one_time_code.clone(),
            channel_kind: ChannelKind::Ntfy,
            ntfy_server: server.clone(),
            ntfy_topic: topic.clone(),
            expires_at,
        };
        let encoded = URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).map_err(|e| e.to_string())?);
        let invite_link = format!("remindpair://v1/{encoded}");

        let conn = self.lock();
        conn.execute(
            r#"
            INSERT INTO pairing_invites (
                id, code_hash, inviter_name, channel_kind, ntfy_server, ntfy_topic, expires_at, used_at, created_at
            ) VALUES (?1, ?2, ?3, 'ntfy', ?4, ?5, ?6, NULL, ?7)
            "#,
            params![invite_id, code_hash, name, server, topic, expires_at, now],
        )
        .map_err(|e| format!("保存配对邀请失败：{e}"))?;

        Ok(PairingInviteCreated {
            invite_id,
            one_time_code,
            invite_link,
            ntfy_server: server,
            ntfy_topic: topic,
            expires_at,
        })
    }

    /// 通过一次性邀请链接（`remindpair://v1/...`）导入接收者；
    /// 严禁通过猜测用户名添加陌生人，且同一个一次性配对码只能兑换一次。
    pub fn accept_invite_link(
        &self,
        invite_link: &str,
        verify_one_time_code: &str,
        recipient_consented: bool,
        now: i64,
    ) -> Result<Recipient, String> {
        let trimmed_link = invite_link.trim();
        let encoded = trimmed_link
            .strip_prefix("remindpair://v1/")
            .ok_or_else(|| "邀请链接格式无效（应以 remindpair://v1/ 开头，不支持通过用户名搜索陌生人）".to_string())?;

        let raw_bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| "邀请链接解码失败，请确认复制完整".to_string())?;
        let payload: InviteTokenPayload = serde_json::from_slice(&raw_bytes)
            .map_err(|_| "邀请链接载荷损坏或版本不兼容".to_string())?;

        if payload.expires_at <= now {
            return Err("该一次性邀请链接已过期，请让接收者重新生成".into());
        }

        if payload.code.trim().to_ascii_uppercase()
            != verify_one_time_code.trim().to_ascii_uppercase()
        {
            return Err("一次性配对码与邀请链接不匹配，请核对接收者提供的配对码".into());
        }

        let topic = validate_high_entropy_topic(&payload.ntfy_topic)?;
        let code_hash = sha256_hex(&payload.code.to_ascii_uppercase());

        let conn = self.lock();
        let already_used: Option<i64> = conn
            .query_row(
                "SELECT redeemed_at FROM redeemed_codes WHERE code_hash = ?1",
                params![code_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if already_used.is_some() {
            return Err("该一次性配对码已被使用过，不可重复绑定".into());
        }

        conn.execute(
            "INSERT INTO redeemed_codes (code_hash, redeemed_at) VALUES (?1, ?2)",
            params![code_hash, now],
        )
        .map_err(|e| e.to_string())?;
        let _ = conn.execute(
            "UPDATE pairing_invites SET used_at = ?1 WHERE code_hash = ?2",
            params![now, code_hash],
        );

        let id = format!("rec_{}", uuid::Uuid::new_v4().simple());
        let (status, consented_at) = if recipient_consented {
            (RecipientStatus::Active, Some(now))
        } else {
            (RecipientStatus::PendingConsent, None)
        };

        conn.execute(
            r#"
            INSERT INTO recipients (
                id, name, is_self, status, consented_at, channel_kind,
                ntfy_server, ntfy_topic, paired_via_code, created_at, updated_at
            ) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
            "#,
            params![
                id,
                payload.inviter_name.trim(),
                status.as_str(),
                consented_at,
                payload.channel_kind.as_str(),
                payload.ntfy_server.trim(),
                topic,
                payload.code.to_ascii_uppercase(),
                now
            ],
        )
        .map_err(|e| format!("创建接收者记录失败：{e}"))?;

        drop(conn);
        self.get_recipient(&id)?
            .ok_or_else(|| "读取新建接收者失败".into())
    }

    pub fn confirm_recipient_consent(&self, recipient_id: &str, now: i64) -> Result<Recipient, String> {
        let conn = self.lock();
        let changed = conn
            .execute(
                "UPDATE recipients SET status = 'active', consented_at = ?1, updated_at = ?1 WHERE id = ?2",
                params![now, recipient_id],
            )
            .map_err(|e| e.to_string())?;
        drop(conn);
        if changed == 0 {
            return Err("未找到指定接收者".into());
        }
        self.get_recipient(recipient_id)?
            .ok_or_else(|| "读取接收者失败".into())
    }

    pub fn update_recipient_status(
        &self,
        recipient_id: &str,
        next_status: RecipientStatus,
        now: i64,
    ) -> Result<Recipient, String> {
        if recipient_id == "self" && matches!(next_status, RecipientStatus::Revoked | RecipientStatus::Blocked) {
            return Err("本机默认接收项不可取消配对，如需停用可选择暂停".into());
        }
        let existing = self
            .get_recipient(recipient_id)?
            .ok_or_else(|| "未找到该接收者".to_string())?;

        if next_status == RecipientStatus::Active && existing.consented_at.is_none() {
            return Err("接收者尚未确认同意接收消息，请先完成明确同意确认".into());
        }

        let conn = self.lock();
        conn.execute(
            "UPDATE recipients SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![next_status.as_str(), now, recipient_id],
        )
        .map_err(|e| e.to_string())?;

        // 一旦取消配对或屏蔽，立即取消队列中待发往该接收者的未发送任务
        if matches!(
            next_status,
            RecipientStatus::Revoked | RecipientStatus::Blocked | RecipientStatus::Paused
        ) {
            conn.execute(
                "UPDATE delivery_jobs SET status = 'cancelled', last_error = '接收者已暂停或取消配对' WHERE recipient_id = ?1 AND status = 'queued'",
                params![recipient_id],
            )
            .map_err(|e| e.to_string())?;
        }
        drop(conn);

        self.get_recipient(recipient_id)?
            .ok_or_else(|| "读取接收者失败".into())
    }

    pub fn update_recipient_channel(
        &self,
        recipient_id: &str,
        name: &str,
        channel_kind: ChannelKind,
        ntfy_server: &str,
        ntfy_topic: &str,
        now: i64,
    ) -> Result<Recipient, String> {
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > 32 {
            return Err("接收者名称需在 1–32 个字符之间".into());
        }
        let clean_topic = if channel_kind == ChannelKind::Ntfy {
            validate_high_entropy_topic(ntfy_topic)?
        } else {
            ntfy_topic.trim().to_string()
        };
        let clean_server = ntfy_server.trim().trim_end_matches('/').to_string();

        let conn = self.lock();
        let changed = conn
            .execute(
                r#"
                UPDATE recipients
                SET name = ?1, channel_kind = ?2, ntfy_server = ?3, ntfy_topic = ?4, updated_at = ?5
                WHERE id = ?6
                "#,
                params![
                    clean_name,
                    channel_kind.as_str(),
                    clean_server,
                    clean_topic,
                    now,
                    recipient_id
                ],
            )
            .map_err(|e| e.to_string())?;
        drop(conn);
        if changed == 0 {
            return Err("未找到指定接收者".into());
        }
        self.get_recipient(recipient_id)?
            .ok_or_else(|| "读取接收者失败".into())
    }

    // ---------------- Reminders CRUD ----------------

    pub fn upsert_reminder(
        &self,
        input: UpsertReminderInput,
        timezone_label: &str,
        now: i64,
    ) -> Result<Reminder, String> {
        let content = validate_content(&input.content)?;
        let recipient = self
            .get_recipient(&input.recipient_id)?
            .ok_or_else(|| "请选择有效的已配对接收对象".to_string())?;
        if recipient.status != RecipientStatus::Active || recipient.consented_at.is_none() {
            return Err("所选接收对象尚未完成同意确认或已暂停/取消配对，无法创建启用提醒".into());
        }

        let (once_local, daily_times, next_trigger_at) = match input.repeat_mode {
            RepeatMode::Once => {
                let raw = input
                    .once_local
                    .as_deref()
                    .ok_or_else(|| "请选择提醒的日期和时间".to_string())?;
                let ms = parse_once_local_in_tz(&Local, raw)?;
                if ms <= now {
                    return Err("单次提醒时间必须晚于当前本地时间".into());
                }
                (Some(raw.trim().to_string()), Vec::new(), Some(ms))
            }
            RepeatMode::Daily => {
                let normalized = normalize_daily_times(&input.daily_times)?;
                let next = compute_next_trigger_in_tz(
                    &Local,
                    RepeatMode::Daily,
                    None,
                    &normalized,
                    now,
                )?;
                (None, normalized, next)
            }
        };

        let daily_json = serde_json::to_string(&daily_times).map_err(|e| e.to_string())?;
        let conn = self.lock();

        let id = if let Some(existing_id) = input.id.filter(|s| !s.trim().is_empty()) {
            let updated = conn
                .execute(
                    r#"
                    UPDATE reminders
                    SET content = ?1, recipient_id = ?2, repeat_mode = ?3,
                        once_local = ?4, daily_times_json = ?5, timezone = ?6,
                        status = 'active', next_trigger_at = ?7, updated_at = ?8
                    WHERE id = ?9
                    "#,
                    params![
                        content,
                        recipient.id,
                        input.repeat_mode.as_str(),
                        once_local,
                        daily_json,
                        timezone_label,
                        next_trigger_at,
                        now,
                        existing_id
                    ],
                )
                .map_err(|e| format!("更新提醒失败：{e}"))?;
            if updated == 0 {
                return Err("要编辑的提醒不存在".into());
            }
            existing_id
        } else {
            let new_id = format!("rem_{}", uuid::Uuid::new_v4().simple());
            conn.execute(
                r#"
                INSERT INTO reminders (
                    id, content, recipient_id, repeat_mode, once_local, daily_times_json,
                    timezone, status, next_trigger_at, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', ?8, ?9, ?9)
                "#,
                params![
                    new_id,
                    content,
                    recipient.id,
                    input.repeat_mode.as_str(),
                    once_local,
                    daily_json,
                    timezone_label,
                    next_trigger_at,
                    now
                ],
            )
            .map_err(|e| format!("创建提醒失败：{e}"))?;
            new_id
        };
        drop(conn);

        self.get_reminder(&id)?
            .ok_or_else(|| "读取保存后的提醒失败".into())
    }

    pub fn list_reminders(&self) -> Result<Vec<Reminder>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                r#"
                SELECT r.id, r.content, r.recipient_id, COALESCE(p.name, '未知接收者'),
                       r.repeat_mode, r.once_local, r.daily_times_json, r.timezone,
                       r.status, r.next_trigger_at, r.last_triggered_at,
                       r.last_result_status, r.last_result_message, r.created_at, r.updated_at
                FROM reminders r
                LEFT JOIN recipients p ON p.id = r.recipient_id
                ORDER BY
                    CASE r.status WHEN 'active' THEN 0 WHEN 'paused' THEN 1 ELSE 2 END,
                    COALESCE(r.next_trigger_at, 9223372036854775807) ASC,
                    r.updated_at DESC
                "#,
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                let daily_raw: String = row.get(6)?;
                let daily_times: Vec<String> =
                    serde_json::from_str(&daily_raw).unwrap_or_default();
                Ok(Reminder {
                    id: row.get(0)?,
                    content: row.get(1)?,
                    recipient_id: row.get(2)?,
                    recipient_name: row.get(3)?,
                    repeat_mode: RepeatMode::from_str(&row.get::<_, String>(4)?),
                    once_local: row.get(5)?,
                    daily_times,
                    timezone: row.get(7)?,
                    status: ReminderStatus::from_str(&row.get::<_, String>(8)?),
                    next_trigger_at: row.get(9)?,
                    last_triggered_at: row.get(10)?,
                    last_result_status: row.get(11)?,
                    last_result_message: row.get(12)?,
                    created_at: row.get(13)?,
                    updated_at: row.get(14)?,
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn get_reminder(&self, id: &str) -> Result<Option<Reminder>, String> {
        let all = self.list_reminders()?;
        Ok(all.into_iter().find(|r| r.id == id))
    }

    pub fn set_reminder_status(
        &self,
        id: &str,
        target: ReminderStatus,
        now: i64,
    ) -> Result<Reminder, String> {
        let existing = self
            .get_reminder(id)?
            .ok_or_else(|| "未找到该提醒".to_string())?;

        let next_trigger_at = match target {
            ReminderStatus::Paused | ReminderStatus::Completed => existing.next_trigger_at,
            ReminderStatus::Active => {
                let computed = compute_next_trigger_in_tz(
                    &Local,
                    existing.repeat_mode,
                    existing.once_local.as_deref(),
                    &existing.daily_times,
                    now,
                )?;
                if computed.is_none() {
                    return Err("单次提醒设定时间已过去，请点击「编辑」选择新的未来时间后再恢复".into());
                }
                computed
            }
        };

        let conn = self.lock();
        conn.execute(
            "UPDATE reminders SET status = ?1, next_trigger_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![target.as_str(), next_trigger_at, now, id],
        )
        .map_err(|e| e.to_string())?;
        if target != ReminderStatus::Active {
            conn.execute(
                "UPDATE delivery_jobs SET status = 'cancelled', last_error = '提醒已暂停' WHERE reminder_id = ?1 AND status = 'queued'",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        }
        drop(conn);

        self.get_reminder(id)?
            .ok_or_else(|| "读取提醒失败".into())
    }

    pub fn delete_reminder(&self, id: &str) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "UPDATE delivery_jobs SET status = 'cancelled' WHERE reminder_id = ?1 AND status = 'queued'",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM reminders WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn record_reminder_schedule_advance(
        &self,
        reminder_id: &str,
        next_status: ReminderStatus,
        next_trigger_at: Option<i64>,
        last_triggered_at: i64,
        result_status: &str,
        result_message: &str,
    ) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            r#"
            UPDATE reminders
            SET status = ?1, next_trigger_at = ?2, last_triggered_at = ?3,
                last_result_status = ?4, last_result_message = ?5, updated_at = ?3
            WHERE id = ?6
            "#,
            params![
                next_status.as_str(),
                next_trigger_at,
                last_triggered_at,
                result_status,
                result_message,
                reminder_id
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_reminder_last_result(
        &self,
        reminder_id: &str,
        result_status: &str,
        result_message: &str,
        now: i64,
    ) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "UPDATE reminders SET last_result_status = ?1, last_result_message = ?2, updated_at = ?3 WHERE id = ?4",
            params![result_status, result_message, now, reminder_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---------------- Outbox Queue & Idempotency ----------------

    pub fn count_outgoing_since(&self, since_ms: i64) -> Result<u32, String> {
        let conn = self.lock();
        let cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM delivery_jobs WHERE created_at >= ?1 AND source_kind IN ('instant', 'scheduled')",
                params![since_ms],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(cnt as u32)
    }

    pub fn get_job_by_idempotency(&self, key: &str) -> Result<Option<DeliveryJob>, String> {
        let conn = self.lock();
        conn.query_row(
            r#"
            SELECT id, idempotency_key, source_kind, reminder_id, recipient_id, content,
                   channel_kind, delivery_mode, scheduled_for, status, attempt_count,
                   max_attempts, next_attempt_at, last_error, sent_at, created_at
            FROM delivery_jobs WHERE idempotency_key = ?1
            "#,
            params![key],
            Self::map_job_row,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    fn map_job_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DeliveryJob> {
        Ok(DeliveryJob {
            id: r.get(0)?,
            idempotency_key: r.get(1)?,
            source_kind: r.get(2)?,
            reminder_id: r.get(3)?,
            recipient_id: r.get(4)?,
            content: r.get(5)?,
            channel_kind: ChannelKind::from_str(&r.get::<_, String>(6)?),
            delivery_mode: r.get(7)?,
            scheduled_for: r.get(8)?,
            status: r.get(9)?,
            attempt_count: r.get(10)?,
            max_attempts: r.get(11)?,
            next_attempt_at: r.get(12)?,
            last_error: r.get(13)?,
            sent_at: r.get(14)?,
            created_at: r.get(15)?,
        })
    }

    pub fn enqueue_job(
        &self,
        idempotency_key: &str,
        source_kind: &str,
        reminder_id: Option<&str>,
        recipient_id: &str,
        content: &str,
        channel_kind: ChannelKind,
        delivery_mode: &str,
        scheduled_for: i64,
        max_attempts: i32,
        now: i64,
    ) -> Result<EnqueueOutcome, String> {
        let clean_key = idempotency_key.trim();
        if clean_key.is_empty() {
            return Err("缺少幂等键 idempotencyKey".into());
        }
        if let Some(existing) = self.get_job_by_idempotency(clean_key)? {
            return Ok(EnqueueOutcome::Duplicate(existing));
        }

        let job_id = format!("job_{}", uuid::Uuid::new_v4().simple());
        let next_attempt_at = scheduled_for.max(now);
        let conn = self.lock();
        let inserted = conn.execute(
            r#"
            INSERT OR IGNORE INTO delivery_jobs (
                id, idempotency_key, source_kind, reminder_id, recipient_id, content,
                channel_kind, delivery_mode, scheduled_for, status, attempt_count,
                max_attempts, next_attempt_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'queued', 0, ?10, ?11, ?12)
            "#,
            params![
                job_id,
                clean_key,
                source_kind,
                reminder_id,
                recipient_id,
                content,
                channel_kind.as_str(),
                delivery_mode,
                scheduled_for,
                max_attempts.clamp(1, 5),
                next_attempt_at,
                now
            ],
        ).map_err(|e| e.to_string())?;
        drop(conn);

        let stored = self
            .get_job_by_idempotency(clean_key)?
            .ok_or_else(|| "读取队列任务失败".to_string())?;
        if inserted == 0 {
            Ok(EnqueueOutcome::Duplicate(stored))
        } else {
            Ok(EnqueueOutcome::Enqueued(stored))
        }
    }

    pub fn fetch_due_jobs(&self, now: i64, limit: usize) -> Result<Vec<DeliveryJob>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                r#"
                SELECT id, idempotency_key, source_kind, reminder_id, recipient_id, content,
                       channel_kind, delivery_mode, scheduled_for, status, attempt_count,
                       max_attempts, next_attempt_at, last_error, sent_at, created_at
                FROM delivery_jobs
                WHERE status = 'queued' AND next_attempt_at <= ?1
                ORDER BY next_attempt_at ASC
                LIMIT ?2
                "#,
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![now, limit as i64], Self::map_job_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn mark_job_sent(&self, job_id: &str, now: i64) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "UPDATE delivery_jobs SET status = 'sent', attempt_count = attempt_count + 1, sent_at = ?1, last_error = NULL WHERE id = ?2",
            params![now, job_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 记录投递失败：若可重试且尚未达到有限次数上限，则计算退避时间重新排队；否则终止重试标记为 failed。
    pub fn record_job_failure(
        &self,
        job: &DeliveryJob,
        retryable: bool,
        error_msg: &str,
        now: i64,
    ) -> Result<(String, bool), String> {
        let next_attempts = job.attempt_count + 1;
        let will_retry = retryable && next_attempts < job.max_attempts;
        let (next_status, next_at, final_err) = if will_retry {
            // 指数退避：第 1 次失败等 15s，第 2 次失败等 45s，绝不刷屏
            let backoff_ms = 15_000_i64 * 3_i64.pow((next_attempts - 1) as u32);
            (
                "queued",
                now + backoff_ms,
                format!("第 {next_attempts}/{} 次尝试失败（稍后自动重试）：{error_msg}", job.max_attempts),
            )
        } else {
            (
                "failed",
                job.next_attempt_at,
                if retryable && job.max_attempts > 1 {
                    format!("已尝试 {next_attempts} 次仍未成功：{error_msg}")
                } else {
                    error_msg.to_string()
                },
            )
        };

        let conn = self.lock();
        conn.execute(
            r#"
            UPDATE delivery_jobs
            SET status = ?1, attempt_count = ?2, next_attempt_at = ?3, last_error = ?4
            WHERE id = ?5
            "#,
            params![next_status, next_attempts, next_at, final_err, job.id],
        )
        .map_err(|e| e.to_string())?;
        Ok((final_err, will_retry))
    }

    pub fn list_recent_jobs(&self, limit: usize) -> Result<Vec<DeliveryJob>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                r#"
                SELECT id, idempotency_key, source_kind, reminder_id, recipient_id, content,
                       channel_kind, delivery_mode, scheduled_for, status, attempt_count,
                       max_attempts, next_attempt_at, last_error, sent_at, created_at
                FROM delivery_jobs
                ORDER BY created_at DESC
                LIMIT ?1
                "#,
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], Self::map_job_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    // ---------------- Receiver Inbox (Ack / Snooze / Quiet Hours / Daily Cap) ----------------

    pub fn receive_into_inbox(
        &self,
        dedup_key: &str,
        sender_name: &str,
        sender_id: Option<&str>,
        content: &str,
        now: i64,
    ) -> Result<IncomingGateOutcome, String> {
        // 检查发送者是否已被屏蔽或取消配对
        if let Some(sid) = sender_id {
            if let Some(rec) = self.get_recipient(sid)? {
                if matches!(
                    rec.status,
                    RecipientStatus::Blocked | RecipientStatus::Revoked | RecipientStatus::Paused | RecipientStatus::PendingConsent
                ) {
                    return Ok(IncomingGateOutcome::BlockedOrUnpaired(
                        "发送方未处于已同意的有效配对状态，已拒收".into(),
                    ));
                }
            }
        }

        let settings = self.get_settings()?;
        let today = local_date_key_in_tz(&Local, now);
        let day_start = chrono::NaiveDate::parse_from_str(&today, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .and_then(|ndt| Local.from_local_datetime(&ndt).earliest())
            .map(|dt| dt.timestamp_millis())
            .unwrap_or(now - 86_400_000);

        let conn = self.lock();
        let exists: Option<String> = conn
            .query_row(
                "SELECT id FROM inbox_messages WHERE dedup_key = ?1",
                params![dedup_key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if exists.is_some() {
            return Ok(IncomingGateOutcome::IgnoredDuplicate);
        }

        let received_today: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM inbox_messages WHERE received_at >= ?1",
                params![day_start],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;

        let in_quiet = is_within_quiet_hours_in_tz(
            &Local,
            now,
            settings.quiet_hours_enabled,
            &settings.quiet_start,
            &settings.quiet_end,
        );

        let (status, notify_desktop) = if (received_today as u32) >= settings.daily_receive_limit {
            ("suppressed_limit", false)
        } else if in_quiet {
            ("muted_quiet_hours", false)
        } else {
            ("unread", true)
        };

        let id = format!("inb_{}", uuid::Uuid::new_v4().simple());
        conn.execute(
            r#"
            INSERT INTO inbox_messages (
                id, dedup_key, sender_name, sender_id, content, received_at, status
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            "#,
            params![id, dedup_key, sender_name, sender_id, content, now, status],
        )
        .map_err(|e| e.to_string())?;
        drop(conn);

        let msg = InboxMessage {
            id,
            dedup_key: dedup_key.to_string(),
            sender_name: sender_name.to_string(),
            sender_id: sender_id.map(|s| s.to_string()),
            content: content.to_string(),
            received_at: now,
            status: status.to_string(),
            snooze_until: None,
            acknowledged_at: None,
        };
        Ok(IncomingGateOutcome::Accepted {
            inbox: msg,
            notify_desktop,
        })
    }

    pub fn list_inbox(&self, limit: usize) -> Result<Vec<InboxMessage>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare(
                r#"
                SELECT id, dedup_key, sender_name, sender_id, content,
                       received_at, status, snooze_until, acknowledged_at
                FROM inbox_messages
                ORDER BY
                    CASE status WHEN 'unread' THEN 0 WHEN 'snoozed' THEN 1 ELSE 2 END,
                    received_at DESC
                LIMIT ?1
                "#,
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(InboxMessage {
                    id: r.get(0)?,
                    dedup_key: r.get(1)?,
                    sender_name: r.get(2)?,
                    sender_id: r.get(3)?,
                    content: r.get(4)?,
                    received_at: r.get(5)?,
                    status: r.get(6)?,
                    snooze_until: r.get(7)?,
                    acknowledged_at: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn acknowledge_inbox(&self, inbox_id: &str, now: i64) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "UPDATE inbox_messages SET status = 'acknowledged', acknowledged_at = ?1, snooze_until = NULL WHERE id = ?2",
            params![now, inbox_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn snooze_inbox(
        &self,
        inbox_id: &str,
        minutes: Option<u32>,
        now: i64,
    ) -> Result<i64, String> {
        let settings = self.get_settings()?;
        let delay_mins = minutes.unwrap_or(settings.default_snooze_minutes).clamp(1, 240);
        let due_at = now + (delay_mins as i64) * 60_000;

        let (sender_name, content): (String, String) = {
            let conn = self.lock();
            let pair = conn
                .query_row(
                    "SELECT sender_name, content FROM inbox_messages WHERE id = ?1",
                    params![inbox_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "未找到该收件消息".to_string())?;

            conn.execute(
                "UPDATE inbox_messages SET status = 'snoozed', snooze_until = ?1 WHERE id = ?2",
                params![due_at, inbox_id],
            )
            .map_err(|e| e.to_string())?;
            pair
        };

        let idem = format!("snooze:{inbox_id}:{due_at}");
        let snooze_text = format!("【稍后提醒 · 来自 {sender_name}】{content}");
        self.enqueue_job(
            &idem,
            "snooze",
            None,
            "self",
            &snooze_text,
            ChannelKind::Desktop,
            "desktop_only",
            due_at,
            1,
            now,
        )?;
        Ok(due_at)
    }

    // ---------------- Export, Revoke All & Wipe ----------------

    pub fn export_snapshot_json(&self) -> Result<String, String> {
        let settings = self.get_settings()?;
        let recipients = self.list_recipients(|_| false)?;
        let reminders = self.list_reminders()?;
        let jobs = self.list_recent_jobs(200)?;
        let inbox = self.list_inbox(200)?;

        let payload = serde_json::json!({
            "schema": "lightfeather-reminder-export/v2",
            "exportedAt": chrono::Utc::now().to_rfc3339(),
            "privacyNote": "仅包含您主动创建的定时提醒、配对关系与投递状态，不包含任何密钥、令牌或设备监控信息。",
            "settings": settings,
            "recipients": recipients,
            "reminders": reminders,
            "recentDeliveryJobs": jobs,
            "inbox": inbox,
        });
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
    }

    pub fn revoke_all_pairings(&self, now: i64) -> Result<usize, String> {
        let conn = self.lock();
        let count = conn
            .execute(
                "UPDATE recipients SET status = 'revoked', updated_at = ?1 WHERE is_self = 0 AND status != 'revoked'",
                params![now],
            )
            .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE delivery_jobs SET status = 'cancelled', last_error = '已撤销全部配对' WHERE recipient_id != 'self' AND status = 'queued'",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(count)
    }

    pub fn wipe_all_data(&self) -> Result<(), String> {
        {
            let conn = self.lock();
            conn.execute_batch(
                r#"
                DELETE FROM delivery_jobs;
                DELETE FROM reminders;
                DELETE FROM inbox_messages;
                DELETE FROM pairing_invites;
                DELETE FROM redeemed_codes;
                DELETE FROM recipients;
                DELETE FROM app_settings;
                "#,
            )
            .map_err(|e| format!("清空数据库失败：{e}"))?;
        }
        self.ensure_defaults()
    }
}
