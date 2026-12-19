// 项目 / clone / worktree 命令

use serde::Serialize;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tauri::{AppHandle, Emitter, State};

use crate::git;
use crate::github;
use crate::store::{self, LinkedWorkItem, ProviderIdentity, StoredCheckout, StoredProject};
use crate::AppState;

mod removal;
#[cfg(test)]
mod tests;
use removal::RemovalPreview;

/// 项目无 GitHub 身份时的统一错误（前端据此降级为空状态）
pub const ERR_NO_GITHUB: &str = "NO_GITHUB_REPO: 该项目未关联 GitHub 仓库（仅支持 github.com 远程）";

/// clone 失败文案：退出码 + 末行 stderr，macOS 的两类环境问题（xcode-select
/// shim 退出码 69：未装 CLT / 未同意 Xcode 许可）追加可操作的修复指引——
/// 这两类问题应用自己修不了（需要 sudo 或系统安装器），只能把命令给到用户
fn clone_error_message(code: Option<i32>, detail: &str) -> String {
    let mut msg = if detail.is_empty() {
        format!("git clone 失败（退出码 {code:?}）")
    } else {
        format!("git clone 失败（退出码 {code:?}）：{detail}")
    };
    if detail.contains("have not agreed to the Xcode license")
        || detail.contains("xcodebuild -license")
    {
        msg.push_str("\n\n修复：打开「终端」执行 sudo xcodebuild -license accept（输入开机密码，按提示翻到底并同意），然后重试。");
    } else if detail.contains("No developer tools were found")
        || detail.contains("no developer tools were found")
        || (code == Some(69) && detail.is_empty())
    {
        msg.push_str("\n\n修复：打开「终端」执行 xcode-select --install 安装命令行开发者工具（或 brew install git），然后重试。");
    }
    msg
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutInfo {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub is_primary: bool,
    pub is_locked: bool,
    pub linked_work_item: Option<LinkedWorkItem>,
    #[serde(flatten)]
    pub tracking: git::Tracking,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    /// 展示名：GitHub 仓库名或目录名
    pub name: String,
    /// GitHub 身份；本地 / 非 GitHub 远程的仓库为 None
    pub provider_identity: Option<ProviderIdentity>,
    pub is_private: bool,
    pub fork_of: Option<String>,
    pub color: String,
    pub local_path: String,
    pub default_branch: String,
    pub added_at: i64,
    pub checkouts: Vec<CheckoutInfo>,
}

fn find_project<'a>(store: &'a store::Store, id: &str) -> Result<&'a StoredProject, String> {
    store
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("项目不存在: {id}"))
}

// Windows 临时目录可能使用 8.3 短名，而 Git 返回长路径。验证失败时不能放行。
pub(crate) fn same_directory(left: &Path, right: &Path) -> bool {
    if !left.is_absolute() || !right.is_absolute() {
        return false;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// 由存储的项目 + git worktree list 组装完整 Project
fn build_project(sp: &StoredProject) -> Project {
    let main = PathBuf::from(&sp.local_path);
    let main_key = store::normalize_path_key(&sp.local_path);
    let mut checkouts = Vec::new();
    if main.exists() {
        if let Ok(wts) = git::worktree_list(&main) {
            let checked_out: Vec<String> = wts.iter().filter_map(|w| w.branch.clone()).collect();
            let tracks = git::branch_tracks(&main, &checked_out);
            for (index, wt) in wts.into_iter().enumerate() {
                let wpath = wt.path.to_string_lossy().to_string();
                let wkey = store::normalize_path_key(&wpath);
                // Git 固定将主工作区列在第一位。历史注册记录可能指向子目录或附属工作树。
                let is_primary = index == 0;
                if !is_primary
                    && sp
                        .hidden_worktrees
                        .iter()
                        .any(|h| store::normalize_path_key(h) == wkey)
                {
                    continue;
                }
                let (branch, tracking) = match wt.branch {
                    Some(b) => {
                        let ab = tracks.get(&b).copied().unwrap_or_default();
                        (b, ab)
                    }
                    None => ("(detached)".into(), git::Tracking {
                        upstream: git::Upstream::Detached, ..Default::default()
                    }),
                };
                let meta = sp
                    .checkouts
                    .iter()
                    .find(|c| store::normalize_path_key(&c.path) == wkey);
                let stored_path = if is_primary && wkey == main_key {
                    sp.local_path.clone()
                } else {
                    meta.map(|m| m.path.clone()).unwrap_or(wpath)
                };
                checkouts.push(CheckoutInfo {
                    id: format!("{}::{}", sp.id, stored_path),
                    path: stored_path,
                    branch,
                    is_primary,
                    is_locked: wt.locked,
                    linked_work_item: meta.and_then(|m| m.linked_work_item.clone()),
                    tracking,
                });
            }
        } else {
            // 目录在但不是 git 仓库 / git 出错：至少给出主 clone
            checkouts.push(CheckoutInfo {
                id: format!("{}::{}", sp.id, sp.local_path),
                path: sp.local_path.clone(),
                branch: git::current_branch(&main),
                is_primary: true,
                is_locked: false,
                linked_work_item: None,
                tracking: git::Tracking::default(),
            });
        }
    }
    checkouts.sort_by_key(|c| !c.is_primary);
    Project {
        id: sp.id.clone(),
        name: sp.display_name(),
        provider_identity: sp.provider_identity.clone(),
        is_private: sp.is_private,
        fork_of: sp.fork_of.clone(),
        color: sp.color.clone(),
        local_path: sp.local_path.clone(),
        default_branch: git::default_branch(&main),
        added_at: sp.added_at,
        checkouts,
    }
}

#[tauri::command]
pub async fn list_projects() -> Result<Vec<Project>, String> {
    tokio::task::spawn_blocking(|| {
        let st = store::load();
        let mut out: Vec<Project> = st.projects.iter().map(build_project).collect();
        out.sort_by_key(|p| p.added_at);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneTargetInfo {
    pub target: String,
    pub exists: bool,
}

#[tauri::command]
pub fn check_clone_target(repo: String) -> Result<CloneTargetInfo, String> {
    let target = git::clone_root().join(&repo);
    Ok(CloneTargetInfo {
        exists: target.exists(),
        target: target.to_string_lossy().to_string(),
    })
}

fn require_identity(sp: &StoredProject) -> Result<&ProviderIdentity, String> {
    sp.provider_identity.as_ref().ok_or_else(|| ERR_NO_GITHUB.to_string())
}

async fn register_project(state: &AppState, identity: Option<ProviderIdentity>, path: &Path) -> Result<Project, String> {
    let token = github::ensure_token(state).unwrap_or_default();
    // 只有带 GitHub 身份的项目才去拉 is_private / fork 信息
    let (is_private, fork_of) = match (&identity, token.is_empty()) {
        (Some(id), false) => github::repo_meta(&state.http, &token, &id.owner, &id.repo).await,
        _ => (false, None),
    };
    let ps = path.to_string_lossy().to_string();
    let pkey = store::normalize_path_key(&ps);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let sp = store::update(|st| {
        if let Some(existing) = st
            .projects
            .iter()
            .find(|p| store::normalize_path_key(&p.local_path) == pkey)
        {
            return Ok(existing.clone());
        }
        let sp = StoredProject {
            id: store::new_id(),
            provider_identity: identity,
            owner: None,
            repo: None,
            is_private,
            fork_of,
            color: store::color_for(&name),
            local_path: ps,
            added_at: store::now_ts(),
            checkouts: vec![],
            hidden_worktrees: vec![],
        };
        st.projects.push(sp.clone());
        Ok(sp)
    })?;
    Ok(build_project(&sp))
}

#[tauri::command]
pub async fn clone_repo(app: AppHandle, state: State<'_, AppState>, url: String, repo: String) -> Result<Project, String> {
    let target = git::clone_root().join(&repo);
    if target.exists() {
        return Err(format!("目标目录已存在: {}", target.to_string_lossy()));
    }
    let token = github::ensure_token(&state).unwrap_or_default();
    let target_s = target.to_string_lossy().to_string();
    let url_s = url.clone();
    let app2 = app.clone();

    tokio::task::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(git::clone_root()).map_err(|e| format!("创建目录失败: {e}"))?;
        let mut args: Vec<String> = git::network_args();
        let clone_url = git::auth_url(&url_s, &token);
        args.extend(["clone".into(), "--progress".into(), clone_url, target_s.clone()]);
        // token 可能为空（公开仓库未登录克隆）；str::replace("", ...) 会在每个
        // 字符间插入替换串，脱敏前必须守卫
        let sanitize = |s: &str| {
            if token.is_empty() {
                s.to_string()
            } else {
                s.replace(&token, "***")
            }
        };
        let mut child = git::new_cmd("git")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("无法启动 git: {e}"))?;
        let mut last = String::new();
        if let Some(err) = child.stderr.take() {
            let reader = std::io::BufReader::new(err);
            let mut lines = reader.lines();
            while let Some(Ok(chunk)) = lines.next() {
                // git 进度用 \r 分隔，取最后一段
                for seg in chunk.split('\r') {
                    let s = seg.trim();
                    if !s.is_empty() {
                        last = s.to_string();
                    }
                }
                if !last.is_empty() {
                    // 进度行里不应含 token，但兜底脱敏
                    let _ = app2.emit("clone-progress", sanitize(&last));
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            // 把 origin 恢复为干净 URL（token 不留在 .git/config）
            let _ = git::run_in(
                Path::new(&target_s),
                &["remote", "set-url", "origin", &url_s],
            );
            Ok(())
        } else {
            let _ = std::fs::remove_dir_all(&target_s);
            // 末行 stderr 往往就是原因（如 macOS 未装 CLT 时 xcode-select shim 的
            // note、仓库不存在、网络不通），只报退出码用户无从下手
            Err(clone_error_message(status.code(), &sanitize(&last)))
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    let (owner, repo_name) = git::parse_github_url(&url).ok_or("无法解析仓库 URL")?;
    register_project(
        &state,
        Some(ProviderIdentity {
            provider: "github".into(),
            owner,
            repo: repo_name,
        }),
        &target,
    )
    .await
}

#[tauri::command]
pub async fn add_existing_project(state: State<'_, AppState>, path: String) -> Result<Project, String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(format!("目录不存在: {path}"));
    }
    // 只要是 git 仓库即可注册；GitHub 身份尽力解析，没有就是纯本地项目
    let is_git = git::run_in(&p, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false);
    if !is_git {
        return Err("该目录不是 git 仓库，无法注册".into());
    }
    removal::verified_worktrees(&p)?;
    let identity = git::remote_owner_repo(&p).map(|(owner, repo)| ProviderIdentity {
        provider: "github".into(),
        owner,
        repo,
    });
    register_project(&state, identity, &p).await
}

#[tauri::command]
pub async fn project_removal_preview(project_id: String) -> Result<RemovalPreview, String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        removal::preview(Path::new(&find_project(&st, &project_id)?.local_path))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_project(project_id: String, delete_files: bool, preview: Option<RemovalPreview>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let sp = {
            let st = store::load();
            find_project(&st, &project_id)?.clone()
        };
        if delete_files {
            let main = PathBuf::from(&sp.local_path);
            if preview.as_ref() != Some(&removal::preview(&main)?) {
                return Err("目录或本地内容已变化，请重新检查回收范围".into());
            }
            trash::delete(&main).map_err(|e| format!("回收目录失败: {e}"))?;
        }
        store::update(|st| {
            st.projects.retain(|p| p.id != project_id);
            Ok(())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_branches(project_id: String) -> Result<Vec<git::BranchInfo>, String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        git::branches(Path::new(&sp.local_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// git fetch --all --prune：让 ahead/behind 与分支列表反映远端真实状态
#[tauri::command]
pub async fn fetch_project(project_id: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        git::fetch(Path::new(&sp.local_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// ff-only 拉取某个工作树；非快进时原样返回 git 报错（前端 toast 展示）
#[tauri::command]
pub async fn pull_checkout(path: String) -> Result<git::Tracking, String> {
    tokio::task::spawn_blocking(move || {
        let p = Path::new(&path);
        git::pull_ff_only(p)?;
        Ok(git::tracking_for(p, &git::current_branch(p)))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 删除已合并分支的预览：返回将删除的清单（供前端确认弹窗）与被保护跳过的分支
#[tauri::command]
pub async fn merged_branches_plan(project_id: String) -> Result<git::BranchDeletePlan, String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        git::merged_branch_plan(Path::new(&sp.local_path))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 批量删除本地分支（确认后执行）；返回 deletedCount 供前端反馈「成功删除 N 个」
#[tauri::command]
pub async fn delete_merged_branches(
    project_id: String,
    branches: Vec<String>,
) -> Result<git::BranchDeleteResult, String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        git::delete_local_branches(Path::new(&sp.local_path), &branches)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn upsert_checkout_meta(sp: &mut StoredProject, path: &str, linked: Option<LinkedWorkItem>) {
    let pkey = store::normalize_path_key(path);
    sp.hidden_worktrees
        .retain(|h| store::normalize_path_key(h) != pkey);
    if let Some(c) = sp
        .checkouts
        .iter_mut()
        .find(|c| store::normalize_path_key(&c.path) == pkey)
    {
        c.path = path.to_string();
        c.linked_work_item = linked;
    } else {
        sp.checkouts.push(StoredCheckout {
            path: path.to_string(),
            linked_work_item: linked,
        });
    }
}

fn make_checkout_info(project_id: &str, path: &Path, linked: Option<LinkedWorkItem>) -> CheckoutInfo {
    let branch = git::current_branch(path);
    CheckoutInfo {
        id: format!("{project_id}::{}", path.to_string_lossy()),
        path: path.to_string_lossy().to_string(),
        tracking: git::tracking_for(path, &branch),
        branch,
        is_primary: false,
        is_locked: false,
        linked_work_item: linked,
    }
}

#[tauri::command]
pub async fn create_worktree(
    project_id: String,
    branch: String,
    base: Option<String>,
    create_branch: bool,
    linked: Option<LinkedWorkItem>,
) -> Result<CheckoutInfo, String> {
    tokio::task::spawn_blocking(move || {
        let main = {
            let st = store::load();
            PathBuf::from(&find_project(&st, &project_id)?.local_path)
        };
        let path = git::worktree_dir(&main, &branch);
        if path.exists() {
            return Err(format!("目录已存在: {}", path.to_string_lossy()));
        }
        git::worktree_add(&main, &path, &branch, create_branch, base.as_deref())?;
        let ps = path.to_string_lossy().to_string();
        let linked_for_store = linked.clone();
        store::update(|st| {
            let sp = st
                .projects
                .iter_mut()
                .find(|p| p.id == project_id)
                .ok_or("项目不存在")?;
            upsert_checkout_meta(sp, &ps, linked_for_store);
            Ok(())
        })?;
        Ok(make_checkout_info(&project_id, &path, linked))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_worktree(
    project_id: String,
    path: String,
    to_trash: bool,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let main_path = {
            let st = store::load();
            find_project(&st, &project_id)?.local_path.clone()
        };
        let main = PathBuf::from(&main_path);
        let p = PathBuf::from(&path);
        let pkey = store::normalize_path_key(&path);
        if pkey == store::normalize_path_key(&main_path) {
            return Err("主 clone 不能删除，只能移除项目".into());
        }
        if to_trash {
            removal::check_worktree(&main, &p)?;
            trash::delete(&p).map_err(|e| format!("移入回收站失败: {e}"))?;
            git::worktree_prune(&main);
        }
        store::update(|st| {
            let sp = st
                .projects
                .iter_mut()
                .find(|p| p.id == project_id)
                .ok_or("项目不存在")?;
            if !to_trash {
                sp.hidden_worktrees.push(path.clone());
            }
            sp.checkouts
                .retain(|c| store::normalize_path_key(&c.path) != pkey);
            Ok(())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn lock_worktree(path: String, lock: bool) -> Result<(), String> {
    tokio::task::spawn_blocking(move || git::worktree_lock(Path::new(&path), lock))
        .await
        .map_err(|e| e.to_string())?
}

/// 从 issue 一键开 worktree：fix/<n>-<slug>，写入 linkedWorkItem
#[tauri::command]
pub async fn spawn_issue_worktree(state: State<'_, AppState>, project_id: String, number: u64, title: String) -> Result<CheckoutInfo, String> {
    let token = github::ensure_token(&state).unwrap_or_default();
    let (main_path, owner, repo) = {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        let id = require_identity(sp)?;
        (sp.local_path.clone(), id.owner.clone(), id.repo.clone())
    };
    let main = PathBuf::from(&main_path);
    let base = git::default_branch(&main);
    let fetch_url = git::auth_url(&format!("https://github.com/{owner}/{repo}.git"), &token);
    let fetch_args: Vec<String> = git::network_args()
        .into_iter()
        .chain(["fetch".into(), fetch_url, base.clone()])
        .collect();
    let fetch_refs: Vec<&str> = fetch_args.iter().map(|s| s.as_str()).collect();
    let _ = git::run_in(&main, &fetch_refs);
    let slug: String = git::slugify(&title).chars().take(24).collect();
    let branch = format!("fix/{number}-{}", slug.trim_matches('-'));
    let path = git::worktree_dir(&main, &branch);
    if path.exists() {
        return Err(format!("worktree 目录已存在: {}", path.to_string_lossy()));
    }
    git::worktree_add(&main, &path, &branch, true, Some(&format!("origin/{base}")))?;
    let linked = LinkedWorkItem {
        kind: "issue".into(),
        number,
        title: title.clone(),
        url: format!("https://github.com/{owner}/{repo}/issues/{number}"),
    };
    let ps = path.to_string_lossy().to_string();
    let linked_for_store = linked.clone();
    store::update(|st| {
        let sp = st
            .projects
            .iter_mut()
            .find(|p| p.id == project_id)
            .ok_or("项目不存在")?;
        upsert_checkout_meta(sp, &ps, Some(linked_for_store));
        Ok(())
    })?;
    Ok(make_checkout_info(&project_id, &path, Some(linked)))
}

/// 从 PR 开 review worktree：fetch pull/<n>/head 到本地分支 pr-<n>
#[tauri::command]
pub async fn spawn_pr_worktree(state: State<'_, AppState>, project_id: String, number: u64) -> Result<CheckoutInfo, String> {
    let token = github::ensure_token(&state)?;
    let (main_path, owner, repo) = {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        let id = require_identity(sp)?;
        (sp.local_path.clone(), id.owner.clone(), id.repo.clone())
    };
    let main = PathBuf::from(&main_path);
    let (_head_ref, title, url) = github::pr_detail(&state.http, &token, &owner, &repo, number).await?;
    let branch = format!("pr-{number}");
    // 幂等：分支可能已存在
    let fetch_url = git::auth_url(&format!("https://github.com/{owner}/{repo}.git"), &token);
    let fetch_args: Vec<String> = git::network_args()
        .into_iter()
        .chain(["fetch".into(), fetch_url, format!("pull/{number}/head:{branch}")])
        .collect();
    let fetch_refs: Vec<&str> = fetch_args.iter().map(|s| s.as_str()).collect();
    let _ = git::run_in(&main, &fetch_refs);
    let path = git::worktree_dir(&main, &branch);
    if path.exists() {
        return Err(format!("worktree 目录已存在: {}", path.to_string_lossy()));
    }
    git::worktree_add(&main, &path, &branch, false, None)?;
    let linked = LinkedWorkItem { kind: "pr".into(), number, title, url };
    let ps = path.to_string_lossy().to_string();
    let linked_for_store = linked.clone();
    store::update(|st| {
        let sp = st
            .projects
            .iter_mut()
            .find(|p| p.id == project_id)
            .ok_or("项目不存在")?;
        upsert_checkout_meta(sp, &ps, Some(linked_for_store));
        Ok(())
    })?;
    Ok(make_checkout_info(&project_id, &path, Some(linked)))
}

// 弹窗打开后，外部编辑器仍可能切换分支。推送前重新确认目录、来源与目标。
fn pr_branches(main: &Path, path: &Path, expected: &str, expected_base: &str) -> Result<(String, String), String> {
    let base = git::default_branch(main);
    let branch = git::current_branch(path);
    if branch.is_empty() || branch != expected || base != expected_base || branch == base {
        return Err("来源或目标分支已变化，或与默认分支相同。请刷新后重试。".into());
    }
    if !git::worktree_list(main)?.iter().any(|wt| {
        wt.branch.as_deref() == Some(branch.as_str()) && same_directory(&wt.path, path)
    }) {
        return Err("工作树已变化，请刷新后重试。".into());
    }
    Ok((branch, base))
}

/// push 当前分支并创建 PR，返回 PR URL
#[tauri::command]
pub async fn create_pr(
    state: State<'_, AppState>, project_id: String, checkout_path: String, expected_branch: String,
    expected_base: String, title: String, body: String,
) -> Result<String, String> {
    let token = github::ensure_token(&state)?;
    let (identity, main_path) = {
        let st = store::load();
        let sp = find_project(&st, &project_id)?;
        (require_identity(sp)?.clone(), sp.local_path.clone())
    };
    let token_for_git = token.clone();
    let (branch, base) = tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
        let path = PathBuf::from(&checkout_path);
        let (branch, base) = pr_branches(Path::new(&main_path), &path, &expected_branch, &expected_base)?;
        // 使用 `url.<authed>.insteadOf=https://github.com/` 在当次命令内存中重写 GitHub HTTPS 地址：
        // - 保留单一推送目标（不会像 `-c remote.origin.url=...` 那样追加多值远端 URL）；
        // - 仅对 `https://github.com/` 生效（SSH 远端或指向非 GitHub 主机的 pushurl 不会收到 GitHub token）；
        // - 保留 `git push -u origin <branch>` 更新 refs/remotes/origin/<branch> 与 upstream 跟踪，且绝不改写磁盘 .git/config。
        let mut push_args: Vec<String> = git::network_args();
        push_args.extend(git::github_auth_config_args(&token_for_git));
        push_args.extend(["push".into(), "-u".into(), "origin".into(), branch.clone()]);
        let push_refs: Vec<&str> = push_args.iter().map(|s| s.as_str()).collect();
        git::run_in(&path, &push_refs).map_err(|e| git::redact_token(&e, &token_for_git))?;
        Ok((branch, base))
    })
    .await
    .map_err(|e| e.to_string())??;
    github::create_pr_api(&state.http, &token, &identity.owner, &identity.repo, &title, &branch, &base, &body)
        .await.map_err(|e| format!("分支 {branch} 已推送，创建 PR 失败：{e}"))
}
