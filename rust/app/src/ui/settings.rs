//! 设置窗口（屏 04 / 05）：860×560，左侧三项导航 + 右侧内容。
//!
//! 是**独立窗口**（不是覆盖层），并且和主窗口用同一套外观实现：
//! 客户端装饰 + 自绘标题栏（logo / 标题 / — ✕）+ 跟光标拖动 + Esc 关闭。
//! 两个窗口共用同一个 `AppView` 实体，所以主题、账号、日志都是实时同步的；
//! 窗口归属靠 `main_window_id` 区分（同一个 render 里分流）。

use gpui_kit::base::StyledExt;
use gpui_kit::prelude::*;
use gpui_kit::{img, KeyDownEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{div, px, rgb, AnyElement, App, Context, Div, Hsla};

use crate::theme::*;
use crate::ui::main_view::{window_button, AppView, SettingsTab, WindowButton};
use crate::ui::widgets::*;

pub fn render(view: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    let body = match view.settings_tab {
        SettingsTab::General => general(view, p, cx),
        SettingsTab::Data => data(view, p, cx),
        SettingsTab::About => about(view, p, cx),
    };

    // 图标改用 gpui-kit 内置的 Lucide 图标集（与 ElegantClipboard 同一套），
    // 不再自己维护 assets/icons/*.svg
    let items = [
        (SettingsTab::General, IconName::Settings, "常规"),
        (SettingsTab::Data, IconName::HardDrive, "数据"),
        (SettingsTab::About, IconName::Info, "关于"),
    ];
    let mut nav = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(10.0))
        .w(px(176.0))
        .h_full()
        .bg(rgb(p.surface_2))
        .border_r_1()
        .border_color(rgb(p.line));
    for (tab, icon, title) in items {
        let active = view.settings_tab == tab;
        let mut item = div()
            .id(gpui_kit::SharedString::from(format!("set-tab-{title}")))
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(30.0))
            .px(px(9.0))
            .rounded(px(7.0))
            .cursor_pointer()
            // 选中项用强调色实底 + 白字（参考 ElegantClipboard 的导航）
            .bg(rgb(if active { p.accent } else { p.surface_2 }))
            .border_1()
            .border_color(rgb(if active { p.accent } else { p.surface_2 }))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.settings_tab = tab;
                cx.notify();
            }))
            .child(
                Icon::new(icon)
                    .w(px(14.0))
                    .h(px(14.0))
                    .text_color(rgb(if active { 0xffffff } else { p.text_3 })),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(if active { 0xffffff } else { p.text_2 }))
                    .child(title),
            );

        if !active {
            item = item.hover(|style| style.bg(rgb(p.surface_3)));
        }
        nav = nav.child(item);
    }

    // 底部版本信息（参考图的左下角）
    nav = nav
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(rgb(p.line))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_3))
                        .child(format!("版本号  v{}", env!("CARGO_PKG_VERSION"))),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_3))
                        .child("Rust 版 · MIT License"),
                ),
        );

    // 与主窗口同一套自绘标题栏：设置窗口也不再要系统标题栏
    let titlebar = div()
        .h(px(TITLEBAR_H))
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .bg(rgb(p.surface_2))
        .border_b_1()
        .border_color(rgb(p.line))
        .child(
            div()
                .flex()
                .items_center()
                .h_full()
                .flex_1()
                .min_w_0()
                .pl(px(12.0))
                .pr(px(8.0))
                .gap(px(8.0))
                .child(img("logo-64.png").w(px(20.0)).h(px(20.0)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgb(p.text_2))
                        .child("设置"),
                ),
        )
        // 按钮不落在拖拽区里，否则按不到
        .child(window_button(WindowButton::Min, p, cx))
        .child(window_button(WindowButton::Close, p, cx));

    div()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&view.settings_focus)
        .bg(rgb(p.surface))
        // 拖动/吸附由系统接管（WM_NCHITTEST → HTCAPTION），这里只留 Esc 关闭
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key.as_str() == "escape" {
                this.close_settings(window, cx);
            }
        }))
        .child(titlebar)
        .child(div().flex_1().min_h_0().flex().child(nav).child(body))
        .into_any_element()
}

fn pane(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .p(px(16.0))
        .gap(px(2.0))
}

fn group(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(p.line))
        .px(px(14.0))
}

fn heading(text: &'static str, p: &Palette) -> Div {
    div().text_size(px(13.0)).text_color(rgb(p.text)).child(text)
}

fn sub(text: &'static str, p: &Palette) -> Div {
    div()
        .text_size(px(11.5))
        .text_color(rgb(p.text_3))
        .mb(px(8.0))
        .child(text)
}

fn row(title: &'static str, description: &'static str, control: AnyElement, p: &Palette) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .py(px(11.0))
        .border_b_1()
        .border_color(rgb(p.line))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(12.5)).text_color(rgb(p.text)).child(title))
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_3))
                        .child(description),
                ),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn general(view: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    // 开关按**本机注册表实际状态**显示，而不是 json 里的意愿：便携版换台机器、
    // 换个盘符之后，json 说「开」、注册表里却没有 —— 那就是没开，不能让界面撒谎。
    let autostart = crate::system::autostart::is_active();
    let minimize = view.state.settings.minimize_to_tray;
    let theme_index = match view.state.theme {
        ThemeMode::Light => 0,
        ThemeMode::Dark => 1,
        ThemeMode::System => 2,
    };

    // 用 gpui-kit 的 Switch（带键盘可达性与过渡动画），只把轨道色接成我们的强调色
    let app = cx.entity();
    let autostart_switch = Switch::new("set-autostart")
        .checked(autostart)
        .color(Hsla::from(rgb(p.accent)))
        .on_change(move |checked: &bool, _window, cx: &mut App| {
            let next = *checked;
            app.update(cx, |view, cx| {
                // 先创建快捷方式，再以「写完的真实状态」为准落盘 —— 否则设置里
                // 「开着」而实际没写上，用户看到的是个假开关。
                crate::system::autostart::set_enabled(next);
                let actual = crate::system::autostart::is_active();
                if actual == next {
                    view.state.settings.autostart = next;
                    let _ = view.state.settings.save(view.state.paths.settings_file());
                } else {
                    view.state.log(
                        crate::state::LogKind::Warn,
                        "开机自启创建开始菜单快捷方式失败（可能被安全软件拦住）",
                    );
                }
                cx.notify();
            });
        })
        .into_any_element();

    // 关窗行为：TabBar（组件自带键盘左右切换与焦点态）
    let close_app = cx.entity();
    let close_seg = TabBar::new("close-mode-tabs")
        .segmented()
        .selected_index(if minimize { 0 } else { 1 })
        .on_click(move |index: &usize, _, cx: &mut App| {
            let minimize = *index == 0;
            close_app.update(cx, |view, cx| {
                view.state.settings.minimize_to_tray = minimize;
                let _ = view.state.settings.save(view.state.paths.settings_file());
                cx.notify();
            });
        })
        .children(
            ["最小化到托盘", "直接退出"]
                .into_iter()
                .map(|label| Tab::new().label(label).flex_1()),
        );

    let theme_app = cx.entity();
    let theme_seg = TabBar::new("theme-mode-tabs")
        .segmented()
        .selected_index(theme_index)
        .on_click(move |index: &usize, _, cx: &mut App| {
            let mode = ThemeMode::all()[*index];
            theme_app.update(cx, |view, cx| {
                // 统一走 switch_theme：换色 + 把两个窗口的显隐恢复原样，
                // 不再出现「切成深色后设置页消失、主窗口冒出来」
                view.switch_theme(mode, cx);
            });
        })
        .children(
            ["浅色", "深色", "跟随系统"]
                .into_iter()
                .map(|label| Tab::new().label(label).flex_1()),
        );

    pane(p)
        .child(heading("启动与窗口", p))
        .child(sub("这些开关只影响本机，不随账号同步。", p))
        .child(
            group(p)
                .child(row(
                    "开机自动启动",
                    "在开始菜单启动文件夹创建快捷方式，登录 Windows 后静默进托盘",
                    autostart_switch,
                    p,
                ))
                .child(row(
                    "关闭窗口时",
                    "默认最小化到托盘，定时任务继续运行；要退出请用托盘菜单",
                    close_seg.into_any_element(),
                    p,
                ))
                .child(row(
                    "同时只允许一个实例",
                    "这是固定行为，不提供开关：重复启动会唤起已运行的窗口，避免重复签到",
                    // 不可关闭的项不放开关，免得看起来像「能点但点不动」
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_3))
                        .child("始终生效")
                        .into_any_element(),
                    p,
                )),
        )
        .child(div().mt(px(16.0)).child(heading("外观", p)))
        .child(sub("与 Web 端使用同一套令牌，切换后立即生效。", p))
        .child(group(p).child(row(
            "主题",
            "「跟随系统」会读取 Windows 的浅色 / 深色设置",
            theme_seg.into_any_element(),
            p,
        )))
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .pt(px(14.0))
                .mt(px(14.0))
                .border_t_1()
                .border_color(rgb(p.line))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_3))
                        .child("设置即时保存，关闭本页不影响已保存的配置"),
                )
                .child(
                    button("关闭", BtnKind::Primary, BtnSize::Small, false, p)
                        .id("settings-done")
                        .cursor_pointer()
                        .on_click(click(cx, |view, _, window, cx| {
                            view.close_settings(window, cx);
                        })),
                ),
        )
        .into_any_element()
}

fn data(view: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    let dir = view.state.data_dir().display().to_string();
    let logs = view.state.logs.len();
    let files = view.state.paths.log_files().len();

    // 日志保留天数：0 = 不自动清理。四个档位够用，不做自由输入。
    let retention = view.state.settings.log_retention_days;
    let options: [u32; 4] = [0, 7, 30, 90];
    let selected = options.iter().position(|days| *days == retention).unwrap_or(2);
    let retention_app = cx.entity();
    let retention_seg = TabBar::new("log-retention-tabs")
        .segmented()
        .selected_index(selected)
        .on_click(move |index: &usize, _, cx: &mut App| {
            let days = options[*index];
            retention_app.update(cx, |view, cx| {
                view.state.settings.log_retention_days = days;
                let _ = view.state.settings.save(view.state.paths.settings_file());
                if days > 0 {
                    let removed = view.state.purge_logs(days);
                    if removed > 0 {
                        view.state.log(
                            crate::state::LogKind::Info,
                            format!("已按「保留 {days} 天」清掉 {removed} 个旧日志文件"),
                        );
                    }
                }
                cx.notify();
            });
        })
        .children(
            ["不清理", "7 天", "30 天", "90 天"]
                .into_iter()
                .map(|label| Tab::new().label(label).flex_1()),
        );

    pane(p)
        .child(heading("数据目录", p))
        .child(sub("便携模式下自动使用 exe 同级的 data 目录。", p))
        .child(
            group(p)
                .child(row(
                    "当前路径",
                    "配置、Cookie、日志都在这里",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_2))
                                .child(dir.clone()),
                        )
                        .child(
                            button("打开", BtnKind::Default, BtnSize::Small, false, p)
                                .id("open-data-dir")
                                .cursor_pointer()
                                .on_click(click(cx, |view, _, _, cx| {
                                    let path = view.state.data_dir().display().to_string();
                                    let _ = crate::ui::main_view::open_url(&path);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                    p,
                ))
                .child(row(
                    "运行日志",
                    "界面显示最近 200 行；历史按天写在 logs/ 目录",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_2))
                                .child(format!("{logs} 行 · {files} 个文件")),
                        )
                        .child(
                            button("删除日志", BtnKind::Danger, BtnSize::Small, false, p)
                                .id("delete-logs")
                                .cursor_pointer()
                                .on_click(click(cx, |_, _, window, cx| {
                                    let this = cx.entity();
                                    window.open_dialog(cx, move |dialog, _window, _cx| {
                                        dialog
                                            .title("删除全部日志？")
                                            .w(px(380.0))
                                            .centered()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .child("logs/ 下的历史日志会被删除，无法恢复；界面上的列表也会一起清空。"),
                                            )
                                            .footer(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_end()
                                                    .gap(px(8.0))
                                                    .child(Button::new("cancel-delete-logs").label("取消").on_click(
                                                        |_, window, cx| window.close_dialog(cx),
                                                    ))
                                                    .child({
                                                        let this = this.clone();
                                                        Button::new("confirm-delete-logs")
                                                            .danger()
                                                            .label("删除")
                                                            .on_click(move |_, window, cx| {
                                                                let _ = this.update(cx, |view, cx| {
                                                                    view.delete_logs(cx)
                                                                });
                                                                window.close_dialog(cx);
                                                            })
                                                    }),
                                            )
                                    });
                                })),
                        )
                        .into_any_element(),
                    p,
                ))
                .child(row(
                    "自动清理",
                    "超过保留天数的日志文件会在每天第一次写日志时删掉",
                    retention_seg.into_any_element(),
                    p,
                )),
        )
        .child(div().mt(px(16.0)).child(heading("备份与迁移", p)))
        .child(sub("导出文件包含账号与配置，不含日志。请勿分享给他人。", p))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(
                    button("导出配置（.json）", BtnKind::Default, BtnSize::Small, false, p)
                        .id("export-config")
                        .cursor_pointer()
                        .on_click(click(cx, |view, _, _, cx| {
                            view.export_config(cx);
                            cx.notify();
                        })),
                )
                .child(
                    button("导入配置", BtnKind::Default, BtnSize::Small, false, p)
                        .id("import-config-settings")
                        .cursor_pointer()
                        .on_click(click(cx, |view, _, _, cx| {
                            view.import_config(cx);
                            cx.notify();
                        })),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .items_center()
                .pt(px(14.0))
                .mt(px(14.0))
                .border_t_1()
                .border_color(rgb(p.line))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_3))
                        .child("单实例 · 本地存储 · 不收集任何数据"),
                )
                .child(
                    button("关闭", BtnKind::Primary, BtnSize::Small, false, p)
                        .id("settings-done-data")
                        .cursor_pointer()
                        .on_click(click(cx, |view, _, window, cx| {
                            view.close_settings(window, cx);
                        })),
                ),
        )
        .into_any_element()
}

fn about(view: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    use crate::update::UpdatePhase;

    let phase = view.update.clone();
    let busy = phase.is_busy();
    let kind = if matches!(phase, UpdatePhase::Available { .. }) {
        BtnKind::Primary
    } else {
        BtnKind::Default
    };
    let status = phase.label();
    let action = phase.action_label();
    let phase_for_click = phase.clone();
    // 弹窗回调要求 'static，颜色是 Copy，先取出来再 move 进去。
    let text_2 = p.text_2;
    let text = p.text;
    let line = p.line;
    let surface_3 = p.surface_3;

    let update_button = button(action, kind, BtnSize::Small, busy, p)
        .id("check-update")
        .cursor_pointer()
        .on_click(click(cx, move |view, _, window, cx| match phase_for_click {
            UpdatePhase::Scoop => {
                let this = cx.entity();
                window.open_dialog(cx, move |dialog, _window, _cx| {
                    let copy = this.clone();
                    dialog
                        .title("由 Scoop 管理更新")
                        .w(px(440.0))
                        .centered()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(text_2))
                                .child("当前程序由 Scoop 安装，内置更新器已禁用。请在终端运行："),
                        )
                        .child(
                            div()
                                .mt(px(10.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(rgb(line))
                                .bg(rgb(surface_3))
                                .px(px(10.0))
                                .py(px(8.0))
                                .text_size(px(12.0))
                                .text_color(rgb(text))
                                .child("scoop update autosignbjmf"),
                        )
                        .footer(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .child(
                                    Button::new("copy-scoop-command")
                                        .label("复制命令")
                                        .on_click(move |_, _window, cx| {
                                            let _ = copy.update(cx, |view, _| {
                                                view.copy_scoop_command()
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("close-scoop-dialog")
                                        .primary()
                                        .label("知道了")
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                ),
                        )
                });
            }
            UpdatePhase::Available { .. } => {
                let version = match &view.update {
                    UpdatePhase::Available { version } => version.clone(),
                    _ => String::new(),
                };
                let this = cx.entity();
                window.open_dialog(cx, move |dialog, _window, _cx| {
                    let install = this.clone();
                    dialog
                        .title(format!("安装更新 v{version}？"))
                        .w(px(420.0))
                        .centered()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(text_2))
                                .child("将下载并校验更新包，然后自动重启。当前正在运行的签到会中断。"),
                        )
                        .footer(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .child(
                                    Button::new("cancel-update")
                                        .label("取消")
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("confirm-update")
                                        .primary()
                                        .label("立即更新")
                                        .on_click(move |_, window, cx| {
                                            let _ = install
                                                .update(cx, |view, cx| view.install_update(cx));
                                            window.close_dialog(cx);
                                        }),
                                ),
                        )
                });
            }
            UpdatePhase::Checking | UpdatePhase::Downloading { .. } => {}
            _ => view.check_updates(cx),
        }));

    let update_control = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(rgb(p.text_2))
                .child(status),
        )
        .child(update_button)
        .into_any_element();

    pane(p)
        .child(heading("关于", p))
        .child(
            group(p)
                .child(row(
                    "班级魔方自动签到",
                    "Rust 版 · 每天在固定时间点自动签到",
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_2))
                        .child(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .into_any_element(),
                    p,
                ))
                .child(row(
                    "软件更新",
                    "绿色版自动检查 GitHub Releases；Scoop 安装请使用 scoop update",
                    update_control,
                    p,
                ))
                .child(row(
                    "开源许可",
                    "MIT License",
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.text_2))
                        .child("MIT")
                        .into_any_element(),
                    p,
                )),
        )
        .child(
            div()
                .mt(px(12.0))
                .text_size(px(11.5))
                .text_color(rgb(p.text_3))
                .child("本工具只做本地签到提交，不上传任何数据；账号凭证仅保存在本机 data.json。"),
        )
        .child(div().flex_1())
        .into_any_element()
}
