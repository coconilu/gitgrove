use crate::{git, store};
use serde::{Deserialize, Serialize};
use std::path::Path;

fn matches_path(left: &Path, right: &Path) -> bool {
    left.is_absolute()
        && right.is_absolute()
        && store::normalize_path_key(&left.to_string_lossy())
            == store::normalize_path_key(&right.to_string_lossy())
}

// 不接受仓库子目录、附属工作树或指向别处的历史注册路径作为主仓库。
pub(super) fn verified_worktrees(main: &Path) -> Result<Vec<git::RawWorktree>, String> {
    let list = git::worktree_list(main)?;
    let primary = list.first().ok_or("无法确认主工作区")?;
    if !matches_path(main, &primary.path) {
        return Err(format!(
            "请使用 Git 主工作区根目录：{}",
            primary.path.display()
        ));
    }
    Ok(list)
}

fn clean_directory(path: &Path) -> Result<usize, String> {
    let top = git::run_in(path, &["rev-parse", "--show-toplevel"])?;
    if !matches_path(path, Path::new(top.trim_end_matches(['\r', '\n']))) {
        return Err("目录已变化，请刷新后再试".into());
    }
    let status = git::status_porcelain(path)?;
    if !status.changes.is_empty() {
        return Err(format!(
            "{} 有 {} 项未提交改动。请先在其他位置保留需要的内容。",
            path.display(),
            status.changes.len()
        ));
    }
    Ok(status.ignored.len())
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPreview {
    path: String,
    ignored_entries: usize,
    local_commits: u64,
}

pub(super) fn preview(main: &Path) -> Result<RemovalPreview, String> {
    let list = verified_worktrees(main)?;
    if main.parent().is_none() || main.is_symlink() || !main.join(".git").is_dir() {
        return Err("仅支持回收独立的 Git 主目录。可从列表移除并保留文件。".into());
    }
    // 移走主目录会让外部工作树的 .git 引用失效。隐藏项也必须参与检查。
    if list.len() > 1 {
        let others: Vec<_> = list
            .iter()
            .skip(1)
            .map(|wt| {
                format!(
                    "{}{}",
                    wt.path.display(),
                    if wt.locked { "（已锁定）" } else { "" }
                )
            })
            .collect();
        return Err(format!(
            "仍有关联工作树，不能回收主目录。可仅移除项目，或先单独处理以下目录：\n{}",
            others.join("\n")
        ));
    }
    let ignored_entries = clean_directory(main)?;
    let count = git::run_in(
        main,
        &["rev-list", "--count", "--all", "--not", "--remotes"],
    )?;
    Ok(RemovalPreview {
        path: main.to_string_lossy().into_owned(),
        ignored_entries,
        local_commits: count.trim().parse().map_err(|_| "无法统计本地提交")?,
    })
}

pub(super) fn check_worktree(main: &Path, path: &Path) -> Result<(), String> {
    let list = verified_worktrees(main)?;
    let wt = list
        .iter()
        .skip(1)
        .find(|wt| matches_path(path, &wt.path))
        .ok_or("只能移除此项目的附属工作树，请刷新项目")?;
    if wt.locked {
        return Err("工作树已锁定，请先解锁".into());
    }
    if list
        .iter()
        .any(|other| other.path != wt.path && other.path.starts_with(&wt.path))
    {
        return Err("目录中包含其他工作树，不能一并回收。".into());
    }
    if !path.join(".git").is_file() || path.is_symlink() {
        return Err("无法确认工作树目录，请先检查 Git 状态".into());
    }
    let admin = git::run_in(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    if !matches_path(
        &main.join(".git"),
        Path::new(admin.trim_end_matches(['\r', '\n'])),
    ) {
        return Err("工作树已不属于当前项目，请刷新".into());
    }
    clean_directory(path)?;
    Ok(())
}
