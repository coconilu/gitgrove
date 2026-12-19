use super::*;
use std::{cell::RefCell, time::Duration};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

// 读取真实发布清单，在临时目录模拟中断。只验签，不运行安装器。
#[tokio::test]
#[ignore = "手动验收：需要访问 GitHub Releases"]
async fn live_release_resumes_and_verifies() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let updater = &config["plugins"]["updater"];
    let key = updater["pubkey"].as_str().unwrap();
    let policy = Policy::new().unwrap();
    let release: tauri_plugin_updater::RemoteRelease = policy
        .client
        .get(updater["endpoints"][0].as_str().unwrap())
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let target = if cfg!(target_os = "macos") {
        "darwin-aarch64"
    } else {
        "windows-x86_64"
    };
    let package = Package {
        version: release.version.to_string(),
        url: release.download_url(target).unwrap().to_string(),
        signature: release.signature(target).unwrap().clone(),
    };
    let dir = tempfile::tempdir().unwrap();
    let mut res = policy
        .client
        .get(&package.url)
        .timeout(policy.timeout)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let total = res.content_length().unwrap();
    let etag = res
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let prefix = res.chunk().await.unwrap().unwrap();
    drop(res);
    let offset = prefix.len() as u64;
    assert!(offset > 0 && offset < total);
    fs::write(dir.path().join("installer.part"), prefix)
        .await
        .unwrap();
    fs::write(
        dir.path().join("installer.json"),
        serde_json::json!({"package":package, "total":total, "etag":etag}).to_string(),
    )
    .await
    .unwrap();
    println!("v{} 恢复下载 {offset}/{total}", package.version);
    let events = RefCell::new(Vec::new());
    run_update(
        &package,
        key,
        dir.path(),
        &policy,
        |event| {
            println!("{event:?}");
            events.borrow_mut().push(event);
        },
        |bytes| {
            assert_eq!(bytes.len() as u64, total);
            Ok(())
        },
    )
    .await
    .unwrap();
    assert!(events.borrow().iter().any(|e| matches!(e, UpdateEvent::Progress { downloaded, resumed:true, .. } if *downloaded == total)));
}

// minisign-verify 0.2.5 的 verify_prehashed 公开测试向量，签名对应 b"test"。
fn test_key() -> String {
    STANDARD.encode("untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3")
}

fn test_signature() -> String {
    STANDARD.encode(concat!(
        "untrusted comment: signature from minisign secret key\n",
        "RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/",
        "z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n",
        "trusted comment: timestamp:1556193335\tfile:test\n",
        "y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg=="
    ))
}

fn test_policy() -> Policy {
    Policy {
        client: reqwest::Client::builder().no_proxy().build().unwrap(),
        timeout: Duration::from_secs(3),
        backoff: Duration::ZERO,
    }
}

const DROP: &str = "200 OK\r\nContent-Length: 4\r\nETag: \"one\"\r\n\r\nte";
const REST: &str = "206 Partial Content\r\nContent-Length: 2\r\nContent-Range: bytes 2-3/4\r\nETag: \"one\"\r\n\r\nst";
const FULL: &str = "200 OK\r\nContent-Length: 4\r\n\r\ntest";
const BUSY: &str = "503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";

// 用真实 HTTP 客户端读取不完整响应，验证网络错误也能保留已写入的字节。
async fn serve(replies: &[&'static str]) -> (Package, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let package = Package {
        url: format!("http://{}/setup.exe", listener.local_addr().unwrap()),
        version: "1.0.1".into(),
        signature: test_signature(),
    };
    let replies = replies.to_vec();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut data = Vec::new();
            while !data.ends_with(b"\r\n\r\n") {
                let mut buf = [0; 1024];
                let n = socket.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                data.extend_from_slice(&buf[..n]);
            }
            requests.push(String::from_utf8(data).unwrap().to_lowercase());
            let stall = reply == "stall";
            let content = if stall { DROP } else { reply };
            socket
                .write_all(format!("HTTP/1.1 {content}").as_bytes())
                .await
                .unwrap();
            if stall {
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    drop(socket);
                });
            }
        }
        requests
    });
    (package, task)
}

async fn verify_download(package: &Package, dir: &Path, policy: &Policy) -> Vec<UpdateEvent> {
    let events = RefCell::new(Vec::new());
    let installed = std::cell::Cell::new(false);
    run_update(
        package,
        &test_key(),
        dir,
        policy,
        |e| events.borrow_mut().push(e),
        |bytes| {
            assert_eq!(bytes, b"test");
            installed.set(true);
            Ok(())
        },
    )
    .await
    .unwrap();
    assert!(installed.get());
    assert!(!dir.join("installer.part").exists());
    assert!(!dir.join("installer.json").exists());
    let events = events.into_inner();
    assert!(matches!(
        events.as_slice(),
        [.., UpdateEvent::Verifying, UpdateEvent::Installing]
    ));
    events
}

#[tokio::test]
async fn interrupted_stream_is_flushed_resumed_and_verified() {
    let (package, server) = serve(&[DROP, REST]).await;
    let dir = tempfile::tempdir().unwrap();
    let events = verify_download(&package, dir.path(), &test_policy()).await;
    let requests = server.await.unwrap();
    assert!(!requests[0].contains("range:"));
    assert!(requests[1].contains("range: bytes=2-\r\n"));
    assert!(requests[1].contains("if-range: \"one\""));
    assert!(events.iter().any(|e| matches!(
        e,
        UpdateEvent::Retrying {
            retry: 1,
            max_retries: 3,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        UpdateEvent::Progress {
            downloaded: 4,
            total: Some(4),
            resumed: true
        }
    )));
}

#[tokio::test]
async fn body_timeout_uses_360_seconds_in_production_and_resumes_in_test() {
    let defaults = Policy::new().unwrap();
    assert_eq!(defaults.timeout, Duration::from_secs(360));
    assert_eq!(defaults.backoff, Duration::from_secs(2));
    let (package, server) = serve(&["stall", REST]).await;
    let dir = tempfile::tempdir().unwrap();
    let mut policy = test_policy();
    policy.timeout = Duration::from_millis(500);
    let events = verify_download(&package, dir.path(), &policy).await;
    assert!(server.await.unwrap()[1].contains("range: bytes=2-"));
    assert!(events
        .iter()
        .any(|e| matches!(e, UpdateEvent::Retrying { reason, .. } if reason.contains("超时"))));
}

#[tokio::test]
async fn exhausted_retries_keep_cache_for_a_new_session() {
    let (package, server) = serve(&[DROP, BUSY, BUSY, BUSY, REST]).await;
    let dir = tempfile::tempdir().unwrap();
    let retries = RefCell::new(Vec::new());
    let error = run_update(
        &package,
        &test_key(),
        dir.path(),
        &test_policy(),
        |e| {
            if let UpdateEvent::Retrying { retry, .. } = e {
                retries.borrow_mut().push(retry);
            }
        },
        |_| panic!("不完整的安装包不能安装"),
    )
    .await
    .unwrap_err();
    assert!(
        error.contains("503") && error.contains("3 次") && error.contains("进度已保留"),
        "{error}"
    );
    assert_eq!(retries.into_inner(), vec![1, 2, 3]);
    assert_eq!(
        fs::read(dir.path().join("installer.part")).await.unwrap(),
        b"te"
    );
    verify_download(&package, dir.path(), &test_policy()).await;
    assert!(server.await.unwrap()[4].contains("range: bytes=2-"));
}

#[tokio::test]
async fn retries_rate_limit_and_request_timeout_but_honors_long_retry_after() {
    let (package, server) = serve(&[
        "429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 0\r\n\r\n",
        "408 Request Timeout\r\nContent-Length: 0\r\n\r\n",
        FULL,
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let events = verify_download(&package, dir.path(), &test_policy()).await;
    assert_eq!(server.await.unwrap().len(), 3);
    assert!(events.iter().any(
        |e| matches!(e, UpdateEvent::Retrying { reason, retry:1, .. } if reason.contains("429"))
    ));
    assert!(events.iter().any(
        |e| matches!(e, UpdateEvent::Retrying { reason, retry:2, .. } if reason.contains("408"))
    ));
    let (package, server) =
        serve(&["429 Too Many Requests\r\nRetry-After: 900\r\nContent-Length: 0\r\n\r\n"]).await;
    let error = run_update(
        &package,
        &test_key(),
        dir.path(),
        &test_policy(),
        |_| {},
        |_| panic!(),
    )
    .await
    .unwrap_err();
    assert!(error.contains("900 秒"));
    server.await.unwrap();
}

#[tokio::test]
async fn complete_cache_is_verified_even_offline() {
    let (package, server) = serve(&[]).await;
    server.await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (data, ok) in [(b"fake", false), (b"test", true)] {
        fs::write(dir.path().join("installer.part"), data)
            .await
            .unwrap();
        fs::write(
            dir.path().join("installer.json"),
            serde_json::json!({"package": package,"total":4}).to_string(),
        )
        .await
        .unwrap();
        if ok {
            verify_download(&package, dir.path(), &test_policy()).await;
        } else {
            let error = run_update(
                &package,
                &test_key(),
                dir.path(),
                &test_policy(),
                |_| {},
                |_| panic!(),
            )
            .await
            .unwrap_err();
            assert!(error.contains("签名校验失败"));
            assert!(!dir.path().join("installer.part").exists());
        }
    }
}

#[tokio::test]
async fn ignored_range_overwrites_and_bad_ranges_restart_cleanly() {
    let cases = [
        "416 Range Not Satisfiable\r\nContent-Range: bytes */4\r\n\r\n",
        "206 Partial Content\r\nContent-Range: bytes 1-3/4\r\nContent-Length: 3\r\n\r\nest",
        "206 Partial Content\r\nContent-Range: bytes 2-3/4\r\nContent-Length: 2\r\nETag: \"two\"\r\n\r\nst",
        "206 Partial Content\r\nContent-Range: bytes 2-5/6\r\nContent-Length: 4\r\n\r\nstxx",
        "206 Partial Content\r\nContent-Length: 2\r\n\r\nst",
    ];
    for bad in cases {
        let (package, server) = serve(&[DROP, bad, FULL]).await;
        let dir = tempfile::tempdir().unwrap();
        verify_download(&package, dir.path(), &test_policy()).await;
        let requests = server.await.unwrap();
        assert!(requests[1].contains("range: bytes=2-"));
        assert!(!requests[2].contains("range:"));
    }
    let (package, server) = serve(&[DROP, FULL]).await;
    let dir = tempfile::tempdir().unwrap();
    let events = verify_download(&package, dir.path(), &test_policy()).await;
    assert!(server.await.unwrap()[1].contains("range: bytes=2-"));
    assert!(events.iter().any(|e| matches!(
        e,
        UpdateEvent::Progress {
            downloaded: 4,
            resumed: false,
            ..
        }
    )));
}

#[tokio::test]
async fn old_package_and_malformed_cache_are_not_reused() {
    for changed in ["version", "url", "signature", "corrupt"] {
        let (package, server) = serve(&[FULL]).await;
        let dir = tempfile::tempdir().unwrap();
        let mut stale = serde_json::json!({"package":package,"total":4,"etag":null});
        stale["package"][changed] = "obsolete".into();
        let meta = if changed == "corrupt" {
            "{".into()
        } else {
            stale.to_string()
        };
        fs::write(dir.path().join("installer.json"), meta)
            .await
            .unwrap();
        fs::write(dir.path().join("installer.part"), b"xx")
            .await
            .unwrap();
        verify_download(&package, dir.path(), &test_policy()).await;
        assert!(!server.await.unwrap()[0].contains("range:"));
    }
}

#[tokio::test]
async fn permanent_http_or_signature_error_never_installs() {
    for (reply, reason) in [
        ("404 Not Found\r\nContent-Length: 0\r\n\r\n", "404"),
        ("200 OK\r\nContent-Length: 4\r\n\r\nfake", "签名校验失败"),
    ] {
        let (package, server) = serve(&[reply]).await;
        let dir = tempfile::tempdir().unwrap();
        let err = run_update(
            &package,
            &test_key(),
            dir.path(),
            &test_policy(),
            |e| {
                assert!(!matches!(
                    e,
                    UpdateEvent::Installing | UpdateEvent::Retrying { .. }
                ))
            },
            |_| panic!("不得执行未验证的安装包"),
        )
        .await
        .unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert!(!dir.path().join("installer.part").exists());
        server.await.unwrap();
    }
}

#[tokio::test]
async fn disk_and_installer_failures_are_not_network_retries() {
    let (package, server) = serve(&[FULL]).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-directory");
    fs::write(&file, "occupied").await.unwrap();
    let err = run_update(
        &package,
        &test_key(),
        &file,
        &test_policy(),
        |_| panic!(),
        |_| panic!(),
    )
    .await
    .unwrap_err();
    assert!(err.contains("缓存失败"), "{err}");
    let err = run_update(
        &package,
        &test_key(),
        dir.path(),
        &test_policy(),
        |e| assert!(!matches!(e, UpdateEvent::Retrying { .. })),
        |_| Err("权限不足".into()),
    )
    .await
    .unwrap_err();
    assert_eq!(err, "安装失败：权限不足");
    server.await.unwrap();
}

#[test]
fn progress_events_match_the_webview_wire_format() {
    let event = UpdateEvent::Retrying {
        retry: 2,
        max_retries: 3,
        delay_secs: 4,
        reason: "503".into(),
    };
    assert_eq!(
        serde_json::to_value(event).unwrap(),
        serde_json::json!({"event":"Retrying","retry":2,"maxRetries":3,"delaySecs":4,"reason":"503"})
    );
}
