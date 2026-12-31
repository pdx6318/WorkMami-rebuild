//! 移动端页面注入插件（仅移动端编译）。
//!
//! 通过 Tauri 插件初始化脚本，在每个页面（含导航到的外部授权页）加载前注入
//! `mobile_shim.js`：伪装桌面 UA 让 WorkBuddy 登录页渲染扫码登录，并挂一个
//! 悬浮「返回应用」按钮。桌面端不注册该插件。

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("wm-mobile-shim")
        .js_init_script(include_str!("mobile_shim.js"))
        .build()
}
