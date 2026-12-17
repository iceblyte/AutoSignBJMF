//! 桌面端入口。

// 双击运行时不弹控制台窗口。
// release 用 Windows 子系统（无控制台），debug / test 保留控制台，方便看 panic 与测试输出。
#![cfg_attr(
    all(not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod assets;
mod boot;

/// 界面侧诊断日志：写到临时目录，release（无控制台）也能事后查。
pub fn ui_debug(message: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("bjmf-ui-debug.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}
mod runtime;
mod state;
mod system;
mod theme;
mod ui;
mod update;
mod window_policy;

use std::sync::Arc;

use bjmf_core::Paths;
use gpui_kit::*;

use crate::assets::Assets;
use crate::runtime::Runtime;
use crate::state::AppState;
use crate::ui::AppView;

/// 主窗口标题。单实例冲突时靠它找到已运行的窗口。
///
/// 统一取 `identity::APP_NAME`：任务栏、托盘、窗口标题、vbs 激活都用同一个串，
/// 避免哪天改了一处、别处还留着旧名字。
pub const WINDOW_TITLE: &str = system::identity::APP_NAME;

fn main() {
    // 单实例：已经有窗口在跑就把它叫到前面，然后退出（不重复签到）。
    // 注意这里是 GUI 子系统，println/eprintln 看不到，所以用窗口激活 + MessageBox 兜底。
    // QA/自动化场景允许跳过单实例检查，避免和用户正在运行的实例抢锁
    let skip_single = std::env::var_os("AUTOSIGN_NO_SINGLE").is_some();
    let _guard = if skip_single {
        None
    } else {
        Some(system::singleton::SingleInstance::acquire())
    };
    if !skip_single && _guard.as_ref().map(|guard| guard.is_none()).unwrap_or(false) {
        #[cfg(debug_assertions)]
        eprintln!("{WINDOW_TITLE} 已经在运行，已通知它把主窗口叫到前台。");
        // 先走命名事件：常驻实例可能已经把窗口销毁了（收进托盘 / --tray 模式），
        // 那种状态按标题根本找不到窗口，只有事件能把它叫出来。
        if system::wake::signal(system::wake::EVENT_NAME) {
            return;
        }
        // 事件不存在（老版本实例 / 被安全软件拦）：退回「找窗口 → 弹提示」
        if !system::win::activate_window_by_title(WINDOW_TITLE) {
            // 窗口找不到（可能已被隐藏/最小化到托盘），至少给用户一个看得见的提示
            system::win::message_box(
                WINDOW_TITLE,
                "程序已经在运行。\n窗口可能被最小化到了托盘，请在任务栏右下角的托盘图标里找一下。",
            );
        }
        return;
    }

    let paths = Paths::for_current_process();
    let _ = paths.ensure();
    let config_path = paths.config_file();
    let settings_path = paths.settings_file();
    // 首次运行（还没有 settings.json）默认开启开机自启；已有配置尊重用户选择。
    let first_run = !settings_path.exists();
    let mut state = AppState::load(paths);
    if first_run {
        state.settings.autostart = true;
        match state.settings.save(state.paths.settings_file()) {
            Ok(()) => state.log(
                state::LogKind::Info,
                "首次运行：已默认开启开机自启（开始菜单启动文件夹）",
            ),
            Err(error) => state.log(state::LogKind::Warn, format!("首次运行设置保存失败：{error}")),
        }
    }
    // 记一条启动日志：落盘后用户下次打开还能看到上次什么时候跑过
    state.log(
        crate::state::LogKind::Info,
        format!("程序启动，共 {} 个账号", state.config.students.len()),
    );

    // 开机自启：注册表是**本机**的，设置是跟着 data 目录走的（便携版会换机器、
    // 换盘符），所以每次启动按设置对齐一次。不这样做就会出现「界面显示已开启、
    // 开机其实没起来」——老版本只在注册表已有值时才改写，正是这个问题。
    //
    // 1.3.0 之前的 Run 项会让登录时先拉起旧副本（数据写进用户目录、还可能占住
    // 单实例锁），升级后顺手清掉。
    if system::autostart::remove_legacy_run_entry() {
        state.log(
            state::LogKind::Info,
            "开机自启：已清理旧版注册表启动项（HKCU Run）",
        );
    }
    match system::autostart::sync(state.settings.autostart) {
        system::autostart::Synced::Written => state.log(
            state::LogKind::Info,
            "开机自启：已在开始菜单启动文件夹创建快捷方式（--tray 静默启动）",
        ),
        system::autostart::Synced::Removed => {
            state.log(state::LogKind::Info, "开机自启：已从开始菜单启动文件夹移除")
        }
        system::autostart::Synced::Kept => state.log(
            state::LogKind::Info,
            "开机自启：现有快捷方式由 Scoop 安装管理，本副本未覆盖",
        ),
        system::autostart::Synced::Failed => state.log(
            state::LogKind::Warn,
            "开机自启：创建开始菜单启动快捷方式失败（可能被安全软件拦住）",
        ),
        system::autostart::Synced::UpToDate | system::autostart::Synced::Absent => {}
    }

    // 应用身份：显式 AppID + 注册显示名（必须在第一个窗口创建之前）
    system::identity::install();
    if let Some(warning) = system::identity::self_check() {
        state.log(crate::state::LogKind::Warn, warning);
    }

    // 后台：调度线程 + 托盘
    // 托盘菜单的初始文案取**注册表实际状态**，别拿 json 里的意愿冒充
    let runtime = Arc::new(Runtime::start(
        config_path,
        settings_path,
        system::autostart::is_active(),
    ));

    // 开机自启（注册表里带 --tray）或显式要求：不建窗口，只跑托盘 + 调度。
    // 这样开机那一刻不会初始化 D3D，第一次点托盘才建窗。
    let tray_only = std::env::var_os("AUTOSIGN_TRAY_ONLY").is_some()
        || std::env::args().any(|arg| arg == "--tray" || arg == "--silent");

    // 唤醒监听：第二次双击 exe 的进程会 SetEvent，这里收到就当一次「托盘打开」，
    // 复用同一条已经验证过的通道（托盘模式建窗 / 正常模式显示或重建主窗口）。
    // 必须建在 Runtime 之后、窗口之前：托盘模式下没有窗口也要能收到。
    if let Some(wake) = system::wake::create(system::wake::EVENT_NAME) {
        let runtime = runtime.clone();
        let spawned = std::thread::Builder::new()
            .name("bjmf-wake".into())
            .spawn(move || loop {
                if !system::wake::wait(&wake, u32::MAX) {
                    break;
                }
                crate::ui_debug("wake: 收到第二次启动的唤醒");
                runtime.send_tray_command(system::tray::TrayCommand::Open);
            });
        if let Err(error) = spawned {
            crate::ui_debug(&format!("wake: 监听线程起不来：{error}"));
        }
    } else {
        crate::ui_debug("wake: 事件创建失败，第二次启动只能退回找窗口 / 弹提示");
    }

    let mut app = application().with_assets(Assets);
    if tray_only {
        // headless 起步：平台不 attach GPU（设备 / 图集 / 交换链一个都不占）
        app = app.with_windowing(gpui_kit::WindowingRequest::Headless);
    }

    app.run(move |cx| {
        gpui_kit::init(cx);
        // 托盘模式下启动时一个窗口都没有，gpui 默认会当成"该退出了"
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);

        if tray_only {
            boot::tray_only(state, runtime, cx);
        } else {
            boot::open_main_window(state, runtime, cx);
        }
    });
}
