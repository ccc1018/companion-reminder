//! 统一消息发送渠道接口（DeliveryProvider）与具体实现：
//! 1. App 内收件箱与跨平台桌面系统通知（Desktop）
//! 2. ntfy 手机推送（支持公共服务与自托管、高熵随机 Topic、令牌认证与双向订阅收件）
//! 3. 企业微信官方群机器人 Webhook 接口（WeCom Official API，严禁任何个人微信非官方协议/Hook/模拟点击）

use crate::db::{validate_high_entropy_topic, Database, IncomingGateOutcome};
use crate::models::{AppSettings, ChannelKind, Recipient};
use crate::platform::{DesktopNotifier, DesktopToast};
use crate::secrets;
use crate::time_calc::format_time_hhmm_local;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("LightFeatherReminder/0.2")
        .build()
        .expect("failed to build http client")
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// 强制校验 HTTPS 传输安全（仅本机回环地址允许 HTTP 供本地开发/自测使用）。
pub fn validate_https_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "服务器地址格式不正确".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("请勿在 URL 中明文嵌入账号或密码，请使用安全存储保存认证令牌".into());
    }
    let host = url.host_str().unwrap_or_default();
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback(host) => Ok(url),
        "http" => Err("出于安全要求，远程推送服务必须使用 HTTPS 地址".into()),
        _ => Err("仅支持 HTTPS 服务地址".into()),
    }
}

#[derive(Debug, Clone)]
pub enum DeliveryError {
    /// 渠道参数或密钥未配置（不可重试，需明确提示“渠道未配置”）
    ChannelUnconfigured(String),
    /// 配置错误或鉴权被拒（不可重试）
    Permanent(String),
    /// 网络超时、连接波动或服务端 5xx/429（允许有限次数退避重试）
    Transient(String),
}

impl DeliveryError {
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Transient(_))
    }

    pub fn is_unconfigured(&self) -> bool {
        matches!(self, Self::ChannelUnconfigured(_))
    }

    pub fn message(&self) -> &str {
        match self {
            Self::ChannelUnconfigured(s) | Self::Permanent(s) | Self::Transient(s) => s,
        }
    }
}

pub struct DeliveryPayload<'a> {
    pub dedup_key: &'a str,
    pub sender_name: &'a str,
    pub content: &'a str,
    pub timestamp_ms: i64,
}

/// 统一的渠道投递抽象接口（便于扩展新官方渠道及注入测试桩）。
pub trait DeliveryTransport: Send + Sync {
    fn deliver(
        &self,
        channel: ChannelKind,
        payload: &DeliveryPayload<'_>,
        recipient: &Recipient,
        settings: &AppSettings,
    ) -> Result<String, DeliveryError>;
}

/// 生产环境的真实多渠道投递实现。
pub struct RealDeliveryTransport {
    db: Database,
    notifier: Arc<dyn DesktopNotifier>,
    http: reqwest::Client,
    secret_reader: Arc<dyn Fn(&str) -> Result<Option<String>, String> + Send + Sync>,
}

impl RealDeliveryTransport {
    pub fn new(
        db: Database,
        notifier: Arc<dyn DesktopNotifier>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            db,
            notifier,
            http,
            secret_reader: Arc::new(secrets::get),
        }
    }

    #[cfg(test)]
    pub fn with_secret_reader(
        db: Database,
        notifier: Arc<dyn DesktopNotifier>,
        http: reqwest::Client,
        reader: Arc<dyn Fn(&str) -> Result<Option<String>, String> + Send + Sync>,
    ) -> Self {
        Self {
            db,
            notifier,
            http,
            secret_reader: reader,
        }
    }

    fn resolve_recipient_secret(&self, recipient_id: &str, fallback_slot: &str) -> Option<String> {
        let slot = format!("recipient:{recipient_id}");
        if let Ok(Some(v)) = (self.secret_reader)(&slot) {
            if !v.trim().is_empty() {
                return Some(v);
            }
        }
        if let Ok(Some(v)) = (self.secret_reader)(fallback_slot) {
            if !v.trim().is_empty() {
                return Some(v);
            }
        }
        None
    }

    fn deliver_desktop(
        &self,
        payload: &DeliveryPayload<'_>,
        recipient: &Recipient,
    ) -> Result<String, DeliveryError> {
        if !recipient.is_self {
            return Err(DeliveryError::ChannelUnconfigured(
                "纯本机桌面通知仅支持本机接收；向他人跨设备发送请为该接收者配置 ntfy 推送或企业微信官方接口".into(),
            ));
        }
        let outcome = self
            .db
            .receive_into_inbox(
                payload.dedup_key,
                payload.sender_name,
                Some(&recipient.id),
                payload.content,
                payload.timestamp_ms,
            )
            .map_err(DeliveryError::Permanent)?;

        match outcome {
            IncomingGateOutcome::Accepted {
                inbox,
                notify_desktop,
            } => {
                if notify_desktop {
                    let time_str = format_time_hhmm_local(payload.timestamp_ms);
                    let toast = DesktopToast {
                        title: format!("来自 {} 的提醒 · {}", payload.sender_name, time_str),
                        body: format!("{}\n（可在面板点击「知道了」或「稍后提醒」）", payload.content),
                        inbox_id: Some(inbox.id),
                    };
                    let _ = self.notifier.notify(&toast);
                    Ok("已送达本机系统通知与收件箱".into())
                } else if inbox.status == "muted_quiet_hours" {
                    Ok("当前处于免打扰时段，已静默存入本机收件箱".into())
                } else {
                    Ok("已达今日接收条数上限，已静默记录".into())
                }
            }
            IncomingGateOutcome::IgnoredDuplicate => Ok("幂等去重：该提醒已在收件箱中".into()),
            IncomingGateOutcome::BlockedOrUnpaired(reason) => Err(DeliveryError::Permanent(reason)),
        }
    }

    fn deliver_ntfy(
        &self,
        payload: &DeliveryPayload<'_>,
        recipient: &Recipient,
    ) -> Result<String, DeliveryError> {
        if recipient.ntfy_server.trim().is_empty() || recipient.ntfy_topic.trim().is_empty() {
            return Err(DeliveryError::ChannelUnconfigured(
                "尚未配置 ntfy 服务器地址或高熵随机 Topic".into(),
            ));
        }
        let url = validate_https_url(&recipient.ntfy_server)
            .map_err(DeliveryError::ChannelUnconfigured)?;
        let topic = validate_high_entropy_topic(&recipient.ntfy_topic)
            .map_err(DeliveryError::ChannelUnconfigured)?;

        let time_str = format_time_hhmm_local(payload.timestamp_ms);
        let body_json = serde_json::json!({
            "topic": topic,
            "title": format!("来自 {} 的提醒（{}）", payload.sender_name, time_str),
            "message": payload.content,
            "priority": 3,
            "tags": ["bell"]
        });

        let token = self.resolve_recipient_secret(&recipient.id, "ntfy_default_token");

        let resp = tauri::async_runtime::block_on(async {
            let mut req = self.http.post(url).json(&body_json);
            if let Some(tk) = token {
                req = req.bearer_auth(tk);
            }
            req.send().await
        })
        .map_err(|e| {
            if e.is_timeout() || e.is_connect() {
                DeliveryError::Transient("无法连接 ntfy 服务器或请求超时".into())
            } else {
                DeliveryError::Transient("ntfy 网络请求异常".into())
            }
        })?;

        let status = resp.status();
        if status.is_success() {
            Ok("已通过 ntfy 推送服务成功发出".into())
        } else if matches!(status.as_u16(), 401 | 403) {
            Err(DeliveryError::Permanent(
                "ntfy 认证失败（401/403）：请检查安全存储中的访问令牌".into(),
            ))
        } else if status.as_u16() == 429 || status.is_server_error() {
            Err(DeliveryError::Transient(format!(
                "ntfy 服务暂时繁忙（HTTP {}）",
                status.as_u16()
            )))
        } else {
            Err(DeliveryError::Permanent(format!(
                "ntfy 返回错误状态 HTTP {}",
                status.as_u16()
            )))
        }
    }

    /// 企业微信官方群机器人 Webhook API。
    /// 仅调用官方授权接口 `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=...`，
    /// 绝不使用任何个人微信非官方协议、Hook 或模拟点击。
    fn deliver_wecom_official(
        &self,
        payload: &DeliveryPayload<'_>,
        recipient: &Recipient,
    ) -> Result<String, DeliveryError> {
        let Some(webhook_key_or_url) =
            self.resolve_recipient_secret(&recipient.id, "wecom_webhook_key")
        else {
            return Err(DeliveryError::ChannelUnconfigured(
                "尚未在系统安全存储中配置企业微信官方机器人 Webhook Key".into(),
            ));
        };

        let trimmed = webhook_key_or_url.trim();
        let endpoint = if trimmed.starts_with("https://") || trimmed.starts_with("http://localhost") {
            let parsed = validate_https_url(trimmed).map_err(DeliveryError::Permanent)?;
            let host = parsed.host_str().unwrap_or_default();
            if host != "qyapi.weixin.qq.com" && !is_loopback(host) {
                return Err(DeliveryError::Permanent(
                    "企业微信渠道仅支持官方域名 qyapi.weixin.qq.com".into(),
                ));
            }
            parsed
        } else {
            if !trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Err(DeliveryError::Permanent(
                    "企业微信机器人 Key 格式不正确".into(),
                ));
            }
            let full = format!("https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key={trimmed}");
            Url::parse(&full).map_err(|_| DeliveryError::Permanent("构造企业微信接口地址失败".into()))?
        };

        let time_str = format_time_hhmm_local(payload.timestamp_ms);
        let body = serde_json::json!({
            "msgtype": "text",
            "text": {
                "content": format!("【提醒 · 来自 {}】\n时间：{}\n内容：{}", payload.sender_name, time_str, payload.content)
            }
        });

        let resp = tauri::async_runtime::block_on(async {
            self.http.post(endpoint).json(&body).send().await
        })
        .map_err(|_| DeliveryError::Transient("连接企业微信官方接口超时或网络中断".into()))?;

        let status = resp.status();
        if status.is_server_error() || status.as_u16() == 429 {
            return Err(DeliveryError::Transient(format!(
                "企业微信接口繁忙（HTTP {}）",
                status.as_u16()
            )));
        }

        #[derive(Deserialize)]
        struct WeComResp {
            errcode: i32,
            errmsg: Option<String>,
        }

        let text = tauri::async_runtime::block_on(resp.text()).unwrap_or_default();
        let parsed: WeComResp = serde_json::from_str(&text)
            .map_err(|_| DeliveryError::Permanent("企业微信接口返回格式异常".into()))?;
        if parsed.errcode == 0 {
            Ok("已通过企业微信官方机器人接口送达".into())
        } else {
            let msg = parsed.errmsg.unwrap_or_else(|| "未知错误".into());
            Err(DeliveryError::Permanent(format!(
                "企业微信官方接口拒绝（errcode={}）：{}",
                parsed.errcode,
                msg.chars().take(120).collect::<String>()
            )))
        }
    }
}

impl DeliveryTransport for RealDeliveryTransport {
    fn deliver(
        &self,
        channel: ChannelKind,
        payload: &DeliveryPayload<'_>,
        recipient: &Recipient,
        _settings: &AppSettings,
    ) -> Result<String, DeliveryError> {
        match channel {
            ChannelKind::Desktop => self.deliver_desktop(payload, recipient),
            ChannelKind::Ntfy => self.deliver_ntfy(payload, recipient),
            ChannelKind::WecomBot => self.deliver_wecom_official(payload, recipient),
        }
    }
}

/// 接收端可选 ntfy 轮询：拉取自上次游标以来的消息并送入收件门控（支持系统通知、「知道了」与「稍后提醒」）。
pub fn poll_ntfy_incoming_once(
    db: &Database,
    notifier: &dyn DesktopNotifier,
    http: &reqwest::Client,
    since_cursor: &str,
) -> Result<(usize, Option<String>), String> {
    let settings = db.get_settings()?;
    if !settings.receive_ntfy_enabled || settings.receive_ntfy_topic.trim().is_empty() {
        return Ok((0, None));
    }
    let base = validate_https_url(&settings.receive_ntfy_server)?;
    let topic = validate_high_entropy_topic(&settings.receive_ntfy_topic)?;

    let poll_url = format!(
        "{}/{}/json?poll=1&since={}",
        base.as_str().trim_end_matches('/'),
        topic,
        since_cursor
    );
    let url = validate_https_url(&poll_url)?;
    let token = secrets::get("ntfy_default_token").ok().flatten();

    let text = tauri::async_runtime::block_on(async {
        let mut req = http.get(url).timeout(Duration::from_secs(10));
        if let Some(tk) = token {
            req = req.bearer_auth(tk);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("ntfy 接收轮询状态码 {}", resp.status().as_u16()));
        }
        resp.text().await.map_err(|e| e.to_string())
    })?;

    #[derive(Deserialize)]
    struct NtfyEvent {
        id: String,
        time: i64,
        event: String,
        title: Option<String>,
        message: Option<String>,
    }

    let mut accepted_count = 0usize;
    let mut latest_id: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<NtfyEvent>(trimmed) else {
            continue;
        };
        if ev.event != "message" {
            continue;
        }
        latest_id = Some(ev.id.clone());
        let Some(body) = ev.message.filter(|m| !m.trim().is_empty()) else {
            continue;
        };
        let sender = ev
            .title
            .as_deref()
            .and_then(|t| t.strip_prefix("来自 "))
            .and_then(|rest| rest.split(" 的提醒").next())
            .unwrap_or("远程配对伙伴");

        let ts_ms = ev.time.saturating_mul(1000);
        let dedup = format!("ntfy:{}", ev.id);
        if let Ok(IncomingGateOutcome::Accepted {
            inbox,
            notify_desktop,
        }) = db.receive_into_inbox(&dedup, sender, None, &body, ts_ms)
        {
            accepted_count += 1;
            if notify_desktop {
                let time_str = format_time_hhmm_local(ts_ms);
                let _ = notifier.notify(&DesktopToast {
                    title: format!("来自 {} 的提醒 · {}", sender, time_str),
                    body: format!("{}\n（可在面板点击「知道了」或「稍后提醒」）", body),
                    inbox_id: Some(inbox.id),
                });
            }
        }
    }

    Ok((accepted_count, latest_id))
}
