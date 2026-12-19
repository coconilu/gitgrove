use super::removal;
use crate::git::{self, Upstream};
use std::fs;
use std::path::PathBuf;

// 每个测试只操作自己的空仓库，不访问 GitHub、用户配置或系统回收站。
struct Repo {
    root: PathBuf,
    main: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("gitgrove-test-{}", ulid::Ulid::generate()));
        fs::create_dir(&root).unwrap();
        #[cfg(unix)]
        let root = root.canonicalize().unwrap();
        let main = root.join("main repo");
        fs::create_dir(&main).unwrap();
        git::run_in(&main, &["init", "-b", "main"]).unwrap();
        Self { root, main }
    }

    fn commit(&self, message: &str) {
        git::run_in(
            &self.main,
            &[
                "-c",
                "user.name=GitGrove",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                message,
            ],
        )
        .unwrap();
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn equivalent_paths_are_accepted_but_unknown_paths_are_not() {
    let repo = Repo::new();
    let absolute = repo.main.canonicalize().unwrap();
    assert!(super::same_directory(&absolute, &repo.main));
    assert!(super::same_directory(
        &repo.main.join("..").join("main repo"),
        &repo.main
    ));
    assert!(!super::same_directory(&repo.root, &repo.main));
    let missing = repo.root.join("not-a-checkout");
    assert!(!super::same_directory(&missing, &missing));
    assert!(!super::same_directory(
        std::path::Path::new("."),
        &repo.main
    ));
}

#[test]
fn no_upstream_and_gone_are_not_synced() {
    let repo = Repo::new();
    repo.commit("initial");
    let path = &repo.main;
    let check = |expected| {
        let tracking = git::tracking_for(path, "main");
        assert_eq!(tracking.upstream, expected);
        let local = git::branches(path)
            .unwrap()
            .into_iter()
            .find(|b| !b.remote && b.name == "main")
            .unwrap();
        assert_eq!(local.tracking, tracking);
        tracking
    };
    check(Upstream::NoUpstream);
    git::run_in(path, &["remote", "add", "origin", "."]).unwrap();
    git::run_in(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
    git::run_in(path, &["branch", "--set-upstream-to=origin/main"]).unwrap();
    let synced = check(Upstream::Tracked);
    assert_eq!((synced.ahead, synced.behind), (0, 0));
    repo.commit("second");
    assert_eq!(check(Upstream::Tracked).ahead, 1);
    git::run_in(path, &["update-ref", "-d", "refs/remotes/origin/main"]).unwrap();
    check(Upstream::Gone);
    assert_eq!(
        git::tracking_for(&repo.root, "missing").upstream,
        Upstream::Unknown
    );
}

#[test]
fn preview_requires_main_root_and_rechecks_dirty_and_external_worktrees() {
    let repo = Repo::new();
    let path = &repo.main;
    repo.commit("init");
    let first = removal::preview(path).unwrap();
    let nested = path.join("sub");
    fs::create_dir(&nested).unwrap();
    assert!(removal::preview(&nested).is_err());
    let file = nested.join("change.txt");
    fs::write(&file, "draft").unwrap();
    assert!(removal::preview(path).is_err());
    git::run_in(path, &["add", "sub/change.txt"]).unwrap();
    assert!(removal::preview(path).is_err());
    repo.commit("changed");
    assert_ne!(first, removal::preview(path).unwrap());

    let other = repo.root.join("outside review");
    git::worktree_add(path, &other, "review", true, None).unwrap();
    assert!(removal::preview(path)
        .unwrap_err()
        .contains("outside review"));
    assert!(removal::preview(&other).is_err());
    assert!(removal::check_worktree(path, path).is_err());
    assert!(removal::check_worktree(path, &repo.root).is_err());
    assert!(removal::check_worktree(&other, path).is_err());
    removal::check_worktree(path, &other).unwrap();
    git::worktree_lock(&other, true).unwrap();
    assert!(removal::preview(path).unwrap_err().contains("已锁定"));
    assert!(removal::check_worktree(path, &other)
        .unwrap_err()
        .contains("已锁定"));
    git::worktree_lock(&other, false).unwrap();
    fs::write(other.join("edit.txt"), "keep").unwrap();
    assert!(removal::check_worktree(path, &other).is_err());
    assert!(file.exists() && other.join("edit.txt").exists());
}

#[test]
fn push_guard_rejects_stale_branches_and_foreign_checkouts() {
    let repo = Repo::new();
    repo.commit("initial");
    let path = repo.root.join("feature");
    git::worktree_add(&repo.main, &path, "fix/47-login", true, None).unwrap();
    let validate =
        |main: &PathBuf, branch: &str, base: &str| super::pr_branches(main, &path, branch, base);
    assert_eq!(
        validate(&repo.main, "fix/47-login", "main").unwrap(),
        ("fix/47-login".into(), "main".into())
    );
    assert!(validate(&repo.main, "fix/48-csv", "main").is_err());
    assert!(validate(&repo.main, "fix/47-login", "master").is_err());
    let other = Repo::new();
    other.commit("other");
    assert!(validate(&other.main, "fix/47-login", "main").is_err());
    git::run_in(&path, &["switch", "-c", "changed-elsewhere"]).unwrap();
    assert!(validate(&repo.main, "fix/47-login", "main").is_err());
}

#[test]
fn patch_and_history_are_read_only_and_handle_paths_and_staging() {
    use crate::diff::{preview, DiffTarget};
    let repo = Repo::new();
    let root = &repo.main;
    let name = "登录 [1].txt";
    let file = root.join(name);
    let patch = || preview(root, DiffTarget::File { path: name.into() }).unwrap();
    fs::write(&file, "initial\n").unwrap();
    assert_eq!(patch()[0].kind, "untracked");
    git::run_in(root, &["add", "."]).unwrap();
    assert_eq!(patch()[0].kind, "staged");
    repo.commit("登录");
    assert!(patch().is_empty());
    fs::write(&file, "staged\n").unwrap();
    git::run_in(root, &["add", "."]).unwrap();
    fs::write(&file, "working\n").unwrap();
    let parts = patch();
    assert_eq!(parts.len(), 2);
    assert!(parts[0].text.contains("+staged"));
    assert_eq!(parts[1].kind, "unstaged");
    assert!(parts[1].text.contains("+working"));
    repo.commit("second");
    let list = git::commits(root, 0, 3, None).unwrap();
    assert_eq!((list[0].added, list[0].removed), (1, 1));
    assert_eq!(list[1].author, "GitGrove");
    assert_eq!((list[1].added, list[1].removed), (1, 0));
    let committed = preview(
        root,
        DiffTarget::Commit {
            sha: list[0].sha.clone(),
        },
    )
    .unwrap();
    assert!(committed[0].text.contains("+staged"));
    assert!(!committed[0].text.contains("+working"));
    fs::remove_file(&file).unwrap();
    assert!(patch()[0].text.contains("deleted file"));
    assert!(preview(
        root,
        DiffTarget::File {
            path: "../other".into()
        }
    )
    .is_err());
    assert!(preview(
        root,
        DiffTarget::Commit {
            sha: "--all".into()
        }
    )
    .is_err());
}

#[test]
fn patch_bounds_large_text_and_handles_binary() {
    use crate::diff::{preview, DiffTarget};
    let repo = Repo::new();
    let root = &repo.main;
    fs::write(root.join("file.bin"), [0, 1, 2, 3]).unwrap();
    fs::write(root.join("big.txt"), "a\n".repeat(200_000)).unwrap();
    let patch = |name: &str| {
        preview(
            root,
            DiffTarget::File {
                path: name.to_string(),
            },
        )
        .unwrap()
    };
    let binary = patch("file.bin");
    assert!(!binary[0].text.contains('\0'));
    assert!(patch("big.txt")[0].truncated);
}

#[test]
fn current_checkout_history_and_nested_search_work_without_a_remote() {
    let repo = Repo::new();
    let path = &repo.main;
    assert!(git::commits(path, 0, 4, None).unwrap().is_empty());
    let nested = path.join("src").join("auth");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("login.ts"), "demo").unwrap();
    fs::write(path.join(".gitignore"), "skip-*\n").unwrap();
    fs::write(path.join("skip-login.ts"), "ignored").unwrap();
    assert_eq!(
        git::search_files(path, "LOGIN").unwrap(),
        ["src/auth/login.ts"]
    );
    assert!(git::status_porcelain(path)
        .unwrap()
        .changes
        .iter()
        .any(|e| e.path == "src/auth/login.ts"));
    git::run_in(path, &["add", "."]).unwrap();
    repo.commit("初始提交");
    let other = repo.root.join("feature");
    git::worktree_add(path, &other, "feature", true, None).unwrap();
    repo.commit("second");
    let head = git::commits(path, 0, 1, None).unwrap();
    assert_eq!(head[0].subject, "second");
    assert_eq!(
        git::commits(path, 1, 1, None).unwrap()[0].subject,
        "初始提交"
    );
    assert_eq!(
        git::commits(&other, 0, 3, None).unwrap()[0].subject,
        "初始提交"
    );
    let days = std::array::from_fn(|i| head[0].timestamp + (i as i64 - 13) * 86400);
    let counts = git::activity(path, days).unwrap();
    assert_eq!(counts.iter().sum::<u32>(), 2);
    assert_eq!(git::activity(&other, days).unwrap().iter().sum::<u32>(), 1);
    assert_eq!(
        git::commits(path, 0, 3, Some([days[13], days[14]]))
            .unwrap()
            .len(),
        counts[13] as usize
    );
    assert!(git::activity(path, [1; 15]).is_err());
    assert_eq!(
        git::search_files(&other, r"src\auth").unwrap(),
        ["src/auth/login.ts"]
    );
}
