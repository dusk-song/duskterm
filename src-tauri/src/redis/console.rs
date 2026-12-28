use super::{connection::Connection, data::printable, redis_error, write, RedisState};
use ::redis::{Cmd, Value};
use tauri::State;

fn command(args: &[String]) -> Result<(String, Cmd), String> {
    let verb = args
        .first()
        .filter(|s| !s.is_empty())
        .ok_or("请输入命令")?
        .to_ascii_uppercase();
    // 按 RESP 参数发送，一次提交一条命令。限制单次 IPC 内存，不限制普通会话的命令集合。
    if args.len() > 65536 || args.iter().map(String::len).sum::<usize>() > 1024 * 1024 {
        return Err("单条命令超过 1 MiB 或 65536 个参数".into());
    }
    let mut cmd = ::redis::cmd(&verb);
    cmd.arg(&args[1..]);
    Ok((verb, cmd))
}

// 仅用于只读保护、写入结果核实和避免常用查询额外往返。未知命令在普通会话照常执行。
fn query(verb: &str) -> bool {
    matches!(
        verb,
        "PING"
            | "ECHO"
            | "TIME"
            | "INFO"
            | "DBSIZE"
            | "GET"
            | "MGET"
            | "STRLEN"
            | "GETRANGE"
            | "GETBIT"
            | "BITCOUNT"
            | "BITPOS"
            | "EXISTS"
            | "TYPE"
            | "TTL"
            | "PTTL"
            | "EXPIRETIME"
            | "PEXPIRETIME"
            | "KEYS"
            | "SCAN"
            | "RANDOMKEY"
            | "HGET"
            | "HMGET"
            | "HGETALL"
            | "HSTRLEN"
            | "HLEN"
            | "HKEYS"
            | "HVALS"
            | "HEXISTS"
            | "HSCAN"
            | "LLEN"
            | "LRANGE"
            | "LINDEX"
            | "LPOS"
            | "SCARD"
            | "SMEMBERS"
            | "SISMEMBER"
            | "SMISMEMBER"
            | "SSCAN"
            | "SUNION"
            | "SDIFF"
            | "SINTER"
            | "SRANDMEMBER"
            | "ZCARD"
            | "ZRANGE"
            | "ZREVRANGE"
            | "ZRANGEBYSCORE"
            | "ZCOUNT"
            | "ZSCORE"
            | "ZRANK"
            | "ZREVRANK"
            | "ZSCAN"
            | "XLEN"
            | "XRANGE"
            | "XREVRANGE"
            | "XREAD"
            | "XPENDING"
            | "GEOPOS"
            | "GEODIST"
            | "GEOHASH"
            | "GEOSEARCH"
            | "JSON.GET"
            | "COMMAND"
            | "ROLE"
            | "LASTSAVE"
            | "DUMP"
    )
}

async fn readonly_metadata(connection: &mut Connection, args: &[String]) -> bool {
    // 对扩展命令查询 Redis 自己的标记。ACL 拒绝查询时不对未知命令猜测权限。
    let mut cmd = ::redis::cmd("COMMAND");
    cmd.arg("INFO").arg(&args[0]);
    let Ok(Value::Array(rows)) = connection.single_node(cmd).await else {
        return false;
    };
    let Some(Value::Array(row)) = rows.first() else {
        return false;
    };
    let Some(Value::Array(flags)) = row.get(2) else {
        return false;
    };
    flags.iter().any(|flag| {
        matches!(flag, Value::BulkString(s) if s == b"readonly" )
            || matches!(flag, Value::SimpleString(s) if s == "readonly")
    })
}

async fn send(connection: &mut Connection, cmd: Cmd, verb: &str) -> ::redis::RedisResult<String> {
    // SCAN 的游标属于单节点，redis-rs 无法自动为它选择集群路由。
    let result = if verb == "SCAN" {
        connection.single_node(cmd).await?
    } else {
        cmd.query_async(connection).await?
    };
    Ok(printable(result))
}

#[tauri::command]
pub async fn redis_console(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    args: Vec<String>,
    operation_id: Option<String>,
    expected_primary: Option<super::Endpoint>,
) -> Result<String, write::CommandError> {
    let (verb, cmd) = command(&args)?;
    let runtime = state.session(&id).await?;
    // SELECT 由面板统一切库，不能让缓存连接的实际 DB 和界面 DB 不一致。
    if matches!(
        verb.as_str(),
        "MONITOR" | "SUBSCRIBE" | "PSUBSCRIBE" | "SSUBSCRIBE"
    ) {
        return Err("请使用独立的流式订阅连接".into());
    }
    if verb == "SELECT" {
        return Err("请通过数据库选择器切换 DB".into());
    }
    let readonly = query(&verb);
    let result = if readonly || runtime.read_only() || operation_id.is_none() {
        let mut connection = runtime.connection(db, true).await?;
        if !readonly && !readonly_metadata(&mut connection, &args).await {
            return Err(if runtime.read_only() {
                "当前为只读会话，无法确认该命令只读"
            } else {
                "请先处理未完成的编辑或待核实写入"
            }
            .into());
        }
        send(&mut connection, cmd, &verb)
            .await
            .map_err(|e| write::CommandError::from(redis_error(e)))
    } else {
        let operation_id = write::operation_id(operation_id.as_deref().unwrap())?;
        runtime
            .writes
            .execute(operation_id, async {
                let mut connection = runtime
                    .write_connection(db, true, expected_primary.as_ref())
                    .await?;
                send(&mut connection, cmd, &verb)
                    .await
                    .map_err(write::error)
            })
            .await
    };
    // 流式模式和断开的连接不可作为后续普通命令的响应通道。
    if matches!(verb.as_str(), "QUIT" | "RESET")
        || result.as_ref().is_err_and(write::CommandError::is_unknown)
    {
        runtime.reset_console().await;
    }
    result
}

async fn open_feed(
    runtime: &super::Runtime,
    db: u32,
    args: &[String],
) -> Result<futures::stream::BoxStream<'static, String>, String> {
    use futures::StreamExt;
    let (verb, _) = command(args)?;
    let client = runtime.feed_client(db).await?;
    match verb.as_str() {
        "MONITOR" if args.len() == 1 => {
            let monitor = client.get_async_monitor().await.map_err(redis_error)?;
            Ok(monitor.into_on_message::<Value>().map(printable).boxed())
        }
        "SUBSCRIBE" | "PSUBSCRIBE" if args.len() > 1 => {
            let mut feed = client.get_async_pubsub().await.map_err(redis_error)?;
            if verb == "SUBSCRIBE" {
                feed.subscribe(&args[1..]).await.map_err(redis_error)?;
            } else {
                feed.psubscribe(&args[1..]).await.map_err(redis_error)?;
            }
            Ok(feed
                .into_on_message()
                .map(|message| {
                    let payload = message.get_payload_bytes();
                    let preview = &payload[..payload.len().min(4096)];
                    format!(
                        "{} · {}{}",
                        message.get_channel_name(),
                        String::from_utf8_lossy(preview),
                        if preview.len() < payload.len() {
                            "…"
                        } else {
                            ""
                        }
                    )
                })
                .boxed())
        }
        _ => Err("请输入 MONITOR、SUBSCRIBE 频道或 PSUBSCRIBE 模式".into()),
    }
}

#[tauri::command]
pub async fn redis_feed(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    args: Vec<String>,
    channel: tauri::ipc::Channel<String>,
) -> Result<(), String> {
    use futures::StreamExt;
    use std::time::Duration;
    let runtime = state.session(&id).await?;
    let mut stop = runtime.stop_feed.subscribe();
    if runtime.closed.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Redis 会话已关闭".into());
    }
    let run = async {
        let mut stream =
            tokio::time::timeout(Duration::from_secs(35), open_feed(&runtime, db, &args))
                .await
                .map_err(|_| "Redis 流式连接超时")??;
        channel
            .send("已连接，等待消息…".into())
            .map_err(|_| "订阅窗口已关闭")?;
        // 每 100ms 至多推送一次，限制高频 MONITOR 对 WebView 的冲击。
        let mut flush = tokio::time::interval(Duration::from_millis(100));
        let mut text = String::new();
        let mut skipped = 0_u64;
        loop {
            tokio::select! {
                _ = flush.tick() => {
                    if text.is_empty() { continue }
                    if skipped > 0 { text.push_str(&format!("… 已略过 {skipped} 条消息")); skipped = 0; }
                    if channel.send(std::mem::take(&mut text)).is_err() { return Ok(()) }
                }
                item = stream.next() => {
                    let Some(item) = item else { return Err("Redis 流式连接已结束".to_owned()) };
                    if text.len() >= 16384 { skipped += 1; }
                    else {
                        text.push_str(&item[..item.floor_char_boundary(item.len().min(4096))]);
                        text.push('\n');
                    }
                }
            }
        }
    };
    tokio::select! { _ = stop.changed() => Ok(()), result = run => result }
}

#[tauri::command]
pub async fn redis_stop_feed(state: State<'_, RedisState>, id: String) -> Result<(), String> {
    if let Some(runtime) = state.sessions.lock().await.get(&id) {
        runtime.stop_feed.send_modify(|v| *v = v.wrapping_add(1));
    }
    Ok(())
}
