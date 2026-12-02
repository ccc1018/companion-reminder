//! 跨平台系统通知与开机自启适配层。
//!
//! 业务代码与调度器只依赖 `DesktopNotifier` trait 与本模块统一函数，
//! 不直接调用 macOS / Windows 平台特定 API。

use chrono::Offset;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{is_autostart_enabled, open_system_settings, set_autostart_enabled};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{is_autostart_enabled, open_system_settings, set_autostart_enabled};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn is_autostart_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn set_autostart_enabled(_enabled: bool) -> Result<bool, String> {
    Err("当前平台暂不支持开机自启配置".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn open_system_settings(_section: &str) -> Result<(), String> {
    Err("当前平台暂不支持自动打开系统设置".into())
}

pub fn platform_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "other"
    }
}

/// 获取系统本地 IANA 时区名称与当前 UTC 偏移展示字符串。
pub fn local_timezone_info() -> (String, String) {
    let iana = iana_time_zone::get_timezone().unwrap_or_else(|_| "Local".to_string());
    let offset_secs = chrono::Local::now().offset().fix().local_minus_utc();
    let sign = if offset_secs >= 0 { '+' } else { '-' };
    let abs = offset_secs.abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    let offset_label = format!("UTC{sign}{hours:02}:{mins:02}");
    (iana, offset_label)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopToast {
    pub title: String,
    pub body: String,
    pub inbox_id: Option<String>,
}

/// 跨平台系统桌面通知抽象接口（隔离 Tauri / OS 通知实现，便于在后端单测中无头验证）。
pub trait DesktopNotifier: Send + Sync {
    fn notify(&self, toast: &DesktopToast) -> Result<(), String>;
}

pub struct TauriDesktopNotifier {
    app: AppHandle,
}

impl TauriDesktopNotifier {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl DesktopNotifier for TauriDesktopNotifier {
    fn notify(&self, toast: &DesktopToast) -> Result<(), String> {
        self.app
            .notification()
            .builder()
            .title(&toast.title)
            .body(&toast.body)
            .show()
            .map_err(|e| format!("系统通知调用失败：{e}"))
    }
}

/// 供测试或无界面模式使用的内存桌面通知适配器。
#[derive(Default, Clone)]
pub struct RecordingNotifier {
    pub sent: Arc<Mutex<Vec<DesktopToast>>>,
}

impl DesktopNotifier for RecordingNotifier {
    fn notify(&self, toast: &DesktopToast) -> Result<(), String> {
        if let Ok(mut list) = self.sent.lock() {
            list.push(toast.clone());
        }
        Ok(())
    }
}
