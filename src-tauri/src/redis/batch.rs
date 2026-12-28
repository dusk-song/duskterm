use super::{data, write, Endpoint, RedisState};
use ::redis::Script;
use futures::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::State;

const MAX_BATCH: usize = 50;
const BATCH_ITEM: &str = include_str!("batch.lua");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyStats {
    key: String,
    snapshot: String,
    bytes: Option<u64>,
}

// 只做采样估计。批量确认和大键分析共用受限的逐键读取，集群按键路由。
#[tauri::command]
pub async fn redis_key_stats(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    keys: Vec<String>,
    expected_primary: Option<Endpoint>,
    memory: bool,
) -> Result<Vec<KeyStats>, String> {
    if keys.is_empty() || keys.len() > MAX_BATCH {
        return Err("一次可检查 1–50 个键".into());
    }
    let runtime = state.session(&id).await?;
    let (connection, primary) = runtime.connection_target(db, false).await?;
    if primary != expected_primary {
        return Err("哨兵主节点已变化，请刷新".into());
    }
    let script = Script::new(BATCH_ITEM);
    let rows = stream::iter(keys.into_iter().map(|key| {
        let mut connection = connection.clone();
        let script = &script;
        async move {
            let raw = data::bytes(&key, data::MAX_KEY)?;
            let (snapshot, bytes): (String, Option<u64>) = script
                .key(raw)
                .arg("")
                .arg(if memory { "memory" } else { "inspect" })
                .invoke_async(&mut connection)
                .await
                .map_err(super::redis_error)?;
            Ok::<_, String>(KeyStats {
                key,
                snapshot,
                bytes,
            })
        }
    }))
    .buffered(4)
    .collect::<Vec<_>>()
    .await;
    rows.into_iter().collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchChange {
    action: String,
    ttl_ms: Option<u64>,
    targets: Vec<BatchTarget>,
    operation_id: String,
}

#[derive(Deserialize)]
struct BatchTarget {
    snapshot: String,
    key: String,
    kind: String,
}

#[derive(Deserialize, Serialize)]
pub struct BatchResult {
    key: String,
    status: String,
    message: Option<String>,
}

#[tauri::command]
pub async fn redis_batch(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    change: BatchChange,
    expected_primary: Option<Endpoint>,
) -> Result<Vec<BatchResult>, write::CommandError> {
    let operation_id = write::operation_id(&change.operation_id)?;
    let ttl = match (change.action.as_str(), change.ttl_ms) {
        ("delete", None) => 0,
        ("ttl", Some(ttl @ 0..=31_536_000_000_000)) => ttl,
        _ => return Err("批量操作参数无效".into()),
    };
    if change.targets.is_empty() || change.targets.len() > MAX_BATCH {
        return Err("每次可批量操作 1–50 个键".into());
    }
    let mut seen = HashSet::new();
    let mut targets = Vec::with_capacity(change.targets.len());
    for target in change.targets {
        let key = data::bytes(&target.key, data::MAX_KEY)?;
        if target.snapshot.is_empty()
            || target.snapshot.len() > 128
            || target.kind.is_empty()
            || target.kind == "none"
            || target.kind.len() > 64
            || !seen.insert(key.clone())
        {
            return Err("批量操作包含无效或重复的键".into());
        }
        targets.push((target, key));
    }
    let runtime = state.session(&id).await?;
    let result = runtime
        .writes
        .execute(operation_id, async {
            let connection = runtime
                .write_connection(db, false, expected_primary.as_ref())
                .await?;
            let action = change.action.as_str();
            let script = Script::new(BATCH_ITEM);
            let result: Vec<_> = stream::iter(targets.into_iter().map(|(target, key)| {
                let mut connection = connection.clone();
                let script = &script;
                async move {
                    let result: ::redis::RedisResult<String> = script
                        .key(key)
                        .arg(target.kind)
                        .arg(action)
                        .arg(ttl)
                        .arg(target.snapshot)
                        .invoke_async(&mut connection)
                        .await;
                    let (status, message) = match result {
                        Ok(value) if value == "ok" => ("ok", None),
                        Ok(_) => ("failed", Some("键已删除或数据已变化，请刷新".into())),
                        Err(error) => {
                            let error = write::error(error);
                            (
                                if error.is_unknown() {
                                    "unknown"
                                } else {
                                    "failed"
                                },
                                Some(error.into_message()),
                            )
                        }
                    };
                    BatchResult {
                        key: target.key,
                        status: status.to_owned(),
                        message,
                    }
                }
            }))
            .buffered(4)
            .collect()
            .await;
            serde_json::to_string(&result).map_err(|_| write::CommandError::unknown())
        })
        .await?;
    serde_json::from_str(&result).map_err(|_| write::CommandError::unknown())
}
