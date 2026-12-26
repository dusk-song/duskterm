# 智能助手架构

[返回 README 的智能助手章节](../README.md#智能助手)

DuskTerm 在 Vue 界面和 Rig 之间封装了会话管理、模型接入、上下文、终端工具和任务恢复。普通对话使用 Rig Completion，涉及终端操作时使用 Rig Agent。终端连接、工具审批和任务状态由 DuskTerm 管理。

## 总体结构

```mermaid
flowchart LR
    UI["Vue 智能助手"] --> Store["Pinia 会话状态"]
    Store -->|"Tauri IPC"| Runtime["DuskTerm AI 运行层"]
    Runtime --> Rig["Rig Completion / Agent"]
    Rig <-->|"模型请求和流式响应"| Provider["模型服务"]
    Rig -->|"提出工具调用"| Tools["DuskTerm 工具和审批"]
    Tools <-->|"执行和采集结果"| Terminal["SSH / SFTP / Windows CMD"]
    Tools -->|"返回工具结果"| Rig
    Runtime -->|"Tauri Channel"| Store
```

| 层 | 职责 | 代码入口 |
| --- | --- | --- |
| 前端状态和通信 | 管理当前会话、工作区、草稿、模型选择和生成状态。发送时携带请求 ID 和适用的终端目标，按请求 ID 与事件序号接收流式更新。 | [助手状态](../src/stores/ai.js)、[助手面板](../src/components/ai/AiPanel.vue) |
| 请求入口和运行 | 校验模型接收端、会话及任务目标。按请求选择普通对话、终端任务、任务续跑或解读已有结果，将正文、思考、审批和工具进度回传前端。 | [Tauri 命令](../src-tauri/src/ai/mod.rs)、[任务入口](../src-tauri/src/ai/diagnosis.rs)、[生成运行时](../src-tauri/src/ai/runtime.rs) |
| 模型接入 | 管理模型服务、API 地址、协议、代理、超时、思考参数和模型能力。API Key 存系统凭据库。DuskTerm 获取并解析模型列表，聊天通过按服务配置创建的 Rig 客户端发出。 | [服务接入](../src-tauri/src/ai/provider.rs)、[协议兼容](../src-tauri/src/ai/compatibility.rs)、[输入预算](../src-tauri/src/ai/config.rs) |
| 上下文 | 组织用户消息、有效历史、摘要和工具结果。用户可以把终端选区或近期输出带入可编辑的草稿。长对话按输入预算压缩，变更模型接收端后，发送历史前需要重新确认。 | [终端文本快照](../src/utils/terminalContextSnapshot.js)、[草稿上下文](../src/utils/aiContext.js)、[生成运行时](../src-tauri/src/ai/runtime.rs) |
| 终端工具与审批 | 按连接类型和可用能力注册工具，校验目标、参数、读取范围和审批结果，再调用实际的 SSH、SFTP 或 Windows CMD 执行器。 | [工具注册和调度](../src-tauri/src/ai/tools.rs)、[命令与审批](../src-tauri/src/ai/exec_access.rs)、[文件读取](../src-tauri/src/ai/read_access.rs) |
| 持久化与恢复 | 将会话、工具步骤、用量和检查点保存到本机。长任务可以在批次间续跑。变更结果未知时，按终端目标保存待核实状态，跨会话保留。 | [任务状态](../src-tauri/src/ai/diagnosis.rs)、[SQLite 存储](../src-tauri/src/ai/storage.rs) |

## 一次请求怎么跑

1. 用户发送消息后，Pinia 通过 Tauri 的 `ai_send` 提交请求。支持工具调用的模型可以使用当前绑定的 SSH 或 Windows CMD。工具不可用时，自动绑定的请求可以降级为普通对话，并在界面显示原因。
2. Rust 加载会话和模型设置，准备历史、摘要、终端文本及工具结果，并按模型预算构造本次请求。旧历史要发往新的服务地址或协议时，需要先确认接收端。
3. 普通对话由 Rig Completion 流式生成。终端任务通过 Rig 的 `ToolServer` 装配可用工具，并由 Rig Agent 运行多轮调用。DuskTerm 通过 `AgentHook` 在调用前检查审批和预算，在调用后记录实际结果。
4. 实际命令通过专用执行通道运行。工具把退出状态、输出或查询结果交给模型，模型据此决定下一步。界面同步显示工具状态、审批和回答，Rust 保存会话和检查点。

当前使用的版本以 [Cargo.toml](../src-tauri/Cargo.toml) 为准。应用复用 `rig-core` 的模型请求与流式接口、`rig-agent` 的工具注册与多轮循环、`rig-memory` 的上下文压缩能力，以及 `rig-reqwest` 的 HTTP 传输适配。

Rig `0.48.0-rc.3` 更改了上下文压缩接口。升级四个依赖前，需要把 `runtime.rs` 使用的 `SummaryState`、`HeuristicTokenCounter` 和 `summary_text` 对应到新版 `summary_request`、`extract_summary` 和估算接口，并验证历史工具结果保留、模型输入预算和取消行为。 [候选版压缩源码](https://github.com/0xPlaygrounds/rig/blob/v0.48.0-rc.3/crates/rig-memory/src/compaction.rs)

## 终端工具的范围

| 能力 | 当前支持 |
| --- | --- |
| 工作目录 | SSH 使用显式绝对目录或已核实的任务目录，两者均未提供时在登录默认目录运行。工具可核实、切换或列出任务目录。 |
| SSH 环境发现 | 在当前连接上读取服务器当地时间、已加载的 systemd 服务单元或挂载文件系统用量。Linux 服务运行时长可按部署路径、JAR 或进程名查询，结果包含 PID、启动时间和运行秒数。查询使用应用定义的只读命令，沿用命令知识库与对话审批。 |
| 命令执行 | SSH 按当前对话的审批模式及命令知识库处理。Windows CMD 使用模型设置。 |
| 远程文件 | 通过 SFTP 在获准范围内列目录、读文件、搜文本和筛日志。文本搜索每次默认扫描 4 MiB，返回已覆盖范围、匹配片段和带文件快照的续查游标。小型文本修改先预览差异，批准写入后复核原文件并验证写入结果。 |
| 固定脚本 | 查找或用 `@` 指定本地登记的 Skill。执行时核对入口、版本、参数和目标，再按脚本审批流程执行。 |

新对话首次绑定 SSH 目标时使用全局默认模式。切换目标后，对话回到「请求审批」。两种模式都核对命令知识库，命中敏感或危险规则，或知识库缺失、读取或解析失败时，转人工确认。文件读取范围、远程文件写入和固定脚本各有审批规则。带入聊天的终端文本属于用户可编辑的快照。

工具在发出审批前只校验路径和属性，批准后重新校验并开放读取。目录读取批准后，同一任务在原 SSH 连接和模型接收端可于五分钟内继续读取该目录及其子路径。单文件批准和根目录批准只用于本轮。未知项目位置的目录探索在两次范围批准后，会先询问更具体的位置再扩大检查范围。

工具相关实现见[目录管理](../src-tauri/src/ai/terminal_directory.rs)、[文本修改](../src-tauri/src/ai/text_edit.rs)和 [Skill 管理](../src-tauri/src/ai/skill.rs)。本地脚本配置见 [README 的注册终端 Skill 章节](../README.md#注册终端-skill)。

## 任务结束和恢复

- 新会话根据首条问题生成短标题，标题生成失败时使用首条问题的短文本。历史列表标记待核实的会话，并提供确认删除入口。
- 生成中预览当前工具步骤和前一步，等待审批的步骤自动展开。完成后默认收起执行记录，展开可看全部命令和输出。
- 后续问题可以从输入框发送。要推进原任务，可在原消息上选「继续任务」并补充信息。若模型需要用户决定目标或范围，原消息显示澄清问题，可选答案或自由输入；回答后，应用核对连接身份并沿用原任务和历史证据。
- 回复完成与任务进展分别保存。任务可以等待用户输入、暂停续查或因工具受限而未完成。搜索未覆盖全部范围时，证据保留扫描区间和续查游标。
- 有待核实的变更时，从会话底部的目标状态可直接打开相关历史会话，原会话底部提供「核实结果」。用户在终端核对并确认后，应用同时更新人工核实记录和待核实索引。完成核实后可删除历史会话。

会话记录和任务检查点存于 `~/.duskterm/ai.db`。模型调用摘要记录在 `~/.duskterm/logs/ai-calls.jsonl`，记录阶段、结果和用量等元数据。具体字段见[调用日志](../src-tauri/src/ai/call_log.rs)和[数据类型](../src-tauri/src/ai/types.rs)。

## 通过 SSH 执行任务

1. 用户绑定 SSH 目标，描述想检查或执行的任务。
2. [助手提示词](../src-tauri/src/ai/prompts/assistant.md)引导模型根据任务和目标环境选择命令，按需核实工作目录。
3. DuskTerm 检查对话审批模式和知识库。需要人工确认时，界面显示目标、命令、目录和用途。
4. 模型根据命令的输出和退出状态判断结果，按任务需要继续验证。

在这个过程中，目录准备由提示词和工具定义引导，审批由 DuskTerm 的执行策略处理。结论和可展开记录由[助手消息组件](../src/components/ai/AiMessage.vue)展示。
