//! 平台抽象层：集中解析 WorkBuddy 与 WorkMami 自身的所有落盘路径。
//!
//! macOS 与 Windows 上 WorkBuddy 的目录布局不同，这里通过编译期 cfg 与
//! 运行期探测统一暴露给上层，避免路径字符串散落各处。

use std::path::{Path, PathBuf};

use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
#[cfg(mobile)]
use tauri::Manager;

use crate::error::WmResult;

/// 移动端应用私有数据根目录（Android: /data/user/0/<pkg>/files 等；iOS: App 沙盒）。
/// 由 `init_paths` 在启动时通过 Tauri 的 PathResolver 注入。
#[cfg(mobile)]
static MOBILE_BASE: OnceCell<PathBuf> = OnceCell::new();

/// 当前平台标识，前端展示与移动端布局判定用。
pub fn platform_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

/// WorkMami 相关路径集合。
#[derive(Debug, Clone)]
pub struct WorkmamiPaths {
    /// ~/Library/Application Support/WorkMami 或 %APPDATA%\WorkMami
    pub root: PathBuf,
    pub accounts_file: PathBuf,
    pub settings_file: PathBuf,
    pub usage_db: PathBuf,
    pub backups_dir: PathBuf,
    pub trash_dir: PathBuf,
    pub logs_dir: PathBuf,
}

/// WorkBuddy 官方客户端相关路径集合（只读扫描 / 谨慎写入）。
#[derive(Debug, Clone)]
pub struct WorkbuddyPaths {
    /// ~/.workbuddy （macOS=家目录，Windows=%USERPROFILE%）
    pub home: PathBuf,
    /// ~/.workbuddy/security —— 按 uid 分目录，用于发现历史数据账号
    pub security_dir: PathBuf,
    /// 依次探测的 workbuddy-desktop.info 候选绝对路径。
    /// 覆盖 macOS(~/Library/Application Support) 与 Windows(%APPDATA% / %LOCALAPPDATA%)、
    /// 多种应用目录名（CodeBuddyExtension / WorkBuddy / CodeBuddy）与子路径。
    pub desktop_info_candidates: Vec<PathBuf>,
    /// ~/.workbuddy/keyblob
    pub keyblob: PathBuf,
    /// ~/.workbuddy-key-fallback
    pub key_fallback: PathBuf,
    /// ~/.workbuddy/workbuddy.db
    pub workbuddy_db: PathBuf,
    pub sessions_dir: PathBuf,
    pub memory_dir: PathBuf,
    pub skills_dir: PathBuf,
    pub rules_dir: PathBuf,
    /// ~/WorkBuddy （产出工作区）
    pub workspace: PathBuf,
}

static WM_PATHS: OnceCell<WorkmamiPaths> = OnceCell::new();
static WB_PATHS: OnceCell<WorkbuddyPaths> = OnceCell::new();

fn app_support_base() -> PathBuf {
    // 移动端：Tauri PathResolver 提供的应用私有数据目录（沙盒内，可写）。
    #[cfg(mobile)]
    if let Some(p) = MOBILE_BASE.get() {
        return p.clone();
    }
    // macOS: ~/Library/Application Support  Windows: %APPDATA%  Linux: ~/.local/share
    dirs::data_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn home_dir() -> PathBuf {
    // 移动端不存在 .workbuddy 桌面客户端目录，统一收敛到应用私有目录下的空目录，
    // 避免 dirs::home_dir() 返回 None 后落到不可写的当前目录。
    #[cfg(mobile)]
    if let Some(p) = MOBILE_BASE.get() {
        return p.clone();
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// 初始化并缓存全部路径。应用启动时调用一次。
/// 桌面端沿用系统数据目录；移动端使用 Tauri 提供的应用私有目录。
pub fn init_paths(app: &tauri::AppHandle) {
    #[cfg(mobile)]
    {
        // Android 上应用私有 files 目录；iOS 上为沙盒 Application Support 目录。
        if let Ok(dir) = app.path().app_data_dir() {
            let _ = MOBILE_BASE.set(dir);
        }
    }
    #[cfg(desktop)]
    {
        let _ = app;
    }
    let _ = workmami_paths();
    let _ = workbuddy_paths();
}

/// 应用数据默认根目录（不受用户自定义存储目录影响）。
pub fn default_root() -> PathBuf {
    app_support_base().join("WorkMami")
}

/// 引导配置：固定落在默认根目录。
/// 自定义存储目录不能再把"我在哪"也搬走，否则下次启动就找不到数据了。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Bootstrap {
    /// 自定义数据根目录；None / 空表示使用默认目录。
    data_dir: Option<String>,
}

fn bootstrap_file() -> PathBuf {
    default_root().join("bootstrap.json")
}

fn read_bootstrap() -> Bootstrap {
    std::fs::read(bootstrap_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// 当前生效的数据根目录（用户配置优先，非法值回落默认）。
pub fn current_root() -> PathBuf {
    match read_bootstrap().data_dir {
        Some(d) if !d.trim().is_empty() => {
            let p = PathBuf::from(d);
            if p.is_absolute() {
                p
            } else {
                default_root()
            }
        }
        _ => default_root(),
    }
}

/// 写入自定义数据目录（None 表示恢复默认），下次启动生效。
pub fn set_data_dir(dir: Option<&Path>) -> WmResult<()> {
    // 移动端应用沙盒不允许任意选择目录，固定使用应用私有目录。
    #[cfg(mobile)]
    {
        let _ = dir;
        Err(crate::error::WmError::Config(
            "移动端不支持自定义数据目录".into(),
        ))
    }
    #[cfg(desktop)]
    {
        let file = bootstrap_file();
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let boot = Bootstrap { data_dir: dir.map(|p| p.to_string_lossy().to_string()) };
        std::fs::write(&file, serde_json::to_vec_pretty(&boot)?)?;
        Ok(())
    }
}

/// 递归复制目录：只复制目标侧不存在的文件，不覆盖、不删除，返回复制的字节数。
pub fn copy_missing(src: &Path, dst: &Path) -> WmResult<u64> {
    let mut copied = 0u64;
    if !src.exists() {
        return Ok(0);
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copied += copy_missing(&from, &to)?;
        } else if ty.is_file() && !to.exists() {
            copied += std::fs::copy(&from, &to)?;
        }
    }
    Ok(copied)
}

pub fn workmami_paths() -> &'static WorkmamiPaths {
    WM_PATHS.get_or_init(|| {
        let mut root = current_root();
        // 自定义目录不可用（盘符未挂载、无权限等）时回落到默认目录，避免应用起不来。
        if let Err(e) = std::fs::create_dir_all(&root) {
            tracing::warn!("数据目录不可用 {}: {e}，回落到默认目录", root.display());
            root = default_root();
            let _ = std::fs::create_dir_all(&root);
        }
        WorkmamiPaths {
            accounts_file: root.join("accounts.json"),
            settings_file: root.join("settings.json"),
            usage_db: root.join("workmami-usage.db"),
            backups_dir: root.join("Backups"),
            trash_dir: root.join("trash"),
            logs_dir: root.join("logs"),
            root,
        }
    })
}

pub fn workbuddy_paths() -> &'static WorkbuddyPaths {
    WB_PATHS.get_or_init(|| {
        let home = home_dir();
        let wb_home = home.join(".workbuddy");

        // desktop.info 候选：多基础目录 × 多应用目录名 × 多子路径 × 多文件名。
        // macOS 上三者通常同为 ~/Library/Application Support，去重即可。
        let mut bases: Vec<PathBuf> = Vec::new();
        for b in [
            dirs::data_dir(),
            dirs::config_dir(),
            dirs::data_local_dir(),
        ] {
            if let Some(b) = b {
                if !bases.iter().any(|x| x == &b) {
                    bases.push(b);
                }
            }
        }
        let app_names = ["CodeBuddyExtension", "WorkBuddy", "CodeBuddy"];
        let subpaths: [&[&str]; 2] = [
            &["Data", "Public", "auth"],
            &["auth"],
        ];
        let file_names = ["workbuddy-desktop.info", "workbuddy-desktop-dev.info"];
        let mut candidates: Vec<PathBuf> = Vec::new();
        for base in &bases {
            for app in app_names {
                for sub in subpaths {
                    for f in file_names {
                        let mut p = base.join(app);
                        for seg in sub {
                            p = p.join(seg);
                        }
                        let p = p.join(f);
                        if !candidates.iter().any(|x| x == &p) {
                            candidates.push(p);
                        }
                    }
                }
            }
        }

        WorkbuddyPaths {
            home: wb_home.clone(),
            security_dir: wb_home.join("security"),
            desktop_info_candidates: candidates,
            keyblob: wb_home.join("keyblob"),
            key_fallback: home.join(".workbuddy-key-fallback"),
            workbuddy_db: wb_home.join("workbuddy.db"),
            sessions_dir: wb_home.join("sessions"),
            memory_dir: wb_home.join("memory"),
            skills_dir: wb_home.join("skills"),
            rules_dir: wb_home.join("rules"),
            workspace: home.join("WorkBuddy"),
        }
    })
}

impl WorkbuddyPaths {
    /// 返回实际存在的 desktop.info 文件（按候选顺序探测）。
    pub fn existing_info_file(&self) -> Option<PathBuf> {
        self.desktop_info_candidates
            .iter()
            .find(|p| p.exists())
            .cloned()
    }
}
