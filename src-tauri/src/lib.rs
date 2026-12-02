//! 轻羽提醒 · 定时提醒与消息推送器 Tauri 后端入口。
//!
//! 职责：
//! - 初始化 SQLite 数据库与常驻后台提醒调度线程（窗口关闭隐藏至托盘后依然按时触发）；
//! - 提供提醒 CRUD、立即发送、配对邀请与同意确认、收件箱「知道了 / 稍后提醒」、渠道凭证安全存储等 IPC 命令；
//! - 管理跨平台系统托盘菜单与开机自启设置。

pub mod channels;
mod db;
mod export;
pub mod models;
pub mod platform;
pub mod scheduler;
pub mod secrets;
pub mod time_calc;

#[cfg(test)]
mod scheduler_tests;

use channels::{build_http_client, RealDeliveryTransport};
use db::{generate_high_entropy_topic, now_ms, Database};
use models::{
    AppSettings, ChannelKind, DeliveryJob, InboxMessage, InstantSendInput, InstantSendResult,
    PairingInviteCreated, Recipient, RecipientStatus, Reminder, ReminderStatus,
    UpsertReminderInput,
};
use platform::{DesktopNotifier, TauriDesktopNotifier};
use scheduler::SchedulerEngine;
use serde::Serialize;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use time_calc::compute_next_trigger_in_tz;

const EVT_STATE_CHANGED: &str = "app://state-changed";

struct AppState {
    db: Database,
    scheduler: SchedulerEngine,
    timezone_iana: String,
    timezone_offset: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeInfo {
    os: &'static str,
    version: &'static str,
    timezone_iana: String,
    timezone_offset: String,
    autostart_enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapSnapshot {
    runtime: RuntimeInfo,
    settings: AppSettings,
    recipients: Vec<Recipient>,
    reminders: Vec<Reminder>,
    inbox: Vec<InboxMessage>,
    recent_jobs: Vec<DeliveryJob>,
}

fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn quit_app_cleanly(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.scheduler.shutdown();
    }
    app.exit(0);
}

fn hydrate_settings(db: &Database) -> Result<AppSettings, String> {
    let mut s = db.get_settings()?;
    s.autostart_enabled = platform::is_autostart_enabled().unwrap_or(s.autostart_enabled);
    s.has_default_ntfy_token = secrets::exists("ntfy_default_token").unwrap_or(false);
    s.has_wecom_webhook_key = secrets::exists("wecom_webhook_key").unwrap_or(false);
    Ok(s)
}

fn list_recipients_with_secrets(db: &Database) -> Result<Vec<Recipient>, String> {
    db.list_recipients(|rec_id| {
        let slot = format!("recipient:{rec_id}");
        secrets::exists(&slot).unwrap_or(false)
    })
}

// ---------------- Tauri Commands ----------------

#[tauri::command]
fn app_bootstrap(state: State<AppState>) -> Result<BootstrapSnapshot, String> {
    let settings = hydrate_settings(&state.db)?;
    Ok(BootstrapSnapshot {
        runtime: RuntimeInfo {
            os: platform::platform_name(),
            version: env!("CARGO_PKG_VERSION"),
            timezone_iana: state.timezone_iana.clone(),
            timezone_offset: state.timezone_offset.clone(),
            autostart_enabled: settings.autostart_enabled,
        },
        settings,
        recipients: list_recipients_with_secrets(&state.db)?,
        reminders: state.db.list_reminders()?,
        inbox: state.db.list_inbox(60)?,
        recent_jobs: state.db.list_recent_jobs(40)?,
    })
}

#[tauri::command]
fn preview_next_trigger(
    repeat_mode: models::RepeatMode,
    once_local: Option<String>,
    daily_times: Vec<String>,
) -> Result<Option<i64>, String> {
    compute_next_trigger_in_tz(
        &chrono::Local,
        repeat_mode,
        once_local.as_deref(),
        &daily_times,
        now_ms(),
    )
}

#[tauri::command]
fn reminder_upsert(
    state: State<AppState>,
    input: UpsertReminderInput,
) -> Result<Reminder, String> {
    let tz_display = format!("{} ({})", state.timezone_iana, state.timezone_offset);
    let saved = state.db.upsert_reminder(input, &tz_display, now_ms())?;
    state.scheduler.notify_wake();
    Ok(saved)
}

#[tauri::command]
fn reminder_set_status(
    state: State<AppState>,
    id: String,
    status: ReminderStatus,
) -> Result<Reminder, String> {
    let updated = state.db.set_reminder_status(&id, status, now_ms())?;
    state.scheduler.notify_wake();
    Ok(updated)
}

#[tauri::command]
fn reminder_delete(state: State<AppState>, id: String) -> Result<(), String> {
    state.db.delete_reminder(&id)?;
    state.scheduler.notify_wake();
    Ok(())
}

#[tauri::command]
async fn message_send_instant(
    app: AppHandle,
    input: InstantSendInput,
) -> Result<InstantSendResult, String> {
    let scheduler = app.state::<AppState>().scheduler.clone();
    let res = tauri::async_runtime::spawn_blocking(move || scheduler.send_instant(input, now_ms()))
        .await
        .map_err(|e| format!("任务执行异常：{e}"))??;
    let _ = app.emit(EVT_STATE_CHANGED, ());
    Ok(res)
}

#[tauri::command]
async fn reminder_send_test(
    app: AppHandle,
    recipient_id: String,
) -> Result<InstantSendResult, String> {
    let scheduler = app.state::<AppState>().scheduler.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        scheduler.send_test_reminder(&recipient_id, now_ms())
    })
    .await
    .map_err(|e| format!("测试任务异常：{e}"))??;
    let _ = app.emit(EVT_STATE_CHANGED, ());
    Ok(res)
}

#[tauri::command]
fn pairing_generate_topic(prefix: Option<String>) -> String {
    generate_high_entropy_topic(prefix.as_deref().unwrap_or("cr_push"))
}

#[tauri::command]
fn pairing_create_invite(
    state: State<AppState>,
    inviter_name: String,
    ntfy_server: String,
    explicit_consent: bool,
) -> Result<PairingInviteCreated, String> {
    let invite = state
        .db
        .create_pairing_invite(&inviter_name, &ntfy_server, explicit_consent)?;
    state.scheduler.notify_wake();
    Ok(invite)
}

#[tauri::command]
fn pairing_accept_invite(
    state: State<AppState>,
    invite_link: String,
    one_time_code: String,
    recipient_consented: bool,
) -> Result<Recipient, String> {
    state
        .db
        .accept_invite_link(&invite_link, &one_time_code, recipient_consented, now_ms())
}

#[tauri::command]
fn recipient_confirm_consent(state: State<AppState>, id: String) -> Result<Recipient, String> {
    state.db.confirm_recipient_consent(&id, now_ms())
}

#[tauri::command]
fn recipient_set_status(
    state: State<AppState>,
    id: String,
    status: RecipientStatus,
) -> Result<Recipient, String> {
    let rec = state.db.update_recipient_status(&id, status, now_ms())?;
    state.scheduler.notify_wake();
    Ok(rec)
}

#[tauri::command]
fn recipient_update_channel(
    state: State<AppState>,
    id: String,
    name: String,
    channel_kind: ChannelKind,
    ntfy_server: String,
    ntfy_topic: String,
) -> Result<Recipient, String> {
    state.db.update_recipient_channel(
        &id,
        &name,
        channel_kind,
        &ntfy_server,
        &ntfy_topic,
        now_ms(),
    )
}

#[tauri::command]
fn inbox_acknowledge(state: State<AppState>, id: String) -> Result<(), String> {
    state.db.acknowledge_inbox(&id, now_ms())
}

#[tauri::command]
fn inbox_snooze(
    state: State<AppState>,
    id: String,
    minutes: Option<u32>,
) -> Result<i64, String> {
    let due_at = state.db.snooze_inbox(&id, minutes, now_ms())?;
    state.scheduler.notify_wake();
    Ok(due_at)
}

#[tauri::command]
fn settings_save(state: State<AppState>, mut settings: AppSettings) -> Result<AppSettings, String> {
    if let Ok(applied) = platform::set_autostart_enabled(settings.autostart_enabled) {
        settings.autostart_enabled = applied;
    }
    state.db.save_settings(settings)?;
    state.scheduler.notify_wake();
    hydrate_settings(&state.db)
}

#[tauri::command]
fn secret_set(name: String, value: String) -> Result<(), String> {
    secrets::set(&name, &value)
}

#[tauri::command]
fn secret_delete(name: String) -> Result<(), String> {
    secrets::delete(&name)
}

#[tauri::command]
fn open_system_settings(section: String) -> Result<(), String> {
    platform::open_system_settings(&section)
}

#[tauri::command]
async fn data_export(app: AppHandle, file_name: String) -> Result<bool, String> {
    let contents = {
        let state = app.state::<AppState>();
        state.db.export_snapshot_json()?
    };
    export::export_json(app, contents, file_name).await
}

#[tauri::command]
fn data_revoke_all_pairings(state: State<AppState>) -> Result<usize, String> {
    let count = state.db.revoke_all_pairings(now_ms())?;
    state.scheduler.notify_wake();
    Ok(count)
}

#[tauri::command]
fn data_wipe_all(state: State<AppState>) -> Result<(), String> {
    // 清除已知全局安全存储密钥与接收者专属密钥槽位
    if let Ok(recs) = state.db.list_recipients(|_| false) {
        for r in recs {
            let _ = secrets::delete(&format!("recipient:{}", r.id));
        }
    }
    let _ = secrets::delete("ntfy_default_token");
    let _ = secrets::delete("wecom_webhook_key");
    let _ = secrets::delete("pairing_signing_secret");
    state.db.wipe_all_data()?;
    state.scheduler.notify_wake();
    Ok(())
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    quit_app_cleanly(&app);
}

// ---------------- Tray Setup ----------------

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let header = MenuItem::with_id(app, "header", "● 轻羽提醒 · 后台调度运行中", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "打开提醒面板", true, None::<&str>)?;
    let test = MenuItem::with_id(app, "test", "发送一条本机测试提醒", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出轻羽提醒", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &header,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &test,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("轻羽提醒 · 定时提醒常驻运行中")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "test" => {
                let scheduler = app.state::<AppState>().scheduler.clone();
                let handle = app.clone();
                std::thread::spawn(move || {
                    let _ = scheduler.send_test_reminder("self", now_ms());
                    let _ = handle.emit(EVT_STATE_CHANGED, ());
                });
            }
            "quit" => quit_app_cleanly(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let launched_minimized = std::env::args().any(|a| a == "--minimized");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("无法获取应用数据目录：{e}"))?;
            let db_path = app_data_dir.join("reminders_v2.sqlite3");
            let db = Database::open(&db_path)?;

            let (timezone_iana, timezone_offset) = platform::local_timezone_info();
            let http = build_http_client();
            let notifier: Arc<dyn DesktopNotifier> =
                Arc::new(TauriDesktopNotifier::new(handle.clone()));
            let transport = Arc::new(RealDeliveryTransport::new(
                db.clone(),
                notifier.clone(),
                http.clone(),
            ));

            let scheduler = SchedulerEngine::new(db.clone(), transport);
            let emit_handle = handle.clone();
            scheduler.spawn_background_loop(
                notifier,
                http,
                Arc::new(move || {
                    let _ = emit_handle.emit(EVT_STATE_CHANGED, ());
                }),
            );

            app.manage(AppState {
                db,
                scheduler,
                timezone_iana,
                timezone_offset,
            });

            setup_tray(&handle)?;

            if launched_minimized {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭窗口时隐藏到系统托盘，确保 Rust 后端提醒调度器持续准点触发。
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_bootstrap,
            preview_next_trigger,
            reminder_upsert,
            reminder_set_status,
            reminder_delete,
            message_send_instant,
            reminder_send_test,
            pairing_generate_topic,
            pairing_create_invite,
            pairing_accept_invite,
            recipient_confirm_consent,
            recipient_set_status,
            recipient_update_channel,
            inbox_acknowledge,
            inbox_snooze,
            settings_save,
            secret_set,
            secret_delete,
            open_system_settings,
            data_export,
            data_revoke_all_pairings,
            data_wipe_all,
            quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = &event {
            show_main_window(app);
        }
        if let RunEvent::ExitRequested { .. } = &event {
            if let Some(state) = app.try_state::<AppState>() {
                state.scheduler.shutdown();
            }
        }
    });
}
