//! 网页授权登录（OAuth state 设备流）。
//!
//! 依据 workbuddy-switch / cockpit-tools 的真实实现：WorkBuddy 提供一组**公开**的
//! `/v2/plugin/auth/*` 端点（走 www.codebuddy.cn），基于 `state` 关联登录，**无需 Turing 设备指纹**：
//!   1. POST /v2/plugin/auth/state?platform=workbuddy → {state, authUrl}
//!   2. 打开 authUrl 让用户扫码/登录（服务端把该账号与 state 绑定）
//!   3. GET  /v2/plugin/auth/token?state= → 登录完成后返回 {accessToken, refreshToken, domain, expiresIn}
//!   4. GET  /v2/plugin/login/account?state=（带 Bearer + X-Domain）→ {uid, nickname, enterprise...}
//! 拿到的是真正的插件 Bearer accessToken，可同时驱动积分/签到接口与本地反代。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use tauri::{AppHandle, Manager};

use crate::accounts;
use crate::api::ApiClient;
use crate::error::{WmError, WmResult};
use crate::state::AppState;
use crate::wbauth::AuthTokens;

/// 会话有效期（秒），与官方 OAUTH_TIMEOUT 对齐。
const OAUTH_TIMEOUT_SECONDS: i64 = 600;

/// 登录窗口 label 前缀，用于识别与清理。
const OAUTH_LABEL_PREFIX: &str = "oauth-";

/// 窗口事件回调：用户关闭/销毁登录窗口时，若尚未抓到 token，
/// 立即把该会话标记为结束，避免前端弹窗永远卡在 pending 反复纠缠。
pub fn on_window_event(label: &str, destroyed: bool) {
    let _ = destroyed;
    if let Some(sid) = label.strip_prefix(OAUTH_LABEL_PREFIX) {
        let mut m = caps().lock().unwrap();
        if let Some(c) = m.get_mut(sid) {
            if c.account.is_none() {
                c.done = true;
            }
        }
    }
}

struct Capture {
    state: String,
    created: i64,
    done: bool,
    /// 登录成功并入库后的账号，等待前端 poll 取走。
    account: Option<accounts::Account>,
    /// 移动端：打开登录页前主 WebView 的地址，登录完成后切回。
    return_url: Option<String>,
}

static CAPTURES: OnceLock<Mutex<HashMap<String, Capture>>> = OnceLock::new();
fn caps() -> &'static Mutex<HashMap<String, Capture>> {
    CAPTURES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub enum PollOutcome {
    Pending,
    Authorized(accounts::Account),
    Expired,
}

/// 打开 WorkBuddy 授权页：
/// - 桌面端：弹出独立登录窗口（先清共享 WebView 会话，避免多账号“选择账号”弹窗）；
/// - 移动端：不依赖系统浏览器（部分设备没有浏览器 Activity），直接把应用主 WebView
///   切到授权页（页面自带登录二维码），用户登录期间后端照常轮询 `state` 换 token，
///   完成后自动入库并把主 WebView 切回应用。
///
/// 返回移动端登录前的页面地址（桌面端返回 None）。
async fn open_login_page(app: &AppHandle, auth_url: &str, label: &str) -> WmResult<Option<String>> {
    #[cfg(desktop)]
    {
        let _ = app;
        use tauri::{WebviewUrl, WebviewWindowBuilder};

        // 先关闭可能残留的旧登录窗，避免多次点击叠加出多个窗口（看起来像"一直弹"）。
        for (lbl, w) in app.webview_windows() {
            if lbl.starts_with(OAUTH_LABEL_PREFIX) {
                let _ = w.close();
            }
        }

        // 打开登录窗口（用户在此扫码/登录，动作会把账号与 state 绑定）。
        // 需求：加第 2+ 个账号时，store 里还残留上一个账号的 codebuddy.cn 会话，直接开 authUrl 会弹“选择账号”。
        // 做法：先建窗停在 about:blank → 清一次共享 WebView 会话（去掉上一个账号的 cookie）→ 留足时间等异步清理跑完
        //       → 再 navigate 到 authUrl。关键：清理必须赶在登录页加载之前完成，否则会把本次登录会话一起抹掉→“账号不存在”。
        // 只影响 WebView 存储，不动已入库账号的 Bearer token（存于本地 vault），故不影响第一个账号的验证/刷新/签到。
        let url: tauri::Url = auth_url
            .parse()
            .map_err(|e| WmError::Other(format!("登录地址无效: {e}")))?;
        let blank: tauri::Url = "about:blank"
            .parse()
            .map_err(|e| WmError::Other(format!("空白地址无效: {e}")))?;
        let win = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
            .title("WorkBuddy 登录")
            .inner_size(980.0, 760.0)
            .min_inner_size(520.0, 480.0)
            .resizable(true)
            .build()
            .map_err(|e| WmError::Other(format!("打开登录窗口失败: {e}")))?;
        // 在主窗触发整库清理（macOS/Windows 均为共享 store）；登录窗停在 about:blank 不受影响。
        match app.get_webview_window("main") {
            Some(main) => {
                let _ = main.clear_all_browsing_data();
            }
            None => {
                let _ = win.clear_all_browsing_data();
            }
        }
        // 清理是异步的且无完成回调，给足余量（上次 450ms 不够会抢跑），确保清理先于登录页加载完成。
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let _ = win.navigate(url);
        Ok(None)
    }
    #[cfg(mobile)]
    {
        let _ = label;
        let main = app
            .get_webview_window("main")
            .ok_or_else(|| WmError::Other("找不到主窗口，无法打开登录页".into()))?;
        let return_url = main.url().ok().map(|u| u.to_string());
        let url: tauri::Url = auth_url
            .parse()
            .map_err(|e| WmError::Other(format!("登录地址无效: {e}")))?;
        main.navigate(url)
            .map_err(|e| WmError::Other(format!("打开应用内登录页失败: {e}")))?;
        Ok(return_url)
    }
}

/// 登录流程收尾：
/// - 桌面端关闭登录窗口；
/// - 移动端把主 WebView 切回应用（如果用户已经手动返回应用则不再跳转，避免打断页面）。
/// 移动端主 WebView 的应用入口地址（用于从登录页返回）。
/// iOS 用 `tauri://localhost`，Android 用 `http://tauri.localhost`。
#[cfg(mobile)]
fn mobile_home_url() -> &'static str {
    if cfg!(target_os = "ios") {
        "tauri://localhost/"
    } else {
        "http://tauri.localhost/"
    }
}

fn finish_login_page(app: &AppHandle, label: &str, return_url: Option<&str>) {
    #[cfg(desktop)]
    {
        let _ = return_url;
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.close();
        }
    }
    #[cfg(mobile)]
    {
        let _ = label;
        if let Some(w) = app.get_webview_window("main") {
            if let Ok(current) = w.url() {
                if return_url.is_some_and(|t| current.as_str() == t) {
                    return;
                }
            }
            let target = return_url
                .map(|s| s.to_string())
                .unwrap_or_else(|| mobile_home_url().to_string());
            if let Ok(url) = target.parse::<tauri::Url>() {
                let _ = w.navigate(url);
            }
        }
    }
}

/// 用户主动取消 / 退出登录页（移动端悬浮「返回应用」按钮触发）：
/// 结束所有等待中的会话（后台轮询循环随之下线），并由原生侧把主 WebView 切回应用。
/// 原生导航不依赖页面内 JS 跳转协议（iOS 上 `tauri://` 无法由页面脚本直接跳转）。
pub fn cancel(app: &AppHandle) {
    let mut return_url: Option<String> = None;
    {
        let mut m = caps().lock().unwrap();
        for c in m.values_mut() {
            if c.return_url.is_some() {
                return_url = c.return_url.clone();
            }
            if c.account.is_none() {
                c.done = true;
            }
        }
    }
    #[cfg(desktop)]
    {
        let _ = return_url;
        // 桌面端：关闭所有登录窗口，等价于用户点关闭。
        for (lbl, w) in app.webview_windows() {
            if lbl.starts_with(OAUTH_LABEL_PREFIX) {
                let _ = w.close();
            }
        }
    }
    #[cfg(mobile)]
    {
        if let Some(w) = app.get_webview_window("main") {
            let target = return_url
                .unwrap_or_else(|| mobile_home_url().to_string());
            if let Ok(url) = target.parse::<tauri::Url>() {
                if let Err(e) = w.navigate(url) {
                    tracing::warn!("返回应用页面失败: {e}");
                }
            }
        }
    }
}

/// 发起登录：申请 state、打开登录页、后台轮询 token。返回会话 id。
pub async fn begin(app: &AppHandle, state: Arc<AppState>, api: Arc<ApiClient>) -> WmResult<String> {
    let (state_token, auth_url) = api.oauth_state().await?;
    let session_id = uuid::Uuid::new_v4().to_string();

    caps().lock().unwrap().insert(
        session_id.clone(),
        Capture {
            state: state_token.clone(),
            created: Utc::now().timestamp(),
            done: false,
            account: None,
            return_url: None,
        },
    );

    let label = format!("{OAUTH_LABEL_PREFIX}{session_id}");
    match open_login_page(app, &auth_url, &label).await {
        Ok(return_url) => {
            caps()
                .lock()
                .unwrap()
                .entry(session_id.clone())
                .and_modify(|c| c.return_url = return_url);
        }
        Err(e) => {
            caps().lock().unwrap().remove(&session_id);
            return Err(e);
        }
    }

    // 后台轮询 token；拿到后直接入库，移动端随后自动返回应用页面。
    let sid = session_id.clone();
    let app2 = app.clone();
    let state2 = state.clone();
    tauri::async_runtime::spawn(async move {
        let return_url = caps()
            .lock()
            .unwrap()
            .get(&sid)
            .and_then(|c| c.return_url.clone());
        for _ in 0..(OAUTH_TIMEOUT_SECONDS / 2) {
            tokio::time::sleep(Duration::from_millis(2000)).await;
            {
                let m = caps().lock().unwrap();
                match m.get(&sid) {
                    Some(c) if c.account.is_some() => return,
                    Some(c) if c.done => return,
                    None => return,
                    _ => {}
                }
            }
            match api.oauth_token(&state_token).await {
                Ok(Some(tok)) => {
                    // 拉账号信息
                    let acc = api
                        .oauth_account(&state_token, &tok.access, &tok.domain)
                        .await
                        .unwrap_or_default();
                    let uid = acc
                        .get("uid")
                        .and_then(|v| v.as_str())
                        .or_else(|| acc.get("userId").and_then(|v| v.as_str()))
                        .unwrap_or("")
                        .to_string();
                    let nickname = acc
                        .get("nickname")
                        .and_then(|v| v.as_str())
                        .or_else(|| acc.get("displayName").and_then(|v| v.as_str()))
                        .unwrap_or("")
                        .to_string();
                    let has_ent = acc
                        .get("enterpriseId")
                        .and_then(|v| v.as_str())
                        .map(|s| !s.is_empty())
                        .unwrap_or(false)
                        || acc
                            .get("enterpriseName")
                            .and_then(|v| v.as_str())
                            .map(|s| !s.is_empty())
                            .unwrap_or(false);
                    let etype = if has_ent { "enterprise" } else { "personal" }.to_string();

                    if uid.is_empty() {
                        // 拿到 token 但取不到 uid：视为失败，结束等待
                        caps()
                            .lock()
                            .unwrap()
                            .entry(sid.clone())
                            .and_modify(|c| c.done = true);
                        finish_login_page(&app2, &label, return_url.as_deref());
                        return;
                    }

                    let tokens = AuthTokens {
                        access_token: tok.access.clone(),
                        refresh_token: tok.refresh.clone(),
                        token_type: "Bearer".into(),
                        expires_at: tok.expires_at,
                        refresh_expires_at: None,
                        scope: String::new(),
                        domain: if tok.domain.is_empty() {
                            "www.codebuddy.cn".into()
                        } else {
                            tok.domain.clone()
                        },
                        uid: uid.clone(),
                    };
                    match accounts::upsert_from_oauth(
                        &state2.accounts,
                        &uid,
                        &nickname,
                        &etype,
                        tokens,
                    ) {
                        Ok(account) => {
                            caps()
                                .lock()
                                .unwrap()
                                .entry(sid.clone())
                                .and_modify(|c| c.account = Some(account));
                        }
                        Err(e) => {
                            tracing::warn!("账号入库失败: {e}");
                            caps()
                                .lock()
                                .unwrap()
                                .entry(sid.clone())
                                .and_modify(|c| c.done = true);
                        }
                    }
                    finish_login_page(&app2, &label, return_url.as_deref());
                    return;
                }
                Ok(None) => continue,
                Err(_) => continue,
            }
        }
        // 超时
        caps()
            .lock()
            .unwrap()
            .entry(sid)
            .and_modify(|c| c.done = true);
        finish_login_page(&app2, &label, return_url.as_deref());
    });

    Ok(session_id)
}

/// 轮询登录结果。后台任务完成入库后，这里把账号交给前端。
pub async fn poll(_state: &Arc<AppState>, session_id: &str) -> WmResult<PollOutcome> {
    let mut m = caps().lock().unwrap();
    let Some(c) = m.get_mut(session_id) else {
        return Ok(PollOutcome::Expired);
    };
    if let Some(acc) = c.account.take() {
        c.done = true;
        return Ok(PollOutcome::Authorized(acc));
    }
    let expired = c.done || Utc::now().timestamp() - c.created > OAUTH_TIMEOUT_SECONDS;
    Ok(if expired {
        PollOutcome::Expired
    } else {
        PollOutcome::Pending
    })
}
