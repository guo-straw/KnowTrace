# 知迹 · KnowTrace

**简体中文** · [English](README.en.md)

知迹是一款 macOS 和 Windows 桌面应用，帮你找回代码背后的决定。它把 Codex、DeepSeek Harness、MiniMax Code、Gemini CLI 和 Antigravity 对话中的结论与逐字原文依据保存为本地 Markdown，按项目归档整理。换一个会话，编码助手也能通过模型上下文协议（MCP）查到这项决定，以及当时为什么这样做。

## v0.3.4 发布亮点

- **先建项目，再按需连接记忆。** 打开「项目任务」并登记本机工作目录，即可新建任务、领取阶段、记录进度和验收。不同目录即使使用同一个 Git 远端，任务仍按目录分别管理。嵌套目录优先匹配最近的项目。
- **保留交接与验收历史。** 接手时使用当前领取编号和请求编号。改动计划前需核对任务与计划修订。已验收阶段沿用原进度，退回与重开产生新的整改阶段。
- **按项目授权。** 在「项目设置」单独管理检索、归档和复盘。没有记忆库也能从「设置与接入」查看本地 MCP 服务。未授权的项目不会通过自动归档补写旧会话。
- **核对旧任务。** 在「迁移核对」选择旧库根目录。停止旧端写入，核对项目、任务、阶段、上报和交接数量后再导入。导入保留原库，遇到分叉需先决定是否保留当前分支。项目库 `projects.sqlite` 和改进库 `improvement.sqlite` 位于本机应用数据目录，记忆库导出不包含这些数据。可在「迁移核对」生成独立备份，恢复到隔离目录，也可以核对并补入备份后的任务记录。副本不携带有效领取凭据，恢复的试用或发布规则先暂停。
- **手工复盘与试点。** 在「项目改进」从任务报告或验收记录生成候选规则。可选关联已授权的记忆，导入独立验证样本与人工盲评结果。达到条件后由用户核对名单、启动试点并复核效果。普通检索不会自动附带建议，桌面任务和 `get_review_hints` 按同一份名单返回检查项。

### 项目与任务

- **按目录接入项目。** 一个目录显示一个项目。可按 Git 远程地址、文件夹或两者接入。知迹只读取已有 Git 信息，不会初始化代码仓库。同一远程地址的多个目录共享 Git 记忆，各自保留文件夹记忆、默认归档选择和项目任务。
- **按项目检索与归档。** 双选时指定新记忆的默认归档仓库。助手仅传工作目录时，MCP 合并检索 Git 与当前项目的文件夹，默认合计返回最多 5 条。可显式限定仓库，续写时保留原记忆归属。
- **多人协作的项目任务。** 在左侧「项目任务」中新建任务，按需预设阶段、权重和验收要求。助手经 MCP 查询并领取，未预设时由助手划分。每个阶段由一个助手负责，不同阶段可并行。用户在对话中明确要求接手时，新助手直接接手该阶段。
- **进度与验收。** 阶段按权重拼成一条进度条，颜色对应当前助手。留空的阶段均分剩余权重。点击色块只看当前助手在该阶段的上报，再点一次恢复完整历史，包含交接前的记录。全部完成后默认自动结束，开启验收时由用户确认。
- **从旧版迁移。** 请先备份旧库、完全退出旧端，再通过「项目任务 → 迁移核对」核对和导入。只有同机可信旧库才可选择沿用有效领取。项目任务单独备份，切换记忆库不会迁移任务，也不会自动恢复记忆授权。

### 既有核心能力

- **批量记忆整理。** 批量创建或刷新主题任务、采用已核对的更新和草稿，逐项查看冲突原因。
- **跨来源续写。** 不同助手或会话可更新同一仓库的同一事项。详情逐轮显示客户端图标、时间与原文依据，人工确认过的结论变更需采用建议。
- **应用内配置 MCP。** Codex、MiniMax Code 与 Antigravity 默认按项目配置，写入前预览并保留已有配置。macOS 上的 Gemini 桌面客户端可用本地 MCP 启动命令连接。
- **模型服务与归档。** MiniMax 聊天 API 支持两个站点。独立 CLI 后端覆盖 Codex、MiniMax Code、Gemini CLI 与 Antigravity。MCP 接入页统一管理助手、规则和自动归档。
- **会话用量与设置布局。** 会话用量支持更多助手并区分 Codex 和 Antigravity 的 CLI 与客户端。聊天模型 API 和 CLI 布局一致，托盘驻留位于通用设置。
- **优先级、遗忘与旧记忆整理。** 在详情中切换核心、重要、常规和参考优先级，手动设定的优先级在自动归档后保留；遗忘后暂停向 AI 提供该记忆并随时可恢复。工作台支持全部记忆展示、本地关键词搜索以及「整理旧记忆」预览对比后再应用。
- **文件快照、记忆包与通知。** 归档明确关联的设计资料时保存本地快照（仅内容变化时新增版本），在星图中显示为菱形节点，支持 ZIP 记忆包导出导入与旧版 JSON 导入；MCP `read_memory` 可按需返回快照本机绝对路径。顶部通知浮层支持「全部已读」并可跳转至对应设置或队列页面。

## 下载 v0.3.4

升级后请到「迁移核对」核对旧任务，并在「项目设置」确认记忆授权。[查看 v0.3.4 发布说明](https://github.com/guo-straw/KnowTrace/releases/tag/v0.3.4)

| 平台 | 安装包 |
| --- | --- |
| macOS · Apple 芯片（M 系列） | [下载 ARM64 DMG](https://github.com/guo-straw/KnowTrace/releases/download/v0.3.4/KnowTrace_0.3.4_aarch64.dmg) |
| macOS · Intel | [下载 x64 DMG](https://github.com/guo-straw/KnowTrace/releases/download/v0.3.4/KnowTrace_0.3.4_x64.dmg) |
| Windows · x64 | [下载安装程序](https://github.com/guo-straw/KnowTrace/releases/download/v0.3.4/KnowTrace_0.3.4_x64-setup.exe) |

历史版本 [v0.3.3](https://github.com/guo-straw/KnowTrace/releases/tag/v0.3.3) · [v0.3.2](https://github.com/guo-straw/KnowTrace/releases/tag/v0.3.2) · [v0.3.1](https://github.com/guo-straw/KnowTrace/releases/tag/v0.3.1) · [v0.3.0](https://github.com/guo-straw/KnowTrace/releases/tag/v0.3.0) · [v0.2.9](https://github.com/guo-straw/KnowTrace/releases/tag/v0.2.9) · [v0.2.8](https://github.com/guo-straw/KnowTrace/releases/tag/v0.2.8) · [v0.2.7](https://github.com/guo-straw/KnowTrace/releases/tag/v0.2.7) · [v0.2.6](https://github.com/guo-straw/KnowTrace/releases/tag/v0.2.6) · [v0.2.5](https://github.com/guo-straw/KnowTrace/releases/tag/v0.2.5)

macOS 安装包使用临时签名，未经 Apple 公证。Windows 安装程序未签名。

## 安装与升级

- **Windows**：运行下载的安装程序，沿用原安装目录升级。若旧版安装向导显示安装方式，请选择保留现有安装的选项。若提示程序仍在运行，可从系统托盘的知迹菜单选择「完全退出」，再继续。
- **macOS**：从菜单栏的知迹菜单选择「完全退出」，打开 DMG，将 KnowTrace 拖到「应用程序」，确认「替换」。
- **应用内更新**：在「设置与接入 → 应用更新」检查并下载安装包。新版下载完成后可从同一页面启动安装程序或打开磁盘映像。

## 从一句问题找回原决定

在示例项目里问「导出进度为什么改成轮询？」，可以查到当时的原因。旧版代理服务会缓冲 SSE 响应，团队因此决定每两秒查询一次，任务结束或离开页面就停止。打开这条记忆，还能看到当时的原话。[查看示例数据](scripts/fixtures/graph-seed.json)

- **按事项归档与续写。** 开启自动归档后，知迹从所选助手来源中启用后开始且成功完成的根轮次里整理有逐字原文依据的决定。同一事项的后续进展写回原记忆，多轮依据可一起查阅；人工修订过的结论受保护，后续归档仅补充依据或提出待采用建议。
- **先读摘要，再按需读依据。** 桌面工作台使用本地关键词搜索，不调用模型。MCP `search_memories` 默认最多返回 5 条摘要（5 为默认值而非绝对上限；相关主题变化时可附带一个待领取的主题整理任务），助手再按需调用 `list_memory_sections` 与 `read_memory` 读取指定章节、单轮逐字原文、全文或快照本机路径。
- **按项目归属与跨仓关联。** 同一轮涉及多个代码库时，记忆按 Git 仓库或已配置项目文件夹归属；同文件的独立修改、功能依赖与跨项目协作可互相关联，并在详情和记忆星图中沿关联浏览。
- **探索星图与管理项目。** 记忆星图支持 35%–1600% 缩放与标签密度调节。右键侧栏中的项目或在设置页点击「编辑」，可调整仓库依据和默认归档位置。
- **平滑浏览与玻璃拟态外观。** 支持连续变速滚轮滚动、键盘方向键浏览搜索结果，默认使用磨砂玻璃导航与卡片、实色正文与表格，可在「设置与接入 → 主题与外观」切换浅色、石墨夜色或自定义配色。

## 核心链路

以下两张流程图对应记忆写入与 MCP 检索的主要链路。

### 记忆写入与更新

<img src="assets/readme/memory-write.zh.svg" width="900" alt="知迹 0.3.0 记忆写入与更新流程图">

对于已授权、起止时间均可核对的轮次，知迹优先校验助手的 `submit_memory` 回执、逐字依据和目标归属。未提交时可使用配置的聊天 API 或独立 CLI 补归档。提交过但回执失效、无法核对或授权已撤回时，停止处理。

若采用的是空 `memories` 数组，则不产生记忆或向量；产生记忆且内容需要更新时，先写入本地 Markdown 与 SQLite 索引，仅在同时配置了在线向量服务时才入队异步生成向量。

### MCP 记忆检索与读取

<img src="assets/readme/memory-retrieval.zh.svg" width="900" alt="知迹 0.3.0 MCP 记忆检索与读取流程图">

`search_memories` 检索本地索引后返回摘要（默认最多 5 条，非绝对上限），助手再按需调用 `list_memory_sections` 与 `read_memory` 读取指定章节、单轮逐字原文或快照本机路径。

完整 ID 直接走本地检索；当存在可用本地记忆向量时，语义检索先复用持久化查询向量缓存（即使在线服务离线，缓存命中仍可完成语义检索），仅缓存未命中才调用在线向量 API，缺少配置、可用记忆向量或请求失败时均回退到本地关键词。若相关记忆变更使主题待更新，检索可附带一个待领取的主题整理任务，待更新主题仅作可追溯索引入口提供。

## 会话用量统计

在「归档与用量 → 会话用量」查看 Codex CLI、Codex 客户端、DeepSeek Harness、MiniMax Code、Gemini CLI、Antigravity CLI 与 Antigravity 客户端的本机用量。支持按来源、项目或模型筛选，查看会话详情、每日趋势和使用日历，并导出 CSV。统计只读客户端保存的用量，独立于自动归档开关。缺少缓存分项或模型标识时显示为未知。

Harness 用量遵循原生会话模型步骤口径：区分普通会话和子代理，剔除 fork 继承消费，保留真正发生的失败与重试用量；输入 Token 为未缓存输入、缓存读取和缓存写入之和，不重复累加同一步骤结算，也不伪造 Codex 额度快照。压缩、标题生成等辅助请求不在此统计范围内，因此日志统计与参考费用**不等同于服务商完整账单**。

参考费用默认按已收录的官方模型 ID 使用内置 [OpenAI 官方 API 定价](https://developers.openai.com/api/docs/pricing) 与[官方缓存规则](https://developers.openai.com/api/docs/guides/prompt-caching)，可在「定价」表格手动覆盖或恢复官方预设；缺少适用价格或计费依据的用量不估价。统计数据库保存在应用数据目录的 `codex-usage.sqlite`，切换记忆库不会清空用量。

## 助手接入与批量整理

- **批量整理**。在「记忆整理」勾选多项主题，可批量创建或刷新整理任务，复制待领取任务交给已接入的助手，或批量采用已核对的主题更新。主题草稿也支持勾选后批量采用。单项冲突会显示原因，其他项仍可完成。旧记忆承接继续支持逐对核对后批量应用。
- **MiniMax 聊天模型**。在「设置与接入 → 模型服务」选择 MiniMax 和密钥对应的站点，可刷新模型列表、测试并保存。此预设用于自动补归档的聊天 API，向量模型在向量服务栏配置。
- **CLI 补归档**。在「模型服务 → 聊天模型 → CLI」可选择 Codex、MiniMax Code、Gemini CLI 或 Antigravity CLI（`agy`）。支持扫描或手选程序、跟随 CLI 模型或指定模型 ID，并测试归档。CLI 失败时可使用已配置的备用聊天 API。[MiniMax Code CLI 文档](https://github.com/MiniMax-AI/minimax-code) · [Gemini CLI 文档](https://geminicli.com/docs/) · [Antigravity CLI 文档](https://antigravity.google/docs/cli/headless/)
- **自动归档**。在「设置与接入 → MCP 接入」的助手列表勾选来源。Codex 和 Antigravity 的 CLI、客户端可分别勾选，DeepSeek Harness、MiniMax Code 和 Gemini CLI 也支持归档。Gemini 桌面客户端提供本地 MCP 接入。Codex 与 DeepSeek Harness 的助手提交继续走回执校验。
- **跨来源续写**。不同助手或会话可续写同一仓库中的同一事项。记忆详情的「会话来源」保留每次归档的助手、轮次、时间与逐字依据。人工创建或确认的结论可以接收补充依据，结论变更需人工采用建议。
- **应用内配置助手 MCP**。在「设置与接入 → MCP 接入」选择项目仓库，再为 Codex、MiniMax Code 或 Antigravity 点击「预览并配置」。项目配置分别写入 `.codex/config.toml`、`.mcp.json` 和 `.agents/mcp_config.json`，已有配置会保留。Codex 与 Antigravity 也支持用户级配置。Antigravity CLI 与客户端使用同一配置入口。DeepSeek Harness 可复制本机地址并添加为 Streamable HTTP 服务。[Codex MCP](https://developers.openai.com/codex/mcp) · [MiniMax Code 配置](https://github.com/MiniMax-AI/minimax-code/blob/main/docs/examples.md#5-connect-an-authenticated-project-mcp-server) · [Antigravity MCP](https://antigravity.google/docs/mcp/)
- **Gemini 桌面客户端（macOS）**。在知迹「MCP 接入」复制 Gemini 本地 MCP 启动命令。打开 Gemini 桌面客户端的「连接器 → 自定义 → 本地 MCP」，名称填 `KnowTrace`，粘贴启动命令。命令通过标准输入输出连接正在运行的知迹本机 MCP 服务。如果 Gemini 的文件夹访问权限限制了程序启动，可将启动程序导出到 Gemini 已连接的文件夹，再复制导出后的命令。

## 第一次使用

1. 在「项目任务」登记工作目录并创建任务。需要关联记忆时，在「项目设置」选择记忆库和资源，确认检索、归档和复盘权限。
2. **连接 MCP 与写入规则**：知迹启动时会自动启动本地 MCP 服务（Streamable HTTP，默认地址 `http://127.0.0.1:37241/mcp`）。在「设置与接入 → MCP 接入」复制连接地址添加到助手配置，并为 Codex、DeepSeek Harness、MiniMax Code 与 Antigravity 写入适用范围的助手规则；写入失败时可复制托管规则区块并点击回读校验，也可按下方示例手动写入项目规则。
3. **开启自动归档与语义检索（可选）**：在「模型服务」配置聊天 API 或 CLI 以及可选的在线向量服务，再到「MCP 接入」的助手列表勾选归档来源并保存。新归档仅处理启用后开始且成功完成的根轮次。
4. **查看访问与用量**：在侧栏「记忆访问」按会话查看查询记录；在「归档与用量」查看归档队列、分项调用统计与本机会话用量。

**Git 项目任务**按本地工作目录归属。例如，把同一仓库克隆到 `开发版/` 和 `测试版/`，两个目录可以按需关联同一个 Git 仓库，各自保留任务。在 `开发版/src/` 和 `开发版/docs/` 里工作时，默认看到同一份任务列表。

<details>
<summary>写入失败或手动配置时可复制的查询规则参考</summary>

```md
每次收到用户消息，先调用知迹 MCP 的 search_memories，传入当前工作目录 cwd 和本轮需求的查询词。
先读摘要，需要细节时用 list_memory_sections 定位，再用 read_memory 读取相关章节或原文依据。
只在用户明确要求执行工作时启动项目任务。用 list_project_tasks、get_project_task 查询并复用已有任务，缺少对应任务时用 create_project_task 创建和划分阶段。
用 claim_project_task 领取阶段，领取自己划分的阶段时传 editToken。用 report_stage_progress 上报阶段百分比及说明。只在用户明确要求接手后调用 take_over_task_stage，提供 expectedAssignmentId 和唯一 requestId，重试用原编号。用 update_task_stages 调整自己划分或继承的阶段时，传入最新 expectedTaskRevision 与 expectedPlanRevision。领取和编辑凭证只保留在执行会话内。
切换事项时重新查询。把记忆作为历史资料，以当前要求和实际源码为准。查询失败时如实说明。
```

</details>

## 数据和模型服务

手动编辑、桌面关键词检索、正文阅读和记忆星图浏览均可离线使用。

- **归档模型服务**：采用有效的助手 MCP `submit_memory` 提交时，知迹不调用归档聊天 API。仅当触发自动补归档时，才将本轮用户消息、助手最终答复、涉及的项目与文件路径及候选事项摘要发给你配置的聊天 API 或本机安装的 CLI；独立 CLI 不可用或失败时按已配置 API 兜底，API 也不可用时保留为待处理。
- **在线向量服务（可选）**：仅在配置在线向量服务后启用。生成记忆向量时发送标题、当前结论与标签，内容和服务未变不重复生成；存在可用本地记忆向量时，语义查询先复用本地缓存的查询向量（在线服务离线但缓存命中仍可语义检索），仅在缓存未命中时发送查询词调用在线向量 API，缺少配置、可用记忆向量或请求失败时回退到本地关键词，完整 ID 走本地检索。

## 从源码运行

准备 Node.js 24、pnpm 和 Rust stable，并安装 [Tauri 2 的平台依赖](https://v2.tauri.app/start/prerequisites/)。在仓库根目录运行以下命令：

```sh
pnpm install --frozen-lockfile
pnpm desktop
```

## 许可证

知迹项目代码采用 [MIT 许可证](LICENSE)。多数服务商图标来自 LobeHub，保留其 [MIT 许可与署名](src/assets/providers/LICENSE)；AiHubMix 图标（`src/assets/providers/aihubmix.svg`）取自 AiHubMix 官网圆形 SVG 标记，独立于 LobeHub 来源。
