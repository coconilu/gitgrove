use crate::{git, projects, store};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

const MAX_PATCH: usize = 192 * 1024;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiffTarget {
    File { path: String },
    Commit { sha: String },
}

#[derive(Serialize)]
pub struct DiffSection {
    pub kind: &'static str,
    pub text: String,
    pub truncated: bool,
}

// 直接限流读取输出，避免大提交或压缩文件生成的整份 patch 占满 WebView 内存。
fn section(
    root: &Path,
    kind: &'static str,
    command: &str,
    args: &[&str],
) -> Result<Option<DiffSection>, String> {
    let mut child = git::new_cmd("git")
        .current_dir(root)
        .args([
            "--literal-pathspecs",
            "-c",
            "core.quotePath=false",
            command,
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("无法启动 Git：{e}"))?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .expect("piped stdout")
        .take((MAX_PATCH + 1) as u64)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() > MAX_PATCH;
    if truncated || result.is_err() {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|e| format!("无法获取 Git 结果：{e}"))?;
    result.map_err(|e| format!("读取差异失败：{e}"))?;
    // --no-index 用 1 表示两份内容不同。
    if !truncated && !status.success() && !(kind == "untracked" && status.code() == Some(1)) {
        return Err("无法读取差异，请刷新工作树后重试。".into());
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    bytes.truncate(MAX_PATCH);
    Ok(Some(DiffSection {
        kind,
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
    }))
}

pub(crate) fn preview(root: &Path, target: DiffTarget) -> Result<Vec<DiffSection>, String> {
    let mut result = Vec::new();
    match target {
        DiffTarget::Commit { sha } => {
            if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("提交编号无效".into());
            }
            result.extend(section(
                root,
                "commit",
                "show",
                &[
                    "--no-show-signature",
                    "--format=",
                    "--diff-merges=first-parent",
                    &format!("{sha}^{{commit}}"),
                    "--",
                ],
            )?);
        }
        DiffTarget::File { path } => {
            let relative = Path::new(&path);
            if path.is_empty()
                || relative
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err("文件必须位于当前工作树内".into());
            }
            result.extend(section(root, "staged", "diff", &["--cached", "--", &path])?);
            result.extend(section(root, "unstaged", "diff", &["--", &path])?);
            if result.is_empty() {
                let others = git::run_in(
                    root,
                    &[
                        "--literal-pathspecs",
                        "ls-files",
                        "--others",
                        "--exclude-standard",
                        "-z",
                        "--",
                        &path,
                    ],
                )?;
                let file = root.join(relative);
                if others.split_terminator('\0').any(|f| f == path)
                    && file.is_file()
                    && !file.is_symlink()
                {
                    let real = file.canonicalize().map_err(|e| e.to_string())?;
                    if !real.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
                        return Err("不能预览工作树外的文件".into());
                    }
                    result.extend(section(
                        root,
                        "untracked",
                        "diff",
                        &["--no-index", "--", "/dev/null", &path],
                    )?);
                }
            }
        }
    }
    Ok(result)
}

#[tauri::command]
pub async fn checkout_patch(
    project_id: String,
    path: String,
    target: DiffTarget,
) -> Result<Vec<DiffSection>, String> {
    tokio::task::spawn_blocking(move || {
        let st = store::load();
        let project = st
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .ok_or("项目不存在")?;
        let worktrees = git::worktree_list(Path::new(&project.local_path))?;
        let root = PathBuf::from(path);
        if !worktrees
            .iter()
            .any(|wt| projects::same_directory(&wt.path, &root))
        {
            return Err("工作树已变化，请刷新后再试。".into());
        }
        preview(&root, target)
    })
    .await
    .map_err(|e| e.to_string())?
}
