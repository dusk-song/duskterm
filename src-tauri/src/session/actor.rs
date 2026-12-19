use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::{local_terminal, sftp, ssh, tunnel};

use super::{
    message::SessionMessage,
    state::{LifecycleState, SessionRuntimeState, SharedHostkeyDecision, TransferState},
};

#[derive(Clone)]
pub struct SessionActorHandle {
    pub sender: UnboundedSender<SessionMessage>,
    pub transfers: TransferState,
    pub terminal_handles: Arc<Mutex<HashMap<String, ssh::TerminalRuntimeHandle>>>,
}

fn reap_finished_transfer_tasks(runtime_state: &mut SessionRuntimeState) {
    runtime_state
        .transfer_tasks
        .retain(|_, task| !task.is_finished());
}

async fn drain_transfer_tasks(runtime_state: &mut SessionRuntimeState) {
    runtime_state.transfers.cancel_all();
    let tasks = std::mem::take(&mut runtime_state.transfer_tasks);
    for (_, task) in tasks {
        let _ = task.await;
    }
}

pub fn spawn_session_actor(
    session_id: String,
    pending_ssh_hostkey: SharedHostkeyDecision,
    pending_sftp_hostkey: SharedHostkeyDecision,
) -> SessionActorHandle {
    let (sender, mut receiver) = unbounded_channel::<SessionMessage>();
    let actor_sender = sender.clone();
    let transfers = TransferState::default();
    let actor_transfers = transfers.clone();
    let terminal_handles = Arc::new(Mutex::new(HashMap::new()));
    let actor_terminal_handles = terminal_handles.clone();

    tokio::spawn(async move {
        let mut runtime_state =
            SessionRuntimeState::with_hostkey_decisions(pending_ssh_hostkey, pending_sftp_hostkey);
        runtime_state.transfers = transfers;

        while let Some(message) = receiver.recv().await {
            match message {
                SessionMessage::Connect {
                    app_handle,
                    sftp_state,
                    config,
                    respond_to,
                } => {
                    runtime_state.lifecycle = LifecycleState::Starting;
                    runtime_state.terminal.attached = true;
                    runtime_state.ssh_config = None;

                    let is_local = ssh::is_local_protocol(&config);
                    let ssh_config = (config.protocol.as_deref().unwrap_or("ssh").trim().eq_ignore_ascii_case("ssh"))
                        .then(|| config.clone());
                    let local_config = if is_local {
                        match local_terminal::resolve_local_config(&config) {
                            Ok(config) => Some(config),
                            Err(error) => {
                                runtime_state.lifecycle = LifecycleState::Error;
                                let _ = respond_to.send(Err(error));
                                continue;
                            }
                        }
                    } else {
                        None
                    };

                    let result = if let Some(config) = local_config.clone() {
                        local_terminal::connect_local_terminal_runtime(
                            app_handle,
                            session_id.clone(),
                            config,
                        )
                        .await
                    } else {
                        ssh::connect_ssh_runtime(
                            app_handle,
                            sftp_state,
                            runtime_state.security.pending_ssh_hostkey.clone(),
                            session_id.clone(),
                            config,
                        )
                        .await
                    };

                    let response = match result {
                        Ok(runtime) => {
                            terminal_handles
                                .lock()
                                .unwrap()
                                .insert(session_id.clone(), runtime.handle.clone());
                            runtime_state.ssh = Some(runtime);
                            runtime_state.ssh_config = ssh_config;
                            runtime_state.local_config = local_config;
                            runtime_state.lifecycle = LifecycleState::Active;
                            Ok(session_id.clone())
                        }
                        Err(error) => {
                            runtime_state.lifecycle = LifecycleState::Error;
                            Err(error)
                        }
                    };
                    let _ = respond_to.send(response);
                }
                SessionMessage::ControlSerial {
                    request,
                    respond_to,
                } => {
                    let Some(runtime) = runtime_state.ssh.as_ref() else {
                        let _ = respond_to.send(Err("Session not connected".to_string()));
                        continue;
                    };
                    let handle = runtime.handle.clone();
                    tokio::spawn(async move {
                        let result = ssh::control_serial_runtime(&handle, request).await;
                        let _ = respond_to.send(result);
                    });
                }
                SessionMessage::ResizeTerminal {
                    cols,
                    rows,
                    respond_to,
                } => {
                    let result = runtime_state
                        .ssh
                        .as_ref()
                        .ok_or_else(|| "Session not connected".to_string())
                        .and_then(|runtime| ssh::resize_ssh_runtime(&runtime.handle, cols, rows));
                    let _ = respond_to.send(result);
                }
                SessionMessage::OpenShellChannel {
                    app_handle,
                    channel_id,
                    term_type,
                    login_script,
                    respond_to,
                } => {
                    let result = if runtime_state.shell_channels.contains_key(&channel_id) {
                        Err("Shell channel already exists".to_string())
                    } else if let Some(local_config) = runtime_state.local_config.clone() {
                        local_terminal::connect_local_terminal_runtime(
                            app_handle,
                            channel_id.clone(),
                            local_config,
                        )
                        .await
                        .map(|runtime| {
                            terminal_handles
                                .lock()
                                .unwrap()
                                .insert(channel_id.clone(), runtime.handle.clone());
                            runtime_state.shell_channels.insert(channel_id, runtime);
                        })
                    } else if let Some(root_runtime) = runtime_state.ssh.as_ref() {
                        ssh::open_shared_shell_channel_runtime(
                            app_handle,
                            &root_runtime.handle,
                            session_id.clone(),
                            channel_id.clone(),
                            term_type,
                            login_script,
                        )
                        .await
                        .map(|runtime| {
                            terminal_handles
                                .lock()
                                .unwrap()
                                .insert(channel_id.clone(), runtime.handle.clone());
                            runtime_state.shell_channels.insert(channel_id, runtime);
                        })
                    } else {
                        Err("Root SSH session is not connected".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ResizeShellChannel {
                    channel_id,
                    cols,
                    rows,
                    respond_to,
                } => {
                    let result = runtime_state
                        .shell_channels
                        .get(&channel_id)
                        .ok_or_else(|| "Shell channel not found".to_string())
                        .and_then(|runtime| ssh::resize_ssh_runtime(&runtime.handle, cols, rows));
                    let _ = respond_to.send(result);
                }
                SessionMessage::CloseShellChannel {
                    channel_id,
                    respond_to,
                } => {
                    terminal_handles.lock().unwrap().remove(&channel_id);
                    let result = if let Some(mut runtime) =
                        runtime_state.shell_channels.remove(&channel_id)
                    {
                        let _ = runtime.handle.close_tx.send(());
                        if let Some(task) = runtime.task.take() {
                            let _ = task.await;
                        }
                        Ok(())
                    } else {
                        Ok(())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ControlTerminalTransfer {
                    channel_id,
                    control,
                } => {
                    let transfer_tx = match channel_id.as_deref() {
                        Some(channel_id) => runtime_state
                            .shell_channels
                            .get(channel_id)
                            .and_then(|runtime| runtime.handle.transfer_control_tx.clone()),
                        None => runtime_state
                            .ssh
                            .as_ref()
                            .and_then(|runtime| runtime.handle.transfer_control_tx.clone()),
                    };
                    if let Some(transfer_tx) = transfer_tx {
                        if let Err(error) = transfer_tx.send(control) {
                            error
                                .0
                                .respond(Err("ZMODEM 传输控制通道已关闭".to_string()));
                        }
                    } else {
                        control.respond(Err("当前终端类型不支持 ZMODEM 传输".to_string()));
                    }
                }
                SessionMessage::Disconnect {
                    sftp_state,
                    tunnel_state,
                    respond_to,
                } => {
                    terminal_handles.lock().unwrap().clear();
                    runtime_state.lifecycle = LifecycleState::Closed;
                    runtime_state.terminal.attached = false;
                    drain_transfer_tasks(&mut runtime_state).await;
                    let sftp_handle = runtime_state.sftp.take();
                    runtime_state.sftp = None;
                    let ssh_runtime = runtime_state.ssh.take();
                    runtime_state.ssh_config = None;
                    runtime_state.local_config = None;
                    let child_runtimes = std::mem::take(&mut runtime_state.shell_channels);
                    for (_, mut runtime) in child_runtimes {
                        let _ = runtime.handle.close_tx.send(());
                        if let Some(task) = runtime.task.take() {
                            let _ = task.await;
                        }
                    }
                    let tunnel_result =
                        tunnel::stop_all_runtime_tunnels(&tunnel_state, &mut runtime_state.tunnels)
                            .await;
                    let sftp_result =
                        sftp::disconnect_sftp_runtime(sftp_handle, session_id.clone()).await;
                    let ssh_result =
                        ssh::disconnect_ssh_runtime(ssh_runtime, &sftp_state, session_id.clone())
                            .await;
                    let result = match (sftp_result, ssh_result, tunnel_result) {
                        (Err(error), _, _) => Err(error),
                        (Ok(_), Err(error), _) => Err(error),
                        (Ok(_), Ok(_), Err(error)) => Err(error),
                        (Ok(_), Ok(_), Ok(_)) => Ok(()),
                    };
                    let _ = respond_to.send(result);
                    break;
                }
                SessionMessage::ConnectSftp {
                    app_handle,
                    sftp_state,
                    config,
                    respond_to,
                } => {
                    let result = sftp::connect_sftp_runtime(
                        app_handle,
                        sftp_state,
                        runtime_state
                            .ssh
                            .as_ref()
                            .map(|runtime| runtime.handle.shared_session.clone()),
                        runtime_state.security.pending_sftp_hostkey.clone(),
                        session_id.clone(),
                        config,
                    )
                    .await;
                    let response = match result {
                        Ok(runtime) => {
                            runtime_state.sftp = Some(runtime);
                            Ok(())
                        }
                        Err(error) => Err(error),
                    };
                    let _ = respond_to.send(response);
                }
                SessionMessage::DisconnectSftp { respond_to } => {
                    drain_transfer_tasks(&mut runtime_state).await;
                    let sftp_handle = runtime_state.sftp.take();
                    runtime_state.sftp = None;
                    let result =
                        sftp::disconnect_sftp_runtime(sftp_handle, session_id.clone()).await;
                    let _ = respond_to.send(result);
                }
                SessionMessage::IsSftpConnected { respond_to } => {
                    let _ = respond_to.send(Ok(runtime_state.sftp.is_some()));
                }
                SessionMessage::GetSftpDefaultDirectory { respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_default_directory_runtime(runtime).await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ListSftpDir { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_ls_runtime(&runtime.state, runtime, session_id.clone(), path)
                            .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ListSftpDirPaged {
                    path,
                    offset,
                    limit,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_ls_paged_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                            offset,
                            limit,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ReadSftpFile { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_read_file_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::OpenSftpTextFile { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_open_text_file_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::WriteSftpFile {
                    path,
                    content,
                    expected_modified,
                    expected_size,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_write_file_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                            content,
                            expected_modified,
                            expected_size,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::SaveSftpTextFile {
                    path,
                    content,
                    expected_cas_token,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_save_text_file_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                            content,
                            expected_cas_token,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::SftpExists { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_exists_runtime(&runtime.state, runtime, session_id.clone(), path)
                            .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::MkdirSftp { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_mkdir_runtime(&runtime.state, runtime, session_id.clone(), path)
                            .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::RenameSftp {
                    from_path,
                    to_path,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_rename_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            from_path,
                            to_path,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::RemoveSftp {
                    path,
                    is_dir,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_remove_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                            is_dir,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::ChmodSftp {
                    path,
                    permissions,
                    respond_to,
                } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_chmod_runtime(
                            &runtime.state,
                            runtime,
                            session_id.clone(),
                            path,
                            permissions,
                        )
                        .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::StatSftp { path, respond_to } => {
                    let result = if let Some(runtime) = runtime_state.sftp.as_ref() {
                        sftp::sftp_stat_runtime(&runtime.state, runtime, session_id.clone(), path)
                            .await
                    } else {
                        Err("SFTP Session not found".to_string())
                    };
                    let _ = respond_to.send(result);
                }
                SessionMessage::StartSftpDownload {
                    window,
                    remote_path,
                    local_path,
                    req_id,
                    respond_to,
                } => {
                    let transfer_session_id = session_id.clone();
                    let transfer_runtime = runtime_state.sftp.as_ref().map(|runtime| {
                        (
                            runtime.state.clone(),
                            runtime.handle.sftp.clone(),
                            runtime.handle.session.clone(),
                            runtime.handle.shared_ssh_session.clone(),
                        )
                    });
                    let transfers = runtime_state.transfers.clone();
                    let cancel = transfers.register_cancel_token(&req_id);
                    let transfer_req_id = req_id.clone();
                    let cleanup_req_id = req_id.clone();
                    reap_finished_transfer_tasks(&mut runtime_state);
                    let task = tokio::spawn(async move {
                        let result = if let Some((
                            runtime_state,
                            sftp_handle,
                            client_session,
                            shared_ssh_session,
                        )) = transfer_runtime
                        {
                            sftp::sftp_download_file_runtime(
                                window,
                                &runtime_state,
                                sftp_handle,
                                client_session,
                                shared_ssh_session,
                                cancel,
                                transfer_session_id,
                                remote_path,
                                local_path,
                                req_id,
                            )
                            .await
                        } else {
                            Err("SFTP Session not found".to_string())
                        };
                        transfers.cleanup(&cleanup_req_id);
                        let _ = respond_to.send(result);
                    });
                    runtime_state.transfer_tasks.insert(transfer_req_id, task);
                }
                SessionMessage::StartSftpDragDownload {
                    window,
                    remote_path,
                    req_id,
                    total_size,
                    respond_to,
                } => {
                    let transfer_session_id = session_id.clone();
                    let transfer_runtime = runtime_state.sftp.as_ref().map(|runtime| {
                        (
                            runtime.state.clone(),
                            runtime.handle.sftp.clone(),
                            runtime.handle.reused_from_ssh,
                            runtime.handle.connection_config.clone(),
                        )
                    });
                    let pending_sftp_hostkey = runtime_state.security.pending_sftp_hostkey.clone();
                    let transfers = runtime_state.transfers.clone();
                    let cancel = transfers.register_cancel_token(&req_id);
                    let transfer_req_id = req_id.clone();
                    let cleanup_req_id = req_id.clone();
                    let (stream_tx, stream_rx) =
                        crossbeam_channel::bounded(crate::sftp::SFTP_TRANSFER_CHANNEL_SIZE);
                    let (completion_tx, completion_rx) = crossbeam_channel::bounded(1);
                    let bridge = crate::sftp::SftpStreamBridge {
                        receiver: stream_rx,
                        completion: completion_tx,
                        cancel: cancel.clone(),
                        total_size,
                    };

                    if let Some((sftp_state, sftp_handle, reused_from_ssh, connection_config)) =
                        transfer_runtime
                    {
                        reap_finished_transfer_tasks(&mut runtime_state);
                        let task = tokio::spawn(async move {
                            let _ = sftp::sftp_drag_download_stream_runtime(
                                window,
                                sftp_state,
                                sftp_handle,
                                reused_from_ssh,
                                connection_config,
                                pending_sftp_hostkey,
                                cancel,
                                transfer_session_id,
                                remote_path,
                                req_id,
                                total_size,
                                stream_tx,
                                completion_rx,
                            )
                            .await;
                            transfers.cleanup(&cleanup_req_id);
                        });
                        runtime_state.transfer_tasks.insert(transfer_req_id, task);
                        let _ = respond_to.send(Ok(bridge));
                    } else {
                        transfers.cleanup(&cleanup_req_id);
                        let _ = respond_to.send(Err("SFTP Session not found".to_string()));
                    }
                }
                SessionMessage::StartSftpUpload {
                    window,
                    local_path,
                    remote_path,
                    req_id,
                    respond_to,
                } => {
                    let transfer_session_id = session_id.clone();
                    let transfer_runtime = runtime_state.sftp.as_ref().map(|runtime| {
                        (
                            runtime.state.clone(),
                            runtime.handle.sftp.clone(),
                            runtime.handle.shared_ssh_session.clone(),
                            runtime.handle.reused_from_ssh,
                            runtime.handle.connection_config.clone(),
                        )
                    });
                    let pending_sftp_hostkey = runtime_state.security.pending_sftp_hostkey.clone();
                    let transfers = runtime_state.transfers.clone();
                    let cancel = transfers.register_cancel_token(&req_id);
                    let transfer_req_id = req_id.clone();
                    let cleanup_req_id = req_id.clone();
                    reap_finished_transfer_tasks(&mut runtime_state);
                    let task = tokio::spawn(async move {
                        let result = if let Some((
                            runtime_state,
                            sftp_handle,
                            shared_ssh_session,
                            reused_from_ssh,
                            connection_config,
                        )) = transfer_runtime
                        {
                            sftp::sftp_upload_file_runtime(
                                window,
                                &runtime_state,
                                sftp_handle,
                                shared_ssh_session,
                                reused_from_ssh,
                                connection_config,
                                pending_sftp_hostkey,
                                cancel,
                                transfer_session_id,
                                local_path,
                                remote_path,
                                req_id,
                            )
                            .await
                        } else {
                            Err("SFTP Session not found".to_string())
                        };
                        transfers.cleanup(&cleanup_req_id);
                        let _ = respond_to.send(result);
                    });
                    runtime_state.transfer_tasks.insert(transfer_req_id, task);
                }
                SessionMessage::StartTunnel {
                    app_handle,
                    tunnel_state,
                    mut request,
                    respond_to,
                } => {
                    let ssh_config = if request.temporary == Some(true) {
                        let Some(config) = runtime_state.ssh_config.clone() else {
                            let _ = respond_to.send(Err("当前 SSH 会话不可用".to_string()));
                            continue;
                        };
                        request.host = config.host.clone();
                        request.port = config.port;
                        request.username = config.username.clone();
                        request.config_id = None;
                        Some(config)
                    } else {
                        None
                    };
                    let result = tunnel::start_tunnel_runtime(
                        app_handle,
                        &tunnel_state,
                        &mut runtime_state.tunnels,
                        runtime_state
                            .ssh
                            .as_ref()
                            .map(|runtime| runtime.handle.shared_session.clone()),
                        runtime_state.security.pending_ssh_hostkey.clone(),
                        request,
                        ssh_config,
                    )
                    .await;
                    let _ = respond_to.send(result);
                }
                SessionMessage::StartTunnelFromConfig {
                    app_handle,
                    tunnel_state,
                    storage_state,
                    config_id,
                    respond_to,
                } => {
                    let result = tunnel::start_tunnel_from_config_runtime(
                        app_handle,
                        &tunnel_state,
                        &mut runtime_state.tunnels,
                        None,
                        runtime_state.security.pending_ssh_hostkey.clone(),
                        &storage_state,
                        config_id,
                    )
                    .await;
                    let _ = respond_to.send(result);
                }
                SessionMessage::CheckTunnelTarget {
                    app_handle,
                    tunnel_state,
                    tunnel_id,
                    respond_to,
                } => {
                    let result = tunnel::check_tunnel_target_runtime(
                        app_handle,
                        &tunnel_state,
                        &runtime_state.tunnels,
                        &tunnel_id,
                    ).await;
                    let _ = respond_to.send(result);
                }
                SessionMessage::StopTunnel {
                    tunnel_state,
                    tunnel_id,
                    respond_to,
                } => {
                    let result = tunnel::stop_tunnel_runtime(
                        &tunnel_state,
                        &mut runtime_state.tunnels,
                        &tunnel_id,
                    )
                    .await;
                    let _ = respond_to.send(result);
                }
            }
        }
        terminal_handles.lock().unwrap().clear();
    });

    SessionActorHandle {
        sender: actor_sender,
        transfers: actor_transfers,
        terminal_handles: actor_terminal_handles,
    }
}
