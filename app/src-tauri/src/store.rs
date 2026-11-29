// 项目 / checkout 元数据持久化：%APPDATA%/gh-projects/projects.json

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static STORE_LOCK: Mutex<()> = Mutex::new(());

/// 路径比较归一化：Windows 下统一正斜杠、去除末尾分隔符并忽略大小写；
/// Unix 下仅去除末尾 `/`（保留目录名中的反斜杠、大小写与空格）
pub fn normalize_path_key(p: &str) -> String {
    normalize_path_key_for(p, cfg!(windows))
}

pub fn normalize_path_key_for(p: &str, windows: bool) -> String {
    if windows {
        let s = p.replace('\\', "/");
        let trimmed = s.trim_end_matches('/');
        if trimmed.is_empty() {
            "/".to_string()
        } else {
            trimmed.to_lowercase()
        }
    } else {
        let trimmed = p.trim_end_matches('/');
        if trimmed.is_empty() {
            "/".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LinkedWorkItem {
    #[serde(rename = "type")]
    pub kind: String, // "issue" | "pr"
    pub number: u64,
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoredCheckout {
    pub path: String,
    #[serde(default)]
    pub linked_work_item: Option<LinkedWorkItem>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProviderIdentity {
    pub provider: String, // "github"；预留 "gitlab" 等扩展
    pub owner: String,
    pub repo: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StoredProject {
    pub id: String,
    /// GitHub 身份；本地 / 非 GitHub 远程的仓库为 None
    #[serde(default)]
    pub provider_identity: Option<ProviderIdentity>,
    /// 旧版字段：仅用于读取老 projects.json，保存时迁移为 providerIdentity
    #[serde(default, skip_serializing)]
    pub owner: Option<String>,
    #[serde(default, skip_serializing)]
    pub repo: Option<String>,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub fork_of: Option<String>,
    pub color: String,
    pub local_path: String,
    pub added_at: i64,
    /// 仅保存元数据槽：worktree 实体以 git worktree list 为准
    #[serde(default)]
    pub checkouts: Vec<StoredCheckout>,
    /// 用户选择“仅从应用移除”的 worktree 路径（git 里还在，但不再展示）
    #[serde(default)]
    pub hidden_worktrees: Vec<String>,
}

impl StoredProject {
    /// 读取旧数据后归一化：owner/repo 提升为 providerIdentity
    pub fn normalized(mut self) -> Self {
        if self.provider_identity.is_none() {
            if let (Some(owner), Some(repo)) = (self.owner.take(), self.repo.take()) {
                self.provider_identity = Some(ProviderIdentity {
                    provider: "github".into(),
                    owner,
                    repo,
                });
            }
        }
        self
    }

    /// 展示名：GitHub 仓库名，否则目录名
    pub fn display_name(&self) -> String {
        if let Some(id) = &self.provider_identity {
            return id.repo.clone();
        }
        std::path::Path::new(&self.local_path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "project".into())
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    #[serde(default)]
    pub projects: Vec<StoredProject>,
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| crate::git::home_dir().join(".config"));
    base.join("gh-projects")
}

fn store_path() -> PathBuf {
    app_data_dir().join("projects.json")
}

pub fn load() -> Store {
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_from(&store_path())
}

fn load_from(p: &Path) -> Store {
    match std::fs::read_to_string(p) {
        Ok(s) => match serde_json::from_str::<Store>(&s) {
            Ok(mut st) => {
                st.projects = st
                    .projects
                    .into_iter()
                    .map(StoredProject::normalized)
                    .collect();
                st
            }
            Err(_) => {
                // 损坏文件先备份，避免下次 save 静默覆盖用户已注册项目数据
                let backup = p.with_extension("json.corrupt");
                let _ = std::fs::copy(p, backup);
                Store::default()
            }
        },
        Err(_) => Store::default(),
    }
}

/// 在同一把互斥锁内完成「读取最新 projects.json → 修改 → 原子落盘」，
/// 防止耗时 git 操作期间的并发修改被旧内存快照覆盖
pub fn update<T>(f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = store_path();
    let mut st = load_from(&path);
    let out = f(&mut st)?;
    save_to(&path, &st)?;
    Ok(out)
}

fn save_to(p: &Path, store: &Store) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建数据目录失败: {e}"))?;
    }
    let s = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, s).map_err(|e| format!("写入 projects.json 临时文件失败: {e}"))?;
    std::fs::rename(&tmp, p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("原子更新 projects.json 失败: {e}")
    })
}

const PALETTE: [&str; 7] = [
    "#2f81f7", "#a371f7", "#3fb950", "#d29922", "#f85149", "#f778ba", "#76e3ea",
];

pub fn color_for(name: &str) -> String {
    let h: u32 = name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[(h as usize) % PALETTE.len()].to_string()
}

pub fn new_id() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("p{t:x}")
}

pub fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_path_key_unifies_slashes_and_trailing_separators() {
        assert_eq!(
            normalize_path_key_for(r"C:\Users\admin\gh-projects\gitgrove\", true),
            normalize_path_key_for("c:/users/admin/gh-projects/gitgrove", true)
        );
        // Unix 下保留反斜杠、大小写与尾部空格，仅去末尾 /
        assert_ne!(
            normalize_path_key_for(r"/work/a\b", false),
            normalize_path_key_for("/work/a/b", false)
        );
        assert_eq!(
            normalize_path_key_for("/work/repo/", false),
            "/work/repo"
        );
        assert_eq!(
            normalize_path_key_for("/work/repo ", false),
            "/work/repo "
        );
    }

    #[test]
    fn atomic_save_and_corrupt_backup_preservation() {
        let dir = std::env::temp_dir().join(format!(
            "gitgrove-store-test-{}-{}",
            std::process::id(),
            new_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("projects.json");

        let mut st = Store::default();
        st.projects.push(StoredProject {
            id: "p1".into(),
            provider_identity: Some(ProviderIdentity {
                provider: "github".into(),
                owner: "coconilu".into(),
                repo: "gitgrove".into(),
            }),
            owner: None,
            repo: None,
            is_private: false,
            fork_of: None,
            color: color_for("gitgrove"),
            local_path: "C:/repo".into(),
            added_at: 1,
            checkouts: vec![],
            hidden_worktrees: vec![],
        });
        save_to(&file, &st).unwrap();
        assert!(!file.with_extension("json.tmp").exists());

        let loaded = load_from(&file);
        assert_eq!(loaded.projects.len(), 1);
        assert_eq!(
            loaded.projects[0]
                .provider_identity
                .as_ref()
                .unwrap()
                .repo,
            "gitgrove"
        );

        // 写入损坏内容：load_from 应自动备份到 .json.corrupt
        std::fs::write(&file, "{broken json").unwrap();
        let fallback = load_from(&file);
        assert!(fallback.projects.is_empty());
        assert!(file.with_extension("json.corrupt").is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
