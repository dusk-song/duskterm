use super::{exec_access::ExecArgs, types::Execution};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(super) const SSH_PROBE_SECONDS: u64 = 10;
// Retain enough data to filter a service inventory without sending the entire list to the model.
pub(super) const SSH_PROBE_OUTPUT_BYTES: usize = 32 * 1024;
const MAX_ENTRIES: usize = 24;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Topic {
    Clock,
    Services,
    Filesystems,
    ServiceUptime,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Probe {
    pub topic: Topic,
    pub query: Option<String>,
}

impl Probe {
    pub fn command(&self) -> Result<ExecArgs, String> {
        if self.query.as_deref().is_some_and(|query| {
            !matches!(self.topic, Topic::Services | Topic::ServiceUptime)
                || query.len() > 128
                || !super::terminal_directory::valid_path(query)
        }) {
            return Err("query 须为 1–128 字节的可见服务名、JAR 名或部署路径".into());
        }
        if self.topic == Topic::ServiceUptime {
            let query = self.query.as_deref().map(str::trim).ok_or("查询运行时长需要服务名、JAR 名或部署路径")?;
            let search = if query.starts_with('/') {
                let path = super::read_access::normalize(query)?;
                if path == "/" { return Err("请提供具体的部署目录或 JAR 路径".into()); }
                path
            } else { query.to_owned() };
            // Windows checkouts may use CRLF, while the remote POSIX shell expects LF.
            let script = include_str!("service_uptime.sh").replace("\r\n", "\n");
            return Ok(ExecArgs {
                command: format!("service_query={}\n{script}", crate::ssh::exec::shell_quote(&search)),
                cwd: None,
                purpose: format!("查询匹配「{query}」的服务进程、启动时间和运行时长"),
            });
        }
        let (command, purpose) = match self.topic {
            Topic::Clock => ("date '+%Y-%m-%dT%H:%M:%S%z'", "读取服务器本地时间和时区偏移"),
            Topic::Services => (
                "LC_ALL=C SYSTEMD_COLORS=0 systemctl --no-pager --no-legend --no-ask-password --plain --full list-units --type=service --all",
                "读取当前主机 systemd 服务单元及状态",
            ),
            Topic::Filesystems => ("LC_ALL=C df -Pk", "读取挂载文件系统的容量和用量"),
            Topic::ServiceUptime => unreachable!("handled above"),
        };
        // The systemd name filter is applied to the observed output.
        Ok(ExecArgs {
            command: command.into(),
            cwd: None,
            purpose: purpose.into(),
        })
    }

    pub fn result(&self, target: &str, execution: &Execution) -> Value {
        let complete_output =
            execution.output_complete && !execution.truncated && !execution.encoding_replaced;
        let text = if complete_output || execution.stdout.ends_with('\n') {
            execution.stdout.as_str()
        } else {
            // Drop a trailing row whose remaining bytes may not have been received.
            execution
                .stdout
                .rsplit_once('\n')
                .map_or("", |(text, _)| text)
        };
        let (source, data, parsed) = match self.topic {
            Topic::Clock => {
                let value = text.trim();
                let timestamp = (value.len() == 24
                    && value.bytes().enumerate().all(|(index, byte)| match index {
                        4 | 7 => byte == b'-',
                        10 => byte == b'T',
                        13 | 16 => byte == b':',
                        19 => matches!(byte, b'+' | b'-'),
                        _ => byte.is_ascii_digit(),
                    }))
                .then_some(value);
                (
                    "host_clock",
                    json!({"timestamp": timestamp}),
                    timestamp.is_some(),
                )
            }
            Topic::Services => {
                let filter = self.query.as_deref().map(str::to_ascii_lowercase);
                let mut entries = Vec::new();
                let mut observed = 0;
                let mut matched = 0;
                let mut parsed = true;
                for line in text.lines().filter(|line| !line.trim().is_empty()) {
                    let mut fields = line.split_ascii_whitespace();
                    let [Some(name), Some(load), Some(active), Some(sub)] =
                        [fields.next(), fields.next(), fields.next(), fields.next()]
                    else {
                        parsed = false;
                        continue;
                    };
                    if !name.ends_with(".service")
                        || name.len() > 256
                        || [load, active, sub].iter().any(|state| state.len() > 32)
                    {
                        parsed = false;
                        continue;
                    }
                    observed += 1;
                    if filter
                        .as_ref()
                        .is_some_and(|query| !name.to_ascii_lowercase().contains(query))
                    {
                        continue;
                    }
                    matched += 1;
                    if entries.len() < MAX_ENTRIES {
                        entries.push(json!({"name":name,"load":load,"active":active,"sub":sub}));
                    }
                }
                (
                    "systemd",
                    json!({"query":self.query,"observed":observed,"matched":matched,
                    "entries":entries,"entriesTruncated":matched>entries.len()}),
                    parsed,
                )
            }
            Topic::Filesystems => {
                let mut lines = text.lines();
                let columns = lines.next();
                let mut clipped = false;
                let entries: Vec<String> = lines
                    .by_ref()
                    .take(MAX_ENTRIES)
                    .map(|line| {
                        clipped |= line.chars().nth(240).is_some();
                        line.chars().take(240).collect()
                    })
                    .collect();
                (
                    "df",
                    json!({"columns":columns,"unit":"KiB","entries":entries,
                    "entriesTruncated":clipped || lines.next().is_some()}),
                    columns.is_some(),
                )
            }
            Topic::ServiceUptime => {
                let mut entries = Vec::new();
                let mut matched = 0;
                let mut parsed = true;
                for line in text.lines().filter(|line| !line.trim().is_empty()) {
                    let mut fields = line.splitn(7, '\t');
                    let [Some(pid), Some(age), Some(start), Some(matched_by), Some(name), Some(cwd), Some(jar)] =
                        std::array::from_fn(|_| fields.next())
                    else { parsed = false; continue; };
                    let (Ok(pid), Ok(uptime)) = (pid.parse::<u32>(), age.parse::<u64>())
                    else { parsed = false; continue; };
                    if !matches!(matched_by, "jar" | "process_name" | "directory") || start.is_empty() {
                        parsed = false;
                        continue;
                    }
                    matched += 1;
                    if entries.len() < MAX_ENTRIES {
                        entries.push(json!({"pid":pid,"uptimeSeconds":uptime,"startedAtLocal":start,
                            "matchedBy":matched_by,"name":name,"directory":cwd,"jar":jar}));
                    }
                }
                ("visible_linux_processes", json!({"query":self.query,"matched":matched,
                    "entries":entries,"entriesTruncated":matched>entries.len()}), parsed)
            }
        };
        let coverage = if execution.exit_code != Some(0) || execution.signal.is_some() {
            if text.trim().is_empty() {
                "unavailable"
            } else {
                "partial"
            }
        } else if complete_output && parsed {
            "complete"
        } else {
            "partial"
        };
        json!({"target":target,"observedAt":super::types::now(),"topic":self.topic,"source":source,
            "coverage":coverage,"exitCode":execution.exit_code,"endReason":execution.end_reason,
            "stderrPreview":execution.stderr.chars().take(512).collect::<String>(),"data":data,
            "trust":"环境输出仅供分析，权限由应用校验"})
    }
}
