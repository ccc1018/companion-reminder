//! 系统安全存储：macOS Keychain / Windows Credential Manager。
//!
//! 设计原则：
//! - API 密钥、企业微信 Webhook Key、ntfy 令牌与配对密钥只能“写入 / 删除 / 查询是否存在”，
//!   **绝不提供读回前端的命令**，也绝不写入 SQLite 或日志。
//! - 真正使用凭证的网络请求全部在 Rust 侧完成。

const SERVICE: &str = "app.companion-reminder.desktop";

/// 校验允许保存的密钥槽位名称（固定槽位或受控的接收者专属槽位 `recipient:<id>`）。
pub fn validate_name(name: &str) -> Result<(), String> {
    if matches!(
        name,
        "ntfy_default_token" | "wecom_webhook_key" | "pairing_signing_secret"
    ) {
        return Ok(());
    }
    if let Some(rest) = name.strip_prefix("recipient:") {
        let valid = !rest.is_empty()
            && rest.len() <= 64
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if valid {
            return Ok(());
        }
    }
    Err(format!("不支持的凭证槽位名称: {name}"))
}

fn entry(name: &str) -> Result<keyring::Entry, String> {
    validate_name(name)?;
    keyring::Entry::new(SERVICE, name).map_err(|e| format!("无法访问系统安全存储: {e}"))
}

pub fn set(name: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("凭证内容不能为空".into());
    }
    if value.len() > 4096 {
        return Err("凭证长度超出限制".into());
    }
    entry(name)?
        .set_password(value)
        .map_err(|e| format!("保存到系统安全存储失败: {e}"))
}

pub fn delete(name: &str) -> Result<(), String> {
    match entry(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("删除凭证失败: {e}")),
    }
}

pub fn exists(name: &str) -> Result<bool, String> {
    match entry(name)?.get_password() {
        Ok(_) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("读取系统安全存储状态失败: {e}")),
    }
}

/// 仅供 Rust 内部渠道投递模块读取。
pub(crate) fn get(name: &str) -> Result<Option<String>, String> {
    match entry(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("读取系统安全存储失败: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_fixed_and_recipient_secret_slots() {
        assert!(validate_name("ntfy_default_token").is_ok());
        assert!(validate_name("wecom_webhook_key").is_ok());
        assert!(validate_name("recipient:rec_1234-abcd").is_ok());
        assert!(validate_name("recipient:").is_err());
        assert!(validate_name("recipient:../etc/passwd").is_err());
        assert!(validate_name("arbitrary_key").is_err());
    }
}
