//! 窗口关闭策略：一张判定表，决定「关掉这个窗口之后该做什么」。
//!
//! 为什么要有这个模块：
//!
//! 以前三条关闭路径各自算「还剩几个窗口」，于是出现了自相矛盾的行为：
//!
//! - 关设置页 → 只 `ShowWindow(SW_HIDE)`（为了「再开秒开」），窗口其实还活着；
//! - 关主窗口 → 只有「窗口数 = 0」才切 headless；
//! - 而 gpui 的 `App::request_windowing()` 源码规定：**只要 `windows` 非空就拒绝
//!   切换**（隐藏窗口也算）。两件事叠起来的结果是：本次运行只要开过一次设置页，
//!   主窗口收进托盘后 GPU / D3D 资源就再也释放不掉（实测工作集卡在 61 MB），
//!   必须再走一次「托盘 → 设置 → 完成」才会销毁设置窗并降到 4 MB。
//!
//! 现在把判定收敛到这里，界面层只负责执行动作：
//!
//! | 关的是   | 条件                     | 动作 |
//! |----------|--------------------------|------|
//! | 设置页   | 主窗口还在               | 只销毁自己（主窗口继续占 GPU） |
//! | 设置页   | 主窗口已收进托盘         | 全部销毁 → 切 headless → 让出工作集 |
//! | 主窗口   | 设置「最小化到托盘」     | 主窗口 + 设置页一起销毁 → 切 headless |
//! | 主窗口   | 设置「直接退出」         | 退出进程 |
//!
//! 「全部销毁 → headless」是唯一的低内存终态：`request_windowing(Headless)` 会
//! `detach_gpu()`（停 vsync、释放 D3D 设备），随后再 `enter_background()` 把工作集
//! 让给系统。任何留着窗口的路径都不该被当成「已经收进托盘」。

/// 被关闭的窗口在这次关闭里的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRole {
    /// 主窗口（账号列表 + 签到面板）。
    Main,
    /// 独立的设置窗口。
    Settings,
    /// 既不是主窗口也不是设置窗口（例如记录已过期、或误传了别的句柄）。
    Unknown,
}

/// 关窗动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// 什么都不做（记录过期 / 不该被关的窗口）。
    Ignore,
    /// 只销毁当前这个窗口，其余窗口保持原样。
    DestroySelf,
    /// 销毁全部窗口 → 等窗口数归零 → 切 headless → 让出工作集。
    DestroyAllThenBackground,
    /// 直接退出进程（设置里选了「直接退出」）。
    ExitProcess,
}

/// 关窗判定。
///
/// - `minimize_to_tray`：设置页里「关闭窗口时」的选择；只有主窗口用它。
/// - `main_exists`：主窗口此刻是否还活着（关设置页时才需要）。
pub fn decide(role: WindowRole, minimize_to_tray: bool, main_exists: bool) -> CloseAction {
    match role {
        WindowRole::Unknown => CloseAction::Ignore,
        // 主窗口还在：设置页只是它上面的一扇独立窗口，销毁自己即可。
        // 主窗口占着的 D3D 设备继续复用，不必为关一扇辅助窗口重建。
        WindowRole::Settings if main_exists => CloseAction::DestroySelf,
        // 设置页是最后一个窗口：必须一并切 headless，否则平台一直停在 windowed。
        WindowRole::Settings => CloseAction::DestroyAllThenBackground,
        // 「最小化到托盘」= 两个窗口一起收（用户确认：设置页不单独留在屏幕上）。
        WindowRole::Main if minimize_to_tray => CloseAction::DestroyAllThenBackground,
        WindowRole::Main => CloseAction::ExitProcess,
    }
}

/// 依据窗口 id 判断角色。
///
/// 主窗口优先：`main_window_id` 是同一个 `AppView` 在两个窗口里渲染时的分流依据，
/// 一旦两者记录相同，宁可把这次关闭当成「误关主窗口」忽略，也不能真的拆掉主窗口。
pub fn role_of(
    id: gpui_kit::WindowId,
    main: Option<gpui_kit::WindowId>,
    settings: Option<gpui_kit::WindowId>,
) -> WindowRole {
    if main == Some(id) {
        WindowRole::Main
    } else if settings == Some(id) {
        WindowRole::Settings
    } else {
        WindowRole::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 关设置页且主窗口还在时只销毁自己() {
        // 主窗口继续用它已经 attach 的 GPU：这条路径绝不能顺手把主窗口也拆了
        assert_eq!(
            decide(WindowRole::Settings, true, true),
            CloseAction::DestroySelf
        );
        // 「直接退出」这个设置只影响主窗口，关设置页时不该退出进程
        assert_eq!(
            decide(WindowRole::Settings, false, true),
            CloseAction::DestroySelf
        );
    }

    #[test]
    fn 关设置页且主窗口已收托盘时全部销毁并切后台() {
        // 这是用户报的「内存卡在 20 多 MB」的收尾路径：设置页是最后一个窗口，
        // 只有全部销毁后才切得到 headless
        assert_eq!(
            decide(WindowRole::Settings, true, false),
            CloseAction::DestroyAllThenBackground
        );
        assert_eq!(
            decide(WindowRole::Settings, false, false),
            CloseAction::DestroyAllThenBackground
        );
    }

    #[test]
    fn 关主窗口按最小化到托盘设置分流() {
        assert_eq!(
            decide(WindowRole::Main, true, true),
            CloseAction::DestroyAllThenBackground
        );
        assert_eq!(
            decide(WindowRole::Main, false, true),
            CloseAction::ExitProcess
        );
        // 主窗口是最后一个窗口时两个设置值仍然各自有效
        assert_eq!(
            decide(WindowRole::Main, true, false),
            CloseAction::DestroyAllThenBackground
        );
        assert_eq!(
            decide(WindowRole::Main, false, false),
            CloseAction::ExitProcess
        );
    }

    #[test]
    fn 认不出的窗口一律忽略() {
        assert_eq!(
            decide(WindowRole::Unknown, true, true),
            CloseAction::Ignore
        );
    }

    #[test]
    fn 角色判定以主窗口优先() {
        use gpui_kit::WindowId;
        let main = WindowId::from(1u64);
        let settings = WindowId::from(2u64);

        assert_eq!(role_of(main, Some(main), Some(settings)), WindowRole::Main);
        assert_eq!(
            role_of(settings, Some(main), Some(settings)),
            WindowRole::Settings
        );
        // 记录相同（异常情况）：仍按主窗口处理，宁可忽略也不能拆错窗口
        assert_eq!(role_of(main, Some(main), Some(main)), WindowRole::Main);
        // 都对不上（记录已过期、或别的窗口）：不认
        assert_eq!(
            role_of(WindowId::from(9u64), Some(main), Some(settings)),
            WindowRole::Unknown
        );
        assert_eq!(role_of(main, None, None), WindowRole::Unknown);
    }
}
