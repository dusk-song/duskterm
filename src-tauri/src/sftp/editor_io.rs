use super::*;

const EDITOR_IO_TIMEOUT: Duration = Duration::from_secs(90);

pub struct EditorRequest {
    pub req_id: String,
    app: AppHandle,
    // 目录列表的大小只用于选择连接。实际读取仍受远端属性、EOF 和 8 MiB 上限约束。
    size_hint: u64,
}

impl EditorRequest {
    pub(super) fn new(
        app: AppHandle,
        req_id: Option<String>,
        size_hint: Option<u64>,
    ) -> Result<Self, String> {
        let id = match req_id {
            Some(id) => uuid::Uuid::parse_str(&id).map_err(|_| "Invalid editor request ID")?,
            None => uuid::Uuid::new_v4(),
        };
        Ok(Self {
            req_id: format!("editor-{id}"),
            app,
            size_hint: size_hint.unwrap_or(0),
        })
    }
}

#[derive(Default)]
pub(super) struct EditorIo {
    pub cancel: Arc<AtomicBool>,
    // 每次操作独占一个原始子系统。一次保存的多轮校验复用它，结束或超时后一起释放。
    reader: Option<(Arc<RawSftpSession>, usize)>,
}

impl EditorIo {
    pub async fn connect(
        request: EditorRequest,
        runtime: &ManagedSftpRuntime,
        session_id: &str,
        content_len: usize,
        cancel: Arc<AtomicBool>,
    ) -> Result<(Arc<SftpConnectionHandle>, Self), String> {
        let large = request.size_hint.max(content_len as u64) > SFTP_TRANSFER_BUFFER_SIZE as u64;
        let mut io = Self {
            cancel,
            reader: None,
        };
        if !large {
            return Ok((runtime.handle.clone(), io));
        }

        let handle = transfer_step(
            &io.cancel,
            transfer_connection(&request.app, runtime, &runtime.editor, session_id),
        )
        .await?
        .map_err(|error| format!("[EDITOR_CONNECT] {error}"))?;
        // 部分服务器限制 SSH 子通道数。此时在已经认证的连接上顺序读取。
        let open = open_raw_sftp_subsystem_for_transfer(
            handle.session.as_ref(),
            handle.shared_ssh_session.as_ref(),
        );
        if let Ok(Ok(transfer)) = transfer_step(
            &io.cancel,
            tokio::time::timeout(Duration::from_secs(10), open),
        )
        .await?
        {
            let size = effective_transfer_size(
                transfer.max_read_len,
                transfer.max_packet_len,
                SFTP_FALLBACK_READ_SIZE,
            );
            io.reader = Some((Arc::new(transfer.raw), size));
        }
        Ok((handle, io))
    }

    pub async fn step<T>(
        &self,
        future: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        transfer_step(
            &self.cancel,
            tokio::time::timeout(EDITOR_IO_TIMEOUT, future),
        )
        .await?
        .map_err(|_| "SFTP editor I/O timed out".to_string())?
    }

    // 提交后忽略取消信号，必须完成最终校验或恢复。
    pub fn committed(&self) -> Self {
        Self {
            cancel: Arc::default(),
            reader: self.reader.clone(),
        }
    }

    pub async fn read(
        &self,
        sftp: &SftpSession,
        path: &str,
        expected: Option<u64>,
        max_bytes: u64,
    ) -> Result<Vec<u8>, String> {
        self.step(async {
            if let (Some((raw, size)), Some(len)) = (&self.reader, expected) {
                if len > SFTP_TRANSFER_BUFFER_SIZE as u64 && len <= max_bytes {
                    let mut bytes = Vec::with_capacity(len as usize);
                    let result = download_ranges(
                        raw.clone(),
                        path,
                        len,
                        *size,
                        INLINE_EDITOR_MAX_CONCURRENT_READS,
                        &mut DownloadTarget::Editor(&mut bytes),
                        &self.cancel,
                        |_, _, _| {},
                    )
                    .await;
                    if result.is_ok() {
                        return Ok(bytes);
                    }
                    if self.cancel.load(Ordering::Relaxed) {
                        return Err("Transfer cancelled".into());
                    }
                    // 不支持并行读取或读取期间文件长度变化时，丢弃所有分块并重新读取完整内容。
                }
            }
            read_remote_editable_bytes_sequential(sftp, path, expected, max_bytes).await
        })
        .await
    }

    pub fn log(&self, session_id: &str, stage: &str, start: std::time::Instant) {
        connection_log::append(
            session_id,
            format!(
                "sftp editor stage={stage} parallel_available={} elapsed_ms={}",
                self.reader.is_some(),
                start.elapsed().as_millis()
            ),
        );
    }
}
