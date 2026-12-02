//! Windows 平台适配实现：通知设置跳转与当前用户注册表 Run 开机自启。
//! 不包含任何窗口监听、进程扫描或屏幕读取 API。

const RUN_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "CompanionReminder";

pub fn is_autostart_enabled() -> Result<bool, String> {
    let output = std::process::Command::new("reg.exe")
        .args(["query", RUN_REG_KEY, "/v", RUN_VALUE_NAME])
        .output()
        .map_err(|e| format!("读取开机启动状态失败：{e}"))?;
    Ok(output.status.success())
}

pub fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    if !enabled {
        let _ = std::process::Command::new("reg.exe")
            .args(["delete", RUN_REG_KEY, "/v", RUN_VALUE_NAME, "/f"])
            .output();
        return Ok(false);
    }

    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序路径：{e}"))?;
    let cmd_value = format!("\"{}\" --minimized", exe.to_string_lossy());
    let out = std::process::Command::new("reg.exe")
        .args([
            "add",
            RUN_REG_KEY,
            "/v",
            RUN_VALUE_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &cmd_value,
            "/f",
        ])
        .output()
        .map_err(|e| format!("写入 Windows 开机启动项失败：{e}"))?;
    if !out.status.success() {
        return Err("设置 Windows 开机自启失败".into());
    }
    Ok(true)
}

pub fn open_system_settings(section: &str) -> Result<(), String> {
    let uri = match section {
        "notifications" => "ms-settings:notifications",
        _ => return Err("不支持的系统设置页面".into()),
    };
    std::process::Command::new("explorer.exe")
        .arg(uri)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开 Windows 系统设置：{e}"))
}
