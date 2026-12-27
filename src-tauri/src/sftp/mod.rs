use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use crate::session::state::{ManagedSftpRuntime, SftpConnectionCache, SftpHostkeys};
use crate::{connection_log, ssh, ssh_algorithms};
use encoding_rs::{GBK, UTF_16BE, UTF_16LE, WINDOWS_1252};
use russh::{
    client,
    keys::{check_known_hosts_path, HashAlg, PublicKey, PublicKeyOrCertificate},
};
use russh_sftp::{
    client::{error::Error as SftpClientError, RawSftpSession, SftpSession},
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, Window};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use zeroize::Zeroize;
mod editor_io;
use editor_io::EditorIo;
pub use editor_io::EditorRequest;
mod pipeline;
mod transfer_io;
use pipeline::{AdaptiveWindow, UploadTarget};
use transfer_io::{traced_transfer_step, transfer_step};
const SFTP_TRANSFER_BUFFER_SIZE: usize = 256 * 1024;
// 为 SFTP 包头和文件句柄预留空间，避免 256 KiB 整块反复拆成大包和很小的尾包。
const SFTP_UPLOAD_BUFFER_SIZE: usize = SFTP_TRANSFER_BUFFER_SIZE - 1024;
pub(crate) const SFTP_TRANSFER_CHANNEL_SIZE: usize = 8;
// 高层 File 仅用于在线编辑、兼容模式等，普通上传由单独的确认窗口调度。
const SFTP_MAX_CONCURRENT_WRITES: usize = 8;
const SFTP_FALLBACK_READ_SIZE: usize = 32 * 1024;
// 单任务最多 2 MiB 在途数据，初始小窗口，避免慢链路上积压几十秒的写入。
const SFTP_TARGET_IN_FLIGHT_BYTES: usize = 2 * 1024 * 1024;
const SFTP_MAX_CONCURRENT_REQUESTS: usize = 32;
const SFTP_PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);

pub enum SftpStreamMessage {
    Data(Vec<u8>),
    End,
    Error(String),
}

#[derive(Debug)]
pub enum SftpStreamCompletion {
    Consumed,
    Failed(String),
    Cancelled,
}

pub struct SftpStreamBridge {
    pub receiver: crossbeam_channel::Receiver<SftpStreamMessage>,
    pub completion: crossbeam_channel::Sender<SftpStreamCompletion>,
    pub cancel: Arc<AtomicBool>,
    pub total_size: u64,
}

pub(crate) fn sftp_client_config() -> russh_sftp::client::Config {
    let mut config = russh_sftp::client::Config::default();
    config.request_timeout_secs = 30;
    config.max_concurrent_writes = SFTP_MAX_CONCURRENT_WRITES;
    config
}
const MAX_INLINE_EDITOR_FILE_BYTES: u64 = 8 * 1024 * 1024;
const INLINE_EDITOR_MAX_CONCURRENT_READS: usize = 8;

/// 限制 SFTP list_cache 每个 session 最多缓存 40 个目录列表，防止内存泄漏
const MAX_LIST_CACHE_PER_SESSION: usize = 40;

fn should_emit_transfer_progress(last_emit: &std::time::Instant, bytes_since_emit: u64) -> bool {
    // 高速上传也按时间限频，避免多任务同时刷新进度挤占终端所在的 WebView。
    bytes_since_emit > 0 && last_emit.elapsed() >= SFTP_PROGRESS_EMIT_INTERVAL
}

const EDITABLE_TEXT_EXTENSIONS: &[(&str, &str)] = &[
    ("txt", "plaintext"),
    ("log", "plaintext"),
    ("conf", "plaintext"),
    ("config", "plaintext"),
    ("cfg", "plaintext"),
    ("ini", "ini"),
    ("env", "shell"),
    ("properties", "properties"),
    ("prop", "properties"),
    ("lock", "plaintext"),
    ("json", "json"),
    ("jsonc", "json"),
    ("json5", "json"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("toml", "toml"),
    ("xml", "xml"),
    ("csv", "csv"),
    ("tsv", "tsv"),
    ("diff", "diff"),
    ("patch", "diff"),
    ("md", "markdown"),
    ("markdown", "markdown"),
    ("sql", "sql"),
    ("gql", "graphql"),
    ("graphql", "graphql"),
    ("js", "javascript"),
    ("jsx", "jsx"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
    ("ts", "typescript"),
    ("tsx", "tsx"),
    ("vue", "vue"),
    ("astro", "astro"),
    ("html", "html"),
    ("htm", "html"),
    ("css", "css"),
    ("scss", "scss"),
    ("less", "less"),
    ("rs", "rust"),
    ("py", "python"),
    ("pyw", "python"),
    ("sh", "shell"),
    ("bash", "shell"),
    ("zsh", "shell"),
    ("fish", "shell"),
    ("ps1", "powershell"),
    ("psm1", "powershell"),
    ("bat", "bat"),
    ("cmd", "bat"),
    ("c", "c"),
    ("h", "c"),
    ("cpp", "cpp"),
    ("cc", "cpp"),
    ("cxx", "cpp"),
    ("hpp", "cpp"),
    ("hxx", "cpp"),
    ("java", "java"),
    ("go", "go"),
    ("php", "php"),
    ("rb", "ruby"),
    ("swift", "swift"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("lua", "lua"),
    ("pl", "perl"),
    ("pm", "perl"),
    ("gradle", "groovy"),
    ("groovy", "groovy"),
    ("dart", "dart"),
    ("cs", "csharp"),
    ("csproj", "xml"),
    ("fs", "fsharp"),
    ("fsx", "fsharp"),
    ("vb", "vbscript"),
    ("sln", "plaintext"),
    ("cmake", "plaintext"),
    ("service", "ini"),
    ("socket", "ini"),
    ("timer", "ini"),
    ("target", "ini"),
    ("mount", "ini"),
    ("tf", "terraform"),
    ("tfvars", "terraform"),
    ("proto", "protobuf"),
    ("prisma", "prisma"),
    ("scala", "scala"),
    ("sc", "scala"),
    ("ex", "elixir"),
    ("exs", "elixir"),
    ("erl", "erlang"),
    ("hrl", "erlang"),
    ("hs", "haskell"),
    ("lhs", "haskell"),
    ("r", "r"),
    ("zig", "zig"),
    ("nix", "nix"),
    ("svg", "svg"),
    ("ejs", "ejs"),
    ("hbs", "handlebars"),
    ("handlebars", "handlebars"),
    ("twig", "twig"),
];

const EDITABLE_TEXT_FILE_NAMES: &[(&str, &str)] = &[
    ("dockerfile", "dockerfile"),
    ("containerfile", "dockerfile"),
    ("composefile", "yaml"),
    ("makefile", "makefile"),
    ("gnumakefile", "makefile"),
    ("cmakelists.txt", "plaintext"),
    ("readme", "plaintext"),
    ("license", "plaintext"),
    ("jenkinsfile", "groovy"),
    ("vagrantfile", "plaintext"),
    ("gemfile", "ruby"),
    ("rakefile", "ruby"),
    ("procfile", "plaintext"),
    ("hosts", "plaintext"),
    ("fstab", "plaintext"),
    ("known_hosts", "plaintext"),
    ("authorized_keys", "plaintext"),
    ("nginx.conf", "nginx"),
    ("httpd.conf", "apache_conf"),
    ("apache2.conf", "apache_conf"),
    (".htaccess", "apache_conf"),
    (".gitignore", "gitignore"),
    (".dockerignore", "gitignore"),
    (".gitattributes", "plaintext"),
    (".editorconfig", "ini"),
    (".npmrc", "ini"),
    (".yarnrc", "yaml"),
    (".prettierrc", "json"),
    (".eslintrc", "json"),
    (".bashrc", "shell"),
    (".zshrc", "shell"),
    (".profile", "shell"),
    (".gitconfig", "ini"),
];

fn text_language_for_path(path: &str) -> Option<&'static str> {
    let file_name = Path::new(path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(path)
        .trim()
        .to_ascii_lowercase();

    if file_name.is_empty() {
        return None;
    }

    if file_name.starts_with(".env") {
        return Some("shell");
    }
    if file_name.starts_with("dockerfile.") || file_name.starts_with("containerfile.") {
        return Some("dockerfile");
    }
    if let Some((_, language)) = EDITABLE_TEXT_FILE_NAMES
        .iter()
        .find(|(name, _)| *name == file_name)
    {
        return Some(*language);
    }

    Path::new(&file_name)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .and_then(|ext| {
            EDITABLE_TEXT_EXTENSIONS
                .iter()
                .find(|(candidate, _)| *candidate == ext)
                .map(|(_, language)| *language)
        })
}

pub(crate) fn is_supported_text_path(path: &str) -> bool {
    text_language_for_path(path).is_some()
}

fn ensure_editable_text_path(path: &str) -> Result<(), String> {
    if is_supported_text_path(path) {
        return Ok(());
    }

    Err(
        "Unsupported file type: current editor only supports text, code, and config files"
            .to_string(),
    )
}

fn is_probably_binary(bytes: &[u8]) -> bool {
    if bytes.contains(&0) {
        return true;
    }

    let sample_len = bytes.len().min(4096);
    if sample_len == 0 {
        return false;
    }

    let suspicious = bytes[..sample_len]
        .iter()
        .filter(|byte| matches!(**byte, 0..=8 | 11 | 12 | 14..=31))
        .count();

    suspicious * 8 > sample_len
}

// 同一会话的目录和编辑器共享只读映射，避免每次打开文件都复制所有用户名和组名。
type UserGroupMaps = (Arc<HashMap<u32, String>>, Arc<HashMap<u32, String>>);

#[derive(Clone)]
pub struct SftpAppState {
    pub list_cache: Arc<Mutex<HashMap<String, Vec<FileEntry>>>>,
    dir_pagers: Arc<Mutex<HashMap<String, DirectoryPagerState>>>,
    ug_cache: Arc<Mutex<HashMap<String, UserGroupMaps>>>,
    pub path_locks: Arc<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
}

pub struct SftpConnectionHandle {
    pub sftp: Arc<SftpSession>,
    pub session: Option<Arc<client::Handle<DummyHandler>>>,
    pub jump_session: Option<Arc<client::Handle<DummyHandler>>>,
    pub keepalive: Option<ssh::supervisor::KeepaliveTask>,
    // 仅共享目录连接需要为首次独立传输保留凭据。
    transfer_config: Option<SshConfig>,
    pub shared_ssh_session: Option<crate::ssh::SharedSshSessionSlot>,
}

struct RawTransferSftpSession {
    raw: RawSftpSession,
    max_read_len: Option<usize>,
    max_write_len: Option<usize>,
    fsync: bool,
    max_packet_len: Option<usize>,
}

fn effective_transfer_window(request_size: usize) -> usize {
    (SFTP_TARGET_IN_FLIGHT_BYTES / request_size.max(1)).clamp(1, SFTP_MAX_CONCURRENT_REQUESTS)
}

fn effective_transfer_size(
    server_limit: Option<usize>,
    packet_limit: Option<usize>,
    fallback: usize,
) -> usize {
    let packet_payload_limit = packet_limit.map(|length| length.saturating_sub(1024).max(1));
    server_limit
        .into_iter()
        .chain(packet_payload_limit)
        .min()
        .unwrap_or(fallback)
        .clamp(1, SFTP_TRANSFER_BUFFER_SIZE)
}

struct DirectoryPagerState {
    raw_sftp: Arc<RawSftpSession>,
    directory_handle: String,
    directories: Vec<FileEntry>,
    files: Vec<FileEntry>,
    exhausted: bool,
}

impl SftpAppState {
    pub fn new() -> Self {
        Self {
            list_cache: Arc::new(Mutex::new(HashMap::new())),
            dir_pagers: Arc::new(Mutex::new(HashMap::new())),
            ug_cache: Arc::new(Mutex::new(HashMap::new())),
            path_locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

pub(crate) fn cleanup_session_state(state: &SftpAppState, session_id: &str) {
    let mut ug_cache = state.ug_cache.lock().unwrap();
    ug_cache.remove(session_id);
    drop(ug_cache);

    let mut path_locks = state.path_locks.lock().unwrap();
    let prefix = format!("{session_id}::");
    path_locks.retain(|key, lock| !key.starts_with(&prefix) || Arc::strong_count(lock) > 1);
    drop(path_locks);

    let mut cache = state.list_cache.lock().unwrap();
    cache.retain(|key, _| !key.starts_with(&format!("{}::", session_id)));
    drop(cache);

    for pager in take_session_dir_pagers(state, session_id) {
        close_directory_pager(pager);
    }
}

#[allow(dead_code)]
#[derive(Clone, serde::Deserialize, Debug)]
pub struct SshConfig {
    host: String,
    port: u16,
    username: String,
    password: Option<String>,
    private_key_path: Option<String>,
    passphrase: Option<String>,
    connect_timeout: Option<u64>,
    keep_alive_interval: Option<u64>,
    jump_host: Option<String>,
    jump_port: Option<u16>,
    jump_username: Option<String>,
    jump_auth_type: Option<String>,
    jump_password: Option<String>,
    jump_private_key_path: Option<String>,
    jump_passphrase: Option<String>,
}

impl From<&ssh::SshConfig> for SshConfig {
    fn from(active: &ssh::SshConfig) -> Self {
        Self {
            host: active.host.clone(),
            port: active.port,
            username: active.username.clone(),
            password: active.password.clone(),
            private_key_path: active.private_key_path.clone(),
            passphrase: active.passphrase.clone(),
            connect_timeout: active.connect_timeout.or(Some(10)),
            keep_alive_interval: active.keep_alive_interval,
            jump_host: active.jump_host.clone(),
            jump_port: active.jump_port,
            jump_username: active.jump_username.clone(),
            jump_auth_type: active.jump_auth_type.clone(),
            jump_password: active.jump_password.clone(),
            jump_private_key_path: active.jump_private_key_path.clone(),
            jump_passphrase: active.jump_passphrase.clone(),
        }
    }
}

impl Drop for SshConfig {
    fn drop(&mut self) {
        if let Some(ref mut p) = self.password {
            p.zeroize();
        }
        if let Some(ref mut p) = self.passphrase {
            p.zeroize();
        }
        if let Some(ref mut p) = self.jump_password {
            p.zeroize();
        }
        if let Some(ref mut p) = self.jump_passphrase {
            p.zeroize();
        }
    }
}

#[derive(Clone, Debug)]
struct JumpHostConfig {
    host: String,
    port: u16,
    username: String,
    password: Option<String>,
    private_key_path: Option<String>,
    passphrase: Option<String>,
    connect_timeout: Option<u64>,
}

pub struct DummyHandler {
    app_handle: AppHandle,
    session_id: String,
    host: String,
    port: u16,
    known_hosts_path: PathBuf,
    pending_hostkey: SftpHostkeys,
    parent_session_id: String,
    // 已进入身份验证阶段后，任何失败都必须上报，不得降级为共享连接。
    verification_started: Arc<AtomicBool>,
}

fn sanitize_optional(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn extract_jump_host(config: &SshConfig) -> Option<JumpHostConfig> {
    let host = sanitize_optional(config.jump_host.clone())?;
    let username = sanitize_optional(config.jump_username.clone())?;
    let auth_type =
        sanitize_optional(config.jump_auth_type.clone()).unwrap_or_else(|| "password".to_string());
    Some(JumpHostConfig {
        host,
        port: config.jump_port.unwrap_or(22),
        username,
        password: if auth_type == "key" {
            None
        } else {
            sanitize_optional(config.jump_password.clone())
        },
        private_key_path: if auth_type == "key" {
            sanitize_optional(config.jump_private_key_path.clone())
        } else {
            None
        },
        passphrase: if auth_type == "key" {
            sanitize_optional(config.jump_passphrase.clone())
        } else {
            None
        },
        connect_timeout: config.connect_timeout,
    })
}

// 握手可能被取消或超时，退出时仅清理该次请求，防止迟到的确认误用。
struct HostkeyPrompt<'a> {
    handler: &'a DummyHandler,
    token: String,
    id: String,
}

impl Drop for HostkeyPrompt<'_> {
    fn drop(&mut self) {
        self.handler
            .pending_hostkey
            .lock()
            .unwrap()
            .remove(&self.token);
        let _ = self
            .handler
            .app_handle
            .emit("sftp-hostkey-finished", &self.id);
    }
}

impl client::Handler for DummyHandler {
    type Error = russh::Error;

    async fn disconnected(
        &mut self,
        reason: client::DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        // 只记录断开原因，不写入远端提供的自由文本、文件内容或凭据。
        match reason {
            client::DisconnectReason::ReceivedDisconnect(info) => {
                connection_log::append(
                    &self.session_id,
                    format!("sftp ssh peer disconnect reason={:?}", info.reason_code),
                );
                Ok(())
            }
            client::DisconnectReason::Error(error) => {
                connection_log::append(
                    &self.session_id,
                    format!("sftp ssh transport ended error={error}"),
                );
                Err(error)
            }
        }
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        connection_log::append(
            &self.session_id,
            format!(
                "SFTP SSH algorithms negotiated kex={} host_key={} cipher={} client_mac={} server_mac={} client_compression={:?} server_compression={:?} strict_kex={}",
                names.kex.as_ref(),
                names.key,
                names.cipher.as_ref(),
                names.client_mac.as_ref(),
                names.server_mac.as_ref(),
                names.client_compression,
                names.server_compression,
                names.strict_kex(),
            ),
        );
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        self.verification_started.store(true, Ordering::Release);
        let PublicKeyOrCertificate::PublicKey {
            key: server_public_key,
            ..
        } = server_public_key
        else {
            connection_log::append(
                &self.session_id,
                "SFTP server host certificate rejected because certificate trust is not configured",
            );
            return Ok(false);
        };

        let warning = match check_known_hosts_path(
            &self.host,
            self.port,
            server_public_key,
            &self.known_hosts_path,
        ) {
            Ok(true) => return Ok(true),
            Ok(false) => None,
            Err(error) => Some(format!(
                "主机密钥验证失败，请核对指纹，警惕中间人攻击。\n{error}"
            )),
        };
        let token = uuid::Uuid::new_v4().to_string();
        let prompt = HostkeyPrompt {
            id: format!("{}::sftp-key::{token}", self.parent_session_id),
            token,
            handler: self,
        };
        let (tx, rx) = oneshot::channel();
        self.pending_hostkey
            .lock()
            .unwrap()
            .insert(prompt.token.clone(), tx);
        if self
            .app_handle
            .emit(
                "sftp-hostkey-request",
                serde_json::json!({
                    "sessionId": prompt.id,
                    "host": self.host,
                    "port": self.port,
                    "fingerprint": server_public_key.fingerprint(HashAlg::Sha256).to_string(),
                    "algorithm": server_public_key.algorithm().to_string(),
                    "confirmCommand": "confirm_sftp_hostkey",
                    "warning": warning,
                }),
            )
            .is_err()
        {
            return Ok(false);
        }
        if !matches!(
            tokio::time::timeout(Duration::from_secs(30), rx).await,
            Ok(Ok(true))
        ) {
            return Ok(false);
        }
        if let Err(error) = append_known_host(
            &self.host,
            self.port,
            server_public_key,
            &self.known_hosts_path,
        ) {
            let _ = self.app_handle.emit(
                &format!("sftp-error-{}", self.session_id),
                format!("Failed to save host key: {error}"),
            );
        }
        Ok(true)
    }
}

#[cfg(unix)]
fn ensure_private_key_permissions(path: &PathBuf) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mode = metadata.permissions().mode() & 0o777;
    if mode != 0o600 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_private_key_permissions(_path: &PathBuf) -> Result<(), String> {
    Ok(())
}

fn build_client_config(
    keep_alive_interval: Option<u64>,
    profile: ssh_algorithms::NegotiationProfile,
) -> Arc<client::Config> {
    // 使用 russh 的标准 SSH 窗口和包长，SFTP 在其上单独管理并发。
    Arc::new(ssh_algorithms::build_client_config(
        keep_alive_interval,
        profile,
    ))
}

async fn connect_handle<H, A>(
    config: Arc<client::Config>,
    addrs: A,
    handler: H,
    timeout_secs: Option<u64>,
) -> Result<client::Handle<H>, ssh_algorithms::ConnectAttemptError>
where
    H: client::Handler<Error = russh::Error> + Send + 'static,
    A: tokio::net::ToSocketAddrs,
{
    let connect_fut = client::connect(config, addrs, handler);
    if let Some(timeout) = timeout_secs {
        match tokio::time::timeout(Duration::from_secs(timeout), connect_fut).await {
            Ok(Ok(session)) => Ok(session),
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Err(ssh_algorithms::ConnectAttemptError::Timeout),
        }
    } else {
        connect_fut
            .await
            .map_err(ssh_algorithms::ConnectAttemptError::from)
    }
}

async fn connect_stream_handle<H, R>(
    config: Arc<client::Config>,
    stream: R,
    handler: H,
    timeout_secs: Option<u64>,
) -> Result<client::Handle<H>, ssh_algorithms::ConnectAttemptError>
where
    H: client::Handler<Error = russh::Error> + Send + 'static,
    R: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let connect_fut = client::connect_stream(config, stream, handler);
    if let Some(timeout) = timeout_secs {
        match tokio::time::timeout(Duration::from_secs(timeout), connect_fut).await {
            Ok(Ok(session)) => Ok(session),
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Err(ssh_algorithms::ConnectAttemptError::Timeout),
        }
    } else {
        connect_fut
            .await
            .map_err(ssh_algorithms::ConnectAttemptError::from)
    }
}

async fn connect_with_profile_retry<H, F, Fut>(
    app_handle: &AppHandle,
    host: &str,
    port: u16,
    keep_alive_interval: Option<u64>,
    mut attempt: F,
) -> Result<client::Handle<H>, String>
where
    H: client::Handler<Error = russh::Error> + Send + 'static,
    F: FnMut(Arc<client::Config>, ssh_algorithms::NegotiationProfile) -> Fut,
    Fut: Future<Output = Result<client::Handle<H>, ssh_algorithms::ConnectAttemptError>>,
{
    let mut profile = app_handle
        .state::<ssh::SshAppState>()
        .preferred_profile_for_endpoint(host, port);

    loop {
        let client_config = build_client_config(keep_alive_interval, profile);
        match attempt(client_config, profile).await {
            Ok(handle) => {
                app_handle
                    .state::<ssh::SshAppState>()
                    .remember_successful_profile(host, port, profile);
                return Ok(handle);
            }
            Err(error) if ssh_algorithms::should_retry_with_legacy(profile, &error) => {
                profile = ssh_algorithms::NegotiationProfile::LegacyRsaSha1;
            }
            Err(error) => return Err(format!("SFTP Connect Error: {}", error)),
        }
    }
}

pub async fn connect_sftp_legacy(
    app_handle: AppHandle,
    state: SftpAppState,
    shared_session_slot: Option<crate::ssh::SharedSshSessionSlot>,
    pending_hostkey: SftpHostkeys,
    session_id: String,
    config: SshConfig,
) -> Result<SftpConnectionHandle, String> {
    // Active transfers may still own locks from the previous metadata connection.
    // Replacing that connection must not create a second lock for the same path.
    invalidate_session_cache(&state, &session_id);
    state.ug_cache.lock().unwrap().remove(&session_id);

    if let Some(shared_session_slot) = shared_session_slot.as_ref() {
        if let Ok(sftp) = ssh::open_sftp_subsystem_for_session(shared_session_slot).await {
            return Ok(SftpConnectionHandle {
                sftp: Arc::new(sftp),
                session: None,
                jump_session: None,
                keepalive: None,
                transfer_config: Some(config),
                shared_ssh_session: Some(shared_session_slot.clone()),
            });
        }
    }

    connect_dedicated_sftp(
        &app_handle,
        pending_hostkey,
        session_id,
        &config,
        Arc::default(),
    )
    .await
}

async fn connect_dedicated_sftp(
    app_handle: &AppHandle,
    pending_hostkey: SftpHostkeys,
    session_id: String,
    config: &SshConfig,
    verification_started: Arc<AtomicBool>,
) -> Result<SftpConnectionHandle, String> {
    let known_hosts_path = app_known_hosts_path()?;

    let mut jump_session = if let Some(jump) = extract_jump_host(config) {
        let jump_known_hosts_path = app_known_hosts_path()?;
        let jump_session_id = format!("{}::jump", session_id);
        let jump_host = jump.host.clone();
        let jump_port = jump.port;

        let mut jump_handle = connect_with_profile_retry(
            app_handle,
            &jump_host,
            jump_port,
            config.keep_alive_interval,
            |client_config, _profile| {
                let connect_host = jump_host.clone();
                let jump_handler = DummyHandler {
                    app_handle: app_handle.clone(),
                    session_id: jump_session_id.clone(),
                    host: jump_host.clone(),
                    port: jump_port,
                    known_hosts_path: jump_known_hosts_path.clone(),
                    pending_hostkey: pending_hostkey.clone(),
                    parent_session_id: session_id.clone(),
                    verification_started: verification_started.clone(),
                };
                async move {
                    connect_handle(
                        client_config,
                        (connect_host.as_str(), jump_port),
                        jump_handler,
                        jump.connect_timeout,
                    )
                    .await
                }
            },
        )
        .await?;

        ssh::auth::authenticate_session(
            &session_id,
            &mut jump_handle,
            jump.username,
            jump.private_key_path,
            jump.password,
            jump.passphrase,
        )
        .await?;

        Some(jump_handle)
    } else {
        None
    };

    let mut session = if let Some(jump_handle) = jump_session.as_mut() {
        let target_host = config.host.clone();
        let target_port = config.port;
        let target_known_hosts_path = known_hosts_path.clone();
        let mut profile = app_handle
            .state::<ssh::SshAppState>()
            .preferred_profile_for_endpoint(&target_host, target_port);

        loop {
            let handler = DummyHandler {
                app_handle: app_handle.clone(),
                session_id: session_id.clone(),
                host: target_host.clone(),
                port: target_port,
                known_hosts_path: target_known_hosts_path.clone(),
                pending_hostkey: pending_hostkey.clone(),
                parent_session_id: session_id.clone(),
                verification_started: verification_started.clone(),
            };
            let stream = jump_handle
                .channel_open_direct_tcpip(target_host.clone(), target_port as u32, "127.0.0.1", 0)
                .await
                .map_err(|error| format!("SFTP jump tunnel open failed: {}", error))?
                .into_stream();

            let client_config = build_client_config(config.keep_alive_interval, profile);
            match connect_stream_handle(client_config, stream, handler, config.connect_timeout)
                .await
            {
                Ok(session) => {
                    app_handle
                        .state::<ssh::SshAppState>()
                        .remember_successful_profile(&target_host, target_port, profile);
                    break session;
                }
                Err(error) if ssh_algorithms::should_retry_with_legacy(profile, &error) => {
                    profile = ssh_algorithms::NegotiationProfile::LegacyRsaSha1;
                }
                Err(error) => return Err(format!("SFTP Connect Error: {}", error)),
            }
        }
    } else {
        let target_host = config.host.clone();
        let target_port = config.port;
        let target_known_hosts_path = known_hosts_path.clone();

        connect_with_profile_retry(
            app_handle,
            &target_host,
            target_port,
            config.keep_alive_interval,
            |client_config, _profile| {
                let connect_host = target_host.clone();
                let handler = DummyHandler {
                    app_handle: app_handle.clone(),
                    session_id: session_id.clone(),
                    host: target_host.clone(),
                    port: target_port,
                    known_hosts_path: target_known_hosts_path.clone(),
                    pending_hostkey: pending_hostkey.clone(),
                    parent_session_id: session_id.clone(),
                    verification_started: verification_started.clone(),
                };
                async move {
                    connect_handle(
                        client_config,
                        (connect_host.as_str(), target_port),
                        handler,
                        config.connect_timeout,
                    )
                    .await
                }
            },
        )
        .await?
    };

    ssh::auth::authenticate_session(
        &session_id,
        &mut session,
        config.username.clone(),
        config.private_key_path.clone(),
        config.password.clone(),
        config.passphrase.clone(),
    )
    .await?;

    let channel = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel: {}", e))?;

    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("Failed to request sftp subsystem: {}", e))?;

    let sftp = SftpSession::new_with_config(channel.into_stream(), sftp_client_config())
        .await
        .map_err(|e| format!("Failed to init SFTP session: {}", e))?;
    let session = Arc::new(session);
    let jump_session = jump_session.map(Arc::new);
    let keepalive = ssh::supervisor::spawn_keepalive_task(
        session_id,
        ssh_algorithms::effective_keepalive_interval(config.keep_alive_interval),
        session.clone(),
        jump_session.clone(),
    );

    Ok(SftpConnectionHandle {
        sftp: Arc::new(sftp),
        session: Some(session),
        jump_session,
        keepalive,
        transfer_config: None,
        shared_ssh_session: None,
    })
}

pub async fn connect_sftp_runtime(
    app_handle: AppHandle,
    state: SftpAppState,
    shared_session_slot: Option<crate::ssh::SharedSshSessionSlot>,
    pending_hostkey: SftpHostkeys,
    session_id: String,
    config: SshConfig,
) -> Result<crate::session::state::ManagedSftpRuntime, String> {
    let runtime_state = SftpAppState { path_locks: state.path_locks.clone(), ..SftpAppState::new() };
    let handle = connect_sftp_legacy(
        app_handle,
        runtime_state.clone(),
        shared_session_slot,
        pending_hostkey.clone(),
        session_id,
        config,
    )
    .await?;

    Ok(crate::session::state::ManagedSftpRuntime {
        handle: Arc::new(handle),
        pending_hostkeys: pending_hostkey,
        transfer: Default::default(),
        editor: Default::default(),
        state: runtime_state,
    })
}

pub async fn sftp_ls_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
) -> Result<Vec<FileEntry>, String> {
    sftp_ls_legacy(state, &runtime.handle, session_id, path).await
}

pub async fn sftp_default_directory_runtime(
    runtime: &crate::session::state::ManagedSftpRuntime,
) -> Result<String, String> {
    get_sftp_session(&runtime.handle)
        .canonicalize(".")
        .await
        .map_err(|error| format!("Failed to resolve SFTP default directory: {}", error))
}

pub async fn sftp_ls_paged_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<SftpLsPagedResult, String> {
    sftp_ls_paged_legacy(state, &runtime.handle, session_id, path, offset, limit).await
}

pub async fn sftp_read_file_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
) -> Result<String, String> {
    sftp_read_file_legacy(state, &runtime.handle, session_id, path).await
}

pub async fn sftp_write_file_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
    content: String,
    expected_modified: Option<u64>,
    expected_size: Option<u64>,
) -> Result<(), String> {
    sftp_write_file_legacy(
        state,
        &runtime.handle,
        session_id,
        path,
        content,
        expected_modified,
        expected_size,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sftp_drag_download_stream_runtime(
    window: Window,
    runtime: ManagedSftpRuntime,
    cancel: Arc<AtomicBool>,
    session_id: String,
    remote_path: String,
    req_id: String,
    total_size: u64,
    sender: crossbeam_channel::Sender<SftpStreamMessage>,
    completion: crossbeam_channel::Receiver<SftpStreamCompletion>,
) -> Result<(), String> {
    let emit_progress = |current: u64, status: &str, error: Option<String>| {
        let _ = window.emit(
            "sftp-progress",
            ProgressPayload {
                session_id: session_id.clone(),
                id: req_id.clone(),
                direction: "download".to_string(),
                current,
                total: total_size,
                percent: if total_size > 0 {
                    ((current as f64 / total_size as f64) * 100.0).min(100.0) as u8
                } else {
                    0
                },
                status: status.to_string(),
                error,
            },
        );
    };

    let mut downloaded = 0u64;

    let result: Result<(), String> = async {
        ensure_transfer_active(
            &window,
            &cancel,
            &session_id,
            &req_id,
            "download",
            0,
            total_size,
        )?;
        // 拖出时操作系统已绑定文件大小，不能接受另一份大小不同的文件。
        let (handle, attrs) =
            pipeline::initial_download(&window, &runtime, &session_id, &remote_path, &cancel)
                .await?;
        check_download_size(total_size, attrs.size)?;
        downloaded = pipeline::download_with_recovery(
            &window,
            &runtime,
            &session_id,
            &req_id,
            &remote_path,
            &cancel,
            handle,
            attrs,
            DownloadTarget::drag(&sender),
        )
        .await?;
        send_sftp_stream_message(&sender, SftpStreamMessage::End, &cancel).await?;
        wait_for_sftp_stream_completion(&completion, &cancel).await?;
        emit_progress(downloaded, "success", None);
        Ok(())
    }
    .await;

    if let Err(error) = &result {
        let cancelled =
            cancel.load(Ordering::Relaxed) || error.eq_ignore_ascii_case("Transfer cancelled");
        if !cancelled {
            let _ =
                send_sftp_stream_message(&sender, SftpStreamMessage::Error(error.clone()), &cancel)
                    .await;
        }
        emit_progress(
            downloaded,
            if cancelled { "cancelled" } else { "failed" },
            Some(if cancelled {
                "用户取消了下载".to_string()
            } else {
                error.clone()
            }),
        );
    }

    result
}

fn check_download_size(expected: u64, actual: Option<u64>) -> Result<(), String> {
    if actual != Some(expected) {
        return Err("远程文件大小缺失或已变化，请刷新后重新下载".into());
    }
    Ok(())
}

async fn wait_for_sftp_stream_completion(
    completion: &crossbeam_channel::Receiver<SftpStreamCompletion>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        match completion.try_recv() {
            Ok(SftpStreamCompletion::Consumed) => return Ok(()),
            Ok(SftpStreamCompletion::Cancelled) => {
                return Err("Transfer cancelled".to_string());
            }
            Ok(SftpStreamCompletion::Failed(error)) => return Err(error),
            Err(crossbeam_channel::TryRecvError::Empty) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                return Err("下载目标已关闭文件流".to_string());
            }
        }
    }
}

async fn send_sftp_stream_message(
    sender: &crossbeam_channel::Sender<SftpStreamMessage>,
    mut message: SftpStreamMessage,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        match sender.try_send(message) {
            Ok(()) => return Ok(()),
            Err(crossbeam_channel::TrySendError::Full(pending)) => {
                message = pending;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => {
                return Err("Transfer cancelled".to_string());
            }
        }
    }
}

pub async fn sftp_upload_file_runtime(
    window: Window,
    runtime: ManagedSftpRuntime,
    cancel: Arc<AtomicBool>,
    session_id: String,
    local_path: String,
    remote_path: String,
    req_id: String,
) -> Result<(), String> {
    ensure_transfer_active(&window, &cancel, &session_id, &req_id, "upload", 0, 0)?;
    let started = std::time::Instant::now();
    connection_log::append(
        &session_id,
        format!("sftp upload startup request={req_id} stage=open_transport elapsed_ms=0"),
    );
    let transfer_session = traced_transfer_step(
        &cancel,
        transfer_connection(
            window.app_handle(),
            &runtime,
            &runtime.transfer,
            &session_id,
        ),
        &session_id,
        "open_transport",
    )
    .await??;
    let transport = if transfer_session.shared_ssh_session.is_some() {
        "shared"
    } else {
        "dedicated"
    };
    connection_log::append(&session_id, format!("sftp upload transport={transport}"));

    ensure_transfer_active(&window, &cancel, &session_id, &req_id, "upload", 0, 0)?;

    let result = upload_file(
        window,
        &runtime,
        &transfer_session,
        started,
        cancel,
        session_id,
        local_path,
        remote_path,
        req_id,
    )
    .await;
    retire_failed_transport(&runtime.transfer, &transfer_session, &result);
    result
}

pub async fn disconnect_sftp_runtime(
    runtime: Option<crate::session::state::ManagedSftpRuntime>,
    session_id: String,
) -> Result<(), String> {
    if let Some(runtime) = runtime {
        // actor 已等待传输任务退出，此时关闭独立连接及目录连接。
        for cache in [&runtime.transfer, &runtime.editor] {
            let transfer = cache.lock().await.take();
            if let Some(handle) = transfer.and_then(Arc::into_inner) {
                close_sftp_handle(handle).await;
            }
        }
        if let Some(handle) = Arc::into_inner(runtime.handle) {
            close_sftp_handle(handle).await;
        }
        cleanup_session_state(&runtime.state, &session_id);
        Ok(())
    } else {
        Ok(())
    }
}

pub async fn sftp_exists_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
) -> Result<bool, String> {
    sftp_exists_legacy(state, &runtime.handle, session_id, path).await
}

pub async fn sftp_mkdir_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
) -> Result<(), String> {
    sftp_mkdir_legacy(state, &runtime.handle, session_id, path).await
}

pub async fn sftp_rename_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    from_path: String,
    to_path: String,
) -> Result<(), String> {
    sftp_rename_legacy(state, &runtime.handle, session_id, from_path, to_path).await
}

pub async fn sftp_remove_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
    is_dir: bool,
) -> Result<(), String> {
    sftp_remove_legacy(state, &runtime.handle, session_id, path, is_dir).await
}

pub async fn sftp_chmod_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
    permissions: u32,
) -> Result<(), String> {
    sftp_chmod_legacy(state, &runtime.handle, session_id, path, permissions).await
}

pub async fn sftp_stat_runtime(
    state: &SftpAppState,
    runtime: &crate::session::state::ManagedSftpRuntime,
    session_id: String,
    path: String,
) -> Result<FileEntry, String> {
    sftp_stat_legacy(state, &runtime.handle, session_id, path).await
}

#[tauri::command]
pub async fn connect_sftp(
    app_handle: AppHandle,
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    state: tauri::State<'_, SftpAppState>,
    _ssh_state: tauri::State<'_, crate::ssh::SshAppState>,
    session_id: String,
    config: SshConfig,
) -> Result<(), String> {
    supervisor
        .connect_sftp(app_handle, state.inner().clone(), session_id, config)
        .await
}

#[derive(Clone, serde::Serialize)]
pub struct FileEntry {
    name: String,
    is_dir: bool,
    size: u64,
    modified: u64,
    permissions: u32,
    owner: Option<String>,
    group: Option<String>,
    editable: bool,
    language: String,
}

#[derive(serde::Serialize)]
pub struct SftpLsPagedResult {
    items: Vec<FileEntry>,
    offset: usize,
    limit: usize,
    next_offset: usize,
    has_more: bool,
    total: usize,
    total_known: bool,
}

#[derive(serde::Serialize)]
pub struct SftpOpenTextFileResult {
    content: String,
    file: FileEntry,
    cas_token: String,
    encoding: String,
    line_ending: String,
}

#[derive(serde::Serialize)]
pub struct SftpSaveTextFileResult {
    file: FileEntry,
    cas_token: String,
    encoding: String,
    line_ending: String,
}

fn get_sftp_session(handle: &SftpConnectionHandle) -> Arc<SftpSession> {
    handle.sftp.clone()
}

// TCP 仍存活时 SFTP 子系统也可能失效。仅淘汰本次使用的连接，
// 其他任务所持的 Arc 继续有效，迟到的失败不能清掉已重建的连接。
fn retire_failed_transport<T>(
    cache: &SftpConnectionCache,
    handle: &Arc<SftpConnectionHandle>,
    result: &Result<T, String>,
) {
    let Err(error) = result else { return };
    if !pipeline::retryable(error) {
        return;
    }
    if let Ok(mut cached) = cache.try_lock() {
        if cached
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, handle))
        {
            *cached = None;
        }
    }
}

// 目录浏览保持低成本的 SSH 复用。文件传输懒加载独立 TCP 连接，
// 避免大文件占满终端 SSH 发送队列；只在建连时持锁，传输本身可以并行。
async fn transfer_connection(
    app: &AppHandle,
    runtime: &ManagedSftpRuntime,
    cache: &SftpConnectionCache,
    session_id: &str,
) -> Result<Arc<SftpConnectionHandle>, String> {
    let base = &runtime.handle;
    let Some(config) = base.transfer_config.as_ref() else {
        return Ok(base.clone());
    };
    let mut cached = cache.lock().await;
    if let Some(handle) = cached.as_ref() {
        if handle.session.as_ref().is_some_and(|s| !s.is_closed())
            && handle.jump_session.as_ref().is_none_or(|s| !s.is_closed())
        {
            return Ok(handle.clone());
        }
    }
    *cached = None;
    // 仅持有已认证会话且没有可复用凭据时，保持原有共享通道能力。
    if config.private_key_path.as_deref().is_none_or(str::is_empty)
        && config.password.as_deref().is_none_or(str::is_empty)
    {
        connection_log::append(
            session_id,
            "sftp transport=shared reason=no_reusable_credentials",
        );
        return Ok(base.clone());
    }
    let verification_started = Arc::new(AtomicBool::new(false));
    let handshake = connect_dedicated_sftp(
        app,
        runtime.pending_hostkeys.clone(),
        session_id.to_string(),
        config,
        verification_started.clone(),
    );
    // 限制 SSH 认证及子系统初始化的整体等待，兼容拒绝第二条 TCP 连接的服务器。
    let deadline = Duration::from_secs(
        config
            .connect_timeout
            .unwrap_or(10)
            .saturating_mul(2)
            .saturating_add(60),
    );
    let connected = match tokio::time::timeout(deadline, handshake).await {
        Ok(Ok(handle)) => handle,
        Ok(Err(error)) if verification_started.load(Ordering::Acquire) => return Err(error),
        Err(_) if verification_started.load(Ordering::Acquire) => {
            return Err("SFTP connection timed out".into())
        }
        _ => {
            connection_log::append(
                session_id,
                "sftp transport=shared reason=dedicated_connection_unavailable",
            );
            return Ok(base.clone());
        }
    };
    let connected = Arc::new(connected);
    *cached = Some(connected.clone());
    connection_log::append(session_id, "sftp transport=dedicated connected");
    Ok(connected)
}

async fn open_raw_sftp_subsystem_for_client_session(
    session: &client::Handle<DummyHandler>,
) -> Result<RawTransferSftpSession, String> {
    let channel = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open shared SSH channel: {}", e))?;

    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("Failed to request shared sftp subsystem: {}", e))?;

    let raw = RawSftpSession::new_with_config(channel.into_stream(), sftp_client_config());
    configure_raw_transfer_session(raw).await
}

async fn open_raw_sftp_subsystem_for_shared_session(
    shared_session_slot: &crate::ssh::SharedSshSessionSlot,
) -> Result<RawTransferSftpSession, String> {
    let shared_session = shared_session_slot
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "SSH session not ready for SFTP reuse".to_string())?;

    let channel = {
        let session = shared_session.lock().await;
        session
            .channel_open_session()
            .await
            .map_err(|e| format!("Failed to open shared SSH channel: {}", e))?
    };

    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("Failed to request shared sftp subsystem: {}", e))?;

    let raw = RawSftpSession::new_with_config(channel.into_stream(), sftp_client_config());
    configure_raw_transfer_session(raw).await
}

pub(crate) async fn open_ai_query_session(
    slot: &crate::ssh::SharedSshSessionSlot,
) -> Result<(RawSftpSession, u32), String> {
    let session = open_raw_sftp_subsystem_for_shared_session(slot).await?;
    let read_limit = session.max_read_len.unwrap_or(16_384).min(16_384);
    let packet_limit = session
        .max_packet_len
        .map_or(read_limit, |limit| limit.saturating_sub(64));
    Ok((session.raw, read_limit.min(packet_limit).max(1) as u32))
}

async fn configure_raw_transfer_session(
    mut raw: RawSftpSession,
) -> Result<RawTransferSftpSession, String> {
    let version = raw
        .init()
        .await
        .map_err(|e| format!("SFTP init failed: {e}"))?;
    let supports = |name: &str| version.extensions.get(name).is_some_and(|v| v == "1");
    let fsync = supports("fsync@openssh.com");
    let limits = if supports("limits@openssh.com") {
        raw.limits().await.ok()
    } else {
        None
    };
    let max_write_len = limits
        .as_ref()
        .and_then(|limits| usize::try_from(limits.max_write_len).ok())
        .filter(|length| *length > 0);
    let max_read_len = limits
        .as_ref()
        .and_then(|limits| usize::try_from(limits.max_read_len).ok())
        .filter(|length| *length > 0);
    let max_packet_len = limits
        .as_ref()
        .and_then(|limits| usize::try_from(limits.max_packet_len).ok())
        .filter(|length| *length > 0);
    if let Some(limits) = limits {
        raw.set_limits(limits.into());
    }

    Ok(RawTransferSftpSession {
        raw,
        fsync,
        max_write_len,
        max_read_len,
        max_packet_len,
    })
}

async fn open_raw_sftp_subsystem_for_transfer(
    client_session: Option<&Arc<client::Handle<DummyHandler>>>,
    shared_session: Option<&crate::ssh::SharedSshSessionSlot>,
) -> Result<RawTransferSftpSession, String> {
    if let Some(shared_session) = shared_session {
        return open_raw_sftp_subsystem_for_shared_session(shared_session).await;
    }
    if let Some(client_session) = client_session {
        return open_raw_sftp_subsystem_for_client_session(client_session).await;
    }
    Err("SFTP connection cannot open a parallel transfer channel".to_string())
}

async fn open_paged_directory_session(
    handle: &SftpConnectionHandle,
) -> Result<Arc<RawSftpSession>, String> {
    if let Some(shared_session_slot) = handle.shared_ssh_session.as_ref() {
        return open_raw_sftp_subsystem_for_shared_session(shared_session_slot)
            .await
            .map(|transfer| Arc::new(transfer.raw));
    }

    if let Some(session) = handle.session.as_ref() {
        return open_raw_sftp_subsystem_for_client_session(session)
            .await
            .map(|transfer| Arc::new(transfer.raw));
    }

    Err("SFTP connection cannot open a paged directory channel".to_string())
}

fn cache_key(session_id: &str, path: &str) -> String {
    format!("{}::{}", session_id, path)
}

fn close_directory_pager(pager: DirectoryPagerState) {
    let _ = pager.raw_sftp.close_session();
}

fn take_session_dir_pagers(state: &SftpAppState, session_id: &str) -> Vec<DirectoryPagerState> {
    let prefix = format!("{}::", session_id);
    let mut pagers = state.dir_pagers.lock().unwrap();
    let keys = pagers
        .keys()
        .filter(|key| key.starts_with(&prefix))
        .cloned()
        .collect::<Vec<_>>();

    keys.into_iter()
        .filter_map(|key| pagers.remove(&key))
        .collect::<Vec<_>>()
}

fn take_dir_pager(state: &SftpAppState, pager_key: &str) -> Option<DirectoryPagerState> {
    state.dir_pagers.lock().unwrap().remove(pager_key)
}

fn invalidate_session_cache(state: &SftpAppState, session_id: &str) {
    let mut cache = state.list_cache.lock().unwrap();
    cache.retain(|key, _| !key.starts_with(&format!("{}::", session_id)));
    drop(cache);

    for pager in take_session_dir_pagers(state, session_id) {
        close_directory_pager(pager);
    }
}

fn append_known_host(host: &str, port: u16, key: &PublicKey, path: &PathBuf) -> Result<(), String> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;

    let host_spec = if port == 22 {
        host.to_string()
    } else {
        format!("[{}]:{}", host, port)
    };

    let key_string = key.to_openssh().map_err(|e| e.to_string())?;
    writeln!(file, "{} {}", host_spec, key_string).map_err(|e| e.to_string())?;
    Ok(())
}

fn app_known_hosts_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Could not find home directory".to_string())?;
    let app_dir = home.join(".duskterm");
    std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
    let known_hosts = app_dir.join("known_hosts");
    if !known_hosts.exists() {
        std::fs::write(&known_hosts, "").map_err(|e| e.to_string())?;
    }
    let _ = ensure_private_key_permissions(&known_hosts);
    Ok(known_hosts)
}

fn normalize_lock_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        path.to_string()
    } else {
        trimmed.to_string()
    }
}

fn mutation_lock_key(session_id: &str, path: &str) -> String {
    format!("{}::{}", session_id, normalize_lock_path(path))
}

async fn acquire_path_lock(
    state: &SftpAppState,
    session_id: &str,
    path: &str,
) -> OwnedMutexGuard<()> {
    let key = mutation_lock_key(session_id, path);
    let lock = {
        let mut locks = state.path_locks.lock().unwrap();
        locks
            .entry(key)
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    };
    lock.lock_owned().await
}

async fn acquire_path_locks(
    state: &SftpAppState,
    session_id: &str,
    paths: &[&str],
) -> Vec<OwnedMutexGuard<()>> {
    let mut keys = paths
        .iter()
        .map(|path| mutation_lock_key(session_id, path))
        .collect::<Vec<_>>();
    keys.sort();
    keys.dedup();

    let locks = {
        let mut map = state.path_locks.lock().unwrap();
        keys.into_iter()
            .map(|key| {
                map.entry(key)
                    .or_insert_with(|| Arc::new(AsyncMutex::new(())))
                    .clone()
            })
            .collect::<Vec<_>>()
    };

    let mut guards = Vec::with_capacity(locks.len());
    for lock in locks {
        guards.push(lock.lock_owned().await);
    }
    guards
}

async fn read_remote_size_with_retry(
    sftp: &SftpSession,
    path: &str,
    retries: usize,
    delay_ms: u64,
) -> Result<u64, String> {
    for _ in 0..retries {
        match sftp.metadata(path).await {
            Ok(stat) => return stat.size.ok_or_else(|| "Stat Error: missing size".into()),
            Err(error) if pipeline::retryable(&error.to_string()) => {
                return Err(format!("Stat Error: {error}"));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(delay_ms)).await,
        }
    }
    Err(format!("Stat Error: {}", path))
}

async fn remote_metadata_if_exists(
    sftp: &SftpSession,
    path: &str,
) -> Result<Option<FileAttributes>, String> {
    match sftp.metadata(path).await {
        Ok(metadata) => Ok(Some(metadata)),
        Err(SftpClientError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
            Ok(None)
        }
        Err(error) => Err(format!("Stat Error: {}", error)),
    }
}

#[cfg(unix)]
fn local_permissions_from_metadata(metadata: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn local_permissions_from_metadata(_metadata: &std::fs::Metadata) -> Option<u32> {
    None
}

async fn promote_local_download(
    temp_path: &Path,
    target_path: &Path,
    backup_path: &Path,
) -> Result<(), String> {
    let had_original = match tokio::fs::metadata(target_path).await {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(format!("Target metadata Error: {}", error)),
    };

    if had_original {
        tokio::fs::rename(target_path, backup_path)
            .await
            .map_err(|error| format!("Local backup Error: {}", error))?;
    }

    if let Err(error) = tokio::fs::rename(temp_path, target_path).await {
        let rollback_error = if had_original {
            tokio::fs::rename(backup_path, target_path).await.err()
        } else {
            None
        };
        return Err(match rollback_error {
            Some(rollback_error) => format!(
                "Local promote Error: {}; rollback Error: {}",
                error, rollback_error
            ),
            None => format!("Local promote Error: {}", error),
        });
    }

    if had_original {
        let _ = tokio::fs::remove_file(backup_path).await;
    }
    Ok(())
}

async fn read_remote_text(sftp: &SftpSession, path: &str) -> Option<String> {
    // /etc/passwd 和 /etc/group 仅用于显示名称，不能让异常文件无限占用内存。
    const MAX_ACCOUNT_FILE_BYTES: u64 = 8 * 1024 * 1024;
    let file = sftp.open(path).await.ok()?;
    let mut contents = Vec::with_capacity(SFTP_FALLBACK_READ_SIZE);
    file.take(MAX_ACCOUNT_FILE_BYTES + 1)
        .read_to_end(&mut contents)
        .await
        .ok()?;
    if contents.len() as u64 > MAX_ACCOUNT_FILE_BYTES {
        return None;
    }
    String::from_utf8(contents).ok()
}

fn ensure_inline_editor_file_size(path: &str, size: u64) -> Result<(), String> {
    if size <= MAX_INLINE_EDITOR_FILE_BYTES {
        return Ok(());
    }

    Err(format!(
        "Inline editor limit exceeded: {} is too large ({} bytes). Please download it or use an external editor.",
        path, size
    ))
}

pub(crate) fn build_text_cas_token(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{:02x}", byte);
    }
    format!("sha256:{}", hex)
}

#[derive(Clone)]
struct EditableText {
    content: String,
    encoding: &'static str,
    line_ending: &'static str,
}

struct EncodedEditableText {
    bytes: Vec<u8>,
    encoding: &'static str,
    line_ending: &'static str,
}

fn normalize_editor_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn detect_line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "crlf"
    } else if text.contains('\r') {
        "cr"
    } else {
        "lf"
    }
}

fn decode_editable_text(bytes: &[u8]) -> Result<EditableText, String> {
    let (decoded, encoding) = if let Some(payload) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        (
            String::from_utf8(payload.to_vec())
                .map_err(|_| "Read Error: invalid UTF-8 BOM text".to_string())?,
            "utf-8-bom",
        )
    } else if let Some(payload) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let decoded = UTF_16LE
            .decode_without_bom_handling_and_without_replacement(payload)
            .ok_or_else(|| "Read Error: invalid UTF-16 LE text".to_string())?;
        (decoded.into_owned(), "utf-16le")
    } else if let Some(payload) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let decoded = UTF_16BE
            .decode_without_bom_handling_and_without_replacement(payload)
            .ok_or_else(|| "Read Error: invalid UTF-16 BE text".to_string())?;
        (decoded.into_owned(), "utf-16be")
    } else {
        if is_probably_binary(bytes) {
            return Err(
                "Read Error: file contains binary content and cannot be edited here".to_string(),
            );
        }
        if let Ok(text) = std::str::from_utf8(bytes) {
            (text.to_string(), "utf-8")
        } else if let Some(text) = GBK.decode_without_bom_handling_and_without_replacement(bytes) {
            (text.into_owned(), "gbk")
        } else {
            let (text, _, _) = WINDOWS_1252.decode(bytes);
            (text.into_owned(), "windows-1252")
        }
    };

    let line_ending = detect_line_ending(&decoded);
    Ok(EditableText {
        content: normalize_editor_newlines(&decoded),
        encoding,
        line_ending,
    })
}

fn encode_editable_text(
    content: &str,
    encoding: &'static str,
    line_ending: &'static str,
) -> Result<EncodedEditableText, String> {
    let normalized = normalize_editor_newlines(content);
    let text = match line_ending {
        "crlf" => normalized.replace('\n', "\r\n"),
        "cr" => normalized.replace('\n', "\r"),
        _ => normalized,
    };

    let bytes = match encoding {
        "utf-8-bom" => {
            let mut bytes = Vec::with_capacity(text.len() + 3);
            bytes.extend_from_slice(&[0xef, 0xbb, 0xbf]);
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        "utf-16le" | "utf-16be" => {
            let mut bytes = Vec::with_capacity(text.encode_utf16().count() * 2 + 2);
            bytes.extend_from_slice(if encoding == "utf-16le" {
                &[0xff, 0xfe]
            } else {
                &[0xfe, 0xff]
            });
            for unit in text.encode_utf16() {
                let encoded_unit = if encoding == "utf-16le" {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                bytes.extend_from_slice(&encoded_unit);
            }
            bytes
        }
        "gbk" | "windows-1252" => {
            let codec = if encoding == "gbk" { GBK } else { WINDOWS_1252 };
            let (encoded, _, had_errors) = codec.encode(&text);
            if had_errors {
                return Err(format!(
                    "Save Error: content cannot be encoded as {}",
                    encoding
                ));
            }
            encoded.into_owned()
        }
        _ => text.into_bytes(),
    };

    Ok(EncodedEditableText {
        bytes,
        encoding,
        line_ending,
    })
}

async fn read_remote_editable_bytes(sftp: &SftpSession, path: &str) -> Result<Vec<u8>, String> {
    read_remote_editable_bytes_sequential(sftp, path, None, MAX_INLINE_EDITOR_FILE_BYTES).await
}

async fn read_remote_editable_bytes_sequential(
    sftp: &SftpSession,
    path: &str,
    expected_size: Option<u64>,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let file = sftp
        .open(path)
        .await
        .map_err(|e| format!("Open Error: {}", e))?;
    let mut limited = file.take(max_bytes + 1);
    let capacity = expected_size
        .unwrap_or(0)
        .saturating_add(1)
        .min(max_bytes + 1) as usize;
    let mut contents = Vec::with_capacity(capacity);
    limited
        .read_to_end(&mut contents)
        .await
        .map_err(|e| format!("Read Error: {}", e))?;
    if contents.len() as u64 > max_bytes && max_bytes == AI_EDIT_MAX_BYTES {
        return Err("CAS mismatch: remote file exceeds the edit limit".into());
    }
    ensure_inline_editor_file_size(path, contents.len() as u64)?;
    Ok(contents)
}

async fn read_remote_editable_text(sftp: &SftpSession, path: &str) -> Result<EditableText, String> {
    let bytes = read_remote_editable_bytes(sftp, path).await?;
    decode_editable_text(&bytes)
}

fn file_entry_from_attrs(
    file_name: String,
    attrs: &FileAttributes,
    passwd_map: &HashMap<u32, String>,
    group_map: &HashMap<u32, String>,
) -> FileEntry {
    FileEntry {
        editable: !attrs.is_dir() && is_supported_text_path(&file_name),
        language: text_language_for_path(&file_name)
            .unwrap_or("plaintext")
            .to_string(),
        name: file_name,
        is_dir: attrs.is_dir(),
        size: attrs.size.unwrap_or(0),
        modified: attrs.mtime.unwrap_or(0) as u64,
        permissions: attrs.permissions.unwrap_or(0),
        owner: attrs.uid.and_then(|uid| passwd_map.get(&uid).cloned()),
        group: attrs.gid.and_then(|gid| group_map.get(&gid).cloned()),
    }
}

fn sort_file_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| a.name.cmp(&b.name));
}

fn combine_paged_entries(pager: &DirectoryPagerState) -> Vec<FileEntry> {
    let mut combined = pager.directories.clone();
    combined.extend(pager.files.iter().cloned());
    combined
}

async fn read_next_directory_batch(
    state: &SftpAppState,
    session_id: &str,
    sftp: &SftpSession,
    raw_sftp: &RawSftpSession,
    directory_handle: &str,
) -> Result<(Vec<FileEntry>, bool), String> {
    let (passwd_map, group_map) = get_ug_maps(state, session_id, sftp).await;

    match raw_sftp.readdir(directory_handle).await {
        Ok(name) => {
            let items = name
                .files
                .into_iter()
                .filter(|entry| entry.filename != "." && entry.filename != "..")
                .map(|entry| {
                    file_entry_from_attrs(entry.filename, &entry.attrs, &passwd_map, &group_map)
                })
                .collect::<Vec<_>>();
            Ok((items, false))
        }
        Err(SftpClientError::Status(status)) if status.status_code == StatusCode::Eof => {
            Ok((Vec::new(), true))
        }
        Err(error) => Err(format!("LS Error: {}", error)),
    }
}

async fn verify_remote_bytes_with_retry(
    io: &EditorIo,
    sftp: &SftpSession,
    path: &str,
    expected: &[u8],
    retries: usize,
    delay_ms: u64,
) -> Result<(), String> {
    let mut reason = String::new();
    for attempt in 0..retries {
        if attempt > 0 {
            transfer_step(
                &io.cancel,
                tokio::time::sleep(Duration::from_millis(delay_ms)),
            )
            .await?;
        }
        let size = expected.len() as u64;
        match io.read(sftp, path, Some(size), size).await {
            Ok(bytes) if bytes == expected => return Ok(()),
            Ok(bytes) => {
                reason = format!("observed length {}, expected length {size}", bytes.len())
            }
            Err(error) => {
                // 只为短暂的内容不一致重试，网络超时不能再叠加多轮等待。
                if io.cancel.load(Ordering::Relaxed)
                    || error.contains("timed out")
                    || error.contains("Timeout")
                {
                    return Err(error);
                }
                reason = error;
            }
        }
    }
    Err(format!("Write verification failed after retry: {reason}"))
}

async fn load_passwd_map(sftp: &SftpSession) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let contents = if let Some(text) = read_remote_text(sftp, "/etc/passwd").await {
        text
    } else {
        return map;
    };
    for line in contents.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 3 {
            continue;
        }
        if let Ok(uid) = parts[2].parse::<u32>() {
            map.insert(uid, parts[0].to_string());
        }
    }
    map
}

async fn load_group_map(sftp: &SftpSession) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let contents = if let Some(text) = read_remote_text(sftp, "/etc/group").await {
        text
    } else {
        return map;
    };
    for line in contents.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 3 {
            continue;
        }
        if let Ok(gid) = parts[2].parse::<u32>() {
            map.insert(gid, parts[0].to_string());
        }
    }
    map
}

async fn get_ug_maps(state: &SftpAppState, session_id: &str, sftp: &SftpSession) -> UserGroupMaps {
    let cached = {
        let cache = state.ug_cache.lock().unwrap();
        cache.get(session_id).cloned()
    };
    if let Some(c) = cached {
        return c;
    }
    let (p_map, g_map) = tokio::join!(load_passwd_map(sftp), load_group_map(sftp));
    let maps = (Arc::new(p_map), Arc::new(g_map));
    state
        .ug_cache
        .lock()
        .unwrap()
        .insert(session_id.to_string(), maps.clone());
    maps
}

pub async fn sftp_ls_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
) -> Result<Vec<FileEntry>, String> {
    let sftp = get_sftp_session(handle);

    let entries = sftp
        .read_dir(&path)
        .await
        .map_err(|e| format!("LS Error: {}", e))?;

    let (passwd_map, group_map) = get_ug_maps(&state, &session_id, &sftp).await;

    let mut result = Vec::new();
    for entry in entries {
        let file_name = entry.file_name().to_string();
        if file_name == "." || file_name == ".." {
            continue;
        }

        result.push(file_entry_from_attrs(
            file_name,
            &entry.metadata(),
            &passwd_map,
            &group_map,
        ));
    }

    result.sort_by(|a, b| {
        if a.is_dir == b.is_dir {
            a.name.cmp(&b.name)
        } else {
            b.is_dir.cmp(&a.is_dir)
        }
    });

    // 写入缓存并限制每个 session 的目录缓存条目数，防止内存泄漏
    {
        let mut cache = state.list_cache.lock().unwrap();
        cache.insert(cache_key(&session_id, &path), result.clone());

        let prefix = format!("{}::", &session_id);
        let session_keys: Vec<String> = cache
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        if session_keys.len() > MAX_LIST_CACHE_PER_SESSION {
            let remove_count = session_keys.len() - MAX_LIST_CACHE_PER_SESSION;
            for key in session_keys.iter().take(remove_count) {
                cache.remove(key);
            }
        }
    }

    Ok(result)
}

#[tauri::command]
pub async fn sftp_ls(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
) -> Result<Vec<FileEntry>, String> {
    supervisor.list_sftp_dir(session_id, path).await
}

async fn sftp_ls_paged_streaming(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<SftpLsPagedResult, String> {
    let safe_offset = offset.unwrap_or(0);
    let safe_limit = limit.unwrap_or(200).max(1).min(1000);
    let pager_key = cache_key(&session_id, &path);
    let target_end = safe_offset.saturating_add(safe_limit);

    if safe_offset == 0 {
        for pager in take_session_dir_pagers(state, &session_id) {
            close_directory_pager(pager);
        }
    }

    loop {
        let current = {
            let pagers = state.dir_pagers.lock().unwrap();
            pagers.get(&pager_key).map(|pager| {
                (
                    combine_paged_entries(pager),
                    pager.exhausted,
                    pager.raw_sftp.clone(),
                    pager.directory_handle.clone(),
                )
            })
        };

        if let Some((buffered, exhausted, raw_sftp, directory_handle)) = current {
            if exhausted || buffered.len() >= target_end {
                let total = buffered.len();
                let start = safe_offset.min(total);
                let end = (start + safe_limit).min(total);
                if exhausted {
                    if let Some(pager) = take_dir_pager(state, &pager_key) {
                        close_directory_pager(pager);
                    }
                }
                return Ok(SftpLsPagedResult {
                    items: buffered[start..end].to_vec(),
                    offset: start,
                    limit: safe_limit,
                    next_offset: end,
                    has_more: !exhausted || end < total,
                    total,
                    total_known: exhausted,
                });
            }

            let sftp = get_sftp_session(handle);
            let (next_items, exhausted) = read_next_directory_batch(
                state,
                &session_id,
                &sftp,
                raw_sftp.as_ref(),
                &directory_handle,
            )
            .await?;

            let mut pagers = state.dir_pagers.lock().unwrap();
            let pager = pagers
                .get_mut(&pager_key)
                .ok_or_else(|| "Directory pager lost during pagination".to_string())?;
            let (mut directories, mut files): (Vec<_>, Vec<_>) =
                next_items.into_iter().partition(|entry| entry.is_dir);
            pager.directories.extend(directories.drain(..));
            pager.files.extend(files.drain(..));
            sort_file_entries(&mut pager.directories);
            sort_file_entries(&mut pager.files);
            pager.exhausted = exhausted;
            continue;
        }

        let raw_sftp = open_paged_directory_session(handle).await?;
        let directory_handle = raw_sftp
            .opendir(&path)
            .await
            .map_err(|e| format!("LS Error: {}", e))?
            .handle;

        state.dir_pagers.lock().unwrap().insert(
            pager_key.clone(),
            DirectoryPagerState {
                raw_sftp,
                directory_handle,
                directories: Vec::new(),
                files: Vec::new(),
                exhausted: false,
            },
        );
    }
}

fn slice_paged_entries(entries: &[FileEntry], offset: usize, limit: usize) -> SftpLsPagedResult {
    let total = entries.len();
    let start = offset.min(total);
    let end = start.saturating_add(limit).min(total);
    SftpLsPagedResult {
        items: entries[start..end].to_vec(),
        offset: start,
        limit,
        next_offset: end,
        has_more: end < total,
        total,
        total_known: true,
    }
}

pub async fn sftp_ls_paged_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<SftpLsPagedResult, String> {
    let safe_offset = offset.unwrap_or(0);
    let safe_limit = limit.unwrap_or(200).max(1).min(1000);
    let pager_key = cache_key(&session_id, &path);

    if safe_offset > 0 {
        let cached = state.list_cache.lock().unwrap().get(&pager_key).cloned();
        if let Some(entries) = cached {
            return Ok(slice_paged_entries(&entries, safe_offset, safe_limit));
        }
    } else {
        state.list_cache.lock().unwrap().remove(&pager_key);
    }

    match sftp_ls_paged_streaming(
        state,
        handle,
        session_id.clone(),
        path.clone(),
        Some(safe_offset),
        Some(safe_limit),
    )
    .await
    {
        Ok(result) => Ok(result),
        Err(streaming_error) => {
            for pager in take_session_dir_pagers(state, &session_id) {
                close_directory_pager(pager);
            }
            let entries = sftp_ls_legacy(state, handle, session_id, path)
                .await
                .map_err(|fallback_error| {
                    format!(
                        "{}; fallback directory listing failed: {}",
                        streaming_error, fallback_error
                    )
                })?;
            Ok(slice_paged_entries(&entries, safe_offset, safe_limit))
        }
    }
}

#[tauri::command]
pub async fn sftp_ls_paged(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<SftpLsPagedResult, String> {
    supervisor
        .list_sftp_dir_paged(session_id, path, offset, limit)
        .await
}

pub async fn sftp_read_file_legacy(
    _state: &SftpAppState,
    handle: &SftpConnectionHandle,
    _session_id: String,
    path: String,
) -> Result<String, String> {
    ensure_editable_text_path(&path)?;
    let sftp = get_sftp_session(handle);
    read_remote_editable_text(&sftp, &path)
        .await
        .map(|text| text.content)
}

#[tauri::command]
pub async fn sftp_read_file(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
) -> Result<String, String> {
    supervisor.read_sftp_file(session_id, path).await
}

pub async fn sftp_open_text_file_runtime(
    request: EditorRequest,
    runtime: ManagedSftpRuntime,
    cancel: Arc<AtomicBool>,
    session_id: String,
    path: String,
) -> Result<SftpOpenTextFileResult, String> {
    ensure_editable_text_path(&path)?;
    let start = std::time::Instant::now();
    let (handle, io) = EditorIo::connect(request, &runtime, &session_id, 0, cancel).await?;
    io.log(&session_id, "open_transport", start);
    let sftp = &handle.sftp;
    let result = io
        .step(async {
            // 同一路径的保存替换可能短暂移走原文件。只锁住读取快照所需的时间。
            let snapshot = async {
                let _guard = acquire_path_lock(&runtime.state, &session_id, &path).await;
                let attrs = sftp
                    .metadata(&path)
                    .await
                    .map_err(|e| format!("Stat Error: {e}"))?;
                ensure_inline_editor_file_size(&path, attrs.size.unwrap_or(0))?;
                let bytes = io
                    .read(sftp, &path, attrs.size, MAX_INLINE_EDITOR_FILE_BYTES)
                    .await?;
                Ok::<_, String>((attrs, bytes))
            };
            let (snapshot, (passwd_map, group_map)) =
                tokio::join!(snapshot, get_ug_maps(&runtime.state, &session_id, sftp));
            let (attrs, original_bytes) = snapshot?;
            io.log(&session_id, "read", start);
            let decoded = decode_editable_text(&original_bytes)?;
            let file_name = Path::new(&path)
                .file_name()
                .and_then(|v| v.to_str())
                .unwrap_or(&path)
                .to_string();
            Ok(SftpOpenTextFileResult {
                cas_token: build_text_cas_token(&original_bytes),
                content: decoded.content,
                file: file_entry_from_attrs(file_name, &attrs, &passwd_map, &group_map),
                encoding: decoded.encoding.to_string(),
                line_ending: decoded.line_ending.to_string(),
            })
        })
        .await;
    io.log(
        &session_id,
        if result.is_ok() {
            "opened"
        } else {
            "open_failed"
        },
        start,
    );
    retire_failed_transport(&runtime.editor, &handle, &result);
    result
}

#[tauri::command]
pub async fn sftp_open_text_file(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    app: AppHandle,
    req_id: Option<String>,
    size_hint: Option<u64>,
    session_id: String,
    path: String,
) -> Result<SftpOpenTextFileResult, String> {
    supervisor
        .open_sftp_text_file(
            EditorRequest::new(app, req_id, size_hint)?,
            session_id,
            path,
        )
        .await
}

async fn write_text_file_internal(
    state: &SftpAppState,
    sftp: Arc<SftpSession>,
    session_id: String,
    path: String,
    content: String,
    expected_modified: Option<u64>,
    expected_size: Option<u64>,
    expected_cas_token: Option<&str>,
    check_live: Option<&(dyn Fn() -> Result<(), String> + Send + Sync)>,
    io: &EditorIo,
) -> Result<EncodedEditableText, String> {
    ensure_editable_text_path(&path)?;

    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Invalid filename or path".into());
    }

    let _path_guard = io
        .step(async { Ok(acquire_path_lock(state, &session_id, trimmed).await) })
        .await?;
    if let Some(check_live) = check_live {
        check_live()?;
    }
    let max_bytes = if check_live.is_some() {
        AI_EDIT_MAX_BYTES
    } else {
        MAX_INLINE_EDITOR_FILE_BYTES
    };

    let (parent_dir, base_name) = if let Some((dir, name)) = trimmed.rsplit_once('/') {
        if !dir.is_empty() {
            (dir.to_string(), name.to_string())
        } else {
            ("/".to_string(), name.to_string())
        }
    } else {
        ("".to_string(), trimmed.to_string())
    };

    let nonce = uuid::Uuid::new_v4().simple();
    let temp_name = format!(".{base_name}.tmp.{nonce}");
    let temp_path = if parent_dir == "/" {
        format!("/{}", temp_name)
    } else if parent_dir.is_empty() {
        temp_name
    } else {
        format!("{}/{}", parent_dir, temp_name)
    };

    let original_meta = io.step(remote_metadata_if_exists(&sftp, &path)).await?;
    let original_exists = original_meta.is_some();
    let original_permissions = original_meta.as_ref().and_then(|m| m.permissions);

    if check_live.is_some() {
        let attrs = sftp.symlink_metadata(&path).await.map_err(|_| "CAS mismatch: remote file unavailable")?;
        if !attrs.file_type().is_file() || attrs.size.is_none_or(|size| size > AI_EDIT_MAX_BYTES) {
            return Err("CAS mismatch: remote file changed or exceeds the edit limit".into());
        }
    }

    let original_bytes = if let Some(meta) = original_meta.as_ref() {
        ensure_inline_editor_file_size(&path, meta.size.unwrap_or(0))?;
        Some(io.read(&sftp, &path, meta.size, max_bytes).await?)
    } else {
        None
    };

    let original_text = original_bytes
        .as_deref()
        .map(decode_editable_text)
        .transpose()?;

    let encoded = encode_editable_text(
        &content,
        original_text
            .as_ref()
            .map(|text| text.encoding)
            .unwrap_or("utf-8"),
        original_text
            .as_ref()
            .map(|text| text.line_ending)
            .unwrap_or("lf"),
    )?;
    drop(original_text);
    ensure_inline_editor_file_size(&path, encoded.bytes.len() as u64)?;

    let mut already_saved = false;

    if let Some(expected_token) = expected_cas_token {
        if !original_exists {
            return Err("CAS mismatch: remote file no longer exists".to_string());
        }

        let current_token = build_text_cas_token(original_bytes.as_deref().unwrap_or_default());
        if current_token != expected_token {
            if original_bytes.as_deref() == Some(encoded.bytes.as_slice()) {
                // The previous save may have committed remotely while its response was lost.
                // Treat an exact byte match as an idempotent retry success.
                already_saved = true;
            } else {
                return Err(
                    "CAS mismatch: remote file changed; please reopen before saving".to_string(),
                );
            }
        }
    }

    if let (Some(meta), Some(expected)) = (original_meta.as_ref(), expected_modified) {
        let actual_modified = u64::from(meta.mtime.unwrap_or(0));
        if actual_modified != expected {
            return Err(format!(
                "CAS mismatch: remote file changed (mtime {} != expected {})",
                actual_modified, expected
            ));
        }
    }

    if let (Some(meta), Some(expected)) = (original_meta.as_ref(), expected_size) {
        let actual_size = meta.size.unwrap_or(0);
        if actual_size != expected {
            return Err(format!(
                "CAS mismatch: remote file changed (size {} != expected {})",
                actual_size, expected
            ));
        }
    }

    if !original_exists && (expected_modified.is_some() || expected_size.is_some()) {
        return Err("CAS mismatch: remote file no longer exists".to_string());
    }

    if already_saved || original_bytes.as_deref() == Some(encoded.bytes.as_slice()) {
        return Ok(encoded);
    }

    if let Some(check_live) = check_live {
        check_live()?;
        if original_permissions.is_none_or(|mode| mode & 0o7000 != 0) {
            return Err("原文件包含特殊权限或缺少权限信息".into());
        }
    }

    let backup_name = format!(".{base_name}.bak.{nonce}");
    let backup_path = if parent_dir == "/" {
        format!("/{}", backup_name)
    } else if parent_dir.is_empty() {
        backup_name
    } else {
        format!("{}/{}", parent_dir, backup_name)
    };

    {
        // 写入期间临时文件仅允许当前用户访问，校验后再恢复原权限。
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let mut file = sftp
            .open_with_flags_and_attributes(
                &temp_path,
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                attrs,
            )
            .await
            .map_err(|e| format!("Create/Open Error: {e}"))?;
        let written = io
            .step(async {
                for chunk in encoded.bytes.chunks(SFTP_UPLOAD_BUFFER_SIZE) {
                    file.write_all(chunk)
                        .await
                        .map_err(|e| format!("Write Error: {e}"))?;
                }
                transfer_io::finish_upload(&mut file)
                    .await
                    .map_err(|e| format!("Flush/close Error: {e}"))
            })
            .await;
        if let Err(error) = written {
            drop(file);
            let _ = sftp.remove_file(&temp_path).await;
            return Err(error);
        }
    }

    if let Err(error) =
        verify_remote_bytes_with_retry(io, &sftp, &temp_path, &encoded.bytes, 5, 80).await
    {
        let _ = sftp.remove_file(&temp_path).await;
        return Err(format!("Temp verify Error: {error}"));
    }

    if let Some(permissions) = original_permissions {
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(permissions);
        if let Err(error) = sftp.set_metadata(&temp_path, attrs).await {
            let _ = sftp.remove_file(&temp_path).await;
            return Err(format!("Temp metadata Error: {}", error));
        }
    }
    if check_live.is_some() {
        let metadata = sftp.metadata(&temp_path).await;
        if !metadata.is_ok_and(|temp| original_meta.as_ref().is_some_and(|original|
            original.uid.is_some() && original.gid.is_some()
                && temp.uid == original.uid && temp.gid == original.gid
        )) {
            let _ = sftp.remove_file(&temp_path).await;
            return Err("当前 SSH 账号无法保留原文件的所有者和组".into());
        }
    }

    // Revalidate immediately before replacement. The initial CAS check can become stale while
    // the temporary file is being written if another client edits the same remote file.
    if original_exists {
        let current_bytes = match io
            .read(
                &sftp,
                &path,
                original_meta.as_ref().and_then(|m| m.size),
                max_bytes,
            )
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                let _ = sftp.remove_file(&temp_path).await;
                return Err(format!("Pre-commit verify Error: {}", error));
            }
        };
        if original_bytes.as_deref() != Some(current_bytes.as_slice()) {
            let _ = sftp.remove_file(&temp_path).await;
            return Err(
                "CAS mismatch: remote file changed while saving; please reopen before saving"
                    .to_string(),
            );
        }
    } else {
        match remote_metadata_if_exists(&sftp, &path).await {
            Ok(None) => {}
            Ok(Some(_)) => {
                let _ = sftp.remove_file(&temp_path).await;
                return Err(
                    "CAS mismatch: remote file was created while saving; please reopen before saving"
                        .to_string(),
                );
            }
            Err(error) => {
                let _ = sftp.remove_file(&temp_path).await;
                return Err(format!("Pre-commit verify Error: {}", error));
            }
        }
    }

    if let Some(check_live) = check_live {
        let same_metadata = sftp.symlink_metadata(&path).await.is_ok_and(|current| {
            current.file_type().is_file() && original_meta.as_ref().is_some_and(|original| {
                current.uid == original.uid && current.gid == original.gid
                    && current.permissions == original.permissions && current.size == original.size
                    && current.mtime == original.mtime
            })
        });
        let check = if same_metadata { check_live() } else { Err("CAS mismatch: remote file metadata changed".into()) };
        if let Err(error) = check {
            let _ = sftp.remove_file(&temp_path).await;
            return Err(error);
        }
    }

    // 从第一次重命名开始不可取消，防止目录中只留下备份。
    if io.cancel.load(Ordering::Relaxed) {
        let _ = sftp.remove_file(&temp_path).await;
        return Err("Transfer cancelled".into());
    }
    let committed = io.committed();
    if original_exists {
        if let Err(e) = sftp.rename(&path, &backup_path).await {
            let _ = sftp.remove_file(&temp_path).await;
            return Err(format!(
                "Backup Error: {e}; possible recovery copy: {backup_path}"
            ));
        }
    }

    if let Err(e) = sftp.rename(&temp_path, &path).await {
        let _ = sftp.remove_file(&temp_path).await;
        if original_exists && sftp.rename(&backup_path, &path).await.is_err() {
            return Err(format!(
                "Promote Error: {e}; possible recovery copy: {backup_path}"
            ));
        }
        return Err(format!("Promote Error: {e}"));
    }

    if let Err(e) =
        verify_remote_bytes_with_retry(&committed, &sftp, &path, &encoded.bytes, 6, 100).await
    {
        invalidate_session_cache(state, &session_id);
        if check_live.is_some() {
            return Err(format!(
                "Final verify Error: {e}; recovery copy: {backup_path}"
            ));
        }
        if original_exists {
            // 回读失败也可能是网络中断或其他客户端刚写入。先保留待核对的版本，绝不直接删除。
            if sftp.rename(&path, &temp_path).await.is_err() {
                return Err(format!(
                    "Final verify Error: {e}; recovery copy: {backup_path}"
                ));
            }
            if sftp.rename(&backup_path, &path).await.is_err() {
                // 恢复失败时尽量保住正常路径，仍将备份位置告知用户。
                let _ = sftp.rename(&temp_path, &path).await;
                return Err(format!(
                    "Final verify Error: {e}; recovery copy: {backup_path}; check: {temp_path}"
                ));
            }
            return Err(format!(
                "Final verify Error: {e}; original restored, unverified copy: {temp_path}"
            ));
        }
        return Err(format!("Final verify Error: {e}; unverified copy: {path}"));
    }

    if original_exists {
        let _ = sftp.remove_file(&backup_path).await;
    }

    invalidate_session_cache(state, &session_id);
    Ok(encoded)
}

pub async fn sftp_write_file_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
    content: String,
    expected_modified: Option<u64>,
    expected_size: Option<u64>,
) -> Result<(), String> {
    write_text_file_internal(
        state,
        get_sftp_session(handle),
        session_id,
        path,
        content,
        expected_modified,
        expected_size,
        None,
        None,
        &EditorIo::default(),
    )
    .await
    .map(|_| ())
}

#[tauri::command]
pub async fn sftp_write_file(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
    content: String,
    expected_modified: Option<u64>,
    expected_size: Option<u64>,
) -> Result<(), String> {
    supervisor
        .write_sftp_file(session_id, path, content, expected_modified, expected_size)
        .await
}

pub async fn sftp_save_text_file_runtime(
    request: EditorRequest,
    runtime: ManagedSftpRuntime,
    cancel: Arc<AtomicBool>,
    session_id: String,
    path: String,
    content: String,
    expected_cas_token: String,
) -> Result<SftpSaveTextFileResult, String> {
    ensure_editable_text_path(&path)?;
    let start = std::time::Instant::now();
    let (handle, io) =
        EditorIo::connect(request, &runtime, &session_id, content.len(), cancel).await?;
    io.log(&session_id, "save_transport", start);
    let result = async {
        let encoded = write_text_file_internal(
            &runtime.state,
            handle.sftp.clone(),
            session_id.clone(),
            path.clone(),
            content,
            None,
            None,
            Some(expected_cas_token.as_str()),
            None,
            &io,
        )
        .await?;

        io.log(&session_id, "verified", start);
        let sftp = &handle.sftp;
        let attrs = sftp
            .metadata(&path)
            .await
            .map_err(|e| format!("Stat Error: {}", e))?;
        let (passwd_map, group_map) = get_ug_maps(&runtime.state, &session_id, sftp).await;
        let file_name = Path::new(&path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(&path)
            .to_string();

        Ok(SftpSaveTextFileResult {
            cas_token: build_text_cas_token(&encoded.bytes),
            file: file_entry_from_attrs(file_name, &attrs, &passwd_map, &group_map),
            encoding: encoded.encoding.to_string(),
            line_ending: encoded.line_ending.to_string(),
        })
    }
    .await;
    io.log(
        &session_id,
        if result.is_ok() {
            "saved"
        } else {
            "save_failed"
        },
        start,
    );
    retire_failed_transport(&runtime.editor, &handle, &result);
    result
}

pub(crate) const AI_EDIT_MAX_BYTES: u64 = 16_384;

pub(crate) async fn save_ai_text_file(
    state: &SftpAppState,
    slot: &crate::ssh::SharedSshSessionSlot,
    target: String,
    path: String,
    content: String,
    expected: &str,
    check_live: &(dyn Fn() -> Result<(), String> + Send + Sync),
) -> Result<(), String> {
    check_live()?;
    let sftp = crate::ssh::open_sftp_subsystem_for_session(slot).await?;
    check_live()?;
    write_text_file_internal(
        state,
        Arc::new(sftp),
        target,
        path,
        content,
        None,
        None,
        Some(expected),
        Some(check_live),
        &EditorIo::default(),
    )
    .await
    .map(|_| ())
}

#[tauri::command]
pub async fn sftp_save_text_file(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    app: AppHandle,
    req_id: Option<String>,
    size_hint: Option<u64>,
    session_id: String,
    path: String,
    content: String,
    expected_cas_token: String,
) -> Result<SftpSaveTextFileResult, String> {
    supervisor
        .save_sftp_text_file(
            EditorRequest::new(app, req_id, size_hint)?,
            session_id,
            path,
            content,
            expected_cas_token,
        )
        .await
}

fn emit_transfer_cancelled(
    window: &Window,
    session_id: &str,
    req_id: &str,
    direction: &str,
    current: u64,
    total: u64,
) {
    let _ = window.emit(
        "sftp-progress",
        ProgressPayload {
            session_id: session_id.to_string(),
            id: req_id.to_string(),
            direction: direction.to_string(),
            current,
            total,
            percent: if total > 0 {
                ((current as f64 / total as f64) * 100.0) as u8
            } else {
                0
            },
            status: "cancelled".to_string(),
            error: Some("Transfer cancelled".to_string()),
        },
    );
}

fn ensure_transfer_active(
    window: &Window,
    cancel: &Arc<AtomicBool>,
    session_id: &str,
    req_id: &str,
    direction: &str,
    current: u64,
    total: u64,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        emit_transfer_cancelled(window, session_id, req_id, direction, current, total);
        Err("Transfer cancelled".to_string())
    } else {
        Ok(())
    }
}

async fn read_sftp_range(
    raw: Arc<RawSftpSession>,
    handle: String,
    offset: u64,
    length: usize,
    cancel: Arc<AtomicBool>,
) -> Result<(u64, Vec<u8>), String> {
    let mut data = Vec::new();
    while data.len() < length {
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        let read_offset = offset + data.len() as u64;
        let remaining = length - data.len();
        let response = transfer_step(
            &cancel,
            raw.read(handle.clone(), read_offset, remaining as u32),
        )
        .await?
        .map_err(|error| format!("Read Error at offset {}: {}", read_offset, error))?;
        if response.data.is_empty() {
            return Err(format!("Premature EOF at offset {}", read_offset));
        }
        if response.data.len() > remaining {
            return Err(format!("Oversized read at offset {read_offset}"));
        }
        // 完整响应可直接交给重排队列，仅短读时才拼接。
        if data.is_empty() && response.data.len() == length {
            return Ok((offset, response.data));
        }
        data.extend_from_slice(&response.data);
    }
    Ok((offset, data))
}

enum DownloadTarget<'a> {
    Editor(&'a mut Vec<u8>),
    Local(&'a mut tokio::fs::File),
    Drag {
        sender: &'a crossbeam_channel::Sender<SftpStreamMessage>,
        delivered: u64,
        digest: Sha256,
    },
}

impl<'a> DownloadTarget<'a> {
    fn drag(sender: &'a crossbeam_channel::Sender<SftpStreamMessage>) -> Self {
        Self::Drag {
            sender,
            delivered: 0,
            digest: Sha256::new(),
        }
    }

    async fn write(&mut self, chunk: Vec<u8>, cancel: &Arc<AtomicBool>) -> Result<(), String> {
        match self {
            Self::Editor(bytes) => {
                bytes.extend_from_slice(&chunk);
                Ok(())
            }
            Self::Local(file) => transfer_step(cancel, file.write_all(&chunk))
                .await?
                .map_err(|error| format!("Write Error: {error}")),
            Self::Drag {
                sender,
                delivered,
                digest,
            } => {
                // 只有 Windows 消费队列接受的数据才进入恢复校验，避免重复交付。
                let mut next = digest.clone();
                next.update(&chunk);
                let len = chunk.len() as u64;
                send_sftp_stream_message(sender, SftpStreamMessage::Data(chunk), cancel).await?;
                *digest = next;
                *delivered += len;
                Ok(())
            }
        }
    }
}

async fn download_ranges(
    raw: Arc<RawSftpSession>,
    remote_path: &str,
    total_size: u64,
    read_size: usize,
    read_window: usize,
    target: &mut DownloadTarget<'_>,
    cancel: &Arc<AtomicBool>,
    mut report: impl FnMut(u64, Duration, usize),
) -> Result<u64, String> {
    let opened = transfer_step(
        cancel,
        raw.open(remote_path, OpenFlags::READ, FileAttributes::empty()),
    )
    .await?
    .map_err(|error| format!("Open Error: {}", error))?;
    let handle = opened.handle;
    let mut window = AdaptiveWindow::new(read_window);
    let mut tasks = tokio::task::JoinSet::new();
    let mut pending = BTreeMap::<u64, Vec<u8>>::new();
    let mut next_request_offset = 0u64;
    let mut next_write_offset = 0u64;
    let mut last_emit = std::time::Instant::now();
    let mut last_emit_bytes = 0u64;

    let transfer_result = async {
        while next_write_offset < total_size {
            // A stalled early block must not let later completed blocks grow to file size.
            while tasks.len() + pending.len() < window.limit && next_request_offset < total_size {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Transfer cancelled".to_string());
                }
                let length =
                    usize::try_from((total_size - next_request_offset).min(read_size as u64))
                        .map_err(|_| "Read size conversion error".to_string())?;
                let task_raw = raw.clone();
                let task_handle = handle.clone();
                let task_cancel = cancel.clone();
                let offset = next_request_offset;
                tasks.spawn(async move {
                    let started = std::time::Instant::now();
                    let block =
                        read_sftp_range(task_raw, task_handle, offset, length, task_cancel).await?;
                    Ok::<_, String>((block, started.elapsed()))
                });
                next_request_offset += length as u64;
            }

            let (result, latency) = transfer_step(cancel, tasks.join_next())
                .await?
                .ok_or_else(|| "Download pipeline stopped before EOF".to_string())?
                .map_err(|error| format!("Download task failed: {}", error))??;
            window.observe(latency);
            pending.insert(result.0, result.1);

            while let Some(chunk) = pending.remove(&next_write_offset) {
                let length = chunk.len() as u64;
                target.write(chunk, cancel).await?;
                next_write_offset += length;

                if should_emit_transfer_progress(
                    &last_emit,
                    next_write_offset.saturating_sub(last_emit_bytes),
                ) {
                    report(next_write_offset, latency, window.limit);
                    last_emit = std::time::Instant::now();
                    last_emit_bytes = next_write_offset;
                }
            }
        }
        if matches!(target, DownloadTarget::Editor(_)) {
            // 编辑内容和保存校验都必须覆盖整份文件，不能把增长后的文件前缀当作完整快照。
            match transfer_step(cancel, raw.read(handle.clone(), total_size, 1)).await? {
                Err(SftpClientError::Status(status)) if status.status_code == StatusCode::Eof => {}
                Ok(data) if data.data.is_empty() => {}
                Ok(_) => return Err("File grew during editor read".into()),
                Err(error) => return Err(format!("Editor EOF check failed: {error}")),
            }
        }
        Ok(next_write_offset)
    }
    .await;

    if transfer_result.is_err() {
        // Wait until all in-flight reads are cancelled before closing their shared handle.
        // Closing immediately after abort_all can race with tasks that have not observed
        // cancellation yet on high-latency links.
        tasks.shutdown().await;
        // 关闭失败不能覆盖真正的读错误，也不能再次耗尽请求超时。
        let _ = tokio::time::timeout(Duration::from_secs(2), raw.close(handle)).await;
        return transfer_result;
    }
    let close_result = if cancel.load(Ordering::Relaxed) {
        // Data tasks are drained above; a dead peer must not hold cancellation for 30s.
        tokio::time::timeout(Duration::from_secs(2), raw.close(handle))
            .await
            .map_err(|_| "Cancelled download handle close timed out".to_string())?
    } else {
        transfer_step(cancel, raw.close(handle)).await?
    }
    .map_err(|error| format!("Close Error: {}", error));
    transfer_result.and(close_result.map(|_| next_write_offset))
}

pub async fn sftp_download_file_runtime(
    window: Window,
    runtime: ManagedSftpRuntime,
    cancel: Arc<AtomicBool>,
    session_id: String,
    remote_path: String,
    local_path: String,
    req_id: String,
) -> Result<(), String> {
    ensure_transfer_active(&window, &cancel, &session_id, &req_id, "download", 0, 0)?;

    let emit_failed = |current: u64, total: u64, err: String| {
        let _ = window.emit(
            "sftp-progress",
            ProgressPayload {
                session_id: session_id.clone(),
                id: req_id.clone(),
                direction: "download".to_string(),
                current,
                total,
                percent: if total > 0 {
                    ((current as f64 / total as f64) * 100.0) as u8
                } else {
                    0
                },
                status: "failed".to_string(),
                error: Some(err),
            },
        );
    };

    let (handle, attrs) =
        pipeline::initial_download(&window, &runtime, &session_id, &remote_path, &cancel).await?;
    let total_size = attrs.size.ok_or("远程文件缺少大小信息，请刷新后重新下载")?;

    ensure_transfer_active(
        &window,
        &cancel,
        &session_id,
        &req_id,
        "download",
        0,
        total_size,
    )?;

    let local_target_path = PathBuf::from(&local_path);
    let local_file_name = local_target_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            let error = "Invalid local filename or path".to_string();
            emit_failed(0, total_size, error.clone());
            error
        })?;
    let local_parent = local_target_path.parent().unwrap_or_else(|| Path::new(""));
    let nonce = uuid::Uuid::new_v4().simple();
    let local_temp_path = local_parent.join(format!(".{local_file_name}.download.tmp.{nonce}"));
    let local_backup_path = local_parent.join(format!(".{local_file_name}.download.bak.{nonce}"));

    // 独占创建，避免覆盖已存在的文件或跟随符号链接。
    let mut local = tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&local_temp_path)
        .await
        .map_err(|e| {
            let err = format!("Create Error: {}", e);
            emit_failed(0, total_size, err.clone());
            err
        })?;

    let started_at = std::time::Instant::now();
    let result = pipeline::download_with_recovery(
        &window,
        &runtime,
        &session_id,
        &req_id,
        &remote_path,
        &cancel,
        handle,
        attrs,
        DownloadTarget::Local(&mut local),
    )
    .await;

    match result {
        Ok(downloaded) => {
            let elapsed = started_at.elapsed().as_secs_f64();
            connection_log::append(
                &session_id,
                format!(
                    "sftp download data bytes={} elapsed_ms={} rate_mib_s={:.2} read_window={}",
                    downloaded,
                    started_at.elapsed().as_millis(),
                    if elapsed > 0.0 {
                        downloaded as f64 / 1024.0 / 1024.0 / elapsed
                    } else {
                        0.0
                    },
                    "adaptive",
                ),
            );
            if downloaded != total_size {
                drop(local);
                let _ = tokio::fs::remove_file(&local_temp_path).await;
                let error = format!(
                    "Download size mismatch: expected {}, received {}",
                    total_size, downloaded
                );
                emit_failed(downloaded, total_size, error.clone());
                return Err(error);
            }
            if let Err(error) = ensure_transfer_active(
                &window,
                &cancel,
                &session_id,
                &req_id,
                "download",
                downloaded,
                total_size,
            ) {
                drop(local);
                let _ = tokio::fs::remove_file(&local_temp_path).await;
                return Err(error);
            }
            let finalizing_started_at = std::time::Instant::now();
            let _ = window.emit(
                "sftp-progress",
                ProgressPayload {
                    session_id: session_id.clone(),
                    id: req_id.clone(),
                    direction: "download".to_string(),
                    current: downloaded,
                    total: total_size,
                    percent: if total_size > 0 { 100 } else { 0 },
                    status: "finalizing".to_string(),
                    error: None,
                },
            );

            use tokio::io::AsyncWriteExt;
            if let Err(error) = local.flush().await {
                drop(local);
                let _ = tokio::fs::remove_file(&local_temp_path).await;
                let error = format!("Flush Error: {}", error);
                emit_failed(downloaded, total_size, error.clone());
                return Err(error);
            }
            if let Err(error) = local.sync_all().await {
                drop(local);
                let _ = tokio::fs::remove_file(&local_temp_path).await;
                let error = format!("Sync Error: {}", error);
                emit_failed(downloaded, total_size, error.clone());
                return Err(error);
            }
            drop(local);

            if let Err(error) =
                promote_local_download(&local_temp_path, &local_target_path, &local_backup_path)
                    .await
            {
                emit_failed(downloaded, total_size, error.clone());
                return Err(error);
            }
            connection_log::append(
                &session_id,
                format!(
                    "sftp download finalizing elapsed_ms={}",
                    finalizing_started_at.elapsed().as_millis()
                ),
            );

            let _ = window.emit(
                "sftp-progress",
                ProgressPayload {
                    session_id: session_id.clone(),
                    id: req_id,
                    direction: "download".to_string(),
                    current: downloaded,
                    total: total_size,
                    percent: if total_size > 0 { 100 } else { 0 },
                    status: "success".to_string(),
                    error: None,
                },
            );
            Ok(())
        }
        Err(e) => {
            drop(local);
            let _ = tokio::fs::remove_file(&local_temp_path).await;
            if cancel.load(Ordering::Relaxed) {
                let _ = window.emit(
                    "sftp-progress",
                    ProgressPayload {
                        session_id: session_id.clone(),
                        id: req_id,
                        direction: "download".to_string(),
                        current: 0,
                        total: total_size,
                        percent: 0,
                        status: "cancelled".to_string(),
                        error: Some("用户取消了下载".to_string()),
                    },
                );
            } else {
                emit_failed(0, total_size, e.clone());
            }
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn sftp_download_file(
    window: Window,
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    remote_path: String,
    local_path: String,
    req_id: String,
) -> Result<(), String> {
    supervisor
        .start_sftp_download(window, session_id, remote_path, local_path, req_id)
        .await
}

// Never hide a failed restore behind the original cancellation or network error.
async fn restore_upload_target(
    sftp: &SftpSession,
    remote_path: &str,
    backup_path: &str,
    had_original: bool,
    promoted: bool,
) -> Result<(), String> {
    if promoted {
        match sftp.remove_file(remote_path).await {
            Ok(()) => {}
            Err(SftpClientError::Status(status))
                if status.status_code == StatusCode::NoSuchFile => {}
            Err(error) => {
                return Err(format!(
                "[RECOVERY_FAILED] 新目标清理失败：{error}；未继续恢复备份，请检查 {backup_path}"
            ))
            }
        }
    }
    if had_original {
        sftp.rename(backup_path, remote_path)
            .await
            .map_err(|error| {
                format!("[RECOVERY_FAILED] 原文件恢复失败：{error}；备份保留于 {backup_path}")
            })?;
    }
    Ok(())
}

async fn upload_file(
    window: Window,
    runtime: &ManagedSftpRuntime,
    connection: &SftpConnectionHandle,
    started: std::time::Instant,
    cancel: Arc<AtomicBool>,
    session_id: String,
    local_path: String,
    remote_path: String,
    req_id: String,
) -> Result<(), String> {
    let state = &runtime.state;
    let sftp = connection.sftp.clone();
    let preparing = |phase: &'static str| {
        connection_log::append(
            &session_id,
            format!(
                "sftp upload startup request={req_id} stage={phase} elapsed_ms={}",
                started.elapsed().as_millis()
            ),
        );
    };
    let emit_failed = |current: u64, total: u64, err: String| {
        let _ = window.emit(
            "sftp-progress",
            ProgressPayload {
                session_id: session_id.clone(),
                id: req_id.clone(),
                direction: "upload".to_string(),
                current,
                total,
                percent: if total > 0 {
                    ((current as f64 / total as f64) * 100.0) as u8
                } else {
                    0
                },
                status: "failed".to_string(),
                error: Some(err),
            },
        );
    };

    preparing("inspect_local");
    let local = match tokio::fs::File::open(&local_path).await {
        Ok(file) => file,
        Err(e) => {
            let err = format!("Open Error: {}", e);
            emit_failed(0, 0, err.clone());
            return Err(err);
        }
    };

    let local_meta = match local.metadata().await {
        Ok(m) => m,
        Err(e) => {
            let err = format!("Metadata Error: {}", e);
            emit_failed(0, 0, err.clone());
            return Err(err);
        }
    };
    let total_size = local_meta.len();
    ensure_transfer_active(
        &window,
        &cancel,
        &session_id,
        &req_id,
        "upload",
        0,
        total_size,
    )?;
    let local_mtime = local_meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| u32::try_from(duration.as_secs()).ok());
    let local_atime = local_meta
        .accessed()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| u32::try_from(duration.as_secs()).ok());

    let trimmed = remote_path.trim_end_matches('/');
    if trimmed.is_empty() {
        let err = "Invalid filename or path".to_string();
        emit_failed(0, total_size, err.clone());
        return Err(err);
    }

    preparing("wait_target_lock");
    let _path_guard =
        transfer_step(&cancel, acquire_path_lock(state, &session_id, trimmed)).await?;

    let (parent_dir, base_name) = if let Some((dir, name)) = trimmed.rsplit_once('/') {
        if !dir.is_empty() {
            (dir.to_string(), name.to_string())
        } else {
            ("/".to_string(), name.to_string())
        }
    } else {
        ("".to_string(), trimmed.to_string())
    };

    let nonce = uuid::Uuid::new_v4().simple();
    let temp_name = format!(".{base_name}.upload.tmp.{nonce}");
    let temp_path = if parent_dir == "/" {
        format!("/{}", temp_name)
    } else if parent_dir.is_empty() {
        temp_name
    } else {
        format!("{}/{}", parent_dir, temp_name)
    };

    preparing("stat_target");
    let original_meta = match connection
        .monitor(&cancel, remote_metadata_if_exists(&sftp, &remote_path))
        .await
    {
        Ok(metadata) => metadata,
        Err(error) => {
            emit_failed(0, total_size, error.clone());
            return Err(error);
        }
    };
    let had_original = original_meta.is_some();
    let original_permissions = original_meta.as_ref().and_then(|meta| meta.permissions);
    let local_permissions = local_permissions_from_metadata(&local_meta);
    let target_permissions = original_permissions.or(local_permissions);
    let backup_name = format!(".{base_name}.upload.bak.{nonce}");
    let backup_path = if parent_dir == "/" {
        format!("/{}", backup_name)
    } else if parent_dir.is_empty() {
        backup_name
    } else {
        format!("{}/{}", parent_dir, backup_name)
    };

    ensure_transfer_active(
        &window,
        &cancel,
        &session_id,
        &req_id,
        "upload",
        0,
        total_size,
    )?;

    preparing("create_temp");
    // 不允许截断已有同名文件。替换受限文件时，临时内容也不能使用更宽松的默认权限。
    let mut attrs = FileAttributes::empty();
    if target_permissions.is_some() {
        attrs.permissions = Some(0o600);
    }
    let mut remote = UploadTarget::open(connection, &temp_path, attrs, total_size, &cancel)
        .await
        .map_err(|error| {
            // 创建应答丢失时无法判定文件归属，绝不删除尚未确认由我们创建的路径。
            if pipeline::retryable(&error) {
                connection_log::append(
                    &session_id,
                    format!("sftp upload create unconfirmed temp_id={nonce}"),
                );
            }
            emit_failed(0, total_size, error.clone());
            error
        })?;
    let temp_id = nonce.to_string();
    let cleanup_temp = || {
        pipeline::discard_temp(
            connection,
            &runtime.handle,
            &temp_path,
            total_size,
            &session_id,
            &temp_id,
        )
    };
    connection_log::append(
        &session_id,
        format!("sftp upload mode={} bytes={total_size}", remote.mode()),
    );

    let _ = window.emit(
        "sftp-progress",
        ProgressPayload {
            session_id: session_id.clone(),
            id: req_id.clone(),
            direction: "upload".to_string(),
            current: 0,
            total: total_size,
            percent: 0,
            status: "uploading".to_string(),
            error: None,
        },
    );

    connection_log::append(
        &session_id,
        format!(
            "sftp upload startup request={req_id} stage=ready elapsed_ms={}",
            started.elapsed().as_millis()
        ),
    );
    let data_started_at = std::time::Instant::now();
    let mut uploaded = 0;
    let mut finalizing_started_at = data_started_at;
    let mut last_emit = data_started_at;
    let mut last_diagnostic = data_started_at;
    let result = connection
        .monitor(&cancel, async {
            remote
                .send(local, total_size, |progress| {
                    uploaded = progress.confirmed;
                    if last_diagnostic.elapsed() >= Duration::from_secs(5) {
                        connection_log::append(
                            &session_id,
                            format!(
                    "sftp upload read={} submitted={} confirmed={} pending={} ack_ms={} window={}",
                    progress.read, progress.submitted, uploaded, progress.submitted - uploaded,
                    progress.latency.as_millis(), progress.window),
                        );
                        last_diagnostic = std::time::Instant::now();
                    }
                    if uploaded < total_size && last_emit.elapsed() >= SFTP_PROGRESS_EMIT_INTERVAL {
                        let _ = window.emit(
                            "sftp-progress",
                            ProgressPayload {
                                session_id: session_id.clone(),
                                id: req_id.clone(),
                                direction: "upload".into(),
                                current: uploaded,
                                total: total_size,
                                percent: ((uploaded as f64 / total_size.max(1) as f64) * 100.0)
                                    as u8,
                                status: "uploading".into(),
                                error: None,
                            },
                        );
                        last_emit = std::time::Instant::now();
                    }
                })
                .await?;
            if uploaded != total_size {
                return Err(format!(
                    "Upload size mismatch: expected {total_size}, confirmed {uploaded}"
                ));
            }
            // 所有数据已经获服务器确认。同步、关闭和校验归入收尾，不能继续显示过期速度。
            finalizing_started_at = std::time::Instant::now();
            let elapsed = finalizing_started_at.duration_since(data_started_at);
            connection_log::append(
                &session_id,
                format!(
            "sftp upload data bytes={uploaded} elapsed_ms={} rate_mib_s={:.2} ack_drained=true",
            elapsed.as_millis(), uploaded as f64 / 1048576.0 / elapsed.as_secs_f64().max(0.000001)),
            );
            let _ = window.emit(
                "sftp-progress",
                ProgressPayload {
                    session_id: session_id.clone(),
                    id: req_id.clone(),
                    direction: "upload".to_string(),
                    current: uploaded,
                    total: total_size,
                    percent: if total_size > 0 { 100 } else { 0 },
                    status: "finalizing".to_string(),
                    error: None,
                },
            );

            traced_transfer_step(&cancel, remote.finish(), &session_id, "sync_close").await?
        })
        .await;
    drop(remote);
    if let Err(error) = result {
        let cancelled = cancel.load(Ordering::Relaxed);
        connection_log::append(
            &session_id,
            format!("sftp upload stopped confirmed={uploaded} cancelled={cancelled}"),
        );
        let error = if cleanup_temp().await {
            error
        } else {
            format!("{error}，请检查可能残留的远程临时文件 {temp_path}")
        };
        if cancelled {
            emit_transfer_cancelled(
                &window,
                &session_id,
                &req_id,
                "upload",
                uploaded,
                total_size,
            );
        } else {
            emit_failed(uploaded, total_size, error.clone());
        }
        return Err(error);
    }

    let temp_size = match connection
        .monitor(
            &cancel,
            read_remote_size_with_retry(&sftp, temp_path.as_str(), 8, 120),
        )
        .await
    {
        Ok(size) => size,
        Err(error) => {
            cleanup_temp().await;
            if cancel.load(Ordering::Relaxed) {
                emit_transfer_cancelled(
                    &window,
                    &session_id,
                    &req_id,
                    "upload",
                    uploaded,
                    total_size,
                );
            } else {
                emit_failed(uploaded, total_size, error.clone());
            }
            return Err(error);
        }
    };

    if temp_size != total_size {
        cleanup_temp().await;
        let err = format!(
            "Temp size mismatch: expected {}, observed {}",
            total_size, temp_size
        );
        emit_failed(temp_size, total_size, err.clone());
        return Err(err);
    }

    if cancel.load(Ordering::Relaxed) {
        emit_transfer_cancelled(
            &window,
            &session_id,
            &req_id,
            "upload",
            uploaded,
            total_size,
        );
        cleanup_temp().await;
        return Err("Transfer cancelled".to_string());
    }

    if had_original {
        if let Err(error) = sftp.rename(&remote_path, &backup_path).await {
            let error = format!("[RECOVERY_FAILED] 备份操作未确认完成：{error}；请检查目标与备份 {backup_path}，未继续替换文件");
            emit_failed(uploaded, total_size, error.clone());
            return Err(error);
        }
    }

    let mut promoted = false;
    let commit = async {
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        sftp.rename(&temp_path, &remote_path)
            .await
            .map_err(|error| format!("[VERIFY_FAILED] Promote Error: {error}"))?;
        promoted = true;
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        let final_size = read_remote_size_with_retry(&sftp, &remote_path, 10, 200)
            .await
            .map_err(|error| format!("[VERIFY_FAILED] Final verify Error: {error}"))?;
        if final_size != total_size {
            return Err(format!(
                "[VERIFY_FAILED] Final size mismatch: expected {total_size}, observed {final_size}"
            ));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        if local_atime.is_some() || local_mtime.is_some() || target_permissions.is_some() {
            let mut attrs = FileAttributes::empty();
            attrs.atime = local_atime;
            attrs.mtime = local_mtime;
            attrs.permissions = target_permissions;
            sftp.set_metadata(&remote_path, attrs)
                .await
                .map_err(|error| format!("[VERIFY_FAILED] Timestamp Sync Error: {error}"))?;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".to_string());
        }
        Ok::<(), String>(())
    }
    .await;

    if let Err(error) = commit {
        let error =
            match restore_upload_target(&sftp, &remote_path, &backup_path, had_original, promoted)
                .await
            {
                Ok(()) => error,
                Err(recovery) => format!("{recovery}；原操作错误：{error}"),
            };
        let _ = tokio::time::timeout(Duration::from_secs(2), sftp.remove_file(&temp_path)).await;
        if error == "Transfer cancelled" {
            emit_transfer_cancelled(
                &window,
                &session_id,
                &req_id,
                "upload",
                uploaded,
                total_size,
            );
        } else {
            emit_failed(uploaded, total_size, error.clone());
        }
        return Err(error);
    }
    if had_original {
        if let Err(error) = sftp.remove_file(&backup_path).await {
            let error = format!("[RECOVERY_FAILED] 新文件已上传并校验，但备份清理失败：{error}；备份保留于 {backup_path}");
            emit_failed(uploaded, total_size, error.clone());
            return Err(error);
        }
    }

    connection_log::append(
        &session_id,
        format!(
            "sftp upload finalizing elapsed_ms={}",
            finalizing_started_at.elapsed().as_millis()
        ),
    );

    // Final success event
    let final_percent = if total_size > 0 { 100 } else { 0 };
    let _ = window.emit(
        "sftp-progress",
        ProgressPayload {
            session_id: session_id.clone(),
            id: req_id,
            direction: "upload".to_string(),
            current: total_size,
            total: total_size,
            percent: final_percent,
            status: "success".to_string(),
            error: None,
        },
    );

    invalidate_session_cache(state, &session_id);

    Ok(())
}

#[tauri::command]
pub async fn sftp_upload_file(
    window: Window,
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    local_path: String,
    remote_path: String,
    req_id: String,
) -> Result<(), String> {
    supervisor
        .start_sftp_upload(window, session_id, local_path, remote_path, req_id)
        .await
}

#[tauri::command]
pub async fn sftp_cancel_transfer(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    req_id: String,
) -> Result<(), String> {
    supervisor.cancel_sftp_transfer(session_id, req_id).await
}

#[derive(Clone, serde::Serialize)]
struct ProgressPayload {
    #[serde(rename = "sessionId")]
    session_id: String,
    id: String,
    direction: String,
    current: u64,
    total: u64,
    percent: u8,
    status: String,
    error: Option<String>,
}

async fn close_sftp_handle(mut handle: SftpConnectionHandle) {
    if let Some(keepalive) = handle.keepalive.take() {
        keepalive.stop("SFTP connection disconnecting").await;
    }
    let _ = handle.sftp.close().await;
    if let Some(session) = handle.session {
        let _ = session
            .disconnect(russh::Disconnect::ByApplication, "", "English")
            .await;
    }
    if let Some(jump_session) = handle.jump_session {
        let _ = jump_session
            .disconnect(russh::Disconnect::ByApplication, "", "English")
            .await;
    }
}

#[tauri::command]
pub async fn sftp_disconnect(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
) -> Result<(), String> {
    supervisor.disconnect_sftp(session_id).await
}

#[tauri::command]
pub async fn sftp_is_connected(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
) -> Result<bool, String> {
    supervisor.is_sftp_connected(session_id).await
}

#[tauri::command]
pub async fn sftp_default_directory(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
) -> Result<String, String> {
    supervisor.sftp_default_directory(session_id).await
}

#[tauri::command]
pub async fn confirm_sftp_hostkey(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    accept: bool,
) -> Result<(), String> {
    supervisor.confirm_sftp_hostkey(session_id, accept).await
}

pub async fn sftp_exists_legacy(
    _state: &SftpAppState,
    handle: &SftpConnectionHandle,
    _session_id: String,
    path: String,
) -> Result<bool, String> {
    let sftp = get_sftp_session(handle);

    match sftp.metadata(&path).await {
        Ok(_) => Ok(true),
        Err(_) => Ok(false),
    }
}

#[tauri::command]
pub async fn sftp_exists(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
) -> Result<bool, String> {
    supervisor.sftp_exists(session_id, path).await
}

pub async fn sftp_mkdir_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
) -> Result<(), String> {
    let sftp = get_sftp_session(handle);
    sftp.create_dir(&path)
        .await
        .map_err(|e| format!("MKDIR Error: {}", e))?;
    invalidate_session_cache(&state, &session_id);
    Ok(())
}

#[tauri::command]
pub async fn sftp_mkdir(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
) -> Result<(), String> {
    supervisor.mkdir_sftp(session_id, path).await
}

pub async fn sftp_rename_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    from_path: String,
    to_path: String,
) -> Result<(), String> {
    let sftp = get_sftp_session(handle);
    let lock_paths = vec![from_path.as_str(), to_path.as_str()];
    let _path_guards = acquire_path_locks(&state, &session_id, &lock_paths).await;
    sftp.rename(&from_path, &to_path)
        .await
        .map_err(|e| format!("Rename Error: {}", e))?;
    invalidate_session_cache(&state, &session_id);
    Ok(())
}

#[tauri::command]
pub async fn sftp_rename(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    from_path: String,
    to_path: String,
) -> Result<(), String> {
    supervisor.rename_sftp(session_id, from_path, to_path).await
}

pub async fn sftp_remove_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
    is_dir: bool,
) -> Result<(), String> {
    let sftp = get_sftp_session(handle);
    let _path_guard = acquire_path_lock(&state, &session_id, &path).await;
    if is_dir {
        sftp.remove_dir(&path)
            .await
            .map_err(|e| format!("Remove dir Error: {}", e))?;
    } else {
        sftp.remove_file(&path)
            .await
            .map_err(|e| format!("Remove file Error: {}", e))?;
    }
    invalidate_session_cache(&state, &session_id);
    Ok(())
}

#[tauri::command]
pub async fn sftp_remove(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
    is_dir: bool,
) -> Result<(), String> {
    supervisor.remove_sftp(session_id, path, is_dir).await
}

pub async fn sftp_chmod_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
    permissions: u32,
) -> Result<(), String> {
    let sftp = get_sftp_session(handle);
    let _path_guard = acquire_path_lock(&state, &session_id, &path).await;
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(permissions);
    sftp.set_metadata(&path, attrs)
        .await
        .map_err(|e| format!("Chmod Error: {}", e))?;
    invalidate_session_cache(&state, &session_id);
    Ok(())
}

#[tauri::command]
pub async fn sftp_chmod(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
    permissions: u32,
) -> Result<(), String> {
    supervisor.chmod_sftp(session_id, path, permissions).await
}

pub async fn sftp_stat_legacy(
    state: &SftpAppState,
    handle: &SftpConnectionHandle,
    session_id: String,
    path: String,
) -> Result<FileEntry, String> {
    let sftp = get_sftp_session(handle);
    let attrs = sftp
        .metadata(&path)
        .await
        .map_err(|e| format!("Stat Error: {}", e))?;
    let (passwd_map, group_map) = get_ug_maps(&state, &session_id, &sftp).await;
    let file_name = std::path::Path::new(&path)
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or(&path)
        .to_string();

    Ok(file_entry_from_attrs(
        file_name,
        &attrs,
        &passwd_map,
        &group_map,
    ))
}

#[tauri::command]
pub async fn sftp_stat(
    supervisor: tauri::State<'_, crate::session::supervisor::SessionSupervisor>,
    _state: tauri::State<'_, SftpAppState>,
    session_id: String,
    path: String,
) -> Result<FileEntry, String> {
    supervisor.stat_sftp(session_id, path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cas_token_uses_exact_remote_bytes() {
        assert_ne!(build_text_cas_token(b"a\n"), build_text_cas_token(b"a\r\n"));
    }

    #[test]
    fn utf8_bom_and_crlf_round_trip_without_format_drift() {
        let original = b"\xef\xbb\xbfkey=value\r\nnext=line\r\n";
        let decoded = decode_editable_text(original).expect("decode UTF-8 BOM text");

        assert_eq!(decoded.content, "key=value\nnext=line\n");
        assert_eq!(decoded.encoding, "utf-8-bom");
        assert_eq!(decoded.line_ending, "crlf");

        let encoded = encode_editable_text(&decoded.content, decoded.encoding, decoded.line_ending)
            .expect("encode UTF-8 BOM text");
        assert_eq!(encoded.bytes, original);
    }

    #[test]
    fn utf16le_round_trip_preserves_bom_and_line_endings() {
        let encoded = encode_editable_text("标题\n正文\n", "utf-16le", "crlf")
            .expect("encode UTF-16 LE text");
        let decoded = decode_editable_text(&encoded.bytes).expect("decode UTF-16 LE text");

        assert_eq!(decoded.content, "标题\n正文\n");
        assert_eq!(decoded.encoding, "utf-16le");
        assert_eq!(decoded.line_ending, "crlf");
    }

    #[test]
    fn gbk_round_trip_preserves_chinese_text() {
        let encoded =
            encode_editable_text("中文配置=启用\n", "gbk", "lf").expect("encode GBK text");
        let decoded = decode_editable_text(&encoded.bytes).expect("decode GBK text");

        assert_eq!(decoded.content, "中文配置=启用\n");
        assert_eq!(decoded.encoding, "gbk");
        assert_eq!(decoded.line_ending, "lf");
    }

    #[test]
    fn backend_file_type_mapping_is_authoritative() {
        assert_eq!(
            text_language_for_path("/opt/app/application.properties"),
            Some("properties")
        );
        assert_eq!(
            text_language_for_path("/etc/nginx/nginx.conf"),
            Some("nginx")
        );
        assert_eq!(
            text_language_for_path("/opt/app/Dockerfile.production"),
            Some("dockerfile")
        );
        assert_eq!(
            text_language_for_path("/opt/app/Jenkinsfile"),
            Some("groovy")
        );
        assert_eq!(text_language_for_path("/opt/app/src/App.tsx"), Some("tsx"));
        assert_eq!(
            text_language_for_path("/opt/app/main.tf"),
            Some("terraform")
        );
        assert_eq!(
            text_language_for_path("/opt/app/.env.production"),
            Some("shell")
        );
        assert_eq!(text_language_for_path("/opt/app/release.jar"), None);
    }
}
