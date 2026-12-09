use super::{connection::Connection, data, redis_error, write, Endpoint, RedisState};
use ::redis::{
    cluster_routing::{RoutingInfo, SingleNodeRoutingInfo},
    cmd, Script,
};
use serde::{Deserialize, Serialize};
use tauri::State;

const INSPECT: &str = include_str!("inspect.lua");
const JSON_REPLACE: &str = include_str!("json_replace.lua");
const CAPABILITIES: &str = r#"
local keys = redis.call('SCAN', '0', 'COUNT', 16)[2]
if not redis.acl_check_cmd then return 'legacy' end
local key
for i = 1, math.min(#keys, 32) do
    local sample = keys[i]
    if redis.acl_check_cmd('TYPE', sample) and redis.acl_check_cmd('PTTL', sample) then
        key = sample
        break
    end
end
if not key then return 'unverified' end
if redis.acl_check_cmd('SET', key, '') or redis.acl_check_cmd('HSET', key, '', '')
    or redis.acl_check_cmd('RPUSH', key, '') or redis.acl_check_cmd('SADD', key, '')
    or redis.acl_check_cmd('ZADD', key, 0, '')
    or redis.acl_check_cmd('UNLINK', key) or redis.acl_check_cmd('PEXPIRE', key, 1000) then
    return 'sample_allowed'
end
return 'unknown'
"#;

#[derive(Serialize)]
pub(super) struct Capabilities {
    browse: Result<(), String>,
    status: Result<(), String>,
    topology: Result<(), String>,
    write: &'static str,
    version: Option<String>,
}

pub(super) async fn capabilities(connection: &mut Connection, read_only: bool) -> Capabilities {
    let (mut browsing, mut status_connection, mut topology_connection) =
        (connection.clone(), connection.clone(), connection.clone());
    let (browse, status, topology) = tokio::join!(
        async {
            Script::new(CAPABILITIES)
                .invoke_async::<_, String>(&mut browsing)
                .await
                .map_err(redis_error)
        },
        async {
            cmd("INFO")
                .arg("server")
                .query_async::<String>(&mut status_connection)
                .await
                .map_err(redis_error)
        },
        async {
            if let Connection::Cluster(cluster, _) = &mut topology_connection {
                let mut command = cmd("CLUSTER");
                command.arg("NODES");
                return cluster
                    .route_command(
                        command,
                        RoutingInfo::SingleNode(SingleNodeRoutingInfo::Random),
                    )
                    .await
                    .map(|_| ())
                    .map_err(redis_error);
            }
            cmd("INFO")
                .arg("replication")
                .query_async::<String>(&mut topology_connection)
                .await
                .map(|_| ())
                .map_err(redis_error)
        }
    );
    let write = if read_only {
        "read_only"
    } else {
        match browse.as_deref() {
            Ok("sample_allowed") => "sample_allowed",
            Ok("legacy") => "legacy",
            Ok(_) => "unknown",
            Err(_) => "script_unavailable",
        }
    };
    let version = status.as_ref().ok().and_then(|info| {
        info.lines()
            .find_map(|line| line.strip_prefix("redis_version:"))
            .map(str::to_owned)
    });
    Capabilities {
        browse: browse.and_then(|value| {
            if value == "unverified" {
                Err("可扫描，当前页没有可验证的键，访问范围由 ACL 决定".into())
            } else {
                Ok(())
            }
        }),
        status: status.map(|_| ()),
        topology,
        write,
        version,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectQuery {
    view: String,
    argument: Option<String>,
    start: Option<String>,
    #[serde(default)]
    after: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    items: Vec<Vec<data::Bytes>>,
    next_cursor: Option<String>,
    primary: Option<Endpoint>,
}

#[tauri::command]
pub async fn redis_inspect(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    key: String,
    query: InspectQuery,
) -> Result<Inspection, String> {
    let key = data::bytes(&key, data::MAX_KEY)?;
    let argument = query.argument.as_deref().unwrap_or_default();
    let start = query.start.as_deref().unwrap_or_default();
    let binary = matches!(
        query.view.as_str(),
        "hash_field" | "zset_member" | "set_member"
    );
    if (!binary && argument.len() > data::MAX_KEY) || start.len() > 48 {
        return Err("Redis 检查参数超出上限".into());
    }
    match query.view.as_str() {
        "stream" if start.is_empty() || stream_id(start) => (),
        "bitmap"
            if argument
                .parse::<u64>()
                .is_ok_and(|offset| offset <= 536_870_904) =>
        {
            ()
        }
        "json" if valid_json_path(argument) => (),
        "hash_field" | "zset_member" | "set_member" => (),
        "list_index" if argument.parse::<u32>().is_ok() => (),
        "stream_groups" | "hyperloglog" | "geo" | "timeseries" | "vectorset" => (),
        _ => return Err("Redis 检查参数无效".into()),
    }
    // Base64 may take more characters than the decoded key or member.
    let argument = if binary {
        data::bytes(argument, data::MAX_VALUE)?
    } else {
        argument.as_bytes().to_vec()
    };
    let runtime = state.session(&id).await?;
    let (mut connection, primary) = runtime.connection_target(db, false).await?;
    type Row = Vec<(Vec<u8>, usize)>;
    let (cursor, items): (String, Vec<Row>) = Script::new(INSPECT)
        .key(key)
        .arg(query.view)
        .arg(argument)
        .arg(start)
        .arg(u8::from(query.after))
        .invoke_async(&mut connection)
        .await
        .map_err(redis_error)?;
    Ok(Inspection {
        items: items
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(preview, len)| data::Bytes::new(preview, len))
                    .collect()
            })
            .collect(),
        next_cursor: (!cursor.is_empty()).then_some(cursor),
        primary,
    })
}

fn stream_id(id: &str) -> bool {
    id.split_once('-')
        .is_some_and(|(ms, seq)| ms.parse::<u64>().is_ok() && seq.parse::<u64>().is_ok())
}

fn valid_json_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 256
        && path.starts_with(['.', '$'])
        && !path.chars().any(char::is_control)
}

fn editable_json_path(path: &str) -> bool {
    // One legacy path with an explicit object field or array index at each step.
    valid_json_path(path)
        && path.starts_with('.')
        && !path.contains("..")
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-[]".contains(&byte))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonChange {
    key: String,
    path: String,
    expected: String,
    value: String,
    operation_id: String,
}

#[tauri::command]
pub async fn redis_json_set(
    state: State<'_, RedisState>,
    id: String,
    db: u32,
    change: JsonChange,
    expected_primary: Option<Endpoint>,
) -> Result<(), write::CommandError> {
    if !editable_json_path(&change.path) {
        return Err("请选择单一 JSON 路径，例如 .、.profile.name 或 .items[0]".into());
    }
    if change.expected.len() > data::MAX_VALUE
        || change.value.len() > data::MAX_VALUE
        || serde_json::from_str::<serde_json::Value>(&change.value).is_err()
    {
        return Err("请输入 64 KiB 以内的有效 JSON".into());
    }
    let key = data::bytes(&change.key, data::MAX_KEY)?;
    let operation = write::operation_id(&change.operation_id)?;
    let runtime = state.session(&id).await?;
    runtime
        .writes
        .execute(operation, async {
            let mut connection = runtime
                .write_connection(db, false, expected_primary.as_ref())
                .await?;
            let result: String = Script::new(JSON_REPLACE)
                .key(key)
                .arg(change.path)
                .arg(change.expected)
                .arg(change.value)
                .invoke_async(&mut connection)
                .await
                .map_err(write::error)?;
            if result == "ok" {
                Ok(result)
            } else {
                Err("JSON 路径的值已变化，请重新读取".into())
            }
        })
        .await
        .map(|_| ())
}
