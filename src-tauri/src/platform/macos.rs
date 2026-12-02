//! macOS 平台适配实现：通知设置跳转与 LaunchAgents 开机自启。
//! 不包含任何前台应用、屏幕、键盘或隐私监控 API。

use std::fs;
use std::path::PathBuf;

const LAUNCH_AGENT_LABEL: &str = "app.companion-reminder.desktop";

fn launch_agent_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "无法获取 HOME 目录".to_string())?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LAUNCH_AGENT_LABEL}.plist")))
}

pub fn is_autostart_enabled() -> Result<bool, String> {
    Ok(launch_agent_path()?.exists())
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    let plist_path = launch_agent_path()?;
    if !enabled {
        if plist_path.exists() {
            fs::remove_file(&plist_path).map_err(|e| format!("移除开机启动项失败：{e}"))?;
        }
        return Ok(false);
    }

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序路径：{e}"))?;
    let exe_str = exe.to_string_lossy();
    if let Some(parent) = plist_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 LaunchAgents 目录失败：{e}"))?;
    }

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCH_AGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe_str}</string>
    <string>--minimized</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    );
    fs::write(&plist_path, plist).map_err(|e| format!("写入开机启动配置失败：{e}"))?;
    Ok(true)
}

pub fn open_system_settings(section: &str) -> Result<(), String> {
    let url = match section {
        "notifications" => "x-apple.systempreferences:com.apple.Notifications-Settings.extension",
        _ => return Err("不支持的系统设置页面".into()),
    };
    std::process::Command::new("open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开 macOS 系统设置：{e}"))
}
