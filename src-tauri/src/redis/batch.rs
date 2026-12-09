use super::{data, write, Endpoint, RedisState};
use ::redis::Script;
use futures::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::State;

const MAX_BATCH: usize = 50;
const BATCH_ITEM: &str = r#"
local kind = redis.call('TYPE', KEYS[1]).ok
local aliases = {['ReJSON-RL'] = 'json', ['TSDB-TYPE'] = 'timeseries'}
if (aliases[kind] or kind) ~= ARGV[1] then return 'conflict' end
if ARGV[2] == 'delete' then
    return redis.call('UNLINK', KEYS[1]) == 1 and 'ok' or 'conflict'
end
if tonumber(ARGV[3]) == 0 then
    if redis.call('PTTL', KEYS[1]) == -1 then return 'ok' end
    return redis.call('PERSIST', KEYS[1]) == 1 and 'ok' or 'conflict'
end
return redis.call('PEXPIRE', KEYS[1], ARGV[3]) == 1 and 'ok' or 'conflict'
"#;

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
        if target.kind.is_empty()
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
                        .invoke_async(&mut connection)
                        .await;
                    let (status, message) = match result {
                        Ok(value) if value == "ok" => ("ok", None),
                        Ok(_) => ("failed", Some("键已删除或类型已变化".into())),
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
