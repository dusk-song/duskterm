use super::{
    redis_error, ssh_transport::SshTransport, write::WriteHistory, Endpoint, Mode, Passwords,
};
use crate::storage::SessionConfig;
use ::redis::{
    aio::{ConnectionLike, MultiplexedConnection},
    cluster::{ClusterClient, NodeAddress},
    cluster_async::ClusterConnection,
    cluster_routing::{Route, RoutingInfo, SingleNodeRoutingInfo, Slot, SlotAddr},
    AsyncConnectionConfig, Client, Cmd, ConnectionAddr, ConnectionInfo, FromRedisValue,
    IntoConnectionInfo, Pipeline, ProtocolVersion, RedisConnectionInfo, RedisFuture, RedisResult,
    Value,
};
use futures::{stream::FuturesUnordered, StreamExt};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

#[derive(Clone)]
pub(super) enum Connection {
    Direct(MultiplexedConnection),
    Cluster(ClusterConnection, Arc<Access>),
}

impl Connection {
    // INFO、PING 和节点运维命令只取一个稳定分片，避免按 String 解析集群返回的 Map。
    pub(super) async fn single_node(&mut self, command: Cmd) -> RedisResult<Value> {
        match self {
            Self::Direct(connection) => command.query_async(connection).await,
            Self::Cluster(cluster, _) => {
                let route = Route::with_slot(Slot::new(0).unwrap(), SlotAddr::Master);
                cluster
                    .route_command(
                        command,
                        RoutingInfo::SingleNode(SingleNodeRoutingInfo::SpecificNode(route)),
                    )
                    .await?
                    .extract_error()
            }
        }
    }
}

impl ConnectionLike for Connection {
    fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> RedisFuture<'a, Value> {
        match self {
            Self::Direct(connection) => connection.req_packed_command(cmd),
            Self::Cluster(connection, access) => Box::pin(async move {
                let error = match connection.req_packed_command(cmd).await {
                    Ok(value) => return Ok(value),
                    Err(error) => error,
                };
                // Only a Redis redirect proves that this command was not executed.
                // Transport failures can hide a completed write.
                let (Some("MOVED" | "ASK"), Some((address, _))) =
                    (error.code(), error.redirect_node())
                else {
                    return Err(error);
                };
                let Some(endpoint) = parse_endpoint(address) else {
                    return Err(error);
                };
                let mut target = access.connect(access.mapped(&endpoint), 0).await?;
                if error.code() == Some("ASK") {
                    let replies = ::redis::pipe()
                        .cmd("ASKING")
                        .add_command(cmd.clone())
                        .query_async::<(Value, Value)>(&mut target)
                        .await?;
                    return Ok(replies.1);
                }
                target.req_packed_command(cmd).await
            }),
        }
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        pipeline: &'a Pipeline,
        offset: usize,
        count: usize,
    ) -> RedisFuture<'a, Vec<Value>> {
        match self {
            Self::Direct(connection) => connection.req_packed_commands(pipeline, offset, count),
            Self::Cluster(connection, _) => connection.req_packed_commands(pipeline, offset, count),
        }
    }

    fn get_db(&self) -> i64 {
        match self {
            Self::Direct(connection) => connection.get_db(),
            Self::Cluster(_, _) => 0,
        }
    }
}

fn parse_endpoint(address: &str) -> Option<Endpoint> {
    let (host, port) = address.rsplit_once(':')?;
    let endpoint = Endpoint {
        host: host.trim_matches(['[', ']']).to_owned(),
        port: port.parse().ok()?,
    };
    endpoint.valid().then_some(endpoint)
}

pub(super) struct Access {
    username: String,
    password: Option<Zeroizing<String>>,
    tls: bool,
    timeout: Duration,
    ssh: Option<SshTransport>,
    mappings: HashMap<Endpoint, Endpoint>,
}

#[derive(serde::Serialize)]
pub struct SentinelNode {
    endpoint: Endpoint,
    status: &'static str,
}

impl Access {
    fn mapped<'a>(&'a self, endpoint: &'a Endpoint) -> &'a Endpoint {
        self.mappings.get(endpoint).unwrap_or(endpoint)
    }

    fn endpoint(&self, endpoint: &Endpoint, db: u32) -> RedisResult<ConnectionInfo> {
        let host = endpoint.host.trim_matches(['[', ']']).to_owned();
        let addr = if self.tls {
            ConnectionAddr::TcpTls {
                host,
                port: endpoint.port,
                insecure: false,
                tls_params: None,
            }
        } else {
            ConnectionAddr::Tcp(host, endpoint.port)
        };
        let mut settings = RedisConnectionInfo::default()
            .set_db(db.into())
            .set_protocol(ProtocolVersion::RESP2);
        if !self.username.is_empty() {
            settings = settings.set_username(&self.username);
        }
        if let Some(password) = &self.password {
            settings = settings.set_password(password.as_str());
        }
        Ok(addr.into_connection_info()?.set_redis_settings(settings))
    }

    async fn connect(&self, endpoint: &Endpoint, db: u32) -> RedisResult<MultiplexedConnection> {
        let client = Client::open(self.endpoint(endpoint, db)?)?;
        let mut config = AsyncConnectionConfig::new()
            .set_connection_timeout(Some(self.timeout))
            .set_response_timeout(Some(Duration::from_secs(6)));
        if let Some(ssh) = &self.ssh {
            config = config.set_dns_resolver(ssh.clone());
        }
        client
            .get_multiplexed_async_connection_with_config(&config)
            .await
    }
}

struct CachedConnection {
    db: u32,
    primary: Option<Endpoint>,
    connection: Connection,
}

const SESSION_REQUESTS: u32 = 8;

pub(super) struct SessionLease {
    runtime: Arc<Runtime>,
    _permit: OwnedSemaphorePermit,
}

impl std::ops::Deref for SessionLease {
    type Target = Runtime;

    fn deref(&self) -> &Runtime {
        &self.runtime
    }
}

pub(super) struct Runtime {
    pub(super) profile: SessionConfig,
    pub(super) mode: Mode,
    data: Arc<Access>,
    sentinel: Access,
    seeds: Vec<Endpoint>,
    sentinel_service: String,
    primary: Mutex<Option<(Endpoint, Instant)>>,
    pub(super) scan_nodes: Mutex<Option<(Instant, Vec<super::data::ClusterNode>)>>,
    browse: Mutex<Option<CachedConnection>>,
    console: Mutex<Option<CachedConnection>>,
    pub(super) closed: AtomicBool,
    requests: Arc<Semaphore>,
    pub(super) writes: WriteHistory,
    // 流式控制台独立于浏览和交互命令，在会话关闭前先停止订阅。
    pub(super) stop_feed: tokio::sync::watch::Sender<u64>,
}

impl Runtime {
    pub(super) fn new(
        profile: SessionConfig,
        passwords: Passwords,
        ssh: Option<SshTransport>,
    ) -> Self {
        let options = profile.redis.clone().unwrap_or_default();
        let timeout = Duration::from_secs(profile.connect_timeout.unwrap_or(5).clamp(1, 30));
        let data = Arc::new(Access {
            username: profile.username.clone(),
            password: passwords.data,
            tls: options.tls,
            timeout,
            ssh: ssh.clone(),
            mappings: options
                .node_mappings
                .into_iter()
                .map(|m| (m.source, m.target))
                .collect(),
        });
        let sentinel = Access {
            username: options.sentinel_username,
            password: passwords.sentinel,
            tls: options.sentinel_tls,
            timeout,
            ssh,
            mappings: HashMap::new(),
        };
        let mut seeds = vec![Endpoint {
            host: profile.host.clone(),
            port: profile.port,
        }];
        seeds.extend(options.seeds);
        Self {
            profile,
            mode: options.mode,
            data,
            sentinel,
            seeds,
            sentinel_service: options.sentinel_service,
            primary: Mutex::default(),
            scan_nodes: Mutex::default(),
            browse: Mutex::default(),
            console: Mutex::default(),
            closed: AtomicBool::new(false),
            requests: Arc::new(Semaphore::new(SESSION_REQUESTS as usize)),
            writes: WriteHistory::default(),
            stop_feed: tokio::sync::watch::channel(0).0,
        }
    }

    pub(super) fn acquire(self: &Arc<Self>) -> Result<SessionLease, String> {
        let permit = self
            .requests
            .clone()
            .try_acquire_owned()
            .map_err(|_| "Redis 会话请求较多，请稍后重试")?;
        if self.closed.load(Ordering::Acquire) {
            return Err("Redis 会话已断开，请重连".into());
        }
        Ok(SessionLease {
            runtime: self.clone(),
            _permit: permit,
        })
    }

    pub(super) async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.stop_feed.send_modify(|v| *v = v.wrapping_add(1));
        let _drained = self.requests.acquire_many(SESSION_REQUESTS).await;
        self.browse.lock().await.take();
        self.console.lock().await.take();
        if let Some(ssh) = &self.data.ssh {
            ssh.close().await;
        }
    }

    async fn discover_primary(&self) -> Result<Endpoint, String> {
        // 每个哨兵独立完成发现和角色验证，慢主节点不阻塞其余候选。
        let checked = Mutex::new(HashSet::new());
        let mut pending = FuturesUnordered::new();
        for seed in &self.seeds {
            let checked = &checked;
            pending.push(async move {
                let mut connection = self.sentinel.connect(seed, 0).await.map_err(redis_error)?;
                let answer = ::redis::cmd("SENTINEL").arg("GET-MASTER-ADDR-BY-NAME")
                    .arg(&self.sentinel_service)
                    .query_async::<Option<(String, u16)>>(&mut connection).await.map_err(redis_error)?;
                let Some((host, port)) = answer else { return Err("哨兵未找到服务，请检查主节点服务名".to_owned()) };
                let endpoint = Endpoint { host: host.trim_matches(['[', ']']).into(), port };
                if !endpoint.valid() { return Err("哨兵返回的主节点地址无效".into()) }
                let endpoint = self.data.mapped(&endpoint).clone();
                if !checked.lock().await.insert(endpoint.clone()) { return Ok(None) }
                let mut connection = self.data.connect(&endpoint, 0).await.map_err(|error| {
                    let reason = redis_error(error);
                    if reason.starts_with("Redis 网络") {
                        format!("Redis 网络连接失败，无法访问哨兵主节点 {}:{}，请检查节点映射或 SSH 转发", endpoint.host, endpoint.port)
                    } else { reason }
                })?;
                if is_primary(&mut connection).await.map_err(redis_error)? {
                    Ok(Some(endpoint))
                } else {
                    Err("Redis 网络连接失败，哨兵返回副本，正在等待主节点切换".into())
                }
            });
        }
        let mut failure = None;
        while let Some(answer) = pending.next().await {
            match answer {
                Ok(Some(endpoint)) => return Ok(endpoint),
                Ok(None) => {}
                Err(reason) => {
                    if failure.as_ref().is_none_or(|r: &String| {
                        r.starts_with("Redis 网络") || r == "Redis 请求超时"
                    }) {
                        failure = Some(reason);
                    }
                }
            }
        }
        Err(failure.unwrap_or_else(|| "Redis 网络连接失败，哨兵无法发现指定服务的主节点".into()))
    }

    pub(super) async fn sentinel_nodes(&self) -> Result<Vec<SentinelNode>, String> {
        if self.mode != Mode::Sentinel {
            return Err("当前会话未使用哨兵模式".into());
        }
        let read = async {
            let mut pending = FuturesUnordered::new();
            for seed in &self.seeds {
                pending.push(async move {
                    let result = async {
                        let mut connection = self.sentinel.connect(seed, 0).await?;
                        ::redis::cmd("SENTINEL")
                            .arg("SENTINELS")
                            .arg(&self.sentinel_service)
                            .query_async::<Vec<HashMap<String, String>>>(&mut connection)
                            .await
                    }
                    .await;
                    (seed, result)
                });
            }
            let mut auth_error = None;
            while let Some((seed, result)) = pending.next().await {
                match result {
                    Ok(peers) => {
                        let mut seen = HashSet::from([seed.clone()]);
                        let mut nodes = vec![SentinelNode {
                            endpoint: seed.clone(),
                            status: "responding",
                        }];
                        for peer in peers {
                            if let Some(node) = sentinel_peer(&peer) {
                                if seen.insert(node.endpoint.clone()) {
                                    nodes.push(node);
                                }
                            }
                        }
                        return Ok(nodes);
                    }
                    Err(error)
                        if matches!(error.code(), Some("NOAUTH" | "WRONGPASS" | "NOPERM")) =>
                    {
                        auth_error = Some(redis_error(error));
                    }
                    Err(_) => {}
                }
            }
            Err(auth_error.unwrap_or_else(|| "无法读取哨兵节点列表".into()))
        };
        tokio::time::timeout(self.sentinel.timeout, read)
            .await
            .map_err(|_| "读取哨兵节点列表超时")?
    }

    async fn sentinel_primary(&self) -> Result<Endpoint, String> {
        let mut cached = self.primary.lock().await;
        if let Some((endpoint, checked)) = cached.as_ref() {
            if checked.elapsed() < Duration::from_secs(3) {
                return Ok(endpoint.clone());
            }
        }
        let endpoint = tokio::time::timeout(
            self.sentinel.timeout * 2 + Duration::from_secs(6),
            self.discover_primary(),
        )
        .await
        .map_err(|_| "Redis 网络连接失败，哨兵发现主节点超时")??;
        *cached = Some((endpoint.clone(), Instant::now()));
        Ok(endpoint)
    }

    async fn open_cluster(&self) -> Result<Connection, String> {
        let seeds = self
            .seeds
            .iter()
            .map(|seed| self.data.endpoint(seed, 0))
            .collect::<RedisResult<Vec<_>>>()
            .map_err(redis_error)?;
        let address = |e: &Endpoint| NodeAddress::new(e.host.clone(), e.port);
        let mut builder = ClusterClient::builder(seeds)
            .node_address_map(
                self.data
                    .mappings
                    .iter()
                    .map(|(from, to)| (address(from), address(to)))
                    .collect(),
            )
            .retries(0)
            .connection_timeout(self.data.timeout)
            .response_timeout(Duration::from_secs(6))
            .overall_response_timeout(Some(Duration::from_secs(8)));
        if let Some(ssh) = &self.data.ssh {
            builder = builder.async_dns_resolver(ssh.clone());
        }
        let client = builder.build().map_err(redis_error)?;
        // redis-rs 等待所有种子完成，再发现槽位。分别预留连接与拓扑发现的时间。
        let budget = self.data.timeout * 2 + Duration::from_secs(6);
        let connection = tokio::time::timeout(budget, client.get_async_connection())
            .await
            .map_err(|_| {
                "Redis 网络连接失败，集群拓扑发现超时，请检查各节点公布的地址、节点映射和 SSH 转发"
            })?
            .map_err(redis_error)?;
        Ok(Connection::Cluster(connection, self.data.clone()))
    }

    async fn open_at(&self, db: u32, primary: Option<&Endpoint>) -> Result<Connection, String> {
        if self.mode == Mode::Cluster {
            return self.open_cluster().await;
        }
        let mut connection = self
            .data
            .connect(primary.unwrap_or(&self.seeds[0]), db)
            .await
            .map_err(redis_error)?;
        if primary.is_some() {
            if !is_primary(&mut connection).await.map_err(redis_error)? {
                *self.primary.lock().await = None;
                return Err("Redis 网络连接失败，哨兵返回的主节点校验失败，请重连".into());
            }
        }
        Ok(Connection::Direct(connection))
    }

    pub(super) async fn feed_client(&self, db: u32) -> Result<Client, String> {
        let endpoint = match self.mode {
            Mode::Standalone => self.seeds[0].clone(),
            Mode::Sentinel => self.sentinel_primary().await?,
            Mode::Cluster => {
                let mut pending = FuturesUnordered::new();
                for seed in &self.seeds {
                    pending.push(
                        async move { self.data.connect(seed, 0).await.map(|_| seed.clone()) },
                    );
                }
                let mut chosen = None;
                while let Some(answer) = pending.next().await {
                    if let Ok(node) = answer {
                        chosen = Some(node);
                        break;
                    }
                }
                chosen.ok_or("无法找到可访问的订阅入口")?
            }
        };
        let mut info = self.data.endpoint(&endpoint, db).map_err(redis_error)?;
        if let Some(ssh) = &self.data.ssh {
            // redis-rs 的专用流接口没有 DNS resolver 钩子，禁止回退为直连或关闭证书验证。
            if self.data.tls {
                return Err("SSH 叠加 TLS 暂不支持独立流式连接".into());
            }
            let local = ssh
                .address(endpoint)
                .await
                .map_err(|_| "无法建立订阅转发")?;
            info = info.set_addr(ConnectionAddr::Tcp(local.ip().to_string(), local.port()));
        }
        Client::open(info).map_err(redis_error)
    }

    pub(super) async fn reset_console(&self) {
        self.console.lock().await.take();
    }

    pub(super) async fn connection(&self, db: u32, console: bool) -> Result<Connection, String> {
        self.connection_target(db, console)
            .await
            .map(|(connection, _)| connection)
    }

    pub(super) async fn write_connection(
        &self,
        db: u32,
        console: bool,
        expected_primary: Option<&Endpoint>,
    ) -> Result<Connection, String> {
        if self.read_only() {
            return Err("当前 Redis 会话为只读".into());
        }
        let (connection, primary) = self.connection_target(db, console).await?;
        if self.mode == Mode::Sentinel && primary.as_ref() != expected_primary {
            return Err("Redis 网络连接失败，哨兵主节点已变化，请重连后重新确认写入".into());
        }
        Ok(connection)
    }

    pub(super) fn read_only(&self) -> bool {
        self.profile
            .redis
            .as_ref()
            .is_some_and(|options| options.read_only)
    }

    pub(super) async fn connection_target(
        &self,
        db: u32,
        console: bool,
    ) -> Result<(Connection, Option<Endpoint>), String> {
        if self.mode == Mode::Cluster && db != 0 {
            return Err("Redis 集群仅支持 DB 0".into());
        }
        let source = if console { &self.console } else { &self.browse };
        let mut slot = source.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err("Redis 会话已关闭".into());
        }
        let primary = if self.mode == Mode::Sentinel {
            Some(self.sentinel_primary().await?)
        } else {
            None
        };
        if let Some(cached) = slot.as_ref() {
            if cached.db == db && cached.primary == primary {
                return Ok((cached.connection.clone(), primary));
            }
        }
        let connection = self.open_at(db, primary.as_ref()).await?;
        if self.closed.load(Ordering::Acquire) {
            return Err("Redis 会话已关闭".into());
        }
        *slot = Some(CachedConnection {
            db,
            primary: primary.clone(),
            connection: connection.clone(),
        });
        Ok((connection, primary))
    }
}

fn sentinel_peer(peer: &HashMap<String, String>) -> Option<SentinelNode> {
    let endpoint = Endpoint {
        host: peer.get("ip")?.trim_matches(['[', ']']).to_owned(),
        port: peer.get("port")?.parse().ok()?,
    };
    if !endpoint.valid() {
        return None;
    }
    let flags = peer.get("flags")?.split(',').collect::<Vec<_>>();
    let status = if flags.contains(&"o_down") {
        "fail"
    } else if flags.contains(&"s_down") {
        "suspected"
    } else if flags.contains(&"disconnected") {
        "disconnected"
    } else {
        "known"
    };
    Some(SentinelNode { endpoint, status })
}

async fn is_primary(connection: &mut MultiplexedConnection) -> RedisResult<bool> {
    let response: Vec<Value> = match ::redis::cmd("ROLE").query_async(connection).await {
        Ok(role) => role,
        // 托管服务可能关闭 ROLE。只能在 INFO 也明确表明为主节点时放行。
        Err(error) if matches!(error.code(), Some("NOPERM" | "ERR")) => {
            let info: String = ::redis::cmd("INFO")
                .arg("replication")
                .query_async(connection)
                .await?;
            return Ok(info.lines().any(|line| line == "role:master"));
        }
        Err(error) => return Err(error),
    };
    Ok(response
        .into_iter()
        .next()
        .and_then(|role| String::from_redis_value(role).ok())
        .as_deref()
        == Some("master"))
}
