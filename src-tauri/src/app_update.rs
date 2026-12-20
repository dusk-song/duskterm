use std::sync::atomic::Ordering;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use tauri::{ipc::Channel, AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Mutex;
use url::Url;

const GITHUB_LATEST_RELEASE: &str = "https://github.com/dusk-song/duskterm/releases/latest";
const GITHUB_RELEASE_PATH: &str = "/dusk-song/duskterm/releases/tag/";
const GITHUB_DOWNLOAD_BASE: &str = "https://github.com/dusk-song/duskterm/releases/download/";
const GITEE_RELEASE_API: &str =
    "https://gitee.com/api/v5/repos/lily-yushan/DuskTerm/releases/latest";
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Default)]
pub struct AppUpdateState(Mutex<PendingUpdate>);

#[derive(Default)]
struct PendingUpdate {
    candidates: Vec<UpdateCandidate>,
    downloaded: Option<(usize, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug)]
enum UpdateSource {
    GitHub,
    Gitee,
}

struct UpdateCandidate {
    source: UpdateSource,
    update: Update,
}

enum SourceCheck {
    NoUpdate,
    Available(Update),
    Pending { version: Version, reason: String },
}

impl UpdateSource {
    fn alternate(self) -> Self {
        match self {
            Self::GitHub => Self::Gitee,
            Self::Gitee => Self::GitHub,
        }
    }

    async fn check(self, app: &AppHandle) -> Result<SourceCheck, String> {
        match self {
            Self::GitHub => check_github(app).await,
            Self::Gitee => check_gitee(app).await,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Deserialize)]
struct GiteeRelease {
    tag_name: String,
    prerelease: bool,
    assets: Vec<GiteeAsset>,
}

#[derive(Deserialize)]
struct GiteeAsset {
    name: String,
    browser_download_url: Url,
}

async fn check_manifest(app: &AppHandle, endpoint: Url) -> Result<Option<Update>, String> {
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|error| error.to_string())?
        .configure_client(|client| {
            client
                .connect_timeout(CHECK_TIMEOUT)
                .read_timeout(Duration::from_secs(30))
        })
        .build()
        .map_err(|error| error.to_string())?;
    tokio::time::timeout(CHECK_TIMEOUT, updater.check())
        .await
        .map_err(|_| "检查更新超时".to_string())?
        .map_err(|error| error.to_string())
}

fn parse_release_version(tag: &str) -> Result<Version, String> {
    let version = tag
        .strip_prefix("v.")
        .or_else(|| tag.strip_prefix('v'))
        .unwrap_or(tag);
    Version::parse(version).map_err(|error| error.to_string())
}

fn release_manifest(
    version: &Version,
    current_version: &Version,
    manifest: Option<Url>,
) -> Result<Option<Url>, String> {
    if version <= current_version || !version.pre.is_empty() {
        return Ok(None);
    }
    manifest
        .map(Some)
        .ok_or_else(|| "更新清单尚未发布".to_string())
}

async fn check_release(app: &AppHandle, version: Version, manifest: Option<Url>) -> SourceCheck {
    let endpoint = match release_manifest(&version, &app.package_info().version, manifest) {
        Ok(None) => return SourceCheck::NoUpdate,
        Ok(Some(endpoint)) => endpoint,
        Err(reason) => return SourceCheck::Pending { version, reason },
    };
    match check_manifest(app, endpoint).await {
        Ok(Some(update))
            if parse_release_version(&update.version).ok().as_ref() == Some(&version) =>
        {
            SourceCheck::Available(update)
        }
        Ok(_) => SourceCheck::Pending {
            version,
            reason: "更新清单与发行版不一致".into(),
        },
        Err(reason) => SourceCheck::Pending { version, reason },
    }
}

fn github_release_location(location: &Url) -> Result<(Version, Url), String> {
    let tag = location
        .path()
        .strip_prefix(GITHUB_RELEASE_PATH)
        .filter(|tag| !tag.is_empty() && !tag.contains('/'))
        .ok_or_else(|| "发行版地址无效".to_string())?;
    if location.scheme() != "https" || location.host_str() != Some("github.com") {
        return Err("发行版地址无效".into());
    }
    let version = parse_release_version(tag)?;
    let mut manifest = Url::parse(GITHUB_DOWNLOAD_BASE).expect("valid download base");
    manifest
        .path_segments_mut()
        .expect("valid URL segments")
        .pop_if_empty()
        .push(tag)
        .push("latest.json");
    Ok((version, manifest))
}

async fn check_github(app: &AppHandle) -> Result<SourceCheck, String> {
    // The latest release redirect identifies the published version without requiring
    // a manifest (older releases may not contain one) or a rate-limited API request.
    let response = reqwest::Client::builder()
        .timeout(CHECK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("DuskTerm-Updater")
        .build()
        .map_err(|error| error.to_string())?
        .head(GITHUB_LATEST_RELEASE)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_redirection() {
        return Err(format!("发行版查询返回 HTTP {}", response.status()));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| "缺少发行版跳转地址".to_string())?;
    let location = response
        .url()
        .join(location)
        .map_err(|error| error.to_string())?;
    let (version, manifest) = github_release_location(&location)?;
    Ok(check_release(app, version, Some(manifest)).await)
}

async fn check_gitee(app: &AppHandle) -> Result<SourceCheck, String> {
    let release = reqwest::Client::builder()
        .timeout(CHECK_TIMEOUT)
        .user_agent("DuskTerm-Updater")
        .build()
        .map_err(|error| error.to_string())?
        .get(GITEE_RELEASE_API)
        .send()
        .await
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json::<GiteeRelease>()
        .await
        .map_err(|error| error.to_string())?;

    let version = parse_release_version(&release.tag_name)?;
    if release.prerelease {
        return Ok(SourceCheck::NoUpdate);
    }
    let manifest = release
        .assets
        .into_iter()
        .find(|asset| asset.name == "latest.json")
        .map(|asset| asset.browser_download_url);
    Ok(check_release(app, version, manifest).await)
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    state: State<'_, AppUpdateState>,
) -> Result<Option<UpdateInfo>, String> {
    let mut pending = state.0.try_lock().map_err(|_| "正在处理更新")?;
    *pending = PendingUpdate::default();
    let (github, gitee) = tokio::join!(check_github(&app), check_gitee(&app));
    let mut checked = false;
    let mut pending_version: Option<Version> = None;
    for (source, result) in [(UpdateSource::GitHub, github), (UpdateSource::Gitee, gitee)] {
        match result {
            Ok(SourceCheck::NoUpdate) => checked = true,
            Ok(SourceCheck::Available(update)) => {
                checked = true;
                pending.candidates.push(UpdateCandidate { source, update });
            }
            Ok(SourceCheck::Pending { version, reason }) => {
                eprintln!("Update unavailable ({source:?}, v{version}): {reason}");
                pending_version = pending_version.max(Some(version));
            }
            Err(error) => eprintln!("Update check failed ({source:?}): {error}"),
        }
    }

    pending.candidates.sort_by(|left, right| {
        Version::parse(&right.update.version)
            .ok()
            .cmp(&Version::parse(&left.update.version).ok())
    });
    let Some(update) = pending.candidates.first() else {
        if let Some(version) = pending_version {
            return Err(format!("新版本 v{version} 的更新包暂不可用，请稍后重试"));
        }
        return if checked {
            Ok(None)
        } else {
            Err("无法连接更新服务，请检查网络后重试".into())
        };
    };
    let info = UpdateInfo {
        version: update.update.version.clone(),
        notes: update.update.body.clone(),
    };
    // Only retry the version the user was offered; never silently install an older one.
    pending
        .candidates
        .retain(|candidate| candidate.update.version == info.version);
    Ok(Some(info))
}

#[tauri::command]
pub async fn download_app_update(
    app: AppHandle,
    state: State<'_, AppUpdateState>,
    on_progress: Channel<DownloadProgress>,
) -> Result<(), String> {
    let mut pending = state.0.try_lock().map_err(|_| "正在处理更新")?;
    if pending.candidates.is_empty() {
        return Err("请先检查更新".into());
    }
    if pending.downloaded.is_some() {
        return Ok(());
    }

    for (index, candidate) in pending.candidates.iter().enumerate() {
        if let Some(bytes) = download_candidate(&candidate.update, &on_progress).await {
            pending.downloaded = Some((index, bytes));
            return Ok(());
        }
    }

    // A mirror unavailable during the original version check may be reachable now.
    if pending.candidates.len() == 1 {
        let previous = &pending.candidates[0];
        let source = previous.source.alternate();
        if let Ok(SourceCheck::Available(update)) = source.check(&app).await {
            if update.version == previous.update.version {
                let index = pending.candidates.len();
                pending.candidates.push(UpdateCandidate { source, update });
                if let Some(bytes) =
                    download_candidate(&pending.candidates[index].update, &on_progress).await
                {
                    pending.downloaded = Some((index, bytes));
                    return Ok(());
                }
            }
        }
    }
    Err("更新包下载或验证失败，请重试".into())
}

async fn download_candidate(
    update: &Update,
    on_progress: &Channel<DownloadProgress>,
) -> Option<Vec<u8>> {
    let mut downloaded = 0u64;
    let _ = on_progress.send(DownloadProgress {
        downloaded,
        total: None,
    });
    let result = tokio::time::timeout(
        DOWNLOAD_TIMEOUT,
        update.download(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = on_progress.send(DownloadProgress { downloaded, total });
            },
            || {},
        ),
    )
    .await;
    match result {
        Ok(Ok(bytes)) => Some(bytes),
        Ok(Err(error)) => {
            eprintln!("Update download failed: {error}");
            None
        }
        Err(_) => {
            eprintln!("Update download timed out");
            None
        }
    }
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppUpdateState>,
) -> Result<(), String> {
    let pending = state.0.try_lock().map_err(|_| "正在处理更新")?;
    let (index, bytes) = pending.downloaded.as_ref().ok_or("请先下载更新")?;
    let update = &pending.candidates[*index].update;

    // The updater exits directly on Windows. Finish the same cleanup as normal
    // application shutdown first, without calling exit before launching the installer.
    if crate::SHUTDOWN_STARTED.swap(true, Ordering::SeqCst) {
        return Err("应用正在退出".into());
    }
    if let Err(error) = crate::cleanup_app(&app).await {
        crate::SHUTDOWN_STARTED.store(false, Ordering::SeqCst);
        eprintln!("Cleanup before application update failed: {error}");
        return Err("关闭活动连接失败，请重试".into());
    }
    if let Err(error) = update.install(bytes) {
        crate::SHUTDOWN_STARTED.store(false, Ordering::SeqCst);
        eprintln!("Update installation failed: {error}");
        return Err("安装更新失败，请重试".into());
    }

    app.restart();
}
