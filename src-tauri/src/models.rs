//! 核心领域模型（前后端共享 JSON 契约，不采集任何设备活动或隐私内容）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Desktop,
    Ntfy,
    WecomBot,
}

impl ChannelKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Ntfy => "ntfy",
            Self::WecomBot => "wecom_bot",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "ntfy" => Self::Ntfy,
            "wecom_bot" => Self::WecomBot,
            _ => Self::Desktop,
        }
    }

    pub fn supports_offline(&self) -> bool {
        match self {
            Self::Desktop => false,
            Self::Ntfy | Self::WecomBot => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipientStatus {
    PendingConsent,
    Active,
    Paused,
    Revoked,
    Blocked,
}

impl RecipientStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PendingConsent => "pending_consent",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Revoked => "revoked",
            Self::Blocked => "blocked",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "active" => Self::Active,
            "paused" => Self::Paused,
            "revoked" => Self::Revoked,
            "blocked" => Self::Blocked,
            _ => Self::PendingConsent,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipient {
    pub id: String,
    pub name: String,
    pub is_self: bool,
    pub status: RecipientStatus,
    pub consented_at: Option<i64>,
    pub channel_kind: ChannelKind,
    pub ntfy_server: String,
    pub ntfy_topic: String,
    pub has_secret: bool,
    pub supports_offline: bool,
    pub paired_via_code: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInviteCreated {
    pub invite_id: String,
    pub one_time_code: String,
    pub invite_link: String,
    pub ntfy_server: String,
    pub ntfy_topic: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Once,
    Daily,
}

impl RepeatMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Daily => "daily",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "daily" => Self::Daily,
            _ => Self::Once,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderStatus {
    Active,
    Paused,
    Completed,
}

impl ReminderStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "paused" => Self::Paused,
            "completed" => Self::Completed,
            _ => Self::Active,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissedPolicy {
    Skip,
    FireNow,
    DesktopOnly,
}

impl MissedPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::FireNow => "fire_now",
            Self::DesktopOnly => "desktop_only",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "skip" => Self::Skip,
            "desktop_only" => Self::DesktopOnly,
            _ => Self::FireNow,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    pub content: String,
    pub recipient_id: String,
    pub recipient_name: String,
    pub repeat_mode: RepeatMode,
    /// 单次提醒本地时间："YYYY-MM-DDTHH:MM"
    pub once_local: Option<String>,
    /// 每日重复的多个时间点：["08:30", "13:00", "21:00"]
    pub daily_times: Vec<String>,
    pub timezone: String,
    pub status: ReminderStatus,
    pub next_trigger_at: Option<i64>,
    pub last_triggered_at: Option<i64>,
    pub last_result_status: Option<String>,
    pub last_result_message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertReminderInput {
    pub id: Option<String>,
    pub content: String,
    pub recipient_id: String,
    pub repeat_mode: RepeatMode,
    pub once_local: Option<String>,
    pub daily_times: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantSendInput {
    pub recipient_id: String,
    pub content: String,
    /// 客户端生成的幂等键，防止双击或网络抖动导致重复发送
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstantSendOutcome {
    Sent,
    DuplicateIgnored,
    ChannelUnconfigured,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantSendResult {
    pub outcome: InstantSendOutcome,
    pub job_id: Option<String>,
    pub channel_kind: ChannelKind,
    pub message: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryJob {
    pub id: String,
    pub idempotency_key: String,
    pub source_kind: String,
    pub reminder_id: Option<String>,
    pub recipient_id: String,
    pub content: String,
    pub channel_kind: ChannelKind,
    pub delivery_mode: String,
    pub scheduled_for: i64,
    pub status: String,
    pub attempt_count: i32,
    pub max_attempts: i32,
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
    pub sent_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxMessage {
    pub id: String,
    pub dedup_key: String,
    pub sender_name: String,
    pub sender_id: Option<String>,
    pub content: String,
    pub received_at: i64,
    pub status: String,
    pub snooze_until: Option<i64>,
    pub acknowledged_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub sender_name: String,
    pub default_snooze_minutes: u32,
    pub quiet_hours_enabled: bool,
    pub quiet_start: String,
    pub quiet_end: String,
    pub daily_receive_limit: u32,
    pub hourly_send_limit: u32,
    pub missed_policy: MissedPolicy,
    pub autostart_enabled: bool,
    /// 本机接收外部 ntfy 消息的可选订阅配置
    pub receive_ntfy_enabled: bool,
    pub receive_ntfy_server: String,
    pub receive_ntfy_topic: String,
    pub has_default_ntfy_token: bool,
    pub has_wecom_webhook_key: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            sender_name: "我".into(),
            default_snooze_minutes: 10,
            quiet_hours_enabled: true,
            quiet_start: "22:00".into(),
            quiet_end: "08:00".into(),
            daily_receive_limit: 30,
            hourly_send_limit: 20,
            missed_policy: MissedPolicy::FireNow,
            autostart_enabled: false,
            receive_ntfy_enabled: false,
            receive_ntfy_server: "https://ntfy.sh".into(),
            receive_ntfy_topic: String::new(),
            has_default_ntfy_token: false,
            has_wecom_webhook_key: false,
        }
    }
}
