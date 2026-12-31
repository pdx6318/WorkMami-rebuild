//! WorkMami 后端库入口：模块装配 + Tauri Builder。

mod accounts;
mod api;
mod commands;
mod data;
mod error;
#[cfg(mobile)]
mod mobile_shim;
mod oauth;
mod platform;
mod proxy;
mod scheduler;
mod state;
mod usage;
mod vault;
mod wbauth;

use std::sync::Arc;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};

use state::AppState;
use tauri::Manager;

/// 是否正在真正退出：关闭窗口的默认行为是收起到托盘，退出菜单需要绕过它。
#[cfg(desktop)]
static QUITTING: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 是否启用"收起到托盘"（读取失败时按启用处理）。
#[cfg(desktop)]
fn tray_on_close(app: &tauri::AppHandle) -> bool {
    app.try_state::<Arc<AppState>>()
        .map(|s| s.settings.read().unwrap().minimize_to_tray)
        .unwrap_or(true)
}

#[cfg(desktop)]
fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 WorkMami", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("WorkMami")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => {
                QUITTING.store(true, Ordering::SeqCst);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // 左键单击：显示并聚焦主窗口。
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
    let mut builder = tauri::Builder::default();

    // 单实例锁与开机自启仅桌面端可用；移动端由系统进程模型管理。
    #[cfg(desktop)]
    {
        // 单实例：重复启动时把已有窗口唤到前台。
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_main_window(app);
        }));
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![]),
        ));
    }
    builder = builder
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init());

    // 移动端：注入脚本伪装桌面 UA（登录页显示扫码/其他登录方式）并加悬浮返回按钮。
    #[cfg(mobile)]
    {
        builder = builder.plugin(mobile_shim::plugin());
    }

    // 桌面端窗口事件：登录窗关闭时终止 OAuth 会话；主窗关闭/最小化收起到托盘。
    // 移动端为单 WebView 且无系统托盘，不注册窗口事件。
    #[cfg(desktop)]
    {
        builder = builder.on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let is_main = window.label() == "main";
                if is_main
                    && !QUITTING.load(Ordering::SeqCst)
                    && tray_on_close(window.app_handle())
                {
                    api.prevent_close();
                    let _ = window.hide();
                    return;
                }
                oauth::on_window_event(window.label(), false);
            }
            tauri::WindowEvent::Destroyed => oauth::on_window_event(window.label(), true),
            tauri::WindowEvent::Resized(_) => {
                // Windows/macOS 最小化会触发 Resized，此时直接隐藏窗口（任务栏也不再占位）。
                if window.label() == "main"
                    && !QUITTING.load(Ordering::SeqCst)
                    && tray_on_close(window.app_handle())
                    && window.is_minimized().unwrap_or(false)
                {
                    let _ = window.hide();
                }
            }
            _ => {}
        });
    }

    builder = builder.setup(|app| {
        platform::init_paths(app.handle());
        let app_state = Arc::new(AppState::load()?);
        app.manage(app_state.clone());

        // 系统托盘（仅桌面端）：关闭/最小化后从这里恢复或退出。
        #[cfg(desktop)]
        {
            if let Err(e) = build_tray(app.handle()) {
                tracing::warn!("创建托盘图标失败: {e}");
            }

            // 一次性迁移：旧钥匙串 token → 本地加密 vault（迁移后 keyring 条目删除）
            {
                let uids: Vec<String> = app_state.accounts.all().iter().map(|a| a.uid.clone()).collect();
                if !uids.is_empty() {
                    vault::migrate_from_keyring("com.workmami.accounts", &uids);
                }
            }
        }
    
        // 账号统一通过"网页授权"添加（扫描无法取得可用 token，已退役）。
        // 登录窗会话隔离（清掉上一个账号的 WebView 会话、避免"选择账号"弹窗）已下沉到 oauth::begin，
        // 每次开窗前清一次并等清理跑完再导航；不在此处启动时清，避免与快速点击的 begin 清理重叠。
    
        // 启动反代（若配置为启用）
        if app_state.proxy_settings().enabled {
            let st = app_state.clone();
            tauri::async_runtime::spawn(async move {
                proxy::start(st).await;
            });
        }
    
        // 启动调度器（传 AppHandle 用于旅行自动领取通知）
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            match scheduler::start(handle, app_state.clone()).await {
                Ok(sched) => {
                    // 持有 scheduler 防止被 drop
                    use std::sync::OnceLock;
                    static SCHED: OnceLock<tokio_cron_scheduler::JobScheduler> = OnceLock::new();
                    let _ = SCHED.set(sched);
                }
                Err(e) => tracing::error!("调度器启动失败: {e}"),
            }
        });
    
        Ok(())
    });

    builder = builder.invoke_handler(tauri::generate_handler![
        commands::app_info,
        commands::get_settings,
        commands::save_settings,
        commands::storage_info,
        commands::set_storage_dir,
        commands::set_minimize_to_tray,
        commands::autostart_status,
        commands::set_autostart,
        commands::open_data_dir,
        commands::restart_app,
        commands::proxy_status,
        commands::list_accounts,
        commands::credential_status,
        commands::set_account_enabled,
        commands::set_account_tags,
        commands::delete_account,
        commands::refresh_quota,
        commands::credit_ledger,
        commands::list_models,
        commands::oauth_begin,
        commands::oauth_poll,
        commands::oauth_cancel,
        commands::checkin_status,
        commands::checkin_all,
        commands::checkin_one,
        commands::travel_overview,
        commands::travel_depart,
        commands::travel_claim,
        commands::travel_records,
        commands::data_list,
        commands::data_read,
        commands::data_delete,
        commands::data_export,
        commands::data_backup,
        commands::data_migrate,
        commands::data_uids,
        commands::dashboard_summary,
        commands::dashboard_trend,
        commands::dashboard_top,
        commands::dashboard_heatmap,
        commands::dashboard_balances,
        commands::dashboard_import_app,
        commands::dashboard_requests,
        commands::dashboard_account_billing,
    ]);

    builder.run(tauri::generate_context!()).expect("运行 WorkMami 失败");
}
