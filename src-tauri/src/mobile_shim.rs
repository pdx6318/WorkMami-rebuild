//! 移动端页面注入插件（仅移动端编译）。
//!
//! 通过 Tauri 插件初始化脚本，在每个页面（含导航到的外部授权页）加载前注入
//! `mobile_shim.js`：伪装桌面 UA 让 WorkBuddy 登录页渲染扫码登录，并挂一个
//! 悬浮「返回应用」按钮。桌面端不注册该插件。
//!
//! 「返回应用」按钮的退出机制：
//! - 远程授权页不能直接调用应用命令（Tauri 的 ACL 会拦截远程 origin 的 IPC）；
//! - iOS 的 WKWebView 也不允许页面脚本从 https 页面跳转到 `tauri://` 自定义协议。
//! 因此按钮导航到一个带特殊标记的地址（`https://wm-exit.invalid/__wm_exit__`），
//! 由这里的 `on_navigation` 钩子拦截、取消加载，并在原生侧把主 WebView 切回应用。

use std::time::Duration;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::Manager;

const EXIT_MARK: &str = "__wm_exit__";

pub fn plugin() -> TauriPlugin<tauri::Wry> {
    Builder::new("wm-mobile-shim")
        .js_init_script(include_str!("mobile_shim.js"))
        .on_navigation(|webview, url| {
            if url.as_str().contains(EXIT_MARK) {
                let app = webview.app_handle().clone();
                // 在导航回调里直接 navigate 容易重入，稍作延迟后由原生侧切回应用页面。
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(60));
                    crate::oauth::cancel(&app);
                });
                return false;
            }
            true
        })
        .build()
}
