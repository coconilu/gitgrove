// git 命令封装：一律调用户的 git 二进制；Windows 子进程全部 CREATE_NO_WINDOW

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn new_cmd(program: &str) -> Command {
    // git 走 git_program() 解析：macOS GUI 进程 PATH 极简，brew 的 git 不在
    // 其中；而 PATH 里的 /usr/bin/git 可能是 xcode-select 占位 stub
    let is_git = program == "git";
    let resolved;
    let program = if is_git {
        resolved = git_program();
        resolved.as_str()
    } else {
        program
    };
    let mut c = Command::new(program);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    if is_git {
        // 禁止任何形式的交互式凭据提示（否则无控制台环境下会永久挂起）
        c.env("GIT_TERMINAL_PROMPT", "0");
    }
    c
}

/// --- 外部工具可执行文件解析（gh 的同款模式见 github.rs::gh_program） ---
/// GUI 进程（macOS 从 Finder/Dock 启动）继承不到用户 shell 的 PATH，按名
/// spawn 会 ENOENT，统一走「PATH 扫描 → 平台常见绝对路径兜底」。

/// PATH 中名为 `prog` 的可执行文件绝对路径，按 PATH 顺序。
/// Windows 补 .exe；.cmd/.bat shim 需要 cmd /c 才能执行，Command::new 直接
/// spawn 不了，不算命中。
pub fn path_candidates(prog: &str) -> Vec<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{prog}.exe"), prog.to_string()]
    } else {
        vec![prog.to_string()]
    };
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
                .filter(|p| executable_file(p))
                .collect()
        })
        .unwrap_or_default()
}

/// PATH 中是否存在名为 `prog` 的可执行文件
pub fn on_path(prog: &str) -> bool {
    !path_candidates(prog).is_empty()
}

/// 可执行文件校验：Unix 上同名普通文件/目录不能误判命中
#[cfg(unix)]
pub fn executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
pub fn executable_file(p: &Path) -> bool {
    p.is_file()
}

/// 解析可用的 git 可执行文件。
/// macOS 上 /usr/bin/git 是 xcode-select shim，有两种失效形态（退出码都是
/// 69 / EX_UNAVAILABLE）：未装 CLT 时是占位 stub；装了 Xcode 但没同意许可时
/// shim 路由到 Xcode 的 git，报 "You have not agreed to the Xcode license"。
/// 「文件存在」不等于「可用」，所以 shim 只在确认 CLT/Xcode 存在时才列入候选，
/// 且排在最后——CLT 的真实二进制（/Library/Developer/CommandLineTools/...）
/// 和 brew/MacPorts 的 git 都不受 Xcode 许可门槛影响，优先用它们。
/// 不通过试跑 `git --version` 验证——stub 被调用时可能弹系统安装对话框把
/// 进程挂住。
/// 正结果 OnceLock 缓存（可用的 git 不会在运行中消失）；找不到不缓存——用户
/// 装好 CLT/git 后下一次操作即生效。
pub fn git_program() -> String {
    static GIT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(p) = GIT.get() {
        return p.clone();
    }
    let found = git_candidates()
        .into_iter()
        .find(|p| executable_file(Path::new(p)));
    if let Some(p) = &found {
        let _ = GIT.set(p.clone());
    }
    // 找不到时仍按名调用：macOS 上会命中 shim，由它触发系统的 CLT 安装引导，
    // 用户装完即自愈；调用方把 shim 的 stderr 末行带进错误文案说明原因
    found.unwrap_or_else(|| "git".into())
}

/// git 候选，按优先级排序
#[cfg(target_os = "macos")]
fn git_candidates() -> Vec<String> {
    let mut v: Vec<String> = path_candidates("git")
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        // shim 移出 PATH 段，排到最后再考虑
        .filter(|p| p != "/usr/bin/git")
        .collect();
    for p in [
        "/opt/homebrew/bin/git", // Apple Silicon Homebrew
        "/usr/local/bin/git",    // Intel Homebrew / git-osx-installer
        "/opt/local/bin/git",    // MacPorts
        // CLT 真实二进制：不受 xcode-select 指向与 Xcode 许可影响
        "/Library/Developer/CommandLineTools/usr/bin/git",
    ] {
        v.push(p.into());
    }
    // shim 最后兜底：CLT/Xcode 在才考虑；许可未同意的场景由 clone 错误文案引导
    if macos_clt_installed() {
        v.push("/usr/bin/git".into());
    }
    v
}

#[cfg(not(target_os = "macos"))]
fn git_candidates() -> Vec<String> {
    path_candidates("git")
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .chain(git_fallback_paths())
        .collect()
}

#[cfg(target_os = "macos")]
fn macos_clt_installed() -> bool {
    Path::new("/Library/Developer/CommandLineTools/usr/bin/git").exists()
        || Path::new("/Applications/Xcode.app/Contents/Developer/usr/bin/git").exists()
}

#[cfg(target_os = "linux")]
fn git_fallback_paths() -> Vec<String> {
    vec![
        "/usr/bin/git".into(),
        "/usr/local/bin/git".into(),
        "/snap/bin/git".into(),
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn git_fallback_paths() -> Vec<String> {
    Vec::new() // Windows：Git 安装器写 PATH，GUI 与终端一致
}

/// 把 token 注入 GitHub https URL（仅限 github.com 主机，绝不向第三方域名发送 GitHub 凭证）
pub fn auth_url(url: &str, token: &str) -> String {
    if token.is_empty() {
        return url.to_string();
    }
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        format!("https://x-access-token:{token}@github.com/{rest}")
    } else {
        url.to_string()
    }
}

/// 单次 git 命令内存级 GitHub HTTPS 鉴权重写参数：
/// 仅替换 `https://github.com/` 前缀（不追加多值 remote URL、不改写磁盘 .git/config、不向非 GitHub 主机或 SSH 远端泄露 token）
pub fn github_auth_config_args(token: &str) -> Vec<String> {
    if token.is_empty() {
        Vec::new()
    } else {
        vec![
            "-c".into(),
            format!("url.https://x-access-token:{token}@github.com/.insteadOf=https://github.com/"),
        ]
    }
}

/// 脱敏命令错误消息中的 token（防止 git 报错把含 x-access-token 的 URL 回传给前端）
pub fn redact_token(text: &str, token: &str) -> String {
    if token.is_empty() {
        text.to_string()
    } else {
        text.replace(token, "***")
    }
}

pub fn run(args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
    let mut c = new_cmd("git");
    c.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    let out = c.output().map_err(|e| format!("无法启动 git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("git {} 退出码 {:?}", args.join(" "), out.status.code())
        } else {
            err
        })
    }
}

pub fn run_in(dir: &Path, args: &[&str]) -> Result<String, String> {
    run(args, Some(dir))
}

pub fn home_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// 系统代理检测（git 不读 Windows IE 代理设置，需要显式注入 http.proxy）。
/// 使用 10 秒 TTL 缓存，兼顾高频 git 调用性能与运行期间用户动态开关代理。
const SYSTEM_PROXY_TTL: std::time::Duration = std::time::Duration::from_secs(10);
static SYSTEM_PROXY: std::sync::Mutex<Option<(std::time::Instant, Option<String>)>> =
    std::sync::Mutex::new(None);

fn detect_system_proxy() -> Option<String> {
    #[cfg(windows)]
    {
        const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        let enabled = new_cmd("reg")
            .args(["query", KEY, "/v", "ProxyEnable"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("0x1"))
            .unwrap_or(false);
        if !enabled {
            return None;
        }
        let out = new_cmd("reg")
            .args(["query", KEY, "/v", "ProxyServer"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with("ProxyServer") {
                if let Some(server) = line.split_whitespace().last() {
                    if server.contains(':') {
                        return Some(format!("http://{server}"));
                    }
                }
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        std::env::var("HTTPS_PROXY")
            .or_else(|_| std::env::var("https_proxy"))
            .ok()
    }
}

pub fn system_proxy() -> Option<String> {
    let now = std::time::Instant::now();
    if let Ok(guard) = SYSTEM_PROXY.lock() {
        if let Some((stamped, ref cached)) = *guard {
            if now.duration_since(stamped) < SYSTEM_PROXY_TTL {
                return cached.clone();
            }
        }
    }
    let detected = detect_system_proxy();
    if let Ok(mut guard) = SYSTEM_PROXY.lock() {
        *guard = Some((now, detected.clone()));
    }
    detected
}

/// 需要联网的 git 命令（clone/fetch/push）附带的 -c 参数
pub fn network_args() -> Vec<String> {
    match system_proxy() {
        Some(p) => vec![
            "-c".into(),
            format!("http.proxy={p}"),
            // schannel 与本机代理的 TLS 拦截不兼容，走代理时换 openssl
            "-c".into(),
            "http.sslBackend=openssl".into(),
        ],
        None => vec![],
    }
}

pub fn clone_root() -> PathBuf {
    home_dir().join("gh-projects")
}

/// worktree 目录：<repo>.worktrees/<slug>/，与主 clone 同级
pub fn worktree_dir(main_path: &Path, branch: &str) -> PathBuf {
    let parent = main_path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let base = main_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".into());
    parent
        .join(format!("{base}.worktrees"))
        .join(slugify(branch))
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "wt".into() } else { out.chars().take(40).collect() }
}

pub struct RawWorktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub locked: bool,
}

/// git worktree list --porcelain
pub fn worktree_list(repo: &Path) -> Result<Vec<RawWorktree>, String> {
    let out = run_in(repo, &["worktree", "list", "--porcelain", "-z"])?;
    let mut list = Vec::new();
    let mut path: Option<PathBuf> = None;
    let mut branch: Option<String> = None;
    let mut locked = false;
    let mut push = |path: &mut Option<PathBuf>, branch: &mut Option<String>, locked: &mut bool| {
        if let Some(p) = path.take() {
            list.push(RawWorktree { path: p, branch: branch.take(), locked: *locked });
        }
        *locked = false;
    };
    for line in out.split('\0') {
        if let Some(p) = line.strip_prefix("worktree ") {
            push(&mut path, &mut branch, &mut locked);
            path = Some(PathBuf::from(p));
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            branch = Some(b.to_string());
        } else if line.starts_with("locked") {
            locked = true;
        }
    }
    push(&mut path, &mut branch, &mut locked);
    Ok(list)
}

pub fn worktree_add(repo: &Path, path: &Path, branch: &str, create: bool, base: Option<&str>) -> Result<(), String> {
    let p = path.to_string_lossy().to_string();
    let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
    if create {
        args.push("-b".into());
        args.push(branch.into());
        args.push(p);
        args.push(base.unwrap_or("HEAD").into());
    } else {
        args.push(p);
        args.push(branch.into());
    }
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_in(repo, &refs).map(|_| ())
}

pub fn worktree_lock(path: &Path, lock: bool) -> Result<(), String> {
    let p = path.to_string_lossy().to_string();
    run_in(path, &["worktree", if lock { "lock" } else { "unlock" }, &p]).map(|_| ())
}

pub fn worktree_prune(repo: &Path) {
    let _ = run_in(repo, &["worktree", "prune"]);
}

pub fn current_branch(path: &Path) -> String {
    run_in(path, &["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn default_branch(repo: &Path) -> String {
    if let Ok(s) = run_in(repo, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        if let Some(b) = s.trim().strip_prefix("origin/") {
            return b.to_string();
        }
    }
    // 退路：main / master 二选一
    if run_in(repo, &["rev-parse", "--verify", "main"]).is_ok() {
        "main".into()
    } else {
        "master".into()
    }
}

/// git fetch --all --prune：刷新 remote-tracking 引用，ahead/behind 与分支列表的数据源
pub fn fetch(repo: &Path) -> Result<(), String> {
    let args: Vec<String> = network_args()
        .into_iter()
        .chain(["fetch".into(), "--all".into(), "--prune".into()])
        .collect();
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_in(repo, &refs).map(|_| ())
}

/// git pull --ff-only：只允许快进；分叉等非 ff 情况把 git 报错原文返回给前端 toast
pub fn pull_ff_only(path: &Path) -> Result<(), String> {
    let args: Vec<String> = network_args()
        .into_iter()
        .chain(["pull".into(), "--ff-only".into()])
        .collect();
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_in(path, &refs).map(|_| ())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Upstream {
    Tracked,
    NoUpstream,
    Gone,
    Detached,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tracking {
    pub upstream: Upstream,
    pub ahead: u32,
    pub behind: u32,
}

// Git 的 track 空串有两种含义，必须结合 upstream 名称才能判定同步。
fn parse_tracking(upstream: &str, track: &str) -> Tracking {
    let ahead = extract_num(track, "ahead ");
    let behind = extract_num(track, "behind ");
    let upstream = match track {
        "" if upstream.is_empty() => Upstream::NoUpstream,
        "[gone]" => Upstream::Gone,
        "" => Upstream::Tracked,
        _ if !upstream.is_empty() && (ahead.is_some() || behind.is_some()) => Upstream::Tracked,
        _ => Upstream::Unknown,
    };
    Tracking { upstream, ahead: ahead.unwrap_or(0), behind: behind.unwrap_or(0) }
}

pub fn tracking_for(repo: &Path, branch: &str) -> Tracking {
    branch_tracks(repo, &[branch.to_owned()]).remove(branch).unwrap_or_default()
}

/// 一次性读取指定本地分支集合的 ahead/behind，避免对每个 worktree 串行调 rev-list，也不遍历未检出的历史分支
pub fn branch_tracks(repo: &Path, branches: &[String]) -> std::collections::HashMap<String, Tracking> {
    let mut map = std::collections::HashMap::new();
    let refs: Vec<String> = branches
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| format!("refs/heads/{b}"))
        .collect();
    if refs.is_empty() {
        return map;
    }
    let mut args = vec![
        "for-each-ref",
        "--format=%(refname:strip=2)%09%(upstream)%09%(upstream:track)",
    ];
    args.extend(refs.iter().map(|s| s.as_str()));
    let Ok(out) = run_in_c_locale(repo, &args) else {
        return map;
    };
    for line in out.lines() {
        let mut cols = line.split('\t');
        if let (Some(name), Some(upstream), Some(track)) = (cols.next(), cols.next(), cols.next()) {
            map.insert(name.to_string(), parse_tracking(upstream, track));
        }
    }
    map
}

fn run_in_c_locale(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = new_cmd("git");
    c.args(args)
        .current_dir(dir)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("LANGUAGE", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = c.output().map_err(|e| format!("无法启动 git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("git {} 退出码 {:?}", args.join(" "), out.status.code())
        } else {
            err
        })
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfo {
    pub name: String,
    pub remote: bool,
    #[serde(flatten)]
    pub tracking: Tracking,
    pub last_commit_ts: i64,
    pub sha: String,
    pub subject: String,
}

/// 本地 + 远程分支列表（含 upstream track）
pub fn branches(repo: &Path) -> Result<Vec<BranchInfo>, String> {
    let fmt = "%(refname)%09%(upstream)%09%(upstream:track)%09%(committerdate:unix)%09%(objectname:short)%09%(contents:subject)";
    let out = run_in_c_locale(repo, &["for-each-ref", &format!("--format={fmt}"), "refs/heads", "refs/remotes"])?;
    let mut list = Vec::new();
    for line in out.lines() {
        let cols: Vec<&str> = line.splitn(6, '\t').collect();
        if cols.len() < 6 {
            continue;
        }
        let refname = cols[0];
        let (name, remote) = if let Some(n) = refname.strip_prefix("refs/heads/") {
            (n.to_string(), false)
        } else if let Some(n) = refname.strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue;
            }
            (n.to_string(), true)
        } else {
            continue;
        };
        list.push(BranchInfo {
            name,
            remote,
            tracking: parse_tracking(cols[1], cols[2]),
            last_commit_ts: cols[3].parse().unwrap_or(0),
            sha: cols[4].to_string(),
            subject: cols[5].chars().take(72).collect(),
        });
    }
    list.sort_by_key(|b| (b.remote, -b.last_commit_ts));
    Ok(list)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SkippedBranch {
    pub name: String,
    /// 跳过原因：当前分支 / 主干分支 / 已在 worktree 检出 / 未合并到主干
    pub reason: String,
}

/// 删除前预览：deletable 将出现在确认弹窗里
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BranchDeletePlan {
    pub base: String,
    pub deletable: Vec<String>,
    pub skipped: Vec<SkippedBranch>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BranchDeleteResult {
    pub deleted: Vec<String>,
    pub deleted_count: u32,
    pub skipped: Vec<SkippedBranch>,
    pub failed: Vec<SkippedBranch>,
}

/// 本地分支名集合（refs/heads）
fn local_branch_names(repo: &Path) -> Result<Vec<String>, String> {
    let out = run_in(repo, &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads"])?;
    Ok(out.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

/// 已合并进 base 的本地分支（git branch --merged <base> 语义）
pub fn merged_local_branches(repo: &Path, base: &str) -> Result<Vec<String>, String> {
    // base 本地不存在时退到 origin/<base>
    let base_ref = if run_in(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{base}")]).is_ok() {
        base.to_string()
    } else {
        format!("refs/remotes/origin/{base}")
    };
    let out = run_in(repo, &["for-each-ref", &format!("--merged={base_ref}"), "--format=%(refname:strip=2)", "refs/heads"])?;
    Ok(out.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

/// 被任意 worktree 检出的分支集合（这些分支 git 拒绝删除）
fn checked_out_branches(repo: &Path) -> Vec<String> {
    worktree_list(repo)
        .map(|wts| wts.into_iter().filter_map(|w| w.branch).collect())
        .unwrap_or_default()
}

fn classify_branch(name: &str, current: &str, base: &str, checked_out: &[String], merged: &[String]) -> Option<String> {
    if name == current {
        return Some("当前分支".into());
    }
    if name == base || name == "master" || name == "main" {
        return Some("主干分支".into());
    }
    if checked_out.iter().any(|b| b == name) {
        return Some("已在 worktree 检出".into());
    }
    if !merged.iter().any(|b| b == name) {
        return Some("未合并到主干".into());
    }
    None
}

/// 删除已合并分支的预览清单：相对主干 base，保护当前/主干/未合并/已检出分支
pub fn merged_branch_plan(repo: &Path) -> Result<BranchDeletePlan, String> {
    let base = default_branch(repo);
    let current = current_branch(repo);
    let checked_out = checked_out_branches(repo);
    let merged = merged_local_branches(repo, &base)?;
    let mut deletable = Vec::new();
    let mut skipped = Vec::new();
    for name in local_branch_names(repo)? {
        match classify_branch(&name, &current, &base, &checked_out, &merged) {
            Some(reason) => skipped.push(SkippedBranch { name, reason }),
            None => deletable.push(name),
        }
    }
    Ok(BranchDeletePlan { base, deletable, skipped })
}

/// 批量删除本地分支；每个名字都重新过一遍保护规则，未通过的一律跳过不删
pub fn delete_local_branches(repo: &Path, names: &[String]) -> Result<BranchDeleteResult, String> {
    let base = default_branch(repo);
    let current = current_branch(repo);
    let checked_out = checked_out_branches(repo);
    let merged = merged_local_branches(repo, &base)?;
    let locals = local_branch_names(repo)?;
    let mut deleted = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();
    for name in names {
        if let Some(reason) = classify_branch(name, &current, &base, &checked_out, &merged) {
            skipped.push(SkippedBranch { name: name.clone(), reason });
            continue;
        }
        if !locals.iter().any(|b| b == name) {
            failed.push(SkippedBranch { name: name.clone(), reason: "本地分支不存在".into() });
            continue;
        }
        match run_in(repo, &["branch", "-d", name]) {
            Ok(_) => deleted.push(name.clone()),
            Err(e) => failed.push(SkippedBranch { name: name.clone(), reason: e }),
        }
    }
    let deleted_count = deleted.len() as u32;
    Ok(BranchDeleteResult { deleted, deleted_count, skipped, failed })
}

fn extract_num(track: &str, key: &str) -> Option<u32> {
    let i = track.find(key)?;
    let rest = &track[i + key.len()..];
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num.parse().ok()
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StatusEntry {
    pub path: String,
    pub code: String, // M / A / D
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StatusMap {
    pub changes: Vec<StatusEntry>,
    pub ignored: Vec<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub sha: String,
    pub timestamp: i64,
    pub subject: String,
    pub author: String,
    pub added: u32,
    pub removed: u32,
}

fn history(path: &Path, options: &[&str], range: Option<[i64; 2]>) -> Result<String, String> {
    let mut args = vec![
        "log",
        "--no-show-signature",
        "--no-decorate",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
    ];
    args.extend_from_slice(options);
    let (since, until);
    if let Some([start, end]) = range {
        if start < 0 || end <= start || end - start > 16 * 86_400 {
            return Err("提交日期范围无效".to_string());
        }
        since = format!("--since=@{start}");
        until = format!("--until=@{}", end - 1);
        args.extend([since.as_str(), until.as_str()]);
    }
    args.push("--");
    match run_in_c_locale(path, &args) {
        Ok(log) => Ok(log),
        Err(e) => {
            // 只有尚未提交的符号分支允许空历史。其他错误要展示给用户。
            let head = run_in(path, &["symbolic-ref", "-q", "HEAD"]).map_err(|_| e.clone())?;
            if run_in(path, &["for-each-ref", "--count=1", head.trim()])?.is_empty() {
                return Ok(String::new());
            }
            Err(e)
        }
    }
}

// 边界由界面按本地自然日提供，夏令时切换的那天也按实际长度统计。
pub fn activity(path: &Path, days: [i64; 15]) -> Result<[u32; 14], String> {
    if days.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err("提交日期顺序无效".to_string());
    }
    let log = history(path, &["--format=%ct"], Some([days[0], days[14]]))?;
    let mut counts = [0; 14];
    for line in log.lines() {
        let timestamp = line.parse::<i64>().map_err(|_| "无法读取提交时间")?;
        let i = days.partition_point(|day| *day <= timestamp);
        if (1..=14).contains(&i) {
            counts[i - 1] += 1;
        }
    }
    Ok(counts)
}

pub fn commits(
    path: &Path,
    offset: u32,
    limit: u32,
    range: Option<[i64; 2]>,
) -> Result<Vec<CommitInfo>, String> {
    let log = history(
        path,
        &[
            "--shortstat",
            "--diff-merges=first-parent",
            "--format=%x00%H%x00%ct%x00%an%x00%s%x00",
            &format!("--skip={offset}"),
            &format!("--max-count={}", limit.clamp(1, 51)),
        ],
        range,
    )?;
    // NUL 只出现在字段边界。短统计使用 C locale，空提交不会产生统计行。
    let mut fields = log.split('\0').skip(1);
    let mut list = Vec::new();
    while let (Some(sha), Some(time), Some(author), Some(subject), Some(stats)) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        let count = |name: &str| {
            stats
                .split(',')
                .find(|s| s.contains(name))
                .and_then(|s| s.split_whitespace().next()?.parse::<u32>().ok())
                .unwrap_or(0)
        };
        list.push(CommitInfo {
            sha: sha.to_string(),
            timestamp: time.parse().map_err(|_| "无法读取提交时间")?,
            subject: subject.chars().take(512).collect(),
            author: author.chars().take(96).collect(),
            added: count("insertion"),
            removed: count("deletion"),
        });
    }
    Ok(list)
}

pub fn search_files(path: &Path, query: &str) -> Result<Vec<String>, String> {
    let needle = query.trim().replace('\\', "/").to_lowercase();
    if needle.is_empty() {
        return Ok(vec![]);
    }
    let files = run_in(path, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let mut results = Vec::new();
    for file in files.split_terminator('\0') {
        if file.to_lowercase().contains(&needle) && results.last().map(String::as_str) != Some(file) {
            results.push(file.to_owned());
            if results.len() == 201 {
                break;
            }
        }
    }
    Ok(results)
}

/// git status --porcelain=v1 -z --ignored（含 ignored 目录，用于灰显）
pub fn status_porcelain(path: &Path) -> Result<StatusMap, String> {
    let out = run_in(path, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored=matching"])?;
    let mut changes = Vec::new();
    let mut ignored = Vec::new();
    let mut parts = out.split('\0');
    while let Some(rec) = parts.next() {
        if rec.len() < 4 {
            continue;
        }
        let xy = &rec[..2];
        let mut p = rec[3..].to_string();
        if xy.starts_with('R') || xy.starts_with('C') {
            // 重命名记录后跟一个原始路径记录，跳过
            let _ = parts.next();
        }
        if p.ends_with('/') {
            p.pop();
        }
        if p.is_empty() {
            continue;
        }
        if xy == "!!" {
            ignored.push(p);
            continue;
        }
        let code = if xy == "??" || xy.contains('A') {
            "A"
        } else if xy.contains('D') {
            "D"
        } else {
            "M"
        };
        changes.push(StatusEntry { path: p, code: code.into() });
    }
    Ok(StatusMap { changes, ignored })
}

/// 从 remote.origin.url 解析 owner/repo
pub fn remote_owner_repo(path: &Path) -> Option<(String, String)> {
    let url = run_in(path, &["config", "--get", "remote.origin.url"]).ok()?;
    parse_github_url(url.trim())
}

pub fn parse_github_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let rest = rest.trim_end_matches('/').trim_end_matches(".git");
    let mut it = rest.splitn(2, '/');
    let owner = it.next()?.to_string();
    let repo = it.next()?.to_string();
    if owner.is_empty() || repo.is_empty() {
        None
    } else {
        Some((owner, repo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 解析出的 git 必须真的能跑——macOS stub（退出码 69）不满足这条
    #[test]
    fn git_program_resolves_to_a_working_git() {
        // 什么都没解析到时 git_program 兜底返回裸 "git"；在无 CLT 的裸 macOS 上
        // 试跑会命中 stub 并弹系统安装对话框——跳过实测而不是卡死测试进程
        if git_program() == "git" {
            eprintln!("未找到可用 git 安装（可能是无 CLT 的裸 macOS），跳过实测");
            return;
        }
        let out = run(&["--version"], None).expect("git --version 应成功");
        assert!(out.trim_start().starts_with("git version"), "意外输出: {out}");
    }

    #[test]
    fn path_candidates_misses_nonexistent_program() {
        assert!(path_candidates("gitgrove-definitely-not-a-real-binary-xyz").is_empty());
        assert!(!on_path("gitgrove-definitely-not-a-real-binary-xyz"));
    }
}
