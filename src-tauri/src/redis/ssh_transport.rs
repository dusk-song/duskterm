use super::{Endpoint, ProfileOptions};
use crate::{
    session::supervisor::SessionSupervisor,
    ssh::{self, SharedTunnelSshConnection},
    storage::{decrypt_session_config, load_session_record, SessionConfig, SharedStorageState},
    tunnel,
};
use ::redis::{io::AsyncDNSResolver, RedisFuture};
use std::{collections::HashMap, io, net::SocketAddr, sync::Arc};
use tauri::AppHandle;
use tokio::{
    net::TcpListener,
    sync::{Mutex, Semaphore},
    task::{JoinHandle, JoinSet},
};

const MAX_NODES: usize = 128;
const MAX_CHANNELS_PER_NODE: usize = 16;
const MAX_CHANNELS: usize = 64;

struct Forward {
    address: SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct TransportState {
    connection: Option<SharedTunnelSshConnection>,
    forwards: HashMap<Endpoint, Forward>,
    channels: Arc<Semaphore>,
}

#[derive(Clone)]
pub(super) struct SshTransport(Arc<Mutex<TransportState>>);

pub(super) fn load_config(
    storage: &SharedStorageState,
    redis_profile: &SessionConfig,
) -> Result<Option<ssh::SshConfig>, String> {
    let Some(id) = redis_profile
        .redis
        .as_ref()
        .and_then(ProfileOptions::forwarding_session_id)
    else {
        return Ok(None);
    };
    let storage = storage.lock().map_err(|_| "无法访问会话存储")?;
    // 在同一把存储锁下复核转发目标，避免读凭据后 SSH 配置恰好发生变化。
    let mut current = redis_profile.clone();
    super::bind_route(&storage, &mut current)?;
    if !super::same_route(redis_profile, &current)
        && redis_profile
            .redis
            .as_ref()
            .is_some_and(|o| o.password_saved || o.sentinel_password_saved)
    {
        return Err("SSH 转发配置已变化，请重新确认 Redis 凭据".into());
    }
    let saved = load_session_record(&storage, id).map_err(|_| "引用的 SSH 会话不存在")?;
    if !saved
        .protocol
        .as_deref()
        .unwrap_or("ssh")
        .trim()
        .eq_ignore_ascii_case("ssh")
    {
        return Err("请选择已保存的 SSH 会话作为 Redis 转发入口".into());
    }
    let session = decrypt_session_config(&storage, saved)?;
    let keep_alive = session.keep_alive_interval;
    Ok(Some(tunnel::saved_ssh_config(session, keep_alive)))
}

impl SshTransport {
    pub(super) async fn open(
        app: AppHandle,
        supervisor: &SessionSupervisor,
        config: Option<ssh::SshConfig>,
    ) -> Result<Option<Self>, String> {
        let Some(config) = config else {
            return Ok(None);
        };
        let connection = supervisor
            .connect_database_ssh(app, config)
            .await
            .map_err(|error| format!("Redis SSH 连接失败：{error}"))?;
        Ok(Some(Self(Arc::new(Mutex::new(TransportState {
            connection: Some(connection),
            forwards: HashMap::new(),
            channels: Arc::new(Semaphore::new(MAX_CHANNELS)),
        })))))
    }

    pub(super) async fn close(&self) {
        let connection = {
            let mut state = self.0.lock().await;
            state.forwards.clear();
            state.connection.take()
        };
        if let Some(connection) = connection {
            connection.disconnect().await;
        }
    }

    pub(super) async fn address(&self, endpoint: Endpoint) -> io::Result<SocketAddr> {
        if !endpoint.valid() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid Redis node address",
            ));
        }
        let mut state = self.0.lock().await;
        if let Some(forward) = state
            .forwards
            .get(&endpoint)
            .filter(|forward| !forward.task.is_finished())
        {
            return Ok(forward.address);
        }
        state
            .forwards
            .retain(|_, forward| !forward.task.is_finished());
        if state.forwards.len() >= MAX_NODES {
            return Err(io::Error::other("Redis SSH node forwarding limit reached"));
        }
        let slot = state
            .connection
            .as_ref()
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotConnected, "Redis SSH connection closed")
            })?
            .shared_session_slot();
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let (host, port) = (endpoint.host.clone(), endpoint.port);
        let limit = state.channels.clone();
        let task = tokio::spawn(async move {
            let mut channels = JoinSet::new();
            loop {
                tokio::select! {
                    Some(_) = channels.join_next(), if !channels.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        if channels.len() >= MAX_CHANNELS_PER_NODE { continue; }
                        let Ok(permit) = limit.clone().try_acquire_owned() else { continue };
                        let (slot, host) = (slot.clone(), host.clone());
                        channels.spawn(async move {
                            let _permit = permit;
                            tunnel::proxy_stream_to_ssh(stream, slot, host, port).await
                        });
                    }
                }
            }
        });
        state.forwards.insert(endpoint, Forward { address, task });
        Ok(address)
    }
}

impl AsyncDNSResolver for SshTransport {
    fn resolve<'a, 'b: 'a>(
        &'a self,
        host: &'b str,
        port: u16,
    ) -> RedisFuture<'a, Box<dyn Iterator<Item = SocketAddr> + Send + 'a>> {
        Box::pin(async move {
            let address = self
                .address(Endpoint {
                    host: host.trim_matches(['[', ']']).to_owned(),
                    port,
                })
                .await?;
            let addresses: Box<dyn Iterator<Item = SocketAddr> + Send> =
                Box::new(std::iter::once(address));
            Ok(addresses)
        })
    }
}
