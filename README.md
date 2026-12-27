# DuskTerm
<p align="center">
  <strong>一款面向 SSH 运维与远程连接管理的跨平台桌面终端工具。</strong>
</p>

<p align="center">
  基于 Tauri 2、Rust 和 Vue 3 构建，支持 SSH、SFTP、Telnet、串口、本地终端和端口隧道管理。
</p>

<p align="center">
  <img src="https://img.shields.io/github/stars/dusk-song/duskterm?style=flat-square" alt="GitHub Stars" />
  <img src="https://img.shields.io/github/license/dusk-song/duskterm?style=flat-square" alt="License" />
  <img src="https://img.shields.io/badge/version-2.0.5-6C63FF?style=flat-square" alt="Version 2.0.5" />
  <img src="https://img.shields.io/badge/Tauri-2.x-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri" />
  <img src="https://img.shields.io/badge/Rust-stable-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Vue-3.x-4FC08D?style=flat-square&logo=vuedotjs&logoColor=white" alt="Vue" />
</p>

---

## ✨ 功能特性

| 功能 | 说明 |
| --- | --- |
| 🖥️ 多协议终端 | 支持 SSH、Telnet、Serial，并可快速启动 PowerShell、CMD 等本地终端。 |
| 🗂️ 会话管理 | 支持会话保存、搜索、导入导出、最近访问，以及嵌套分组、排序、置顶和锁定。 |
| 🔑 SSH 连接能力 | 支持密码或私钥认证、登录脚本、SOCKS5 / HTTP 代理、跳板机和主机密钥确认。 |
| 📂 文件管理与传输 | 支持 SFTP 文件管理、拖放上传、ZMODEM `rz` / `sz` 传输，以及统一的全局传输列表。 |
| ✨ 智能助手 | 支持多服务及自定义 API、流式聊天、本地历史、模型切换与长对话摘要。 |
| 🧩 多终端工作区 | 支持多标签、水平/垂直分屏、面板拖动排序、会话总览和多会话同步输入。 |
| 🔀 端口隧道 | 支持本地转发、远程转发和动态 SOCKS 代理，可保存配置并独立启停。 |
| 📚 命令知识库 | 支持命令分类、搜索、导入导出、插入或执行，并可对敏感命令二次确认。 |
| 🔐 安全与存储 | 凭据使用 AES-256-GCM 加密保存，支持 `known_hosts` 校验、敏感命令拦截和应用锁屏。 |
| 🎨 个性化 | 支持终端主题、字体、背景图片、快捷键和可配置桌宠。 |

### 终端与连接

- SSH 会话支持密码、私钥及私钥口令认证，并可配置代理、跳板机、登录脚本和初始端口转发。
- Telnet 与串口会话复用统一终端工作区；串口支持设备枚举、接收区显示以及收发数据日志导出。
- 本地终端基于系统 PTY 启动，在 Windows 上提供 PowerShell 和 CMD 快捷入口。
- SSH 工作区内的分屏终端共享底层连接，同时保持独立 Shell Channel、输入和尺寸状态。
- 标签页模式支持拖拽调整会话顺序、跨行移动和边缘自动滚动；按 Esc 可取消拖拽，排序保留当前活动会话。
- 同步输入以频道组织多个会话，可选择目标终端并统一发送输入。

### 命令知识库

- 默认按 `Alt+3` 打开侧栏。空格分隔多个关键词，分类可叠加搜索。用方向键选择，按 `Enter` 填入终端。只有策略为「执行前确认」且非高危的命令支持 `Ctrl+Enter`，确认后才会执行。
- 点击放大图标进入管理工作区。按 `F2` 编辑侧栏选中项，`Ctrl+N` 新增，`Ctrl+S` 保存。按 `Esc` 还原，未保存的草稿保留到本次应用退出。可以拖动或多选命令整理分类。
- 模板推荐使用 `{{port}}`，兼容样例中的 `<port>` 等占位符。高级设置可以指定默认值或切换为纯文本。参数限简单单值，复杂的 Shell 表达式请在终端编辑。知识库和导出文件为明文，请勿保存凭据。
- 终端历史建议可直接收藏，选中文本后按住 `Shift` 右击也能打开菜单。独立安全规则在管理工作区维护，不进入命令建议。
- 导入前可以核对冲突。保存时保留上一个有效版本，恢复前会另存当前文件。分类随命令导出，空分类与排序保存在本机。

### 文件管理与传输

- SFTP 文件管理器支持上传、下载、重命名、删除、权限修改、属性查看和远程文本编辑。
- 文件选择器与系统文件拖入共用同一套 SFTP 上传调度流程，统一执行路径检查、任务创建和批次上传。
- SSH 终端支持通过远端 `rz` 选择本地文件上传，也支持通过 `sz <file>` 选择本地目录下载。
- SFTP 与 ZMODEM 共用全局传输列表，统一展示方向、状态、进度、速率和预计剩余时间；传输开始时会自动展开面板。
- 传输列表支持全部、进行中和失败筛选。进行中的任务可以取消，完成的下载可以在系统文件管理器中定位，完成的上传可以快速进入对应远端目录。
- ZMODEM 文件数据由 Rust 后端直接在 SSH 字节流与本地文件之间传输；传输期间暂停对应终端输入，结束或取消后自动恢复终端。
- 文件管理器支持分页与虚拟滚动、终端当前目录跟随、远程文件属性查看和文本编辑。
- Windows 支持将 SFTP 面板中的远程文件直接拖到资源管理器等文件接收目标；虚拟文件内容使用系统异步拖放协议传输，放下文件后不会因大文件下载持续占用界面线程。
- 拖出下载时，Windows 不会向源应用返回接收方最终保存路径，因此传输列表将目标显示为“系统拖放位置”；文件实际保存在用户放下文件的位置。
- 当前仅支持拖出单个远程文件，不支持直接拖出远程目录。

### 智能助手

开发文档见[智能助手架构](docs/ai-assistant-architecture.md)，涵盖模型接入、上下文、终端工具审批和任务恢复。

- 智能助手基于开源 Rust LLM 框架 **Rig**，当前使用 0.47.2。Rig 仍处于 1.0 前，后续随正式版本更新依赖，并按上游迁移说明验证模型和工具调用行为。[Rig 官方仓库](https://github.com/0xPlaygrounds/rig) · [0.47.2 迁移指南](https://github.com/0xPlaygrounds/rig/blob/v0.47.2/MIGRATING.md)
- 项目通过 `rust-toolchain.toml` 固定 Rust 1.97.1，CI 使用相同版本，不修改开发者的全局默认工具链。后续升级按 Rig 官方迁移说明成套更新 `rig-core`、`rig-memory`、`rig-agent`、`rig-reqwest` 和锁文件，并验证实际请求、流式、取消与摘要。

- 从顶部 AI 图标、“视图 → 智能助手”或默认快捷键 Alt+5 打开/收起右侧面板（可在快捷键设置中修改），无需先连接 SSH。可在工作区内临时最大化，按 Esc 恢复。
- 在“首选项 → 模型服务”创建服务实例，选择 OpenAI Chat Completions 或 Anthropic Messages 协议，填写 API 根地址和 Key，再手动添加模型 ID 或获取模型列表。模型 ID 不在程序中固定。
- 普通首选项修改后自动保存；AI 服务在编辑区单独保存。获取模型和实际调用测试使用当前表单及临时 Key，不要求先保存，也不自动保存。模型测试和长对话摘要会调用服务并产生用量。
- API Key 使用系统凭据库保存，已有 Key 不返回界面。Windows 使用系统凭据管理器，macOS 使用 Keychain，Linux 需要可用并已解锁的 Secret Service。无凭据自建服务可留空 Key；HTTP/HTTPS 按用户填写的地址直接接入；HTTPS 保持证书校验。
- 对话、已发送会话的草稿、摘要和工具记录保存在本机 `~/.duskterm/ai.db`，聊天历史未另行加密。AI 发送用户确认的文字及继续对话所需的历史、摘要和工具结果。切换服务、修改接收地址或协议后，发送历史前会显示实际接收端并要求重新确认。
- 点击「历史对话」打开悬浮面板，可按工作区浏览、移动和新建对话。启动后首次打开助手进入第一个工作区的空白对话，发送首条消息后才写入历史。工作区版本（数据库 v7）启用时清空旧开发版的对话记录，保留模型服务配置。
- 智能助手输入框底部最左侧为“带入终端输出”，模型选择紧靠发送/停止按钮左侧。可选择当前可见区域、最近 200/500 显示行或当前选区，直接从当前活动终端（含聚焦分屏）带入文字。支持 SSH、PowerShell、CMD。
- 带入内容保留类型、来源、采集时间与范围，直接追加到当前草稿，不因历史存在其他终端来源而确认或新开对话；可编辑后发送，不自动请求模型或向终端写入，不依赖服务器 history。选区超过 64 KiB 时提示缩小；输出快照受 500 行及 64 KiB 限制，截断时保留最近部分并注明，备用屏幕仅代表当前画面。最终正文仍受字符数、256 KB 和模型有效输入预算校验。
- 来源标记是可编辑说明，不验证身份或授予执行权限；终端类型与 Shell 配置名称也不证明当前进程。取消、编辑草稿、切换活动终端/对话或断线会阻止迟到采集写入；历史消息与重新生成使用已发送正文，不重新读取终端。工具运行另需明确授权，附件及图片继续延期。
- 在智能助手的同一个输入框提问、请求方案或描述需要实际完成的操作。发送时绑定输入框上显示的 SSH 或 Windows CMD，支持工具调用的模型可以自动选择工具。需要审批时在聊天中确认。工具能力未知或不支持的模型可继续普通聊天。
- SSH 内置查询支持分页列目录、查看属性、读取 UTF-8 文本、在指定目录查找文件名、按关键词搜索文本，以及从日志末尾按关键词或行首时间前缀筛选。读取文本和查询日志时，可在确认卡片上选择本次文件或其父目录。读取范围仅在当前运行中复用。路径沿途目录须由 root 拥有且组和其他用户不可写，符号链接会被拒绝。每段最多 8 次查询、64 KiB 结果；单次查询最多 10 秒、16 KiB 文本，目录最多 100 项/页、偏移最多 1000。
- 小型 SSH 文本文件可以预览并确认局部替换。审批显示目标路径、行号和新旧文本，保存时复核原文件版本及权限、写入并验证字节。编辑限 16 KiB、无 BOM 的 UTF-8 LF 文本，文件类型和权限还须符合 SFTP 编辑器要求。
- 在模型服务设置中选择 SSH 默认审批模式。对话输入区可切换「请求审批」和「自动执行」，切换 SSH 目标后回到「请求审批」。两种模式都检查命令知识库，命中敏感或危险规则、知识库缺失或读取失败时，需在对话中确认。已获授权的只读检查可直接执行。Windows CMD 使用模型的自动执行设置，文件写入、读取范围和固定脚本分别审批。
- SSH 简单系统命令可在登录默认目录执行。操作 Compose、项目文件或相对路径时，需要提供远端绝对目录或先核实任务目录。审批和执行记录显示完整命令、采用的目录和用途。
- 助手可核实、切换和列出任务工作目录。命令使用专用非交互通道，普通命令最长 30 秒，输出和退出状态返回给模型。Windows CMD 使用终端最近上报的目录，目录未知时可指定绝对路径。
- 可以直接请助手查找适用于当前终端的本地 Skill，也可以在输入框开头键入 `@` 指定。执行前审阅脚本版本、工作目录、目标和参数。
- 助手在一条消息中给出结论、关键证据和仍需处理的问题，完整操作可展开查看。继续执行或解释已有结果都可直接在输入框提出。变更结果未知时，先在终端核对，再点原消息里的「核实结果」。
- 对话使用左右气泡布局；Markdown 使用 Markstream Vue，代码块支持复制及深浅主题。输入区下方展示当前对话累计 Token（包含重新生成、摘要）及服务报告的缓存命中率；缺失用量不会估算为实际消耗。
- 长对话使用模型生成语义摘要，并保留原始本地历史；窗口未知时采用 16K 应用预算（不代表模型真实限制），可按服务文档填写窗口和输出预算。摘要失败不会静默发送全部历史。
- 生成期间可切换或关闭面板，顶部图标保留生成标记；首版全局只运行一个生成任务。停止或失败的部分回答保留但不进入后续上下文，最后一个问题可重新生成并保留历史版本。

- 模型可选择跟随服务、开启或关闭思考；服务和模型的高级兼容配置支持不同厂商适配及自定义网关。能力标签优先使用手动设置、服务元数据及 Rig 内置目录，缺失信息保留未知。新增模型最大输出默认 256K，实际仍受服务限制；旧值保留。模型公开返回的思考内容在消息上方折叠展示。调用摘要写入 `~/.duskterm/logs/ai-calls.jsonl`（超过 4 MiB 轮换为 `ai-calls.previous.jsonl`），包含请求设置、阶段和结果，不包含 Key、请求头或聊天正文。

### 当前限制

- ZMODEM 首版仅支持 SSH 主终端和共享 SSH Shell Channel，并要求远端已经安装可用的 `rz` / `sz` 工具。
- 传输任务暂不支持暂停、恢复、自动重试和断点续传；进行中的任务可以取消。
- SFTP 上传当前只接收文件，选择或拖入文件夹时会忽略该文件夹。
- SFTP、ZMODEM 和端口隧道仅适用于具备相应能力的 SSH 会话，本地、Telnet 和串口会话不会显示不支持的入口。
- 远程文件拖出当前仅在 Windows 上可用。

### 注册终端 Skill

在 `~/.duskterm/skills/deploy-myapp/` 放置 `SKILL.md`、`duskterm.json` 和 `scripts/deploy.sh`。`SKILL.md` 用标准 Agent Skills 格式编写，包含 `name: deploy-myapp`、`description` 和参数、验证等操作说明。DuskTerm 从 `duskterm.json` 读取固定执行配置。

```json
{
  "label": "部署 MyApp",
  "description": "部署并检查测试环境的 MyApp",
  "version": "1.0.0",
  "interpreter": "bash",
  "script": "scripts/deploy.sh",
  "directory": "/srv/myapp",
  "timeoutSecs": 120,
  "parameters": [{ "name": "version", "description": "应用制品版本" }]
}
```

在目标终端开始任务后输入 `@deploy-myapp version=1.8.2`。脚本通过 `$1` 或 CMD 的 `%1` 接收参数，顺序与 `parameters` 一致。`sh`、`bash` 适用 SSH，脚本使用 UTF-8 和 LF。`cmd` 适用 Windows 本机，入口为 ASCII `.cmd` 或 `.bat`，工作目录填本地盘符绝对路径。参数支持字母、数字及 `._:/@+-`，不能以 `-` 开头。

首版执行单文件脚本，SSH 在选定服务器的工作目录执行脚本内容，CMD 执行临时快照。脚本依赖的其他文件可从配置的工作目录访问。脚本运行默认 30 秒，可在配置中设为 1–180 秒。说明、配置或入口内容变化后需重新选择和确认。

## 🖼️ 界面预览

### 终端工作区

<p align="center">
  <img src="./docs/images/terminal-workspace.png" alt="DuskTerm Terminal Workspace" width="900" />
</p>


## 🛠️ 技术栈

| 层级 | 技术 |
| --- | --- |
| 桌面框架 | Tauri 2 |
| 后端与异步运行时 | Rust、Tokio、crossbeam-channel |
| 前端 | Vue 3、Composition API、Pinia |
| UI 与样式 | Tailwind CSS、shadcn-vue、reka-ui、Lucide |
| 终端 | xterm.js、portable-pty |
| SSH / SFTP / ZMODEM | russh、russh-sftp、zmodem2 |
| 文件编辑 | Ace Editor |
| 表格与树 | TanStack Table、he-tree |
| 系统能力 | serialport、Windows COM / OLE |
| 存储加密 | AES-256-GCM、SHA-256 |
| 构建工具 | Vite 6、pnpm、Cargo |

## 💻 平台说明

- 当前发布配置面向 Windows x64，使用 NSIS 生成当前用户安装包，并自动引导安装 WebView2。
- 核心终端与后端代码保留 Windows / Unix 平台适配；其他平台需要自行安装对应的 Tauri 系统依赖并构建验证。
- Windows 专属能力包括资源管理器原生文件拖放、SFTP 虚拟文件拖出以及 PowerShell / CMD 快捷启动。

## 🚀 开发环境

开始开发前，请先安装：

* Node.js 18 或更高版本
* pnpm 8 或更高版本
* Rust stable
* Tauri 2 所需系统依赖：https://tauri.app/start/prerequisites/

安装依赖：

```bash
pnpm install
```

启动桌面开发模式：

```bash
pnpm tauri dev
```

仅启动前端开发服务：

```bash
pnpm dev
```

打包分发：

```bash
pnpm install --frozen-lockfile
pnpm desktop:build
```

构建调试安装包：

```bash
pnpm desktop:build:debug
```

### 安装升级与版本发布

- 已安装的 Windows 用户可直接运行新版 NSIS 安装包覆盖升级，原安装目录与用户配置会保留。
- 已支持应用内更新的版本可从“帮助 → 关于 DuskTerm”检查版本、下载并重启安装。启动时自动检查可在该窗口关闭。
- 正式发布前需在 GitHub 仓库 Actions Secrets 配置 `TAURI_SIGNING_PRIVATE_KEY`（更新私钥内容）、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`（私钥密码）及 `GITEE_TOKEN`（具有 Gitee 发行版权限的访问令牌）。更新公钥已配置在 `src-tauri/tauri.conf.json`，后续版本必须继续使用对应私钥签名。
- 推送版本 Tag 后，由发布工作流生成已签名安装包及 `latest.json`，创建 GitHub Release 草稿。确认并正式发布后，Gitee 镜像工作流同步附件及独立的更新清单；同步失败可通过该工作流的 `tag` 参数重试。Gitee 只托管发行版文件，不需要构建流水线。
- Gitee 普通附件大小有限，超出限制的包继续通过 GitHub 提供。镜像清单只包含已经上传并验证的下载地址。

## ✅ 测试与检查

运行前端测试：

```bash
pnpm test
```

构建前端资源：

```bash
pnpm build
```

检查 Rust / Tauri 后端：

```bash
cd src-tauri
cargo check
```

运行终端传输核心与 ZMODEM 协议测试：

```bash
cargo test --manifest-path src-tauri/crates/terminal-transfer-core/Cargo.toml
cargo test --manifest-path src-tauri/crates/zmodem2/Cargo.toml
```

## 📁 项目结构

```text
src/
  components/          Vue 业务组件
    app-shell/         标题栏、锁屏、传输列表及应用布局
    common/            通用展示组件
    knowledge/         命令知识库
    misc/              桌宠等辅助功能
    session/           会话配置与连接管理组件
    settings/          设置中心
    sftp/              SFTP 文件管理与远程编辑器
    terminal/          终端视图、分屏与同步输入
    tunnel/            隧道管理相关组件
    ui/                基础 UI 组件
  composables/         Vue 组合式逻辑
  stores/              Pinia 状态管理
  utils/               IPC、终端、主题、拖放及格式化工具

src-tauri/
  crates/
    terminal-transfer-core/ ZMODEM 探测、终端字节流复用与恢复状态机
    zmodem2/               隔离维护的 ZMODEM 协议实现与兼容性补丁
  src/
    native_drag/       Windows 本地文件与 SFTP 虚拟文件拖放
    session/           会话监督与运行时管理
    sftp/              SFTP 后端能力
    ssh/               SSH 连接、Shell Channel 与会话管理
    storage/           本地加密存储与数据持久化
    terminal_transfer/ ZMODEM 运行时、文件落盘与同名处理
    tunnel/            端口隧道能力
    background.rs      背景图片导入与缓存
    local_terminal.rs  本地 PTY 终端
    terminal_transfer.rs 终端传输命令、事件与公共数据模型
  tauri.conf.json      Tauri 应用配置

docs/
  images/                              README 截图与宣传图片
```

## 🤝 贡献

提交代码前建议执行：

```bash
pnpm test
pnpm build
cd src-tauri && cargo check
```

欢迎通过 Issue 提交问题、建议或功能需求，也欢迎提交 Pull Request 参与改进。

## 📄 许可证

本项目基于 [MIT License](LICENSE) 开源。
