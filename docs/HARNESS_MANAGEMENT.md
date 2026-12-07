# Harness 管理

侧栏「客户端」分组中的 **Harness 管理** 集中展示 ModelDeck 支持的 10 个客户端。它独立于模型连接配置，也会展示在侧栏中隐藏的客户端。

## 使用

1. 打开管理页，查看本机安装状态、版本和安装位置。可按名称搜索，或筛选「已安装」「可更新」。
2. 点击「检查更新」刷新本机检测并读取官方版本源。网络失败显示为检查失败；没有独立版本接口的客户端由原生更新器检查，界面不会将未知状态标成最新版。
3. 尚未安装的 CLI 可点击「下载安装」；支持自动更新的已有安装可点击「更新」。「安装详情」显示安装来源和执行命令。
4. 展开「详情与执行日志」查看任务输出。切换页面后任务继续执行，再次进入可以查看结果。任务在当前 ModelDeck 进程中保存，退出应用不会恢复任务记录。
5. 桌面版点击「官方下载」打开官方发布页，通过安装包或应用内更新器完成安装、升级后，点击「检查更新」重新检测。
6. 点击客户端右侧的连接设置按钮，进入原有端点与模型选择页。安装后仍需完成客户端自身的首次运行、登录等设置。

## 安装与更新来源

| Harness | 新安装 | 已安装时的更新 |
| --- | --- | --- |
| Codex CLI | 官方 npm 包 `@openai/codex` | 识别到的 npm 原前缀 / Homebrew；自定义发行版使用原安装渠道 |
| Claude Code | 官方原生安装脚本 | 原生 `update`、npm 原前缀或 Homebrew |
| Claude Desktop | 官方下载页 | 应用内更新器或官方安装包 |
| Antigravity CLI | 官方安装脚本 | 原生 `update` 或 Homebrew |
| Cursor CLI | 官方安装脚本 | 标准版原生 `update`；本地版使用原独立发行渠道 |
| Cursor GUI | 官方下载页 | 应用内更新器或官方安装包 |
| Grok | 官方安装脚本 | 原生 `update` 或识别到的 npm 安装 |
| Muse Code | 官方安装脚本 | 官方安装器更新标准用户目录中的安装 |
| OpenCode | 官方安装脚本 | 原生 `upgrade`、npm 原前缀或 Homebrew |
| Hermes | 官方非交互安装脚本 | 原生 `update` |

npm 操作需要已安装 Node.js 和 npm；具体版本要求由上游包校验。桌面应用版本从 macOS 应用包读取。

版本源包括 npm 的 `latest` 发布元数据与 Hermes 的 GitHub release。原生更新器仍遵循该安装自身的发布通道。较新的本地版本不会因版本比较而被标为需要降级。

Cursor 的模型连接适配器有版本兼容要求。更新标准 CLI 后可能需要新的 ModelDeck 适配器，并重新应用连接。本地 `cursor-agent-local` 不会被替换为标准云端 CLI。

## 运行行为

- 后端仅接受受支持的客户端 ID 与安装／更新动作，下载地址、npm 包名、更新参数由内置目录决定。
- 更新尽量锚定当前安装；无法确认来源的自定义安装提供官方指引，不自动创建另一份全局安装。
- 显式配置但已丢失的可执行文件会提示先修正连接路径，不静默切换到其他安装。
- 管理页与受管 CLI 启动器共用路径检测，支持常见用户目录、Homebrew、nvm 和 fnm 目录；排除 ModelDeck 自己的启动脚本，避免递归启动。
- 安装脚本通过 HTTPS 完整下载到临时文件后再执行。下载和执行失败都会终止当前操作。Hermes 安装使用 `--non-interactive`；Antigravity 使用 `--skip-aliases`。
- 同一时间执行一个安装／更新任务。任务超时为 15 分钟；超时终止子进程组。界面保留最近 32 KiB 输出，避免长日志阻塞界面。
- 下载和任务进程使用 ModelDeck 已配置的网络代理。
- 命令返回成功后重新探测版本。无法运行、版本无法验证、版本未变化分别显示，不将退出码 0 直接当作升级成功。
- ModelDeck 的模型资源、凭据和连接配置不由此模块重写；上游安装器可能按官方行为维护自身运行环境。

## 官方参考

安装方式核对于 2026-10-15：

- [Codex CLI](https://developers.openai.com/codex/cli)
- [Claude Code 安装与更新](https://code.claude.com/docs/en/setup)、[Claude Desktop](https://claude.ai/download)
- [Antigravity CLI](https://antigravity.google/docs/cli/install/)
- [Cursor CLI](https://cursor.com/docs/cli/installation)、[Cursor GUI](https://cursor.com/downloads)
- [Grok](https://docs.x.ai/build/overview)
- [Muse Code](https://dev.meta.ai/docs/muse-code)
- [OpenCode](https://opencode.ai/docs/)
- [Hermes 安装](https://hermes-agent.nousresearch.com/docs/getting-started/installation)、[更新](https://hermes-agent.nousresearch.com/docs/getting-started/updating)
