use std::collections::HashMap;
use std::sync::Mutex;

use tauri::{AppHandle, Window};
use tokio::sync::oneshot;

use crate::{
    sftp::{
        FileEntry, SftpAppState, SftpLsPagedResult, SftpOpenTextFileResult, SftpSaveTextFileResult,
        SftpStreamBridge, SshConfig as SftpConfig,
    },
    ssh::{self, SerialControlRequest, SerialControlResponse, SshConfig},
    storage::SharedStorageState,
    terminal_transfer::{TerminalTransferControl, TerminalTransferSelection},
    tunnel::{self, TunnelInfo, TunnelRequest, TunnelState},
};

use super::{
    actor::{spawn_session_actor, SessionActorHandle},
    message::SessionMessage,
    state::{resolve_hostkey_decision, SharedHostkeyDecision},
};

pub struct SessionSupervisor {
    actors: Mutex<HashMap<String, SessionActorHandle>>,
    pending_ssh_hostkeys: Mutex<HashMap<String, SharedHostkeyDecision>>,
    pending_sftp_hostkeys: Mutex<HashMap<String, super::state::SftpHostkeys>>,
}

#[cfg(test)]
mod tests {
    use super::SessionSupervisor;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn cancel_transfer_does_not_wait_for_actor_mailbox() {
        use crate::session::{actor::SessionActorHandle, state::TransferState};
        use std::sync::atomic::Ordering;
        let supervisor = SessionSupervisor::new();
        // Deliberately keep the mailbox unconsumed, like an actor blocked on path I/O.
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let transfers = TransferState::default();
        let token = transfers.register_cancel_token("pending-upload");
        supervisor.actors.lock().unwrap().insert(
            "busy".into(),
            SessionActorHandle {
                sender,
                transfers: transfers.clone(),
                terminal_handles: Default::default(),
            },
        );
        tokio::time::timeout(
            std::time::Duration::from_millis(250),
            supervisor.cancel_sftp_transfer("busy".into(), "pending-upload".into()),
        )
        .await
        .expect("cancel must bypass the busy actor")
        .unwrap();
        // The queued start message must reuse, rather than reset, this cancellation.
        let started = transfers.register_cancel_token("pending-upload");
        assert!(std::sync::Arc::ptr_eq(&token, &started));
        assert!(started.load(Ordering::Relaxed));
        transfers.cleanup("pending-upload");
        assert!(transfers.cancel("pending-upload").is_err());
    }

    #[tokio::test]
    async fn confirm_hostkey_resolves_pending_decision_without_actor_roundtrip() {
        let supervisor = SessionSupervisor::new();
        let (tx, rx) = oneshot::channel();

        {
            let pending = supervisor.ssh_hostkey_decision("session-1");
            *pending.lock().unwrap() = Some(tx);
        }

        let result = supervisor
            .confirm_hostkey("session-1".to_string(), true)
            .await;

        assert!(result.is_ok());
        assert_eq!(rx.await.unwrap(), true);
    }

    #[tokio::test]
    async fn confirm_sftp_hostkey_resolves_pending_decision_without_actor_roundtrip() {
        let supervisor = SessionSupervisor::new();
        let (tx, rx) = oneshot::channel();

        {
            let pending = supervisor.sftp_hostkey_decision("session-1");
            pending.lock().unwrap().insert("request".into(), tx);
        }

        let result = supervisor
            .confirm_sftp_hostkey("session-1::sftp-key::request".to_string(), false)
            .await;

        assert!(result.is_ok());
        assert_eq!(rx.await.unwrap(), false);
    }

    #[tokio::test]
    async fn confirm_jump_hostkey_uses_parent_session_pending_decision() {
        let supervisor = SessionSupervisor::new();
        let (tx, rx) = oneshot::channel();

        {
            let pending = supervisor.ssh_hostkey_decision("session-1");
            *pending.lock().unwrap() = Some(tx);
        }

        let result = supervisor
            .confirm_hostkey("session-1::jump".to_string(), true)
            .await;

        assert!(result.is_ok());
        assert_eq!(rx.await.unwrap(), true);
    }
}

impl SessionSupervisor {
    const GLOBAL_TUNNEL_RUNTIME_ID: &'static str = "__global_tunnel_runtime__";

    pub fn new() -> Self {
        Self {
            actors: Mutex::new(HashMap::new()),
            pending_ssh_hostkeys: Mutex::new(HashMap::new()),
            pending_sftp_hostkeys: Mutex::new(HashMap::new()),
        }
    }

    fn get_actor(&self, session_id: &str) -> Result<SessionActorHandle, String> {
        self.actors
            .lock()
            .unwrap()
            .get(session_id)
            .cloned()
            .ok_or_else(|| "Session runtime not found".to_string())
    }

    // Queries reuse the authenticated root connection; never create or reconnect one.
    pub(crate) fn ai_ssh_session(
        &self,
        session_id: &str,
    ) -> Result<(crate::ssh::SharedSshSessionSlot, String), String> {
        let actor = self.get_actor(session_id)?;
        let handles = actor.terminal_handles.lock().map_err(|_| "终端状态不可用")?;
        let handle = handles
            .get(session_id)
            .filter(|handle| handle.is_live())
            .ok_or("SSH 终端已关闭")?;
        if handle
            .shared_session
            .lock()
            .map_err(|_| "SSH 状态不可用")?
            .is_none()
        {
            return Err("当前会话不是已连接的 SSH 会话".into());
        }
        let identity = handle.ssh_diagnostic_identity.clone().ok_or("SSH 终端缺少连接标识")?;
        Ok((handle.shared_session.clone(), identity))
    }

    #[cfg(windows)]
    pub(crate) fn ai_cmd_session(
        &self,
        session_id: &str,
    ) -> Result<(tokio::sync::mpsc::UnboundedSender<()>, std::path::PathBuf), String> {
        // A local split has its own PTY and directory, under the workspace actor.
        let terminals: Vec<_> = self
            .actors
            .lock()
            .map_err(|_| "终端状态不可用")?
            .values()
            .map(|actor| actor.terminal_handles.clone())
            .collect();
        for terminals in terminals {
            let handles = terminals.lock().map_err(|_| "终端状态不可用")?;
            if let Some(handle) = handles.get(session_id) {
                if !handle.is_live() || handle.close_tx.is_closed() {
                    return Err("本地 CMD 终端已关闭".into());
                }
                let directory = handle.local_cmd_directory.clone().ok_or("当前会话不是本地 CMD")?;
                return Ok((handle.close_tx.clone(), directory));
            }
        }
        Err("本地 CMD 终端已关闭".into())
    }

    fn get_or_spawn_actor(&self, session_id: &str) -> SessionActorHandle {
        let pending_ssh_hostkey = self.ssh_hostkey_decision(session_id);
        let pending_sftp_hostkey = self.sftp_hostkey_decision(session_id);
        let mut actors = self.actors.lock().unwrap();
        actors
            .entry(session_id.to_string())
            .or_insert_with(|| {
                spawn_session_actor(
                    session_id.to_string(),
                    pending_ssh_hostkey,
                    pending_sftp_hostkey,
                )
            })
            .clone()
    }

    fn remove_actor(&self, session_id: &str) {
        self.actors.lock().unwrap().remove(session_id);
        self.pending_ssh_hostkeys.lock().unwrap().remove(session_id);
        self.pending_sftp_hostkeys
            .lock()
            .unwrap()
            .remove(session_id);
    }

    fn hostkey_decision(
        map: &Mutex<HashMap<String, SharedHostkeyDecision>>,
        session_id: &str,
    ) -> SharedHostkeyDecision {
        map.lock()
            .unwrap()
            .entry(session_id.to_string())
            .or_default()
            .clone()
    }

    fn ssh_hostkey_decision(&self, session_id: &str) -> SharedHostkeyDecision {
        Self::hostkey_decision(&self.pending_ssh_hostkeys, session_id)
    }

    pub(crate) async fn connect_database_ssh(
        &self,
        app: AppHandle,
        config: ssh::SshConfig,
    ) -> Result<ssh::SharedTunnelSshConnection, String> {
        let id = format!("redis-ssh-{}", uuid::Uuid::new_v4());
        // Redis 连接可在等待 SSH 主机密钥时取消，Future 被丢弃也要移除登记。
        struct PendingHostkey<'a>(&'a SessionSupervisor, &'a str);
        impl Drop for PendingHostkey<'_> {
            fn drop(&mut self) {
                self.0.pending_ssh_hostkeys.lock().unwrap().remove(self.1);
            }
        }
        let pending = self.ssh_hostkey_decision(&id);
        let _guard = PendingHostkey(self, &id);
        ssh::connect_shared_ssh_runtime(app, pending, id.clone(), config, None).await
    }

    fn sftp_hostkey_decision(&self, session_id: &str) -> super::state::SftpHostkeys {
        self.pending_sftp_hostkeys
            .lock()
            .unwrap()
            .entry(session_id.to_owned())
            .or_default()
            .clone()
    }

    fn jump_parent_session_id(session_id: &str) -> Option<&str> {
        const JUMP_MARKER: &str = "::jump";
        session_id
            .find(JUMP_MARKER)
            .filter(|index| *index > 0)
            .map(|index| &session_id[..index])
    }

    fn resolve_hostkey_for_session(
        map: &Mutex<HashMap<String, SharedHostkeyDecision>>,
        session_id: &str,
        accept: bool,
    ) -> Result<(), String> {
        let exact = map.lock().unwrap().get(session_id).cloned();
        if let Some(pending) = exact {
            if resolve_hostkey_decision(&pending, accept).is_ok() {
                return Ok(());
            }
        }

        if let Some(parent_session_id) = Self::jump_parent_session_id(session_id) {
            let parent = map.lock().unwrap().get(parent_session_id).cloned();
            if let Some(pending) = parent {
                return resolve_hostkey_decision(&pending, accept);
            }
        }

        Err("No pending host key confirmation".to_string())
    }

    fn normalized_session_id(session_id: Option<String>) -> Option<String> {
        session_id.and_then(|value| {
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        })
    }

    pub async fn connect(
        &self,
        app_handle: AppHandle,
        sftp_state: SftpAppState,
        session_id: String,
        config: SshConfig,
        wait_for_serial_ready: bool,
    ) -> Result<String, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::Connect {
                app_handle,
                sftp_state,
                config,
                respond_to,
            })
            .map_err(|_| "Failed to send connect message to session actor".to_string())?;

        let id = rx
            .await
            .map_err(|_| "Session actor dropped connect response".to_string())??;
        if wait_for_serial_ready {
            let handle = actor
                .terminal_handles
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .ok_or_else(|| "串口会话已关闭".to_string())?;
            // 等待初始化时保持会话 actor 可用，以便及时处理用户的关闭请求。
            handle.wait_serial_ready().await?;
        }
        Ok(id)
    }

    pub async fn confirm_hostkey(&self, session_id: String, accept: bool) -> Result<(), String> {
        Self::resolve_hostkey_for_session(&self.pending_ssh_hostkeys, &session_id, accept)
    }

    pub async fn write_terminal(&self, session_id: String, data: String) -> Result<(), String> {
        let actor = self.get_actor(&session_id)?;
        let handle = actor
            .terminal_handles
            .lock()
            .unwrap()
            .get(&session_id)
            .cloned()
            .ok_or_else(|| "Session not connected".to_string())?;
        crate::ssh::write_ssh_runtime(&handle, data)
    }

    pub async fn control_serial(
        &self,
        session_id: String,
        request: SerialControlRequest,
    ) -> Result<SerialControlResponse, String> {
        let actor = self.get_actor(&session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ControlSerial {
                request,
                respond_to,
            })
            .map_err(|_| "Failed to send serial control message to session actor".to_string())?;
        rx.await
            .map_err(|_| "Session actor dropped serial control response".to_string())?
    }

    pub async fn resize_terminal(
        &self,
        session_id: String,
        cols: u32,
        rows: u32,
    ) -> Result<(), String> {
        let actor = self.get_actor(&session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ResizeTerminal {
                cols,
                rows,
                respond_to,
            })
            .map_err(|_| "Failed to send terminal resize to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped resize response".to_string())?
    }

    pub async fn open_shell_channel(
        &self,
        app_handle: AppHandle,
        root_session_id: String,
        channel_id: String,
        term_type: Option<String>,
        login_script: Option<String>,
    ) -> Result<(), String> {
        let actor = self.get_actor(&root_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::OpenShellChannel {
                app_handle,
                channel_id,
                term_type,
                login_script,
                respond_to,
            })
            .map_err(|_| "Failed to send open shell channel message".to_string())?;
        rx.await
            .map_err(|_| "Session actor dropped open shell channel response".to_string())?
    }

    pub async fn write_shell_channel(
        &self,
        root_session_id: String,
        channel_id: String,
        data: String,
    ) -> Result<(), String> {
        let actor = self.get_actor(&root_session_id)?;
        let handle = actor
            .terminal_handles
            .lock()
            .unwrap()
            .get(&channel_id)
            .cloned()
            .ok_or_else(|| "Shell channel not found".to_string())?;
        crate::ssh::write_ssh_runtime(&handle, data)
    }

    pub async fn resize_shell_channel(
        &self,
        root_session_id: String,
        channel_id: String,
        cols: u32,
        rows: u32,
    ) -> Result<(), String> {
        let actor = self.get_actor(&root_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ResizeShellChannel {
                channel_id,
                cols,
                rows,
                respond_to,
            })
            .map_err(|_| "Failed to send shell channel resize".to_string())?;
        rx.await
            .map_err(|_| "Session actor dropped shell channel resize response".to_string())?
    }

    pub async fn close_shell_channel(
        &self,
        root_session_id: String,
        channel_id: String,
    ) -> Result<(), String> {
        let actor = self.get_actor(&root_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::CloseShellChannel {
                channel_id,
                respond_to,
            })
            .map_err(|_| "Failed to send close shell channel message".to_string())?;
        rx.await
            .map_err(|_| "Session actor dropped close shell channel response".to_string())?
    }

    pub async fn accept_terminal_transfer(
        &self,
        workspace_session_id: String,
        channel_id: Option<String>,
        request_id: String,
        selection: TerminalTransferSelection,
    ) -> Result<(), String> {
        let actor = self.get_actor(&workspace_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ControlTerminalTransfer {
                channel_id,
                control: TerminalTransferControl::Accept {
                    request_id,
                    selection,
                    respond_to,
                },
            })
            .map_err(|_| "Failed to send ZMODEM accept message".to_string())?;
        rx.await
            .map_err(|_| "ZMODEM runtime dropped accept response".to_string())?
    }

    pub async fn reject_terminal_transfer(
        &self,
        workspace_session_id: String,
        channel_id: Option<String>,
        request_id: String,
    ) -> Result<(), String> {
        let actor = self.get_actor(&workspace_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ControlTerminalTransfer {
                channel_id,
                control: TerminalTransferControl::Reject {
                    request_id,
                    respond_to,
                },
            })
            .map_err(|_| "Failed to send ZMODEM reject message".to_string())?;
        rx.await
            .map_err(|_| "ZMODEM runtime dropped reject response".to_string())?
    }

    pub async fn cancel_terminal_transfer(
        &self,
        workspace_session_id: String,
        channel_id: Option<String>,
        operation_id: String,
    ) -> Result<(), String> {
        let actor = self.get_actor(&workspace_session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ControlTerminalTransfer {
                channel_id,
                control: TerminalTransferControl::Cancel {
                    operation_id,
                    respond_to,
                },
            })
            .map_err(|_| "Failed to send ZMODEM cancel message".to_string())?;
        rx.await
            .map_err(|_| "ZMODEM runtime dropped cancel response".to_string())?
    }

    pub async fn disconnect(
        &self,
        sftp_state: SftpAppState,
        tunnel_state: TunnelState,
        session_id: String,
    ) -> Result<(), String> {
        let actor = self.get_actor(&session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::Disconnect {
                sftp_state,
                tunnel_state,
                respond_to,
            })
            .map_err(|_| "Failed to send disconnect to session actor".to_string())?;

        let result = rx
            .await
            .map_err(|_| "Session actor dropped disconnect response".to_string())?;
        self.remove_actor(&session_id);
        result
    }

    pub async fn disconnect_all(
        &self,
        sftp_state: SftpAppState,
        tunnel_state: TunnelState,
    ) -> Result<(), String> {
        let session_ids = self
            .actors
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut first_error = None;

        for session_id in session_ids {
            if let Err(error) = self
                .disconnect(sftp_state.clone(), tunnel_state.clone(), session_id)
                .await
            {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub async fn start_tunnel(
        &self,
        app_handle: AppHandle,
        tunnel_state: TunnelState,
        request: TunnelRequest,
    ) -> Result<TunnelInfo, String> {
        let session_id = Self::normalized_session_id(request.session_id.clone())
            .unwrap_or_else(|| Self::GLOBAL_TUNNEL_RUNTIME_ID.to_string());

        let actor = if request.temporary == Some(true) {
            self.get_actor(&session_id)?
        } else {
            self.get_or_spawn_actor(&session_id)
        };
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StartTunnel {
                app_handle,
                tunnel_state,
                request,
                respond_to,
            })
            .map_err(|_| "Failed to send tunnel start message to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped tunnel start response".to_string())?
    }

    pub async fn start_tunnel_from_config(
        &self,
        app_handle: AppHandle,
        tunnel_state: TunnelState,
        storage_state: SharedStorageState,
        config_id: String,
    ) -> Result<TunnelInfo, String> {
        let session_id = tunnel::load_session_id_for_tunnel_config(&storage_state, &config_id)?;
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StartTunnelFromConfig {
                app_handle,
                tunnel_state,
                storage_state,
                config_id,
                respond_to,
            })
            .map_err(|_| {
                "Failed to send saved tunnel start message to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped saved tunnel start response".to_string())?
    }

    pub async fn stop_tunnel(
        &self,
        tunnel_state: TunnelState,
        tunnel_id: String,
    ) -> Result<(), String> {
        let session_id = tunnel_state
            .session_id_for_tunnel(&tunnel_id)?
            .unwrap_or_else(|| Self::GLOBAL_TUNNEL_RUNTIME_ID.to_string());
        let actor = self.get_or_spawn_actor(&session_id);

        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StopTunnel {
                tunnel_state,
                tunnel_id,
                respond_to,
            })
            .map_err(|_| "Failed to send tunnel stop message to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped tunnel stop response".to_string())?
    }

    pub async fn check_tunnel_target(
        &self,
        app_handle: AppHandle,
        tunnel_state: TunnelState,
        tunnel_id: String,
    ) -> Result<TunnelInfo, String> {
        let session_id = tunnel_state.session_id_for_tunnel(&tunnel_id)?
            .unwrap_or_else(|| Self::GLOBAL_TUNNEL_RUNTIME_ID.to_string());
        let actor = self.get_actor(&session_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor.sender.send(SessionMessage::CheckTunnelTarget {
            app_handle, tunnel_state, tunnel_id, respond_to,
        }).map_err(|_| "Failed to send tunnel check message".to_string())?;
        rx.await.map_err(|_| "Session actor dropped tunnel check response".to_string())?
    }

    pub async fn connect_sftp(
        &self,
        app_handle: AppHandle,
        sftp_state: SftpAppState,
        session_id: String,
        config: SftpConfig,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ConnectSftp {
                app_handle,
                sftp_state,
                config,
                respond_to,
            })
            .map_err(|_| "Failed to send SFTP connect message to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP connect response".to_string())?
    }

    pub async fn confirm_sftp_hostkey(
        &self,
        session_id: String,
        accept: bool,
    ) -> Result<(), String> {
        // 仅接受当前请求的完整标识。跳板机和目标机各有自己的确认 ID。
        let (parent, token) = session_id
            .rsplit_once("::sftp-key::")
            .ok_or("Invalid SFTP host key request")?;
        let pending = self
            .pending_sftp_hostkeys
            .lock()
            .unwrap()
            .get(parent)
            .cloned()
            .ok_or("SFTP session closed")?;
        let tx = pending
            .lock()
            .unwrap()
            .remove(token)
            .ok_or("No pending host key confirmation")?;
        tx.send(accept)
            .map_err(|_| "SFTP confirmation expired".into())
    }

    pub async fn disconnect_sftp(&self, session_id: String) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);

        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::DisconnectSftp { respond_to })
            .map_err(|_| "Failed to send SFTP disconnect to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP disconnect response".to_string())?
    }

    pub async fn is_sftp_connected(&self, session_id: String) -> Result<bool, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::IsSftpConnected { respond_to })
            .map_err(|_| "Failed to send SFTP status request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP status response".to_string())?
    }

    pub async fn sftp_default_directory(&self, session_id: String) -> Result<String, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::GetSftpDefaultDirectory { respond_to })
            .map_err(|_| {
                "Failed to send SFTP default directory request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP default directory response".to_string())?
    }

    pub async fn list_sftp_dir(
        &self,
        session_id: String,
        path: String,
    ) -> Result<Vec<FileEntry>, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ListSftpDir { path, respond_to })
            .map_err(|_| "Failed to send SFTP list request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP list response".to_string())?
    }

    pub async fn list_sftp_dir_paged(
        &self,
        session_id: String,
        path: String,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Result<SftpLsPagedResult, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ListSftpDirPaged {
                path,
                offset,
                limit,
                respond_to,
            })
            .map_err(|_| "Failed to send paged SFTP list request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped paged SFTP list response".to_string())?
    }

    pub async fn read_sftp_file(&self, session_id: String, path: String) -> Result<String, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ReadSftpFile { path, respond_to })
            .map_err(|_| "Failed to send SFTP read request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP read response".to_string())?
    }

    pub async fn open_sftp_text_file(
        &self,
        request: crate::sftp::EditorRequest,
        session_id: String,
        path: String,
    ) -> Result<SftpOpenTextFileResult, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let req_id = request.req_id.clone();
        actor.transfers.register_editor(&req_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::OpenSftpTextFile {
                request,
                path,
                respond_to,
            })
            .map_err(|_| {
                actor.transfers.cleanup(&req_id);
                "Failed to send SFTP text open request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP text open response".to_string())?
    }

    pub async fn write_sftp_file(
        &self,
        session_id: String,
        path: String,
        content: String,
        expected_modified: Option<u64>,
        expected_size: Option<u64>,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::WriteSftpFile {
                path,
                content,
                expected_modified,
                expected_size,
                respond_to,
            })
            .map_err(|_| "Failed to send SFTP write request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP write response".to_string())?
    }

    pub async fn save_sftp_text_file(
        &self,
        request: crate::sftp::EditorRequest,
        session_id: String,
        path: String,
        content: String,
        expected_cas_token: String,
    ) -> Result<SftpSaveTextFileResult, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let req_id = request.req_id.clone();
        actor.transfers.register_editor(&req_id)?;
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::SaveSftpTextFile {
                request,
                path,
                content,
                expected_cas_token,
                respond_to,
            })
            .map_err(|_| {
                actor.transfers.cleanup(&req_id);
                "Failed to send SFTP text save request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP text save response".to_string())?
    }

    pub async fn sftp_exists(&self, session_id: String, path: String) -> Result<bool, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::SftpExists { path, respond_to })
            .map_err(|_| "Failed to send SFTP exists request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP exists response".to_string())?
    }

    pub async fn mkdir_sftp(&self, session_id: String, path: String) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::MkdirSftp { path, respond_to })
            .map_err(|_| "Failed to send SFTP mkdir request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP mkdir response".to_string())?
    }

    pub async fn rename_sftp(
        &self,
        session_id: String,
        from_path: String,
        to_path: String,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::RenameSftp {
                from_path,
                to_path,
                respond_to,
            })
            .map_err(|_| "Failed to send SFTP rename request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP rename response".to_string())?
    }

    pub async fn remove_sftp(
        &self,
        session_id: String,
        path: String,
        is_dir: bool,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::RemoveSftp {
                path,
                is_dir,
                respond_to,
            })
            .map_err(|_| "Failed to send SFTP remove request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP remove response".to_string())?
    }

    pub async fn chmod_sftp(
        &self,
        session_id: String,
        path: String,
        permissions: u32,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::ChmodSftp {
                path,
                permissions,
                respond_to,
            })
            .map_err(|_| "Failed to send SFTP chmod request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP chmod response".to_string())?
    }

    pub async fn stat_sftp(&self, session_id: String, path: String) -> Result<FileEntry, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StatSftp { path, respond_to })
            .map_err(|_| "Failed to send SFTP stat request to session actor".to_string())?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP stat response".to_string())?
    }

    pub async fn start_sftp_download(
        &self,
        window: Window,
        session_id: String,
        remote_path: String,
        local_path: String,
        req_id: String,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        actor.transfers.register_cancel_token(&req_id);
        let cleanup_req_id = req_id.clone();
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StartSftpDownload {
                window,
                remote_path,
                local_path,
                req_id,
                respond_to,
            })
            .map_err(|_| {
                actor.transfers.cleanup(&cleanup_req_id);
                "Failed to send SFTP download request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP download response".to_string())?
    }

    pub async fn start_sftp_drag_download(
        &self,
        window: Window,
        session_id: String,
        remote_path: String,
        req_id: String,
        total_size: u64,
    ) -> Result<SftpStreamBridge, String> {
        let actor = self.get_or_spawn_actor(&session_id);
        actor.transfers.register_cancel_token(&req_id);
        let cleanup_req_id = req_id.clone();
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StartSftpDragDownload {
                window,
                remote_path,
                req_id,
                total_size,
                respond_to,
            })
            .map_err(|_| {
                actor.transfers.cleanup(&cleanup_req_id);
                "Failed to send SFTP drag download request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP drag download response".to_string())?
    }

    pub async fn start_sftp_upload(
        &self,
        window: Window,
        session_id: String,
        local_path: String,
        remote_path: String,
        req_id: String,
    ) -> Result<(), String> {
        let actor = self.get_or_spawn_actor(&session_id);
        actor.transfers.register_cancel_token(&req_id);
        let cleanup_req_id = req_id.clone();
        let (respond_to, rx) = oneshot::channel();
        actor
            .sender
            .send(SessionMessage::StartSftpUpload {
                window,
                local_path,
                remote_path,
                req_id,
                respond_to,
            })
            .map_err(|_| {
                actor.transfers.cleanup(&cleanup_req_id);
                "Failed to send SFTP upload request to session actor".to_string()
            })?;

        rx.await
            .map_err(|_| "Session actor dropped SFTP upload response".to_string())?
    }

    pub async fn cancel_sftp_transfer(
        &self,
        session_id: String,
        req_id: String,
    ) -> Result<(), String> {
        // Metadata and path mutations may be awaiting I/O inside the actor. Cancellation
        // must not queue behind those operations (or behind the transfer it must stop).
        self.get_actor(&session_id)?.transfers.cancel(&req_id)
    }
}
