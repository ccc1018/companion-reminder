//! 导出数据：由用户在系统保存对话框中选择位置后写入 JSON 文件。

use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

pub async fn export_json(app: AppHandle, contents: String, file_name: String) -> Result<bool, String> {
    let safe_name: String = file_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(80)
        .collect();
    let safe_name = if safe_name.ends_with(".json") && safe_name.len() > 5 {
        safe_name
    } else {
        "companion-reminder-export.json".to_string()
    };

    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("导出陪伴提醒数据")
            .set_file_name(&safe_name)
            .add_filter("JSON", &["json"])
            .blocking_save_file()
    })
    .await
    .map_err(|_| "无法打开保存对话框".to_string())?;

    let Some(path) = picked else {
        return Ok(false); // 用户取消
    };
    let path = path.into_path().map_err(|_| "无效的保存路径".to_string())?;
    std::fs::write(&path, contents).map_err(|e| format!("写入文件失败：{e}"))?;
    Ok(true)
}
