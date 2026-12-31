//! Tauri IPC 命令层：前端通过 invoke 调用这些命令。

use std::sync::Arc;

use chrono::{Duration, Utc};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_notification::NotificationExt;

use crate::accounts::{self, Account};
use crate::api;
use crate::error::WmError;
use crate::oauth;
use crate::proxy;
use crate::scheduler;
use crate::state::{AppSettings, AppState};

type R<T> = Result<T, WmError>;

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

// ---------- 通用 / 系统 ----------
#[tauri::command]
pub fn app_info() -> Value {
    serde_json::json!({
        "platform": crate::platform::platform_name(),
        "version": env!("CARGO_PKG_VERSION"),
        "paths": {
            "workmamiRoot": crate::platform::workmami_paths().root.to_string_lossy(),
            "workbuddyHome": crate::platform::workbuddy_paths().home.to_string_lossy(),
            "desktopInfo": crate::platform::workbuddy_paths().existing_info_file().map(|p| p.to_string_lossy().to_string()),
        }
    })
}

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> R<AppSettings> {
    Ok(state.settings.read().unwrap().clone())
}

#[tauri::command]
pub async fn save_settings(state: State<'_, Arc<AppState>>, settings: AppSettings) -> R<()> {
    {
        *state.settings.write().unwrap() = settings.clone();
    }
    state.save_settings()?;
    // 依据 enabled 启停反代
    if settings.proxy.enabled {
        proxy::stop(state.inner());
        proxy::start(state.inner().clone()).await;
    } else {
        proxy::stop(state.inner());
    }
    Ok(())
}

// ---------- 账号 ----------
#[tauri::command]
pub fn list_accounts(state: State<'_, Arc<AppState>>) -> R<Vec<Account>> {
    Ok(state.accounts.all())
}

#[tauri::command]
pub fn credential_status(state: State<'_, Arc<AppState>>, uid: String) -> R<bool> {
    let _ = state;
    Ok(accounts::load_token(&uid).is_some())
}

#[tauri::command]
pub fn set_account_enabled(state: State<'_, Arc<AppState>>, uid: String, enabled: bool) -> R<()> {
    state.accounts.set_enabled(&uid, enabled)
}

#[tauri::command]
pub fn set_account_tags(state: State<'_, Arc<AppState>>, uid: String, tags: Vec<String>) -> R<()> {
    state.accounts.set_tags(&uid, tags)
}

#[tauri::command]
pub fn delete_account(state: State<'_, Arc<AppState>>, uid: String) -> R<()> {
    state.accounts.remove(&uid)
}

#[tauri::command]
pub async fn refresh_quota(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    uids: Option<Vec<String>>,
) -> R<Vec<scheduler::RefreshResult>> {
    let st = state.inner().clone();
    let results = scheduler::refresh_quota(st, uids).await;
    let ok = results.iter().filter(|r| r.ok).count();
    let _ = app.emit("quota-refreshed", &results);
    tracing::info!("刷新积分完成：{ok}/{}", results.len());
    Ok(results)
}

// ---------- 积分清单（奖励批次 + 消耗明细） ----------
#[tauri::command]
pub async fn credit_ledger(
    state: State<'_, Arc<AppState>>,
    uid: String,
    days: Option<i64>,
) -> R<Value> {
    let tokens = accounts::load_token(&uid)
        .ok_or_else(|| WmError::Credential("无本地凭证".into()))?;
    let days = days.unwrap_or(7).clamp(1, 90);
    // 奖励与消耗各自独立：任一失败不影响另一部分展示。
    let rewards = state.api.fetch_rewards(&tokens).await.unwrap_or_default();
    let usage = state.api.fetch_usage(&tokens, days).await.unwrap_or_default();
    let reward_count = rewards.iter().filter(|r| r.remaining > 0.0).count();
    let reward_remaining: f64 = rewards.iter().map(|r| r.remaining.max(0.0)).sum();
    let usage_total: f64 = usage.iter().map(|u| u.credits).sum();
    Ok(serde_json::json!({
        "rewards": rewards,
        "rewardCount": reward_count,
        "rewardRemaining": reward_remaining,
        "usage": usage,
        "usageTotal": usage_total,
        "days": days,
    }))
}

// ---------- WorkBuddy 内置模型列表（实时） ----------
/// 拉取当前 WorkBuddy 账号可见的内置模型列表（含上下文窗口等参数），并缓存供反代 /v1/models 复用。
#[tauri::command]
pub async fn list_models(state: State<'_, Arc<AppState>>, uid: Option<String>) -> R<Vec<Value>> {
    // 选一个可用凭证：优先指定 uid，否则第一个启用账号，再退化为任意账号。
    let tokens = match &uid {
        Some(u) => accounts::load_token(u),
        None => state
            .accounts
            .enabled_accounts()
            .into_iter()
            .chain(state.accounts.all())
            .find_map(|a| accounts::load_token(&a.uid)),
    }
    .ok_or_else(|| WmError::Credential("无可用账号凭证，请先添加账号".into()))?;

    let models = state.api.fetch_models(&tokens).await?;
    let vals: Vec<Value> = models
        .iter()
        .map(|m| serde_json::to_value(m).unwrap_or(Value::Null))
        .collect();
    // 更新缓存：反代对外暴露 /v1/models 时直接用真实列表。
    *state.models_cache.lock().unwrap() = vals.clone();
    Ok(vals)
}

// ---------- OAuth 网页授权（内嵌登录窗抓取） ----------
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStart {
    pub session_id: String,
}

#[tauri::command]
pub async fn oauth_begin(app: tauri::AppHandle, state: State<'_, Arc<AppState>>) -> R<OAuthStart> {
    let session_id = oauth::begin(&app, state.inner().clone(), state.api.clone()).await?;
    Ok(OAuthStart { session_id })
}

#[tauri::command]
pub fn oauth_cancel(app: tauri::AppHandle) {
    oauth::cancel(&app);
}

#[tauri::command]
pub async fn oauth_poll(state: State<'_, Arc<AppState>>, session_id: String) -> R<Value> {
    match oauth::poll(state.inner(), &session_id).await {
        Ok(oauth::PollOutcome::Pending) => Ok(serde_json::json!({"status": "pending"})),
        Ok(oauth::PollOutcome::Authorized(acc)) => Ok(serde_json::json!({"status": "authorized", "account": acc})),
        Ok(oauth::PollOutcome::Expired) => Ok(serde_json::json!({"status": "expired"})),
        Err(e) => Err(e.into()),
    }
}

// ---------- 签到 ----------
#[tauri::command]
pub async fn checkin_status(state: State<'_, Arc<AppState>>, uid: String) -> R<Value> {
    let tokens = accounts::load_token(&uid)
        .ok_or_else(|| WmError::Credential("无本地凭证".into()))?;
    let (checked, streak, raw) = state.api.fetch_checkin_status(&tokens).await?;
    Ok(serde_json::json!({ "checkedIn": checked, "streakDays": streak, "status": raw }))
}

#[tauri::command]
pub async fn checkin_all(app: AppHandle, state: State<'_, Arc<AppState>>) -> R<Vec<scheduler::CheckinResult>> {
    let st = state.inner().clone();
    let results = scheduler::checkin_all(st.clone()).await;
    let gained: Vec<_> = results.iter().filter(|r| r.ok && !r.already).collect();
    if !gained.is_empty() {
        let _ = scheduler::refresh_quota(st, None).await;
        let _ = app.notification().builder().title("WorkMami 批量签到").body(format!("成功签到 {} 个账号", gained.len())).show();
    }
    Ok(results)
}

#[tauri::command]
pub async fn checkin_one(app: AppHandle, state: State<'_, Arc<AppState>>, uid: String) -> R<scheduler::CheckinResult> {
    let st = state.inner().clone();
    let r = scheduler::checkin_one(st, &uid).await;
    let _ = app.emit("checkin-done", &r);
    Ok(r)
}

// ---------- 猫猫旅行 ----------
/// 旅行概览：返回所有启用账号的旅行状态 + 共享地点配置。
#[tauri::command]
pub async fn travel_overview(state: State<'_, Arc<AppState>>) -> R<Value> {
    let st = state.inner().clone();
    let enabled = st.accounts.enabled_accounts();
    let api = st.api.clone();

    // 拿一个 token 来获取共享配置（地点列表）
    let tokens_first = enabled
        .iter()
        .find_map(|a| accounts::load_token(&a.uid));

    let config: Vec<Value> = match &tokens_first {
        Some(t) => api
            .buddy_travel_config(t)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|l| serde_json::to_value(&l).unwrap_or(Value::Null))
            .collect(),
        None => Vec::new(),
    };

    // 并发查各账号状态
    let mut handles = Vec::new();
    for acc in &enabled {
        let Some(tokens) = accounts::load_token(&acc.uid) else {
            continue;
        };
        let api = api.clone();
        let uid = acc.uid.clone();
        let nickname = acc.nickname.clone();
        handles.push(tauri::async_runtime::spawn(async move {
            let status = match api.buddy_travel_status(&tokens).await {
                Ok(s) => serde_json::to_value(&s).unwrap_or(Value::Null),
                Err(e) => json!({"error": e.to_string()}),
            };
            // 一并拉取旅行台账（服务端真实记录），供前端展示“今日几次/各赚多少/是否到账”。
            let records = match api.buddy_travel_records(&tokens, 1, 20).await {
                Ok(r) => serde_json::to_value(&r).unwrap_or_else(|_| json!([])),
                Err(_) => json!([]),
            };
            json!({
                "uid": uid,
                "nickname": nickname,
                "status": status,
                "records": records,
            })
        }));
    }
    let mut accounts_out: Vec<Value> = Vec::new();
    for h in handles {
        if let Ok(v) = h.await {
            accounts_out.push(v);
        }
    }

    let settings = st.settings.read().unwrap().travel.clone();
    Ok(json!({
        "config": config,
        "accounts": accounts_out,
        "autoEnabled": settings.auto_enabled,
        "locationPolicy": settings.location_policy,
    }))
}

/// 派猫出发。
#[tauri::command]
pub async fn travel_depart(state: State<'_, Arc<AppState>>, uid: String, location_id: i64) -> R<Value> {
    let tokens = accounts::load_token(&uid)
        .ok_or_else(|| WmError::Credential("无本地凭证".into()))?;
    let result = state.api.buddy_travel_depart(&tokens, location_id).await?;
    Ok(result)
}

/// 领取旅行奖励。
#[tauri::command]
pub async fn travel_claim(state: State<'_, Arc<AppState>>, uid: String) -> R<Value> {
    let tokens = accounts::load_token(&uid)
        .ok_or_else(|| WmError::Credential("无本地凭证".into()))?;
    let result = state.api.buddy_travel_claim(&tokens).await?;
    Ok(result)
}

/// 旅行历史记录（服务端真实台账）：单独拉取，用于历史弹窗；概览已内嵌今日记录。
#[tauri::command]
pub async fn travel_records(state: State<'_, Arc<AppState>>, uid: String) -> R<Vec<api::TravelRecord>> {
    let tokens = accounts::load_token(&uid)
        .ok_or_else(|| WmError::Credential("无本地凭证".into()))?;
    let records = state.api.buddy_travel_records(&tokens, 1, 50).await?;
    Ok(records)
}

// ---------- 工具 ----------
/// 供调度器/启动复用的默认时间范围（近 30 天）。
pub fn default_range() -> (i64, i64) {
    let to = now_ms();
    let from = (Utc::now() - Duration::days(30)).timestamp_millis();
    (from, to)
}
