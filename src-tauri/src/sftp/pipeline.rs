use super::*;
use futures::{stream::FuturesUnordered, StreamExt};
use std::time::Instant;

const INITIAL_WINDOW: usize = 8;
const UPLOAD_BLOCK: usize = 64 * 1024;

pub(super) struct AdaptiveWindow {
    pub limit: usize,
    ceiling: usize,
    samples: usize,
    best: Duration,
    slowest: Duration,
}

impl AdaptiveWindow {
    pub fn new(ceiling: usize) -> Self {
        Self {
            limit: INITIAL_WINDOW.min(ceiling),
            ceiling,
            samples: 0,
            best: Duration::MAX,
            slowest: Duration::ZERO,
        }
    }

    pub fn observe(&mut self, elapsed: Duration) {
        self.samples += 1;
        self.best = self.best.min(elapsed);
        self.slowest = self.slowest.max(elapsed);
        // 每个窗口只调一次。相对基线出现明显积压就减半，响应稳定后逐步增加。
        if self.samples >= self.limit {
            let threshold =
                (self.best * 3).clamp(Duration::from_millis(250), Duration::from_secs(1));
            if self.slowest > threshold {
                self.limit = (self.limit / 2).max(2).min(self.ceiling);
            } else {
                self.limit = (self.limit + 1).min(self.ceiling);
            }
            self.samples = 0;
            self.slowest = Duration::ZERO;
        }
    }
}

impl SftpConnectionHandle {
    fn closed(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.is_closed())
            || self.jump_session.as_ref().is_some_and(|s| s.is_closed())
            || self.shared_ssh_session.as_ref().is_some_and(|slot| {
                let handle = slot.lock().unwrap().clone();
                handle.is_none_or(|s| s.try_lock().is_ok_and(|client| client.is_closed()))
            })
    }

    // 防止 SSH 任务退出后，尚无回包的请求仍要等完整的 SFTP 超时。不可包裹提交或回滚。
    pub async fn monitor<T>(
        &self,
        cancel: &Arc<AtomicBool>,
        io: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let disconnected = async {
            while !self.closed() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            biased;
            _ = disconnected => Err("SFTP connection lost".into()),
            result = transfer_step(cancel, io) => result?,
        }
    }
}

pub(super) enum UploadTarget {
    Parallel {
        transfer: RawTransferSftpSession,
        handle: String,
    },
    Compatible(russh_sftp::client::fs::File),
}

#[derive(Default)]
pub(super) struct UploadProgress {
    pub read: u64,
    pub submitted: u64,
    pub confirmed: u64,
    pub latency: Duration,
    pub window: usize,
}

impl UploadTarget {
    pub async fn open(
        connection: &SftpConnectionHandle,
        path: &str,
        attrs: FileAttributes,
        total: u64,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        // 一个缓冲区内的文件直接 flush 确认，避免额外建立子系统。
        let transfer = if total > SFTP_UPLOAD_BUFFER_SIZE as u64 {
            connection
                .monitor(cancel, async {
                    let open = open_raw_sftp_subsystem_for_transfer(
                        connection.session.as_ref(),
                        connection.shared_ssh_session.as_ref(),
                    );
                    Ok(tokio::time::timeout(Duration::from_secs(10), open)
                        .await
                        .ok()
                        .and_then(Result::ok))
                })
                .await?
        } else {
            None
        };
        if cancel.load(Ordering::Relaxed) {
            return Err("Transfer cancelled".into());
        }
        // 已发出的排他创建要等应答，确认归属后取消路径才能安全回收临时文件。
        connection
            .monitor(&Arc::default(), async {
                if let Some(transfer) = transfer {
                    let handle = transfer
                        .raw
                        .open(path, flags, attrs)
                        .await
                        .map_err(|e| format!("Create Error: {e}"))?
                        .handle;
                    return Ok(Self::Parallel { transfer, handle });
                }
                let file = connection
                    .sftp
                    .open_with_flags_and_attributes(path, flags, attrs)
                    .await
                    .map_err(|e| format!("Create Error: {e}"))?;
                Ok(Self::Compatible(file))
            })
            .await
    }

    pub fn mode(&self) -> &'static str {
        match self {
            Self::Parallel { .. } => "confirmed_writes",
            Self::Compatible(_) => "confirmed_flush",
        }
    }

    pub async fn send(
        &mut self,
        mut local: impl AsyncRead + Unpin,
        expected: u64,
        mut report: impl FnMut(&UploadProgress),
    ) -> Result<(), String> {
        let mut progress = UploadProgress::default();
        let (transfer, handle) = match self {
            Self::Parallel { transfer, handle } => (transfer, handle),
            Self::Compatible(file) => {
                let mut buffer = vec![0u8; SFTP_UPLOAD_BUFFER_SIZE];
                progress.window = 1;
                loop {
                    let n = local
                        .read(&mut buffer)
                        .await
                        .map_err(|e| format!("Local Read Error: {e}"))?;
                    if n == 0 {
                        return Ok(());
                    }
                    progress.read += n as u64;
                    if progress.read > expected {
                        return Err("Local file grew during upload".into());
                    }
                    let start = Instant::now();
                    // 高层 File 的 write_all 只保证入队。没有额外子系统时，以 flush 成功作为确认边界。
                    transfer_io::bounded_upload_io(file.write_all(&buffer[..n]), "write")
                        .await
                        .map_err(|e| format!("Remote Write Error: {e}"))?;
                    progress.submitted = progress.read;
                    transfer_io::bounded_upload_io(file.flush(), "flush")
                        .await
                        .map_err(|e| format!("Remote flush Error: {e}"))?;
                    progress.confirmed = progress.submitted;
                    progress.latency = start.elapsed();
                    report(&progress);
                }
            }
        };

        let block = effective_transfer_size(
            transfer.max_write_len,
            transfer.max_packet_len,
            UPLOAD_BLOCK,
        )
        .min(UPLOAD_BLOCK);
        let mut window = AdaptiveWindow::new(effective_transfer_window(block));
        let raw = &transfer.raw;
        let handle = handle.as_str();
        let mut writes = FuturesUnordered::new();
        let mut eof = false;
        let mut buffer = Vec::with_capacity(block);
        while !eof || !writes.is_empty() {
            tokio::select! {
                biased;
                Some(result) = writes.next(), if !writes.is_empty() => {
                    let (n, elapsed) = result?;
                    window.observe(elapsed);
                    progress.confirmed += n;
                    progress.latency = elapsed;
                    progress.window = window.limit;
                    report(&progress);
                }
                result = local.read_buf(&mut buffer), if !eof && writes.len() < window.limit => {
                    let n = result.map_err(|e| format!("Local Read Error: {e}"))?;
                    if n == 0 { eof = true; continue; }
                    progress.read += n as u64;
                    if progress.read > expected { return Err("Local file grew during upload".into()); }
                    let data = std::mem::replace(&mut buffer, Vec::with_capacity(block));
                    let offset = progress.submitted;
                    progress.submitted += n as u64;
                    // 独立偏移写可乱序完成，每个成功的 STATUS 只计一次；失败时整份临时文件作废。
                    writes.push(async move {
                        let start = Instant::now();
                        raw.write(handle, offset, data).await
                            .map_err(|e| format!("Remote Write Error at offset {offset}: {e}"))?;
                        Ok::<_, String>((n as u64, start.elapsed()))
                    });
                }
            }
        }
        Ok(())
    }

    pub async fn finish(&mut self) -> Result<(), String> {
        match self {
            Self::Compatible(file) => transfer_io::bounded_upload_io(file.shutdown(), "close")
                .await
                .map_err(|e| format!("Upload close Error: {e}")),
            Self::Parallel { transfer, handle } => {
                if transfer.fsync {
                    transfer
                        .raw
                        .fsync(handle.as_str())
                        .await
                        .map_err(|e| format!("Upload fsync Error: {e}"))?;
                }
                transfer
                    .raw
                    .close(handle.as_str())
                    .await
                    .map_err(|e| format!("Upload close Error: {e}"))?;
                Ok(())
            }
        }
    }
}

fn cleanup_candidate(attrs: &FileAttributes, total: u64) -> bool {
    attrs.file_type().is_file() && attrs.size.is_some_and(|size| size <= total)
}

// 仅用于排他创建成功且还未进入目标替换的临时文件。失联时可通过同会话的目录连接清理。
pub(super) async fn discard_temp(
    connection: &SftpConnectionHandle,
    base: &SftpConnectionHandle,
    path: &str,
    total: u64,
    session_id: &str,
    temp_id: &str,
) -> bool {
    let remove = |sftp: Arc<SftpSession>, verify: bool| async move {
        if verify {
            match sftp.symlink_metadata(path).await {
                Ok(attrs) if cleanup_candidate(&attrs, total) => {}
                Err(SftpClientError::Status(s)) if s.status_code == StatusCode::NoSuchFile => {
                    return true
                }
                _ => return false,
            }
        }
        match sftp.remove_file(path).await {
            Ok(()) => true,
            Err(SftpClientError::Status(s)) => s.status_code == StatusCode::NoSuchFile,
            _ => false,
        }
    };
    let limit = Duration::from_secs(2);
    if !connection.closed()
        && tokio::time::timeout(limit, remove(connection.sftp.clone(), false))
            .await
            .unwrap_or(false)
    {
        return true;
    }
    // 相对路径在不同会话下可能解析为不同的文件。
    let cleaned = path.starts_with('/')
        && !Arc::ptr_eq(&connection.sftp, &base.sftp)
        && !base.closed()
        && tokio::time::timeout(limit, remove(base.sftp.clone(), true))
            .await
            .unwrap_or(false);
    connection_log::append(session_id, format!(
        "sftp upload cleanup temp_id={temp_id} directory_retry_confirmed={cleaned} original target untouched"
    ));
    cleaned
}

pub(super) fn retryable(error: &str) -> bool {
    if error.starts_with("Write Error:") || error.starts_with("Local ") {
        return false;
    }
    let message = error.to_ascii_lowercase();
    [
        "timeout",
        "timed out",
        "session closed",
        "connection lost",
        "connection closed",
        "connection reset",
        "connection aborted",
        "channel closed",
        "channel send",
        "broken pipe",
        "disconnect",
        "sender dropped",
        "senderror",
        "recverror",
    ]
    .iter()
    .any(|e| message.contains(e))
}

async fn metadata(
    handle: &SftpConnectionHandle,
    path: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<FileAttributes, String> {
    handle
        .monitor(cancel, async {
            handle
                .sftp
                .metadata(path)
                .await
                .map_err(|e| format!("Stat Error: {e}"))
        })
        .await
}

pub(super) async fn initial_download(
    window: &Window,
    runtime: &ManagedSftpRuntime,
    session_id: &str,
    path: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<(Arc<SftpConnectionHandle>, FileAttributes), String> {
    for attempt in 0..2 {
        let handle = transfer_step(
            cancel,
            transfer_connection(window.app_handle(), runtime, &runtime.transfer, session_id),
        )
        .await??;
        let result = metadata(&handle, path, cancel).await;
        retire_failed_transport(&runtime.transfer, &handle, &result);
        match result {
            Ok(attrs) => return Ok((handle, attrs)),
            Err(error) if attempt == 0 && retryable(&error) => {
                connection_log::append(session_id, "sftp download retry stage=stat");
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

fn unchanged(original: &FileAttributes, current: &FileAttributes) -> Result<(), String> {
    if original.size != current.size || original.mtime != current.mtime {
        return Err("远程文件大小或修改时间已变化，已停止下载，请刷新后重试".into());
    }
    Ok(())
}

pub(super) async fn download_with_recovery(
    window: &Window,
    runtime: &ManagedSftpRuntime,
    session_id: &str,
    req_id: &str,
    path: &str,
    cancel: &Arc<AtomicBool>,
    mut handle: Arc<SftpConnectionHandle>,
    attrs: FileAttributes,
    mut target: DownloadTarget<'_>,
) -> Result<u64, String> {
    let total = attrs.size.ok_or("远程文件缺少大小信息")?;
    let emit = |current, status: &str| {
        let _ = window.emit(
            "sftp-progress",
            ProgressPayload {
                session_id: session_id.to_owned(),
                id: req_id.to_owned(),
                direction: "download".into(),
                current,
                total,
                percent: (current as f64 / total.max(1) as f64 * 100.0) as u8,
                status: status.to_owned(),
                error: None,
            },
        );
    };
    emit(0, "transferring");
    let mut current = 0;
    for attempt in 0..2 {
        let result = handle.monitor(cancel, async {
            let mut report = |bytes| {
                current = bytes;
                emit(bytes, "transferring");
            };
            let raw = if attempt == 0 && total > 0 {
                let open = open_raw_sftp_subsystem_for_transfer(handle.session.as_ref(), handle.shared_ssh_session.as_ref());
                tokio::time::timeout(Duration::from_secs(10), open).await.ok().and_then(Result::ok)
            } else {
                None
            };
            let downloaded = if let Some(transfer) = raw {
                let size = effective_transfer_size(transfer.max_read_len, transfer.max_packet_len, SFTP_FALLBACK_READ_SIZE);
                let ceiling = effective_transfer_window(size);
                connection_log::append(session_id, format!(
                    "sftp download mode=parallel initial_window={INITIAL_WINDOW} max_window={ceiling} read_size={size}"
                ));
                let mut last_log = Instant::now();
                download_ranges(Arc::new(transfer.raw), path, total, size, ceiling, &mut target, cancel, |bytes, latency, limit| {
                    if last_log.elapsed() >= Duration::from_secs(5) {
                        connection_log::append(session_id, format!(
                            "sftp download current={bytes} total={total} read_ms={} window={limit}", latency.as_millis()));
                        last_log = Instant::now();
                    }
                    report(bytes);
                }).await?
            } else {
                // 重连后只保留一个在途请求，避免再次触发并发读失败。
                if attempt > 0 {
                    unchanged(&attrs, &handle.sftp.metadata(path).await.map_err(|e| format!("Stat Error: {e}"))?)?;
                }
                connection_log::append(session_id, format!("sftp download mode=sequential attempt={attempt}"));
                let mut remote = handle.sftp.open(path).await.map_err(|e| format!("Open Error: {e}"))?;
                resume_verified(&mut remote, &mut target, total, cancel, &mut report).await?
            };
            check_download_size(total, Some(downloaded))?;
            let latest = handle.sftp.metadata(path).await.map_err(|e| format!("Stat Error: {e}"))?;
            unchanged(&attrs, &latest)?;
            Ok(downloaded)
        }).await;
        retire_failed_transport(&runtime.transfer, &handle, &result);
        match result {
            Ok(bytes) => return Ok(bytes),
            Err(error) => {
                let retry = attempt == 0 && retryable(&error) && !cancel.load(Ordering::Relaxed);
                connection_log::append(session_id, format!(
                    "sftp download stopped request={req_id} last_progress={current} retry={retry} error={error}"
                ));
                if !retry {
                    return Err(error);
                }
                emit(current, "retrying");
                handle = transfer_step(
                    cancel,
                    transfer_connection(
                        window.app_handle(),
                        runtime,
                        &runtime.transfer,
                        session_id,
                    ),
                )
                .await??;
            }
        }
    }
    unreachable!()
}

// SFTP v3 没有可靠的文件版本号。即使大小和秒级 mtime 相同，也须验证已交付的全部前缀。
// 在同一新句柄上继续读，绝不向本地文件或资源管理器重复写入已交付的数据。
async fn resume_verified(
    remote: &mut (impl AsyncRead + Unpin),
    target: &mut DownloadTarget<'_>,
    total: u64,
    cancel: &Arc<AtomicBool>,
    mut report: impl FnMut(u64),
) -> Result<u64, String> {
    use tokio::io::AsyncSeekExt;
    let prefix = match target {
        DownloadTarget::Local(file) => {
            file.flush()
                .await
                .map_err(|e| format!("Local flush: {e}"))?;
            let end = file
                .stream_position()
                .await
                .map_err(|e| format!("Local offset: {e}"))?;
            if end > 0 {
                file.rewind()
                    .await
                    .map_err(|e| format!("Local rewind: {e}"))?;
            }
            end
        }
        DownloadTarget::Drag { delivered, .. } => *delivered,
        DownloadTarget::Editor(_) => return Err("Invalid download target".into()),
    };
    if prefix > total {
        return Err("下载前缀超过远程文件大小".into());
    }
    let mut buffer = vec![0u8; UPLOAD_BLOCK];
    let mut compare = vec![0u8; prefix.min(buffer.len() as u64) as usize];
    let mut observed = Sha256::new();
    let mut offset = 0u64;
    let mismatch = "远程文件内容已变化，已停止续传，请重新下载";
    while offset < prefix {
        let size = (prefix - offset).min(buffer.len() as u64) as usize;
        remote
            .read_exact(&mut buffer[..size])
            .await
            .map_err(|e| format!("Read Error: {e}"))?;
        match target {
            DownloadTarget::Local(file) => {
                file.read_exact(&mut compare[..size])
                    .await
                    .map_err(|e| format!("Local read: {e}"))?;
                if buffer[..size] != compare[..size] {
                    return Err(mismatch.into());
                }
            }
            DownloadTarget::Drag { .. } => observed.update(&buffer[..size]),
            DownloadTarget::Editor(_) => unreachable!(),
        }
        offset += size as u64;
    }
    if let DownloadTarget::Drag { digest, .. } = target {
        if observed.finalize() != digest.clone().finalize() {
            return Err(mismatch.into());
        }
    }
    report(offset);
    let mut last_emit = Instant::now();
    loop {
        let n = remote
            .read(&mut buffer)
            .await
            .map_err(|e| format!("Read Error: {e}"))?;
        if n == 0 {
            return Ok(offset);
        }
        if n as u64 > total - offset {
            return Err(mismatch.into());
        }
        target.write(buffer[..n].to_vec(), cancel).await?;
        offset += n as u64;
        if last_emit.elapsed() >= SFTP_PROGRESS_EMIT_INTERVAL {
            report(offset);
            last_emit = Instant::now();
        }
    }
}
