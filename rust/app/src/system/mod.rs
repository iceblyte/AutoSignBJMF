//! 与 Windows 打交道的那几件事：开机自启、单实例、托盘、唤醒。

pub mod autostart;
pub mod identity;
pub mod singleton;
pub mod tray;
pub mod wake;
pub mod win;
