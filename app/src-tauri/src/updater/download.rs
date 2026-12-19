use super::UpdateEvent;
use reqwest::{header, Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{fs, io::AsyncWriteExt};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_RETRIES: usize = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(360);

pub(super) struct Policy {
    pub client: Client,
    pub timeout: Duration,
    pub backoff: Duration,
}

impl Policy {
    pub fn new() -> Result<Self, String> {
        let client = Client::builder()
            .https_only(true)
            .user_agent("GitGrove-Updater")
            .build()
            .map_err(|e| format!("无法初始化更新下载：{}", e.without_url()))?;
        Ok(Self {
            client,
            timeout: REQUEST_TIMEOUT,
            backoff: Duration::from_secs(2),
        })
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub(super) struct Package {
    pub version: String,
    pub url: String,
    pub signature: String,
}

#[derive(Deserialize, Serialize)]
struct Record {
    package: Package,
    total: Option<u64>,
    etag: Option<String>,
}

pub(super) struct Cache {
    dir: PathBuf,
    part: PathBuf,
    meta: PathBuf,
}

impl Cache {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.into(),
            part: dir.join("installer.part"),
            meta: dir.join("installer.json"),
        }
    }

    pub async fn clear(&self) -> Result<(), String> {
        for path in [&self.meta, &self.part] {
            if let Err(e) = fs::remove_file(path).await {
                if e.kind() != ErrorKind::NotFound {
                    return Err(format!("清理更新缓存失败：{e}"));
                }
            }
        }
        Ok(())
    }

    async fn resume(&self, package: &Package) -> io::Result<Option<(Record, u64)>> {
        let stat = match fs::symlink_metadata(&self.part).await {
            Ok(stat) => stat,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !stat.is_file() || stat.len() == 0 || stat.len() > MAX_BYTES {
            return Ok(None);
        }
        match fs::symlink_metadata(&self.meta).await {
            Ok(meta) if meta.is_file() && meta.len() <= 64 * 1024 => (),
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        let data = fs::read(&self.meta).await?;
        let Ok(record) = serde_json::from_slice::<Record>(&data) else {
            return Ok(None);
        };
        if &record.package != package
            || record
                .total
                .is_some_and(|total| total < stat.len() || total > MAX_BYTES)
        {
            return Ok(None);
        }
        // 以实际写入长度为准，避免中断时另存的偏移量与缓存不一致。
        Ok(Some((record, stat.len())))
    }

    async fn start(
        &self,
        package: &Package,
        total: Option<u64>,
        etag: Option<&str>,
    ) -> Result<fs::File, Failure> {
        self.clear().await.map_err(Failure::Fatal)?;
        let mut file = fs::File::create_new(&self.meta).await?;
        let record = serde_json::json!({ "package": package, "total": total, "etag": etag });
        file.write_all(record.to_string().as_bytes()).await?;
        file.flush().await?;
        Ok(fs::File::create_new(&self.part).await?)
    }
}

enum Failure {
    Retry(String, Duration),
    Restart(String),
    Fatal(String),
}

fn disk_error(e: io::Error) -> String {
    format!("读写更新缓存失败：{e}")
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::Fatal(disk_error(e))
    }
}

fn network_error(e: reqwest::Error, timeout: Duration) -> Failure {
    let reason = if e.is_timeout() {
        format!("下载超时（{} 秒）", timeout.as_secs())
    } else if e.is_connect() {
        "无法连接更新服务器，请检查网络或代理".to_string()
    } else if e.is_body() || e.is_decode() {
        "接收更新包时连接中断".to_string()
    } else if e.is_redirect() || e.is_builder() {
        return Failure::Fatal(format!("更新地址无效：{}", e.without_url()));
    } else {
        format!("更新请求失败：{}", e.without_url())
    };
    Failure::Retry(reason, Duration::ZERO)
}

// Range: bytes=N- 只接受从 N 连续到文件末尾的单段响应，不能把错位内容追加到缓存。
fn range_total(response: &Response, offset: u64) -> Option<u64> {
    let range = response
        .headers()
        .get(header::CONTENT_RANGE)?
        .to_str()
        .ok()?;
    let (span, size) = range.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let total: u64 = size.parse().ok()?;
    if first.parse::<u64>().ok()? != offset
        || last.parse::<u64>().ok()?.checked_add(1)? != total
        || total <= offset
        || response
            .content_length()
            .is_some_and(|len| len != total - offset)
    {
        return None;
    }
    Some(total)
}

fn http_error(response: &Response) -> Failure {
    let status = response.status();
    let reason = format!("更新服务器返回 HTTP {status}");
    if status.is_server_error()
        || matches!(
            status,
            StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
        )
    {
        let retry_after = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|h| h.to_str().ok()?.parse::<u64>().ok())
            .unwrap_or(0);
        if retry_after > REQUEST_TIMEOUT.as_secs() {
            return Failure::Fatal(format!("{reason}，请在 {retry_after} 秒后重试。"));
        }
        Failure::Retry(reason, Duration::from_secs(retry_after))
    } else {
        Failure::Fatal(reason)
    }
}

async fn attempt(
    package: &Package,
    cache: &Cache,
    policy: &Policy,
    notify: &impl Fn(UpdateEvent),
) -> Result<(), Failure> {
    let saved = cache.resume(package).await?;
    let mut request = policy
        .client
        .get(&package.url)
        .timeout(policy.timeout)
        .header(header::ACCEPT, "application/octet-stream")
        .header(header::ACCEPT_ENCODING, "identity");
    if let Some((record, offset)) = &saved {
        notify(UpdateEvent::Progress {
            downloaded: *offset,
            total: record.total,
            resumed: true,
        });
        if record.total == Some(*offset) {
            return Ok(());
        }
        request = request.header(header::RANGE, format!("bytes={offset}-"));
        if let Some(etag) = &record.etag {
            request = request.header(header::IF_RANGE, etag);
        }
    } else {
        notify(UpdateEvent::Progress {
            downloaded: 0,
            total: None,
            resumed: false,
        });
    }
    let network = |e| network_error(e, policy.timeout);
    let mut response = request.send().await.map_err(network)?;
    let etag = response
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.starts_with('"') && v.ends_with('"'));
    let (mut file, mut downloaded, total) = match (response.status(), saved) {
        // 服务端忽略 Range 或 If-Range 不匹配时返回 200，必须重新写入。
        (StatusCode::OK, _) => {
            let total = response.content_length();
            if total.is_some_and(|size| size > MAX_BYTES) {
                return Err(Failure::Fatal("更新包超过 256 MiB 限制。".into()));
            }
            (cache.start(package, total, etag).await?, 0, total)
        }
        (StatusCode::PARTIAL_CONTENT, Some((record, offset))) => {
            let total = range_total(&response, offset);
            if total.is_none()
                || total.is_some_and(|n| n > MAX_BYTES)
                || (record.total.is_some() && record.total != total)
                || record
                    .etag
                    .as_deref()
                    .zip(etag)
                    .is_some_and(|(a, b)| a != b)
            {
                return Err(Failure::Restart("续传范围或文件标识不匹配".into()));
            }
            let file = fs::OpenOptions::new()
                .append(true)
                .open(&cache.part)
                .await?;
            (file, offset, total)
        }
        (StatusCode::RANGE_NOT_SATISFIABLE, Some(_)) => {
            return Err(Failure::Restart("服务器拒绝续传范围（HTTP 416）".into()));
        }
        _ => return Err(http_error(&response)),
    };
    let resumed = downloaded > 0;
    notify(UpdateEvent::Progress {
        downloaded,
        total,
        resumed,
    });
    let mut last = downloaded;
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(e) => {
                file.flush().await?;
                notify(UpdateEvent::Progress {
                    downloaded,
                    total,
                    resumed,
                });
                return Err(network(e));
            }
        };
        downloaded += chunk.len() as u64;
        if downloaded > MAX_BYTES {
            drop(file);
            cache.clear().await.map_err(Failure::Fatal)?;
            return Err(Failure::Fatal("更新包超过 256 MiB 限制。".into()));
        }
        if total.is_some_and(|n| downloaded > n) {
            return Err(Failure::Restart("下载内容超出预期大小".into()));
        }
        file.write_all(&chunk).await?;
        if downloaded - last >= 64 * 1024 {
            notify(UpdateEvent::Progress {
                downloaded,
                total,
                resumed,
            });
            last = downloaded;
        }
    }
    file.flush().await?;
    notify(UpdateEvent::Progress {
        downloaded,
        total: total.or(Some(downloaded)),
        resumed,
    });
    if downloaded == 0 || total.is_some_and(|n| n != downloaded) {
        return Err(Failure::Retry("更新包下载不完整".into(), Duration::ZERO));
    }
    Ok(())
}

pub(super) async fn download(
    package: &Package,
    cache: &Cache,
    policy: &Policy,
    notify: &impl Fn(UpdateEvent),
) -> Result<Vec<u8>, String> {
    fs::create_dir_all(&cache.dir).await.map_err(disk_error)?;
    let mut retries = 0;
    loop {
        let (reason, minimum) = match attempt(package, cache, policy, notify).await {
            Ok(()) => return fs::read(&cache.part).await.map_err(disk_error),
            Err(Failure::Fatal(reason)) => return Err(reason),
            Err(Failure::Restart(reason)) => {
                cache.clear().await?;
                (format!("{reason}，已清除无效缓存"), Duration::ZERO)
            }
            Err(Failure::Retry(reason, minimum)) => (reason, minimum),
        };
        if retries == MAX_RETRIES {
            let hint = if matches!(cache.resume(package).await, Ok(Some(_))) {
                "进度已保留，重试可继续下载。"
            } else {
                "请稍后重试。"
            };
            return Err(format!("{reason}。自动重试 {retries} 次后仍未完成。{hint}"));
        }
        let wait = minimum.max(policy.backoff * (1 << retries));
        retries += 1;
        notify(UpdateEvent::Retrying {
            retry: retries,
            max_retries: MAX_RETRIES,
            delay_secs: wait.as_secs(),
            reason,
        });
        tokio::time::sleep(wait).await;
    }
}
