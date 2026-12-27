use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

pub type SharedHostkeyDecision = Arc<Mutex<Option<oneshot::Sender<bool>>>>;
// 每次 SFTP 握手独立确认，防止并发、超时或重连后将旧响应交给另一台主机。
pub type SftpHostkeys = Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>;

pub struct SessionRuntimeState {
    pub lifecycle: LifecycleState,
    pub terminal: TerminalState,
    pub ssh: Option<ManagedSshRuntime>,
    pub ssh_config: Option<crate::ssh::SshConfig>,
    pub shell_channels: HashMap<String, ManagedSshRuntime>,
    pub local_config: Option<crate::local_terminal::LocalTerminalConfig>,
    pub sftp: Option<ManagedSftpRuntime>,
    pub tunnels: TunnelRuntimeState,
    pub security: SecurityState,
    pub transfers: TransferState,
    pub transfer_tasks: HashMap<String, tokio::task::JoinHandle<()>>,
}

impl SessionRuntimeState {
    pub fn with_hostkey_decisions(
        pending_ssh_hostkey: SharedHostkeyDecision,
        pending_sftp_hostkey: SftpHostkeys,
    ) -> Self {
        Self {
            security: SecurityState::with_hostkey_decisions(
                pending_ssh_hostkey,
                pending_sftp_hostkey,
            ),
            ..Self::default()
        }
    }
}

impl Default for SessionRuntimeState {
    fn default() -> Self {
        Self {
            lifecycle: LifecycleState::default(),
            terminal: TerminalState::default(),
            ssh: None,
            ssh_config: None,
            shell_channels: HashMap::new(),
            local_config: None,
            sftp: None,
            tunnels: TunnelRuntimeState::default(),
            security: SecurityState::default(),
            transfers: TransferState::default(),
            transfer_tasks: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum LifecycleState {
    #[default]
    Idle,
    Starting,
    Active,
    Error,
    Closed,
}

#[derive(Clone, Debug, Default)]
pub struct TerminalState {
    pub attached: bool,
}

#[derive(Clone, Debug)]
pub struct SecurityState {
    pub pending_ssh_hostkey: SharedHostkeyDecision,
    pub pending_sftp_hostkey: SftpHostkeys,
}

impl Default for SecurityState {
    fn default() -> Self {
        Self {
            pending_ssh_hostkey: Arc::new(Mutex::new(None)),
            pending_sftp_hostkey: Default::default(),
        }
    }
}

impl SecurityState {
    pub fn with_hostkey_decisions(
        pending_ssh_hostkey: SharedHostkeyDecision,
        pending_sftp_hostkey: SftpHostkeys,
    ) -> Self {
        Self {
            pending_ssh_hostkey,
            pending_sftp_hostkey,
        }
    }
}

pub fn resolve_hostkey_decision(
    pending: &SharedHostkeyDecision,
    accept: bool,
) -> Result<(), String> {
    let sender = pending.lock().unwrap().take();
    if let Some(tx) = sender {
        let _ = tx.send(accept);
        Ok(())
    } else {
        Err("No pending host key confirmation".to_string())
    }
}

#[derive(Clone, Debug, Default)]
pub struct TransferState {
    pub cancel_tokens: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl TransferState {
    pub fn register_cancel_token(&self, req_id: &str) -> Arc<AtomicBool> {
        self.cancel_tokens
            .lock()
            .unwrap()
            .entry(req_id.to_string())
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone()
    }

    // 在入队前注册，允许关闭弹窗时取消尚在等待 actor 的请求。
    pub fn register_editor(&self, req_id: &str) -> Result<(), String> {
        let mut tokens = self.cancel_tokens.lock().unwrap();
        if tokens.contains_key(req_id) {
            return Err("Duplicate editor request".into());
        }
        tokens.insert(req_id.to_owned(), Arc::default());
        Ok(())
    }

    pub fn cleanup(&self, req_id: &str) {
        self.cancel_tokens.lock().unwrap().remove(req_id);
    }

    pub fn cancel(&self, req_id: &str) -> Result<(), String> {
        let map = self.cancel_tokens.lock().unwrap();
        if let Some(token) = map.get(req_id) {
            token.store(true, Ordering::Relaxed);
            Ok(())
        } else {
            Err("No active transfer found for this ID".to_string())
        }
    }

    pub fn cancel_all(&self) {
        let map = self.cancel_tokens.lock().unwrap();
        for token in map.values() {
            token.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
pub struct TunnelRuntimeState {
    pub handles: HashMap<String, ManagedTunnelRuntime>,
}

pub struct ManagedTunnelRuntime {
    pub shutdown: Option<oneshot::Sender<()>>,
    pub task: Option<tokio::task::JoinHandle<()>>,
    pub probe_slot: Option<crate::ssh::SharedSshSessionSlot>,
}

pub struct ManagedSshRuntime {
    pub handle: crate::ssh::TerminalRuntimeHandle,
    pub task: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Clone)]
pub struct ManagedSftpRuntime {
    pub handle: Arc<crate::sftp::SftpConnectionHandle>,
    pub pending_hostkeys: SftpHostkeys,
    // 每次重新连接目录会话都新建缓存，避免复用旧账号或旧主机的连接。
    pub transfer: SftpConnectionCache,
    // 仅首次大文件编辑时创建，避免上传任务占满编辑或终端的发送队列。
    pub editor: SftpConnectionCache,
    pub state: crate::sftp::SftpAppState,
}

pub type SftpConnectionCache =
    Arc<tokio::sync::Mutex<Option<Arc<crate::sftp::SftpConnectionHandle>>>>;
