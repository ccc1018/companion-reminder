// 在 Windows 发布版本中不弹出额外的控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    companion_reminder_lib::run()
}
