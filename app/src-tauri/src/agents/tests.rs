#![cfg(windows)]
use super::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT_SCRATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gitgrove-agents-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn schema() -> Value {
    let mut schema = json!({"paths":{}, "components":{"schemas":{}}});
    for (path, field) in [
        ("/api/v1/workspaces", "root"),
        ("/api/v1/sessions", "workspace_id"),
    ] {
        schema["paths"][path] = json!({"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object", "properties":{field:{"type":"string"}}}}}}}});
    }
    schema["paths"]["/api/v1/sessions"]["get"] = json!({"parameters":[
        {"name":"workspace_id","in":"query","schema":{"type":"string"}}, {"name":"page_size","in":"query","schema":{"type":"integer"}},
        {"name":"busy","in":"query","schema":{"type":"boolean"}}, {"name":"include_archive","in":"query","schema":{"type":"boolean"}},
        {"name":"exclude_empty","in":"query","schema":{"type":"boolean"}}, {"name":"archived_only","in":"query","schema":{"type":"boolean"}}
    ]});
    schema
}

#[test]
fn paths_round_trip_without_shell_interpretation() {
    let scratch = Scratch::new();
    for name in [
        "ordinary",
        "with spaces",
        "中文目录",
        "with & ampersand",
        "with # hash",
    ] {
        let path = scratch.0.join(name);
        std::fs::create_dir(&path).unwrap();
        let target = target_directory(path.to_str().unwrap()).unwrap();
        let url = codex_url(&target);
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            vec![("path".into(), target.to_string_lossy())]
        );
        assert!(url.fragment().is_none());
        assert!(!target.to_string_lossy().starts_with(r"\\?\"));
    }
    assert!(target_directory("relative").is_err());
    assert!(target_directory(scratch.0.join("absent").to_str().unwrap()).is_err());
    let file = scratch.0.join("file");
    std::fs::write(&file, "a").unwrap();
    assert!(target_directory(file.to_str().unwrap()).is_err());
}

#[test]
fn discovery_only_accepts_loopback_and_real_instance_records() {
    let scratch = Scratch::new();
    let dir = scratch.0.join("server/instances");
    std::fs::create_dir_all(&dir).unwrap();
    for (idx, host) in [
        "127.0.0.1",
        "::1",
        "0.0.0.0",
        "192.168.0.4",
        "localhost",
        "127.0.0.1@example.org",
        "https://evil.test",
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(
            dir.join(format!("{idx}.json")),
            json!({"host":host,"port":50000+idx,"pid":123,"heartbeat_at":idx}).to_string(),
        )
        .unwrap();
    }
    std::fs::write(dir.join("invalid.json"), "broken").unwrap();
    std::fs::write(
        dir.join("pending.json.tmp"),
        json!({"host":"127.0.0.1","port":12,"pid":123}).to_string(),
    )
    .unwrap();
    let found = instances(&scratch.0).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].base_url().unwrap().as_str(), "http://[::1]:50001/");
}

#[test]
fn incompatible_request_schema_and_unsafe_ids_are_rejected() {
    let original = schema();
    check_schema(&original).unwrap();
    let mut incompatible = original.clone();
    incompatible["paths"]["/api/v1/workspaces"]["post"]["requestBody"]["content"]
        ["application/json"]["schema"]["required"] = json!(["root", "trust"]);
    assert!(check_schema(&incompatible).is_err());
    incompatible = original.clone();
    incompatible["paths"]["/api/v1/sessions"]["get"]["parameters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"secret_new_field","in":"query","required":true}));
    assert!(check_schema(&incompatible).is_err());
    let mut refs = original.clone();
    refs["components"]["schemas"]["Workspace"] = refs["paths"]["/api/v1/workspaces"]["post"]
        ["requestBody"]["content"]["application/json"]["schema"]
        .clone();
    refs["paths"]["/api/v1/workspaces"]["post"]["requestBody"]["content"]["application/json"]
        ["schema"] = json!({"$ref":"#/components/schemas/Workspace"});
    check_schema(&refs).unwrap();
    for id in [
        "",
        ".",
        "..",
        "../evil",
        "//evil.test",
        "a#token=oops",
        "a?prompt=hi",
    ] {
        assert!(safe_id(&json!({"id":id}), "id").is_err());
    }
}

#[derive(Clone)]
struct Request {
    method: String,
    target: String,
    body: Value,
    auth: Option<String>,
}
struct Mock {
    base: Url,
    requests: Arc<Mutex<Vec<Request>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Mock {
    async fn new(
        handler: impl Fn(&Request) -> (u16, String, Value) + Send + Sync + 'static,
    ) -> Self {
        Self::new_at("127.0.0.1", handler).await
    }
    async fn new_at(
        host: &str,
        handler: impl Fn(&Request) -> (u16, String, Value) + Send + Sync + 'static,
    ) -> Self {
        let listener = tokio::net::TcpListener::bind((host, 0)).await.unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0; 4096];
                loop {
                    let count = socket.read(&mut chunk).await.unwrap();
                    if count == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&chunk[..count]);
                    if let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&bytes[..end]);
                        let length = headers
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if bytes.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let mut first = headers.lines().next().unwrap().split_whitespace();
                let request = Request {
                    method: first.next().unwrap().into(),
                    target: first.next().unwrap().into(),
                    body: serde_json::from_slice(&bytes[end + 4..]).unwrap_or(Value::Null),
                    auth: headers.lines().find_map(|l| {
                        l.strip_prefix("authorization:")
                            .map(|s| s.trim().to_string())
                    }),
                };
                let (status, extra_headers, body) = handler(&request);
                captured.lock().unwrap().push(request);
                let body = body.to_string();
                let response = format!("HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}", body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        Self {
            base,
            requests,
            task,
        }
    }
    fn kimi(&self) -> Kimi {
        Kimi {
            http: Client::for_test_current_process(),
            base: self.base.clone(),
            token: "test-only-secret".into(),
            instance: self.instance(),
        }
    }
    fn instance(&self) -> Instance {
        Instance {
            host: self
                .base
                .host_str()
                .unwrap()
                .trim_matches(['[', ']'])
                .to_string(),
            port: self.base.port().unwrap(),
            pid: std::process::id(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64,
            heartbeat_at: 0,
        }
    }
    fn register(&self, home: &Path, index: u64) {
        let dir = home.join("server/instances");
        std::fs::create_dir_all(&dir).unwrap();
        let instance = self.instance();
        std::fs::write(dir.join(format!("{index}.json")), json!({"host":instance.host,"port":instance.port,"pid":instance.pid,"started_at":instance.started_at,"heartbeat_at":index}).to_string()).unwrap();
    }
}

fn success(data: Value) -> (u16, String, Value) {
    (200, String::new(), json!({"code":0,"data":data}))
}

#[tokio::test]
async fn reopens_workspace_and_session_without_duplicate_or_prompt() {
    let scratch = Scratch::new();
    let target = target_directory(scratch.0.to_str().unwrap()).unwrap();
    let root = target.clone();
    let created = Arc::new(Mutex::new(false));
    let flag = created.clone();
    let mock = Mock::new(move |request| {
        if request.target == "/api/v1/workspaces" {
            assert_eq!(request.body, json!({"root":root}));
            return success(json!({"id":"wd_project_0123456789ab","root":root}));
        }
        if request.target.starts_with("/api/v1/sessions?") {
            assert!(request
                .target
                .contains("workspace_id=wd_project_0123456789ab"));
            let items = if *flag.lock().unwrap() {
                json!([{"id":"session-1","workspace_id":"wd_project_0123456789ab"}])
            } else {
                json!([])
            };
            return success(json!({"items":items}));
        }
        assert_eq!(request.target, "/api/v1/sessions");
        assert_eq!(request.method, "POST");
        assert_eq!(
            request.body,
            json!({"workspace_id":"wd_project_0123456789ab"})
        );
        *flag.lock().unwrap() = true;
        success(json!({"id":"session-1","workspace_id":"wd_project_0123456789ab"}))
    })
    .await;
    for _ in 0..2 {
        let url = mock.kimi().session_url(&target).await.unwrap();
        assert_eq!(url.path(), "/sessions/session-1");
        assert_eq!(url.fragment(), Some("token=test-only-secret"));
        assert!(url.query().is_none());
    }
    let requests = mock.requests.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.method == "POST" && r.target == "/api/v1/sessions")
            .count(),
        1
    );
    assert!(requests
        .iter()
        .all(|r| r.auth.as_deref() == Some("Bearer test-only-secret")));
}

#[tokio::test]
async fn auth_failure_redirect_and_business_errors_do_not_leak_credentials() {
    for (status, extra, body) in [
        (401, String::new(), json!({"msg":"test-only-secret"})),
        (
            302,
            "Location: http://127.0.0.1:1/stolen\r\n".into(),
            json!({}),
        ),
        (
            200,
            "".into(),
            json!({"code":40101,"msg":"test-only-secret"}),
        ),
        (
            200,
            "".into(),
            json!({"code":50001,"data":{"id":"wrong"},"msg":"test-only-secret"}),
        ),
    ] {
        let mock = Mock::new(move |_| (status, extra.clone(), body.clone())).await;
        let error = mock
            .kimi()
            .request(Method::POST, "api/v1/workspaces", None)
            .await
            .unwrap_err();
        assert!(!error.contains("test-only-secret"));
        assert!(!error.contains("http"));
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn multiple_instances_skip_stale_or_incompatible_before_starting() {
    let scratch = Scratch::new();
    std::fs::write(scratch.0.join("server.token"), "test-only-secret").unwrap();
    let good = Mock::new(|r| match r.target.as_str() {
        "/api/v1/healthz" => success(json!({"ok":true})),
        "/api/v1/meta" => {
            success(json!({"server_version":"future-compatible","dangerous_bypass_auth":false}))
        }
        "/openapi.json" => (200, String::new(), schema()),
        _ => panic!("unexpected route"),
    })
    .await;
    let bad = Mock::new(|r| {
        if r.target == "/api/v1/healthz" {
            success(json!({"ok":true}))
        } else {
            (401, String::new(), json!({}))
        }
    })
    .await;
    good.register(&scratch.0, 1);
    bad.register(&scratch.0, 2);
    let selected = discover(&scratch.0, &Client::for_test_current_process())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(selected.base, good.base);
    assert_eq!(bad.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn unsafe_auth_configuration_is_not_reused() {
    let mock =
        Mock::new(|_| success(json!({"server_version":"1","dangerous_bypass_auth":true}))).await;
    assert!(mock.kimi().verify().await.unwrap_err().contains("默认鉴权"));
    assert_eq!(mock.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn impersonated_health_server_never_receives_fake_token() {
    let scratch = Scratch::new();
    std::fs::write(scratch.0.join("server.token"), "test-only-secret").unwrap();
    // An impostor would return successful health/meta bodies if queried.
    let mock = Mock::new(|_| {
        success(json!({"ok":true,"server_version":"0.40.1","dangerous_bypass_auth":false}))
    })
    .await;
    mock.register(&scratch.0, 1);
    let record = scratch.0.join("server/instances/1.json");
    let original: Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    for (field, invalid) in [
        ("started_at", 1u64),
        ("started_at", 0),
        ("pid", u32::MAX as u64),
    ] {
        let mut changed = original.clone();
        changed[field] = json!(invalid);
        std::fs::write(&record, changed.to_string()).unwrap();
        assert!(!matches!(
            discover(&scratch.0, &Client::for_test_current_process()).await,
            Ok(Some(_))
        ));
    }
    std::fs::write(&record, original.to_string()).unwrap();
    // Production policy rejects even a same-user listener with a non-Kimi image.
    assert!(discover(&scratch.0, &Client::new().unwrap()).await.is_err());
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn different_user_sid_and_unconfirmable_process_send_no_authorization() {
    let mock = Mock::new(|_| success(json!({}))).await;
    // A valid NULL SID (S-1-0-0) models a different expected OS identity. No test
    // account is created; the actual listener's TokenUser still comes from Win32.
    let other_user = Client::for_test_expected_user(vec![1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let error = other_user
        .json(
            &mock.instance(),
            mock.base.join("api/v1/meta").unwrap(),
            Method::GET,
            "test-only-secret",
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(error, UNVERIFIED_PEER);
    let mut inaccessible = mock.instance();
    inaccessible.pid = 4; // Windows System: access/identity cannot match this test peer.
    assert!(Client::for_test_current_process()
        .json(
            &inaccessible,
            mock.base.join("api/v1/meta").unwrap(),
            Method::GET,
            "test-only-secret",
            None
        )
        .await
        .is_err());
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn authenticated_ipv6_request_uses_the_verified_connection() {
    let mock = Mock::new_at("::1", |_| success(json!({"version":"test"}))).await;
    mock.kimi()
        .request(Method::GET, "api/v1/meta", None)
        .await
        .unwrap();
    assert_eq!(
        mock.requests.lock().unwrap()[0].auth.as_deref(),
        Some("Bearer test-only-secret")
    );
}

#[test]
#[ignore = "Subprocess fixture only: requires a test-owned port and scratch directory"]
fn peer_listener_child() {
    use std::io::{Read, Write};
    let directory = PathBuf::from(std::env::var("GITGROVE_PEER_TEST_DIR").unwrap());
    let port: u16 = std::env::var("GITGROVE_PEER_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    socket.set_reuse_address(true).unwrap();
    let address: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    socket.bind(&address.into()).unwrap();
    socket.listen(8).unwrap();
    let listener: std::net::TcpListener = socket.into();
    std::fs::write(directory.join("ready"), std::process::id().to_string()).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut bytes = [0u8; 8192];
    let length = stream.read(&mut bytes).unwrap();
    std::fs::write(directory.join("captured"), &bytes[..length]).unwrap();
    if length > 0 {
        let body = r#"{"code":0,"data":{"ok":true}}"#;
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

async fn wait_for_file(path: &Path) {
    for _ in 0..100 {
        if path.is_file() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("test helper did not become ready");
}

#[tokio::test]
async fn reconnect_to_same_port_with_a_new_owner_never_sends_authorization() {
    let scratch = Scratch::new();
    let mock = Mock::new(|_| success(json!({"ok":true}))).await;
    let kimi = mock.kimi();
    // First connection really authenticates with our own verified listener.
    kimi.request(Method::GET, "api/v1/meta", None)
        .await
        .unwrap();
    assert_eq!(mock.requests.lock().unwrap().len(), 1);
    let port = mock.base.port().unwrap();
    drop(mock);
    tokio::time::sleep(Duration::from_millis(50)).await;
    // A different process with the SAME image and OS user takes the old port.
    // Checking only the old PID's liveness would still pass (it is this test).
    let child = git::new_cmd(std::env::current_exe().unwrap().to_str().unwrap())
        .args([
            "--ignored",
            "--exact",
            "agents::tests::peer_listener_child",
            "--nocapture",
        ])
        .env("GITGROVE_PEER_TEST_DIR", &scratch.0)
        .env("GITGROVE_PEER_TEST_PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _owned = StartedServer(Some(child));
    wait_for_file(&scratch.0.join("ready")).await;
    let error = kimi
        .request(Method::GET, "api/v1/meta", None)
        .await
        .unwrap_err();
    assert_eq!(error, UNVERIFIED_PEER);
    wait_for_file(&scratch.0.join("captured")).await;
    assert!(std::fs::read(scratch.0.join("captured"))
        .unwrap()
        .is_empty());
    // A final browser-handoff validation also refuses the stale instance.
    assert!(kimi.http.verify_peer(&kimi.instance).await.is_err());
}

#[tokio::test]
async fn final_browser_peer_check_is_credential_free() {
    let mock = Mock::new(|_| panic!("handoff check must not send an HTTP request")).await;
    let kimi = mock.kimi();
    let checked = kimi.http.verify_peer(&kimi.instance).await.unwrap();
    drop(checked);
    tokio::task::yield_now().await;
    assert!(mock.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn backend_busy_guard_rejects_direct_reentry() {
    let _guard = OPEN_LOCK.lock().await;
    let result = open_in_agent("ignored".into(), Agent::Kimi).await;
    assert!(result
        .err()
        .unwrap()
        .contains(if cfg!(windows) { "等待" } else { "Windows" }));
}

#[test]
fn kimi_desktop_command_uses_workspace_flag_as_one_argument() {
    let exe = Path::new(r"C:\Program Files\Kimi Code\Kimi Code.exe");
    let home = Path::new(r"C:\Users\test\仓库 空格 & #");
    let command = kimi_desktop_command(exe, home);
    assert_eq!(command.get_program(), exe);
    assert_eq!(
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        [format!("--workspace={}", home.display())]
    );
}

#[test]
fn kimi_desktop_command_line_executable_extracts_only_the_exe() {
    // 注册表值的真实形状（Kimi Code Desktop 1.0.2）。
    assert_eq!(
        command_line_executable(r#""C:\Program Files\Kimi Code\Kimi Code.exe" "%1""#),
        Some(r"C:\Program Files\Kimi Code\Kimi Code.exe".to_string())
    );
    // 引号内空格保留；`%1` 参数绝不混入 exe 路径。
    assert_eq!(
        command_line_executable(r#""C:\My Apps\Kimi Code.exe" "%1""#),
        Some(r"C:\My Apps\Kimi Code.exe".to_string())
    );
    // 未加引号的命令行取首个空白前的片段。
    assert_eq!(
        command_line_executable(r"C:\Tools\Kimi.exe %1"),
        Some(r"C:\Tools\Kimi.exe".to_string())
    );
    // 残缺值不产生候选，由调用方走兜底安装路径。
    assert_eq!(command_line_executable(r#""unclosed"#), None);
    assert_eq!(command_line_executable(r#""""#), None);
    assert_eq!(command_line_executable("   "), None);
    assert_eq!(command_line_executable(""), None);
}

#[test]
fn kimi_desktop_candidates_cover_machine_and_user_installs() {
    let candidates = kimi_desktop_candidates();
    assert_eq!(
        candidates[0],
        PathBuf::from(r"C:\Program Files\Kimi Code\Kimi Code.exe")
    );
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        assert!(candidates.contains(
            &PathBuf::from(&local).join(r"Programs\Kimi Code\Kimi Code.exe")
        ));
    }
}

#[test]
fn antigravity_candidates_and_commands_cover_hub_and_ide_modes() {
    let candidates = antigravity_candidates(
        true,
        Some(PathBuf::from(r"C:\Users\u\AppData\Local")),
        Some(PathBuf::from(r"C:\Program Files")),
    );
    assert_eq!(
        candidates,
        [
            PathBuf::from(r"C:\Users\u\AppData\Local\Programs\antigravity\Antigravity.exe"),
            PathBuf::from(
                r"C:\Users\u\AppData\Local\Programs\Antigravity IDE\Antigravity IDE.exe"
            ),
            PathBuf::from(r"C:\Program Files\Antigravity\Antigravity.exe"),
            PathBuf::from(r"C:\Program Files\Antigravity IDE\Antigravity IDE.exe"),
        ]
    );
    assert!(antigravity_candidates(false, None, None).is_empty());

    let scratch = Scratch::new();
    let target = scratch.0.join("项目 & space %PATH%; $val");
    std::fs::create_dir_all(&target).unwrap();

    // Hub 2.0 形态：存在 resources/bin/language_server.exe，传 antigravity://open
    let hub_dir = scratch.0.join("hub");
    let hub_exe = hub_dir.join("Antigravity.exe");
    std::fs::create_dir_all(hub_dir.join("resources/bin")).unwrap();
    std::fs::write(&hub_exe, "").unwrap();
    assert!(!is_antigravity_hub_app(&hub_exe));
    std::fs::write(hub_dir.join("resources/bin/language_server.exe"), "").unwrap();
    assert!(is_antigravity_hub_app(&hub_exe));

    let hub_cmd = antigravity_command(&hub_exe, &target, true);
    assert_eq!(hub_cmd.get_program(), hub_exe.as_os_str());
    assert_eq!(
        hub_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["antigravity://open"]
    );
    assert!(hub_cmd
        .get_envs()
        .any(|(k, v)| k == "ELECTRON_RUN_AS_NODE" && v.is_none()));

    // Antigravity IDE 形态：直接把目录作为独立参数传递，不经过 shell
    let ide_cmd = antigravity_command(&hub_exe, &target, false);
    assert_eq!(
        ide_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        [target.to_string_lossy().into_owned()]
    );
}

#[test]
fn agy_candidates_order_default_install_path_and_cli_cache() {
    let candidates = agy_candidates(
        true,
        Some(PathBuf::from(r"C:\Users\u\AppData\Local")),
        PathBuf::from(r"C:\Users\u"),
        vec![PathBuf::from(r"C:\Tools\bin")],
    );
    assert_eq!(
        candidates,
        [
            PathBuf::from(r"C:\Users\u\AppData\Local\agy\bin\agy.exe"),
            PathBuf::from(r"C:\Tools\bin\agy.exe"),
            PathBuf::from(r"C:\Users\u\.gemini\antigravity-cli\bin\agy.exe"),
        ]
    );
}

#[test]
fn server_start_uses_individual_arguments_and_neutral_cwd() {
    let home = Path::new(r"C:\Users\test\Kimi 空格 & #");
    let exe = Path::new(r"C:\Programs\Kimi Code\kimi.exe");
    let command = server_command(exe, home, 49231);
    assert_eq!(command.get_program(), exe);
    assert_eq!(command.get_current_dir(), Some(home));
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["web", "--host", "127.0.0.1", "--port", "49231", "--no-open"]
    );
    assert!(command
        .get_envs()
        .any(|(key, value)| key == "KIMI_CODE_HOME" && value == Some(home.as_os_str())));
}

#[test]
fn dsh_detection_orders_global_cli_before_npx_fallback() {
    let candidates = dsh_candidates(
        true,
        Some(PathBuf::from(r"C:\Users\u\AppData\Roaming")),
        vec![
            PathBuf::from(r"C:\Program Files\nodejs"),
            PathBuf::from(r"C:\bin"),
        ],
    );
    assert_eq!(
        candidates[0],
        PathBuf::from(r"C:\Users\u\AppData\Roaming\npm\dsh.cmd")
    );
    assert_eq!(
        candidates[1],
        PathBuf::from(r"C:\Users\u\AppData\Roaming\npm\npx.cmd")
    );
    assert_eq!(
        candidates[2],
        PathBuf::from(r"C:\Program Files\nodejs\dsh.cmd")
    );
    assert_eq!(
        candidates[3],
        PathBuf::from(r"C:\Program Files\nodejs\npx.cmd")
    );
    assert_eq!(candidates[4], PathBuf::from(r"C:\bin\dsh.cmd"));
    assert_eq!(candidates[5], PathBuf::from(r"C:\bin\npx.cmd"));
    // macOS 形状（未实测）：仅按 PATH 探测 dsh / npx，同一函数在 Windows 上也可执行验证。
    let mac = dsh_candidates(false, None, vec![PathBuf::from("/usr/local/bin")]);
    assert_eq!(
        mac,
        [
            PathBuf::from("/usr/local/bin/dsh"),
            PathBuf::from("/usr/local/bin/npx"),
        ]
    );
}

#[test]
fn dsh_command_uses_explicit_port_and_neutral_cwd() {
    let home = git::home_dir();
    let cli = dsh_command(Path::new(r"C:\Users\u\AppData\Roaming\npm\dsh.cmd"), 41207);
    assert_eq!(
        cli.get_args().collect::<Vec<_>>(),
        ["web", "--host", "127.0.0.1", "--port", "41207", "--no-open"]
    );
    assert_eq!(cli.get_current_dir(), Some(home.as_path()));
    // npx 兜底必须带上包名；目录永不作为位置参数传递（会被 dsh 静默忽略）。
    let npx = dsh_command(Path::new(r"C:\Program Files\nodejs\npx.cmd"), 41208);
    assert_eq!(
        npx.get_args().collect::<Vec<_>>(),
        [
            "--yes",
            "@deepseek-ai/dsh",
            "web",
            "--host",
            "127.0.0.1",
            "--port",
            "41208",
            "--no-open"
        ]
    );
    assert_eq!(npx.get_current_dir(), Some(home.as_path()));
}

#[tokio::test]
async fn dsh_start_reports_ready_only_after_tcp_port_serves() {
    let scratch = Scratch::new();
    let stub = scratch.0.join("dsh.cmd");
    // %5 即 start_dsh 传给 dsh 的端口参数（web --host 127.0.0.1 --port %5
    // --no-open 的第 5 个参数）：桩进程用它在回环上监听，验证端口真实透传
    // 且就绪判定只认 TCP 连接成功。
    std::fs::write(
        &stub,
        "@echo off\r\npowershell -NoProfile -NonInteractive -Command \"$l=\
         [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback,%5);\
         $l.Start();Start-Sleep -Seconds 10;$l.Stop()\"\r\n",
    )
    .unwrap();
    // URL 捕获窗口测试用 1s：静默桩不打印 URL，就绪后到窗口即回退裸地址。
    let (port, owned, url) = start_dsh(&stub, Duration::from_secs(30), Duration::from_secs(1))
        .await
        .unwrap();
    tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    // 静默桩不打印任何 URL：就绪路径必须在捕获窗口结束时回退裸地址。
    assert_eq!(url, None);
    drop(owned);
}

#[tokio::test]
async fn dsh_start_fails_fast_when_process_exits_without_serving() {
    let scratch = Scratch::new();
    let stub = scratch.0.join("dsh.cmd");
    std::fs::write(&stub, "@echo off\r\nexit /b 3\r\n").unwrap();
    let error = match start_dsh(&stub, Duration::from_secs(30), Duration::from_secs(1)).await {
        Ok(_) => panic!("an exiting stub must never be reported ready"),
        Err(error) => error,
    };
    assert!(error.contains("退出"));
}

#[tokio::test]
async fn start_dsh_captures_authenticated_url_from_stdout() {
    let scratch = Scratch::new();
    let stub = scratch.0.join("dsh.cmd");
    // %5 即 start_dsh 传给 dsh 的端口参数。桩按 dsh 真实输出格式（
    // packages/bundle/web-app/src/index.ts：`dsh web: <url> (LAN: <url>)`）
    // 先打印再监听，验证 stdout 捕获贯通 cmd 桩，且选中回环地址而非同行的
    // LAN 地址（#71：裸地址必被认证栅栏挡下，必须开 dsh 自己打印的 URL）。
    std::fs::write(
        &stub,
        "@echo off\r\n\
         echo dsh web: http://127.0.0.1:%5/?token=stub-token (LAN: http://192.0.2.10:%5/?token=stub-token)\r\n\
         powershell -NoProfile -NonInteractive -Command \"$l=\
         [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback,%5);\
         $l.Start();Start-Sleep -Seconds 10;$l.Stop()\"\r\n",
    )
    .unwrap();
    let (port, owned, url) = start_dsh(&stub, Duration::from_secs(30), Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(
        url.as_deref(),
        Some(format!("http://127.0.0.1:{port}/?token=stub-token").as_str())
    );
    drop(owned);
}

#[test]
fn dsh_output_url_extraction_matches_only_this_instance() {
    // 真实输出形状：`dsh web: <loopback URL> (LAN: <LAN URL>)`，取回环候选。
    assert_eq!(
        pick_dsh_url(
            &[ "dsh web: http://127.0.0.1:41207/?token=abc (LAN: http://192.0.2.10:41207/?token=abc)".to_string()],
            41207
        ),
        Some("http://127.0.0.1:41207/?token=abc".to_string())
    );
    // 无关链接（文档地址）出现在前面也不误开：仍选端口匹配的本实例行。
    let noisy = [
        "warning: docs moved to https://example.com/guide, see the release notes.".to_string(),
        "dsh web: http://127.0.0.1:41207/?token=abc".to_string(),
    ];
    assert_eq!(
        pick_dsh_url(&noisy, 41207),
        Some("http://127.0.0.1:41207/?token=abc".to_string())
    );
    assert_eq!(pick_dsh_url(&noisy, 41208), None);
    // 端口匹配但只有 LAN 地址：仍指向本实例，可采纳。
    assert_eq!(
        pick_dsh_url(
            &["dsh web (LAN: http://192.0.2.10:41207/?token=abc)".to_string()],
            41207
        ),
        Some("http://192.0.2.10:41207/?token=abc".to_string())
    );
    // 宽松边界：引号包裹、结尾标点、行首缩进。
    assert_eq!(
        pick_dsh_url(
            &[r#"  see "http://127.0.0.1:41207/?token=abc." for details"#.to_string()],
            41207
        ),
        Some("http://127.0.0.1:41207/?token=abc".to_string())
    );
    // 非 URL 片段与空输入不产生候选。
    assert_eq!(
        pick_dsh_url(&["http".to_string(), "https-not-a-url".to_string()], 41207),
        None
    );
    assert_eq!(pick_dsh_url(&[], 41207), None);
}

#[test]
fn dsh_reuse_candidates_put_default_port_before_history() {
    let scratch = Scratch::new();
    let record = scratch.0.join("ports.json");
    dsh_record_port(&record, 54964, 0);
    dsh_record_port(&record, 60001, 0);
    // 默认端口在前：用户手动实例的浏览器会话通常已有认证 cookie，必须优先
    // 复用，不能被 token 已不可得的遗留记录遮蔽（#71：:3080 在手却打开
    // 54964 遗留实例的认证页）。历史记录本身最近优先。
    assert_eq!(
        dsh_reuse_candidates(&dsh_read_entries(&record)),
        vec![3080, 60001, 54964]
    );
    // 历史记录里出现默认端口时去重。
    dsh_record_port(&record, 3080, 0);
    assert_eq!(
        dsh_reuse_candidates(&dsh_read_entries(&record)),
        vec![3080, 60001, 54964]
    );
    // 记录损坏时至少仍有默认端口。
    std::fs::write(&record, "not-json").unwrap();
    assert_eq!(
        dsh_reuse_candidates(&dsh_read_entries(&record)),
        vec![3080]
    );
}

#[tokio::test]
async fn dsh_first_live_port_finds_a_listener_on_the_default_port() {
    // #71 真实场景回归：默认端口上已有监听（用户手动 dsh web）时，TCP 探测
    // 必须命中。本机空闲则自建 listener 占住 3080；已被占（如开发机上正在
    // 运行的真实 dsh web）则直接探测现役监听。
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", DSH_DEFAULT_PORT)).await {
        Ok(listener) => Some(listener),
        Err(_) => None,
    };
    assert_eq!(
        dsh_first_live_port(vec![DSH_DEFAULT_PORT]).await,
        Some(DSH_DEFAULT_PORT),
        "a live listener on the default port must be probed hit"
    );
    drop(listener);
}

#[test]
fn dsh_port_record_keeps_recent_dedupes_and_survives_corruption() {
    let scratch = Scratch::new();
    let record = scratch.0.join("ports.json");
    let ports = |record: &Path| {
        dsh_read_entries(record)
            .iter()
            .map(|entry| entry.port)
            .collect::<Vec<u16>>()
    };
    for port in [
        50001u16, 50002, 50003, 50004, 50005, 50006, 50007, 50008, 50009,
    ] {
        dsh_record_port(&record, port, 0);
    }
    // 最近优先、最多保留 8 条：最早的 50001 被挤出。
    assert_eq!(
        ports(&record),
        vec![50009, 50008, 50007, 50006, 50005, 50004, 50003, 50002]
    );
    // 重复记录提到最前而不是产生重复项，并连同监听进程 PID 一起更新。
    dsh_record_port(&record, 50004, 4242);
    assert_eq!(
        dsh_read_entries(&record)[0],
        DshRecordEntry {
            port: 50004,
            pid: 4242,
            opened: false
        }
    );
    assert_eq!(ports(&record)[1..].iter().filter(|p| **p == 50004).count(), 0);
    // 认证链接交付后落盘 opened：重启（重新读文件）仍然有效，之后同一端口上起
    // 新实例时随新记录重置（新实例没有浏览器 cookie）。
    dsh_mark_opened(&record, 50004);
    assert!(dsh_read_entries(&record)[0].opened);
    assert!(std::fs::read_to_string(&record).unwrap().contains("opened"));
    dsh_record_port(&record, 50004, 777);
    assert!(!dsh_read_entries(&record)[0].opened);
    // 记录里没有的端口：标记不新建条目，只当次调用无效果。
    dsh_mark_opened(&record, 50099);
    assert!(ports(&record).iter().all(|port| *port != 50099));
    // 端口 0 不合法，读取时过滤。
    std::fs::write(&record, serde_json::to_string(&[0u16, 50001]).unwrap()).unwrap();
    assert_eq!(ports(&record), vec![50001]);
    // v1.2.6 及更早的记录只有端口：读成 pid=0 / opened=false（清理时身份核对更保守）。
    std::fs::write(&record, serde_json::to_string(&[54964u16, 60001]).unwrap()).unwrap();
    assert_eq!(
        dsh_read_entries(&record),
        vec![
            DshRecordEntry {
                port: 54964,
                pid: 0,
                opened: false
            },
            DshRecordEntry {
                port: 60001,
                pid: 0,
                opened: false
            }
        ]
    );
    // 只带 port/pid 的中间格式（无 opened）：读成 false，不视为已交付链接。
    std::fs::write(&record, r#"[{"port":50002,"pid":7}]"#).unwrap();
    assert_eq!(
        dsh_read_entries(&record),
        vec![DshRecordEntry {
            port: 50002,
            pid: 7,
            opened: false
        }]
    );
    // 损坏文件自愈为空列表。
    std::fs::write(&record, "not-json").unwrap();
    assert!(dsh_read_entries(&record).is_empty());
}

#[tokio::test]
async fn dsh_first_live_port_skips_dead_and_honors_candidate_order() {
    // 存活端口真实监听；死端口先绑定再释放（回环拒连立即返回）。
    let live_first = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let dead_port = live_first.local_addr().unwrap().port();
    let live_second = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let live_port = live_second.local_addr().unwrap().port();
    drop(live_first);
    assert_eq!(
        dsh_first_live_port(vec![dead_port, live_port]).await,
        Some(live_port)
    );
    assert_eq!(
        dsh_first_live_port(vec![live_port, dead_port]).await,
        Some(live_port)
    );
    assert_eq!(dsh_first_live_port(vec![dead_port]).await, None);
}

#[test]
fn dsh_health_of_status_line_separates_auth_gate_from_usable() {
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 200 OK"),
        DshHealth::Serving
    );
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 302 Found"),
        DshHealth::Serving
    );
    // 无 cookie 的认证栅栏：dsh 存活，但本应用没有可用 token 与 cookie（#84 的目标实例）。
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 401 Unauthorized"),
        DshHealth::AuthGate
    );
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 403 Forbidden"),
        DshHealth::AuthGate
    );
    // 其它状态码与非法状态行都算异常实例，绝不当作可用。
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 500 Internal Server Error"),
        DshHealth::Broken
    );
    assert_eq!(
        dsh_health_of_status_line("HTTP/1.1 404 Not Found"),
        DshHealth::Broken
    );
    assert_eq!(dsh_health_of_status_line("HTTP/1.1"), DshHealth::Broken);
    assert_eq!(dsh_health_of_status_line("HTTP/1.1 abc OK"), DshHealth::Broken);
    assert_eq!(dsh_health_of_status_line("not-http"), DshHealth::Broken);
}

#[tokio::test]
async fn dsh_health_probe_reads_only_the_status_line_of_a_real_socket() {
    async fn serve(response: Option<&'static str>) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 1024];
                let _ = socket.read(&mut request).await;
                if let Some(response) = response {
                    let _ = socket.write_all(response.as_bytes()).await;
                }
                let _ = socket.shutdown().await;
            }
        });
        port
    }

    let gate = serve(Some("HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n")).await;
    assert_eq!(dsh_health(gate).await, DshHealth::AuthGate);
    let serving = serve(Some("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")).await;
    assert_eq!(dsh_health(serving).await, DshHealth::Serving);
    // 接受连接却不回任何字节：异常实例，超时后必须判为不可用。
    let mute = serve(None).await;
    assert_eq!(dsh_health(mute).await, DshHealth::Broken);
    // 端口无监听：只删记录，不涉及进程。
    let dead = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let dead_port = dead.local_addr().unwrap().port();
    drop(dead);
    assert_eq!(dsh_health(dead_port).await, DshHealth::Dead);
}

#[test]
fn dsh_cleanup_decision_only_touches_verified_own_listeners() {
    let own = DshRecordEntry {
        port: 54964,
        pid: 4242,
        opened: false,
    };
    let legacy = DshRecordEntry {
        port: 54964,
        pid: 0,
        opened: false,
    };
    // 记录过 + 占用者核对为本用户的 node 进程 + 健康检查失败（认证栅栏 / 异常）
    // → 清理。v1.2.6 的遗留记录只留端口（pid=0），核对的是当前占用者。
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::AuthGate, Some(4242)),
        DshCleanup::Kill(4242)
    );
    assert_eq!(
        dsh_cleanup_decision(legacy, DshHealth::AuthGate, Some(4242)),
        DshCleanup::Kill(4242)
    );
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::Broken, Some(4242)),
        DshCleanup::Kill(4242)
    );
    // 端口换了主人（记录里的实例已退出）→ 不是本应用起的进程，只删记录。
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::AuthGate, Some(777)),
        DshCleanup::Forget
    );
    // 占用者核对不出来（别的用户 / 非 node / 权限不足）→ 只删记录，绝不动进程。
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::AuthGate, None),
        DshCleanup::Forget
    );
    // 端口已无监听 → 只删记录。
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::Dead, None),
        DshCleanup::Forget
    );
    // 健康应答的实例（用户手动 dsh web 或本应用起的可用实例）→ 保留，不动进程。
    assert_eq!(
        dsh_cleanup_decision(own, DshHealth::Serving, Some(4242)),
        DshCleanup::Keep
    );
    assert_eq!(
        dsh_cleanup_decision(legacy, DshHealth::Serving, Some(4242)),
        DshCleanup::Keep
    );
}

#[test]
fn loopback_listener_and_same_user_image_resolve_the_test_process() {
    // 端口占用者与进程身份核对走 GetExtendedTcpTable + OpenProcess：用本测试
    // 进程当样本，确认这两条链路真的能解析出结果——否则清理会永远因「核对不
    // 出来」而静默失效，而所有负向断言仍会通过。
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(
        transport::loopback_listener(port).unwrap(),
        Some(std::process::id())
    );
    let image = transport::same_user_image_name(std::process::id())
        .unwrap()
        .expect("the test process belongs to the current user");
    assert_eq!(
        Path::new(&image).file_name().unwrap().to_string_lossy(),
        std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
    );
    // 本测试进程不是 node.exe：端口即使被占也不认作 DSH 实例，绝不清理。
    assert_eq!(dsh_listener_pid(port), None);
    // 没有监听者的端口没有占用者。
    let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let free_port = free.local_addr().unwrap().port();
    drop(free);
    assert_eq!(transport::loopback_listener(free_port).unwrap(), None);
}

#[tokio::test]
async fn dsh_listener_pid_accepts_a_same_user_node_listener_only() {
    // 正向路径：dsh 的运行体是 node.exe，本测试直接起一个同样的 node 监听
    // （401 认证栅栏应答），验证端口占用者能解析出 PID、健康检查判为认证栅栏。
    // 没有 node 的环境（CI 装了 Node 24）跳过正向断言。
    let Some(node) = node_executable() else { return };
    let (mut child, port) = spawn_node_auth_gate(&node);
    let pid = child.id();
    let listening = wait_until_listening(port).await;
    let resolved = if listening {
        dsh_listener_pid(port)
    } else {
        None
    };
    let health = if listening {
        dsh_health(port).await
    } else {
        DshHealth::Dead
    };
    // 先收尸再断言：断言失败也不留下 node 进程。
    let _ = child.kill();
    let _ = child.wait();
    assert!(listening, "the node stub must start listening");
    assert_eq!(resolved, Some(pid));
    assert_eq!(health, DshHealth::AuthGate);
}

#[tokio::test]
async fn dsh_cleanup_kills_the_recorded_unusable_instance_and_spares_others() {
    let Some(node) = node_executable() else { return };
    let scratch = Scratch::new();
    let record = scratch.0.join("ports.json");
    // 本应用记录过的实例（同机 node + 401 认证栅栏）→ 健康检查失败，必须清掉。
    let (mut recorded, recorded_port) = spawn_node_auth_gate(&node);
    // 与记录无关的实例（用户自己起的 dsh 就是这种形状）→ 绝不能碰。
    let (mut bystander, bystander_port) = spawn_node_auth_gate(&node);
    assert!(wait_until_listening(recorded_port).await);
    assert!(wait_until_listening(bystander_port).await);
    let recorded_pid = dsh_listener_pid(recorded_port).expect("node listener resolves to a pid");
    assert_eq!(recorded_pid, recorded.id());
    dsh_record_port(&record, recorded_port, recorded_pid);

    let kept = dsh_cleanup(&record, &dsh_read_entries(&record)).await;

    let recorded_killed = wait_until_exited(&mut recorded).await;
    let bystander_alive = bystander.try_wait().unwrap().is_none();
    let _ = bystander.kill();
    let _ = bystander.wait();
    if !recorded_killed {
        let _ = recorded.kill();
        let _ = recorded.wait();
    }
    assert!(kept.is_empty(), "the unusable recorded instance must be dropped");
    assert!(dsh_read_entries(&record).is_empty());
    assert!(recorded_killed, "the recorded instance must be killed");
    assert!(
        bystander_alive,
        "an instance that is not in the record must never be touched"
    );
}

#[tokio::test]
async fn dsh_cleanup_spares_an_instance_whose_link_was_delivered() {
    let Some(node) = node_executable() else { return };
    let scratch = Scratch::new();
    let record = scratch.0.join("ports.json");
    let (mut child, port) = spawn_node_auth_gate(&node);
    assert!(wait_until_listening(port).await);
    let pid = dsh_listener_pid(port).expect("node listener resolves to a pid");
    dsh_record_port(&record, port, pid);
    // 认证链接已交付浏览器（落盘标记）：浏览器持有 cookie，401 探测不代表不可用。
    dsh_mark_opened(&record, port);
    // 重启路径：从磁盘重新读出的记录必须带着 opened，否则应用重启后仍会误杀它。
    assert_eq!(
        dsh_read_entries(&record),
        vec![DshRecordEntry {
            port,
            pid,
            opened: true
        }]
    );

    let kept = dsh_cleanup(&record, &dsh_read_entries(&record)).await;

    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(
        kept,
        vec![DshRecordEntry {
            port,
            pid,
            opened: true
        }]
    );
    assert!(
        alive,
        "an instance whose authenticated link was delivered must never be killed, across restarts too"
    );
}

// 真实 node（CI 装了 Node 24）：用 dsh 同样的运行体与认证栅栏应答做端到端验证。
fn node_executable() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("node.exe"))
            .find(|candidate| candidate.is_file())
    })
}

fn spawn_node_auth_gate(node: &Path) -> (Child, u16) {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    drop(socket);
    let script = format!(
        "require('http').createServer((req,res)=>{{res.writeHead(401);res.end()}}).listen({port},'127.0.0.1')"
    );
    let child = git::new_cmd(&node.to_string_lossy())
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    (child, port)
}

async fn wait_until_listening(port: u16) -> bool {
    for _ in 0..200 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

async fn wait_until_exited(child: &mut Child) -> bool {
    for _ in 0..100 {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn dsh_cleanup_forgets_dead_and_foreign_ports_without_killing() {
    let scratch = Scratch::new();
    let record = scratch.0.join("ports.json");
    // 死端口：以前起过、现在没人监听 → 只删记录。
    let dead = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let dead_port = dead.local_addr().unwrap().port();
    drop(dead);
    // 被别的进程占用（本测试进程，不是 node.exe）：身份核对不通过 → 绝不按 PID 清理。
    let foreign = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let foreign_port = foreign.local_addr().unwrap().port();
    dsh_record_port(&record, dead_port, 0);
    dsh_record_port(&record, foreign_port, 0);
    // 用户手动 dsh web 的默认端口：探测与清理都跳过，永远留在记录里。
    dsh_record_port(&record, DSH_DEFAULT_PORT, 0);

    let kept = dsh_cleanup(&record, &dsh_read_entries(&record)).await;

    assert_eq!(
        kept,
        vec![DshRecordEntry {
            port: DSH_DEFAULT_PORT,
            pid: 0,
            opened: false
        }]
    );
    assert_eq!(dsh_read_entries(&record), kept);
    // 清理没有杀任何进程：被占用的端口仍在监听。
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", foreign_port))
            .await
            .is_ok()
    );
    drop(foreign);
}

#[tokio::test]
async fn started_server_skips_tree_cleanup_for_already_exited_child() {
    // 早退路径：子进程已退出时 PID 可能被 OS 复用，绝不允许按 PID taskkill
    // （guard 必须为 false）；对照组：存活子进程允许清树（超时路径依赖它）。
    let scratch = Scratch::new();
    let stub = scratch.0.join("dsh.cmd");
    std::fs::write(&stub, "@echo off\r\nexit /b 0\r\n").unwrap();
    let mut exited = git::new_cmd(&stub.to_string_lossy())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if exited.try_wait().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        exited.try_wait().unwrap().is_some(),
        "stub must have exited"
    );
    assert!(!StartedServer::tree_cleanup_allowed(&mut exited));
    let _ = exited.kill();
    let _ = exited.wait();

    let mut live = git::new_cmd("cmd")
        .args(["/C", "ping", "-n", "2", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    assert!(StartedServer::tree_cleanup_allowed(&mut live));
    let _ = live.kill();
    let _ = live.wait();
}

#[tokio::test]
async fn started_server_drop_kills_the_whole_server_process_tree() {
    // 运行中 server 的 Drop 必须连 powershell 这类孙进程一起清掉（r1 P2）：
    // 桩 cmd 等待 powershell 子进程监听端口，drop 后端口必须变为不可达。
    let scratch = Scratch::new();
    let stub = scratch.0.join("dsh.cmd");
    std::fs::write(
        &stub,
        "@echo off\r\npowershell -NoProfile -NonInteractive -Command \"$l=\
         [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback,%5);\
         $l.Start();Start-Sleep -Seconds 30;$l.Stop()\"\r\n",
    )
    .unwrap();
    let (port, owned, _url) = start_dsh(&stub, Duration::from_secs(30), Duration::from_secs(1))
        .await
        .unwrap();
    tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    drop(owned);
    for _ in 0..20 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    panic!("the whole server process tree must die with StartedServer");
}

#[tokio::test]
#[ignore = "Windows GUI acceptance: opens an external app, requires explicit target and tool"]
async fn desktop_open() {
    let path = std::env::var("GITGROVE_AGENT_TARGET")
        .expect("set GITGROVE_AGENT_TARGET to an existing absolute directory");
    let agent = match std::env::var("GITGROVE_AGENT_TOOL").as_deref() {
        Ok("antigravity") => Agent::Antigravity,
        Ok("agy") => Agent::Agy,
        Ok("codex") => Agent::Codex,
        Ok("kimi") => Agent::Kimi,
        Ok("kimidesktop") => Agent::KimiDesktop,
        Ok("dsh") => Agent::Dsh,
        _ => panic!(
            "set GITGROVE_AGENT_TOOL=antigravity, agy, codex, kimi, kimidesktop or dsh"
        ),
    };
    let receipt = open_in_agent(path, agent).await.unwrap();
    println!("{}", receipt.message);
}

#[tokio::test]
#[ignore = "Starts a real Kimi service in an explicit isolated home; kills only the process started here"]
async fn isolated_cold_start() {
    let home = PathBuf::from(
        std::env::var("GITGROVE_TEST_KIMI_HOME").expect("set an isolated absolute Kimi home"),
    );
    assert!(home.is_absolute());
    assert!(
        instances(&home).unwrap().is_empty(),
        "test needs an isolated home with no instances"
    );
    let target = target_directory(&std::env::var("GITGROVE_AGENT_TARGET").unwrap()).unwrap();
    let (kimi, owned) = connect_kimi(&home).await.unwrap();
    assert!(owned.is_some());
    let first = kimi.session_url(&target).await.unwrap();
    let second = kimi.session_url(&target).await.unwrap();
    assert_eq!(first.path(), second.path());
    let handoff = kimi.http.verify_peer(&kimi.instance).await.unwrap();
    drop(handoff);
    println!(
        "verified port={} path={} (credential omitted)",
        kimi.base.port().unwrap(),
        first.path()
    );
    drop(owned);
}

#[tokio::test]
#[ignore = "Read-only compatibility probe: sends only a fixed fake token, never reads server.token"]
async fn existing_kimi_instances_accept_verified_socket_and_reject_fake_token() {
    let client = Client::new().unwrap();
    let records = instances(&kimi_home().unwrap()).unwrap();
    assert!(
        !records.is_empty(),
        "requires an already running Kimi Web instance"
    );
    for instance in records {
        let url = instance.base_url().unwrap().join("api/v1/meta").unwrap();
        let (status, _) = client
            .json(
                &instance,
                url,
                Method::GET,
                "gitgrove-peer-probe-not-a-real-token",
                None,
            )
            .await
            .unwrap();
        assert_eq!(status, 401);
        println!(
            "verified pid={} port={} fake-token status=401",
            instance.pid, instance.port
        );
    }
}
