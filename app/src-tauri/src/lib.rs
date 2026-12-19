mod agents;
mod diff;
mod fsx;
mod git;
mod github;
mod launch;
mod pm;
mod projects;
mod store;
mod updater;
#[cfg(windows)]
mod window_theme;

use std::sync::Mutex;

use tauri::Manager;
use tauri_plugin_window_state::{StateFlags, WindowExt};

// 从托盘退出时可能处于隐藏状态。启动只恢复几何和外观，显式显示一次。
fn window_state_flags() -> StateFlags {
    StateFlags::all() & !StateFlags::VISIBLE
}

pub struct AppState {
    pub token: Mutex<Option<String>>,
    pub http: github::Http,
    /// 当前 token 是否具备 project scope（None = 未探测/无法判断），登录与 auth_status 时记录
    pub has_project_scope: Mutex<Option<bool>>,
    /// 自研 PM 数据层（SQLite，app 数据目录 pm.sqlite3）
    pub pm: Mutex<pm::store::PmStore>,
}

/// 系统托盘：菜单「显示主窗口」/「退出」；tooltip 应用名+版本。
/// macOS 上表现为状态栏图标，行为一致。
fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::TrayIconBuilder;

    let show = MenuItemBuilder::with_id("show", "显示主窗口").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "退出").build(app)?;
    let menu = MenuBuilder::new(app).items(&[&show, &quit]).build()?;
    let tooltip = format!("GitGrove {}", app.package_info().version);

    TrayIconBuilder::new()
        .icon(
            app.default_window_icon()
                .expect("未配置默认窗口图标")
                .clone(),
        )
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            // app.exit 直接结束进程，不触发 CloseRequested 拦截
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let pm_store = pm::store::PmStore::open(&store::app_data_dir().join("pm.sqlite3"))
        .expect("初始化 PM 数据库失败");
    tauri::Builder::default()
        // 单实例：二次启动只激活已有实例的 main 窗口，不再出现第二个窗口/托盘图标。
        // 必须单实例：pm.sqlite3 与 window-state 的状态文件都按单写者设计，
        // 多实例并发读写会互相覆盖甚至损坏数据。插件要注册在 Builder 第一位，
        // 尽早持有实例锁（锁在插件 setup 时创建，晚于本轮的 PmStore::open；
        // 瞬态窗口由 open 的 busy_timeout 兜底——撞上首实例写事务时等待而非 panic）。
        // 与「关闭进托盘」配合：窗口隐藏或最小化时，回调里 unminimize + show + set_focus 唤回。
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // 将恢复和首次显示放在同一个 setup 回调，避免先展示配置中的默认尺寸。
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(window_state_flags())
                .skip_initial_state("main")
                .build(),
        )
        .manage(AppState {
            token: Mutex::new(None),
            http: github::Http::new(),
            has_project_scope: Mutex::new(None),
            pm: Mutex::new(pm_store),
        })
        .setup(|app| {
            setup_tray(app)?;
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(windows)]
                window_theme::apply(&window);
                // 恢复失败也必须显示；插件负责检查保存的位置是否还在当前显示器内。
                if let Err(error) = window.restore_state(window_state_flags()) {
                    eprintln!("恢复窗口状态失败：{error}");
                }
                window.show()?;
                let _ = window.set_focus();
            }
            Ok(())
        })
        // 关闭拦截：点 X 不退出，隐藏进托盘；托盘「退出」走 app.exit，
        // 不触发 CloseRequested，不会死锁
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            updater::install_update,
            // 认证
            github::auth_status,
            github::login_pat,
            github::logout,
            // My GitHub
            github::list_my_repos,
            // PM（自研项目管理）
            pm::pm_list_statuses,
            pm::pm_update_statuses,
            pm::pm_list_items,
            pm::pm_create_item,
            pm::pm_update_item,
            pm::pm_move_item,
            pm::pm_delete_item,
            pm::pm_list_milestones,
            pm::pm_create_milestone,
            pm::pm_update_milestone,
            pm::pm_delete_milestone,
            pm::pm_export_json,
            pm::pm_import_json,
            pm::pm_sync_github,
            pm::pm_set_github_issue_state,
            // 项目 / clone
            projects::check_clone_target,
            projects::clone_repo,
            projects::add_existing_project,
            projects::list_projects,
            github::project_overview,
            projects::project_removal_preview,
            projects::remove_project,
            // worktree / 分支
            projects::list_branches,
            projects::fetch_project,
            projects::pull_checkout,
            projects::merged_branches_plan,
            projects::delete_merged_branches,
            projects::create_worktree,
            projects::remove_worktree,
            projects::lock_worktree,
            // 文件系统
            fsx::read_dir,
            fsx::read_file_preview,
            fsx::checkout_status,
            fsx::checkout_commits,
            fsx::checkout_activity,
            diff::checkout_patch,
            fsx::search_checkout_files,
            fsx::allow_asset_scope,
            fsx::trash_path,
            launch::open_in_editor,
            launch::open_in_terminal,
            launch::open_in_zcode,
            launch::get_launch_preferences,
            launch::save_launch_preferences,
            launch::discover_launch_apps,
            agents::agent_open_support,
            agents::antigravity_installed,
            agents::agy_installed,
            agents::kimi_desktop_installed,
            agents::open_in_agent,
            fsx::reveal_in_explorer,
            // issues / PRs
            github::list_issues,
            github::list_prs,
            projects::spawn_issue_worktree,
            projects::spawn_pr_worktree,
            projects::create_pr,
            // Actions
            github::list_workflows,
            github::workflow_details,
            github::list_runs,
            github::rerun_run,
            github::cancel_run,
            github::dispatch_workflow,
            github::latest_run_for_branch,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[test]
fn startup_restores_geometry_without_restoring_hidden_tray_state() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let main = &config["app"]["windows"][0];
    assert_eq!(main["label"], "main");
    assert_eq!(main["visible"], false);
    assert_eq!(main["backgroundColor"], "#0d1117");
    let flags = window_state_flags();
    assert!(flags.contains(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED));
    assert!(!flags.contains(StateFlags::VISIBLE));
}
