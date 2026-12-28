use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri::PhysicalSize;

static SHUTDOWN_STARTED: AtomicBool = AtomicBool::new(false);

mod ai;
mod app_update;
mod background;
mod connection_log;
mod fileio;
mod local_terminal;
mod native_drag;
mod redis;
mod session;
mod sftp;
mod ssh;
mod ssh_algorithms;
mod storage;
mod terminal_input;
mod terminal_output;
mod terminal_transfer;
mod tunnel;

#[tauri::command]
async fn shutdown_app(app_handle: tauri::AppHandle) -> Result<(), String> {
    if SHUTDOWN_STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let result = cleanup_app(&app_handle).await;
    app_handle.exit(0);
    result
}

async fn cleanup_app(app_handle: &tauri::AppHandle) -> Result<(), String> {
    app_handle.state::<ai::AiState>().cancel_all();
    app_handle.state::<redis::RedisState>().shutdown().await;
    let supervisor = app_handle.state::<session::supervisor::SessionSupervisor>();
    let sftp_state = app_handle.state::<sftp::SftpAppState>();
    let tunnel_state = app_handle.state::<tunnel::TunnelState>();
    supervisor
        .disconnect_all(sftp_state.inner().clone(), tunnel_state.inner().clone())
        .await
}

#[tauri::command]
async fn exit_app(app_handle: tauri::AppHandle) -> Result<(), String> {
    shutdown_app(app_handle).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_update::AppUpdateState::default())
        .manage(session::supervisor::SessionSupervisor::new())
        .manage(ssh::SshAppState::new())
        .manage(terminal_output::TerminalOutputState::default())
        .manage(sftp::SftpAppState::new())
        .manage(tunnel::TunnelState::new())
        .manage(redis::RedisState::default())
        .setup(|app| {
            let storage_state = storage::StorageState::new();
            let command_history_state = storage::command_history::CommandHistoryState::new(
                storage_state.app_dir.join("duskterm.db"),
            )
            .unwrap_or_else(|error| {
                eprintln!(
                    "Failed to initialize persistent command history database; using memory only: {}",
                    error
                );
                storage::command_history::CommandHistoryState::in_memory()
                    .expect("Failed to initialize fallback command history database")
            });
            app.manage(ai::AiState::new(&storage_state.app_dir.parent().unwrap_or(&storage_state.app_dir).join("ai.db")));
            app.manage(Arc::new(Mutex::new(storage_state)));
            app.manage(Arc::new(command_history_state));

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_min_size(Some(PhysicalSize::new(460, 250)));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if !SHUTDOWN_STARTED.load(Ordering::SeqCst) {
                    let app_handle = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = shutdown_app(app_handle).await;
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            exit_app,
            app_update::check_app_update,
            app_update::download_app_update,
            app_update::install_app_update,
            redis::redis_save_profile,
            redis::redis_duplicate_profile,
            storage::record_session_connection,
            redis::redis_test_profile,
            redis::redis_connect,
            redis::redis_disconnect,
            redis::redis_ping,
            redis::data::redis_scan,
            redis::data::redis_detail,
            redis::data::redis_ttl,
            redis::data::redis_mutate,
            redis::data::redis_info,
            redis::data::redis_databases,
            redis::data::redis_cluster_nodes,
            redis::data::redis_sentinel_nodes,
            redis::console::redis_console,
            redis::console::redis_feed,
            redis::console::redis_stop_feed,
            redis::data::redis_preview_msgpack,
            redis::inspect::redis_inspect,
            redis::inspect::redis_json_set,
            redis::batch::redis_batch,
            redis::batch::redis_key_stats,
            redis::data::redis_slowlog,
            ai::ai_get_settings,
            ai::ai_model_catalog,
            ai::ai_save_service,
            ai::ai_delete_service,
            ai::ai_set_default_model,
            ai::ai_set_default_ssh_approval,
            ai::ai_bind_ssh_approval,
            ai::ai_probe,
            ai::ai_list_conversations,
            ai::ai_pending_target_conversation,
            ai::ai_get_conversation,
            ai::ai_verify_task_results,
            ai::ai_create_workspace,
            ai::ai_rename_workspace,
            ai::ai_put_workspace_first,
            ai::ai_move_conversation,
            ai::ai_save_draft,
            ai::ai_delete_conversation,
            ai::ai_delete_message,
            ai::ai_select_answer,
            ai::ai_cancel,
            ai::ai_send,
            ai::ai_list_skills,
            ai::ai_prepare_read_scope,
            ai::ai_prepare_exec_scope,
            ai::ai_revoke_exec_scope,
            ai::ai_respond_tool_approval,
            ai::ai_revoke_read_scope,
            ai::ai_suspend,
            background::import_background_image,
            background::ensure_background_image,
            background::delete_background_image,
            background::cleanup_background_resources,
            local_terminal::list_local_shell_profiles,
            native_drag::native_drag_capabilities,
            native_drag::start_native_local_file_drag,
            native_drag::start_native_sftp_file_drag,
            ssh::connect_ssh,
            ssh::test_ssh_connection,
            ssh::list_serial_ports,
            ssh::serial_write_bytes,
            ssh::serial_write_text,
            ssh::serial_send_file,
            ssh::serial_set_control_line,
            ssh::serial_clear_buffer,
            ssh::serial_start_capture,
            ssh::serial_stop_capture,
            ssh::serial_get_status,
            ssh::write_ssh,
            terminal_output::attach_terminal_output,
            terminal_output::read_terminal_output,
            terminal_output::detach_terminal_output,
            ssh::resize_ssh,
            ssh::open_ssh_shell_channel,
            ssh::write_ssh_shell_channel,
            ssh::resize_ssh_shell_channel,
            ssh::close_ssh_shell_channel,
            terminal_transfer::accept_terminal_transfer,
            terminal_transfer::reject_terminal_transfer,
            terminal_transfer::cancel_terminal_transfer,
            storage::load_sessions,
            storage::clear_recent_sessions,
            storage::trim_recent_sessions,
            storage::save_session,
            storage::delete_session,
            storage::get_decrypted_session,
            storage::knowledge::load_command_knowledge,
            storage::knowledge::save_command_knowledge_entry,
            storage::knowledge::delete_command_knowledge_entry,
            storage::knowledge::replace_command_knowledge_entries,
            storage::knowledge::export_command_knowledge_to,
            storage::knowledge::preview_command_knowledge_import,
            storage::knowledge::restore_command_knowledge,
            storage::knowledge::record_command_knowledge_usage,
            storage::command_history::load_command_history,
            storage::command_history::record_command_history,
            storage::command_history::clear_command_history,
            storage::list_tunnel_configs,
            storage::save_tunnel_config,
            storage::delete_tunnel_config,
            storage::duplicate_tunnel_config,
            storage::delete_tunnel_configs_by_session,
            storage::load_toolbar_layout,
            storage::save_toolbar_layout,
            storage::export_sessions_to,
            storage::import_sessions_from,
            ssh::disconnect_ssh,
            tunnel::start_tunnel,
            tunnel::start_tunnel_from_config,
            tunnel::stop_tunnel,
            tunnel::check_tunnel_target,
            tunnel::list_tunnels,
            tunnel::stop_all_tunnels,
            ssh::confirm_hostkey,
            sftp::connect_sftp,
            sftp::confirm_sftp_hostkey,
            sftp::sftp_ls,
            sftp::sftp_ls_paged,
            sftp::sftp_read_file,
            sftp::sftp_open_text_file,
            sftp::sftp_write_file,
            sftp::sftp_save_text_file,
            sftp::sftp_download_file,
            sftp::sftp_upload_file,
            sftp::sftp_cancel_transfer,
            sftp::sftp_disconnect,
            sftp::sftp_is_connected,
            sftp::sftp_default_directory,
            sftp::sftp_exists,
            sftp::sftp_mkdir,
            sftp::sftp_rename,
            sftp::sftp_remove,
            sftp::sftp_chmod,
            sftp::sftp_stat,
            fileio::save_text_file,
            fileio::save_binary_file,
            fileio::append_binary_file,
            fileio::inspect_local_paths,
            fileio::import_desktop_pet_asset
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
