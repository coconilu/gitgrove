//! 复用 Tauri 检查出的更新句柄，只替换不支持续传的下载步骤。
mod download;
#[cfg(test)]
mod tests;

use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde::Serialize;
use std::path::Path;
use tauri::{ipc::Channel, Manager, ResourceId, Webview};
use tauri_plugin_updater::Update;
use tokio::sync::Mutex;

use download::{Package, Policy};

static INSTALL_LOCK: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all_fields = "camelCase")]
pub enum UpdateEvent {
    Progress {
        downloaded: u64,
        total: Option<u64>,
        resumed: bool,
    },
    Retrying {
        retry: usize,
        max_retries: usize,
        delay_secs: u64,
        reason: String,
    },
    Verifying,
    Installing,
}

fn decode(text: &str) -> Option<String> {
    String::from_utf8(STANDARD.decode(text).ok()?).ok()
}

// Update::install 接受原始字节，不自行验签。使用与 tauri-plugin-updater 相同的
// Minisign 校验，并把通过校验的同一份内存数据交给安装器，避免再次从磁盘读取。
async fn run_update(
    package: &Package,
    public_key: &str,
    dir: &Path,
    policy: &Policy,
    notify: impl Fn(UpdateEvent),
    install: impl FnOnce(Vec<u8>) -> Result<(), String>,
) -> Result<(), String> {
    let key = decode(public_key)
        .and_then(|s| PublicKey::decode(&s).ok())
        .ok_or("无法读取应用内置的更新公钥，已停止安装。")?;
    let signature = decode(&package.signature)
        .and_then(|s| Signature::decode(&s).ok())
        .ok_or("更新清单中的签名格式无效，请重新检查更新。")?;

    let cache = download::Cache::new(dir);
    let bytes = download::download(package, &cache, policy, &notify).await?;
    notify(UpdateEvent::Verifying);
    if key.verify(&bytes, &signature, true).is_err() {
        cache.clear().await?;
        return Err("更新包签名校验失败，已丢弃缓存并停止安装。请重新下载。".into());
    }
    // Windows 启动安装器后进程直接退出。
    cache.clear().await?;
    notify(UpdateEvent::Installing);
    install(bytes).map_err(|error| format!("安装失败：{error}"))
}

// URL、签名和公钥均来自主进程，前端只能引用本窗口已检查过的更新。
fn checked_update<R: tauri::Runtime>(
    webview: &Webview<R>,
    rid: ResourceId,
) -> Result<(std::sync::Arc<Update>, Package, String), String> {
    let update = webview
        .resources_table()
        .get::<Update>(rid)
        .map_err(|_| "更新信息已失效，请重新检查更新。")?;
    let config = webview.config();
    let key = config
        .plugins
        .0
        .get("updater")
        .and_then(|plugin| plugin["pubkey"].as_str())
        .ok_or("应用未配置更新公钥，已停止安装。")?;
    let package = Package {
        url: update.download_url.to_string(),
        version: update.version.clone(),
        signature: update.signature.clone(),
    };
    Ok((update, package, key.to_owned()))
}

#[tauri::command]
pub async fn install_update(
    webview: Webview,
    rid: ResourceId,
    on_event: Channel<UpdateEvent>,
) -> Result<(), String> {
    let _lock = INSTALL_LOCK.try_lock().map_err(|_| "已有更新正在进行。")?;
    let (update, package, key) = checked_update(&webview, rid)?;
    let dir = webview
        .path()
        .app_cache_dir()
        .map_err(|e| format!("无法定位更新缓存目录：{e}"))?
        .join("updates");
    let policy = Policy::new()?;
    run_update(
        &package,
        &key,
        &dir,
        &policy,
        |event| {
            let _ = on_event.send(event);
        },
        |bytes| update.install(bytes).map_err(|e| e.to_string()),
    )
    .await
}
