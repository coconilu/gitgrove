<p align="center">
	<img src="docs/assets/icon.png" width="96" alt="GitGrove logo" />
</p>

<h1 align="center">GitGrove</h1>

<p align="center">
	以「项目 ↔ worktree ↔ issue/PR」关系为主轴的 GitHub 桌面客户端。<br/>
	A GitHub desktop client built around the project ↔ worktree ↔ issue/PR workflow.
</p>

<p align="center">
	<a href="https://github.com/coconilu/gitgrove/releases/latest"><img src="https://img.shields.io/github/v/release/coconilu/gitgrove?label=release" alt="Release" /></a>
	<a href="https://github.com/coconilu/gitgrove/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/coconilu/gitgrove/ci.yml?branch=master&label=CI" alt="CI" /></a>
	<img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-blue" alt="Platform" />
	<img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20React%2019-orange" alt="Stack" />
	<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="License" /></a>
</p>

---

GitHub Desktop 把 worktree 当配角、不管 Actions；Orca 的 worktree 最强但定位是 AI agent 编排器，「GitHub 账号 → 我的仓库 → clone → worktree → issue/PR → CI」这条链路在一个应用里闭环的，目前还没有人做。GitGrove 就是来做这件事的。

![GitGrove 实拍演示：Issues / PRs / Actions / 工作树 / My GitHub 巡览](docs/assets/demo.gif)

![当前工作树概览（示例数据）](docs/assets/worktree-overview.png)

## 功能特性

- **My GitHub 面板** — 列出你的全部仓库（含私有），按最近活动排序，一键 clone 到约定目录并自动注册为项目
- **工作树概览** — 点击文件或提交就地查看[逐行差异](docs/assets/worktree-diff.png)，点击近 14 天的活动柱筛选当天提交。分支最近一次 Actions 运行和主工作区状态分开展示，README 标明来源分支
- **工作树管理** — 从侧栏或顶栏切换，可在编辑器、终端和 Agent 中打开。默认仅从应用移除项目。主目录回收前会检查关联工作树和未提交改动，再列出回收范围
- **从 issue/PR 一键开 worktree** — 自动建分支并持久化关联；已有 worktree 时直接跳转，是最顺滑的一条链路
- **Issues / Pull Requests** — 表格视图（label、assignee、checks、review 状态）+ 详情，PR 可直接开 worktree 做本地 review
- **Actions 面板** — workflow 列表、run 历史、查看日志、手动 dispatch、rerun/cancel，不用开网页就能管 CI
- **文件面板** — 搜索文件名或相对路径，在全部文件和改动清单之间切换。单击预览，双击交给编辑器打开
- **[全局任务看板](docs/assets/task-board.png)** — 从右上角打开占窗口宽度 60% 的抽屉，可跨仓库搜索、筛选与编辑任务。单仓后台同步，多仓通过「同步 N 个仓库」按需拉取。关联 GitHub Issue 的卡片进入最后一列时关闭 Issue，离开时重开，操作前显示受影响的编号
- **Open in Agent** — 一键把项目/worktree 在 Codex 或 Kimi Code 中打开（[细节与安全边界](docs/open-in-agents.md)）
- **自动更新** — 应用内检查、下载并安装新版本。下载中断时自动重试，支持重启后断点续传。可在「设置 → 关于」查看进度和失败原因

| My GitHub 与一键 clone | Issues 表格与「开 worktree」 | Actions 面板 |
| --- | --- | --- |
| ![My GitHub](docs/assets/proto-github.png) | ![Issues](docs/assets/proto-issues.png) | ![Actions](docs/assets/proto-actions.png) |

## 下载安装

从 [Releases](https://github.com/coconilu/gitgrove/releases/latest) 下载最新版本：

- **Windows**：NSIS 安装器（`.exe`）
- **macOS**：`.dmg` / `.app`

安装后通过 GitHub PAT 登录（需 `repo` + `workflow` scope）；如果本机 `gh` CLI 已登录，会自动复用其 token。token 只存系统 keychain，永不进入前端 JS 上下文。

## 技术栈

- **Tauri 2**（Rust 主进程）+ **React 19** + Tailwind 4 + zustand
- git 操作直接调用用户本机的 git 二进制；GitHub API 用 GraphQL 聚合列表 + REST 做 mutation
- 更多见 [架构文档](docs/architecture.md)

## 开发与构建

```powershell
pnpm -C app install
pnpm -C app tauri dev      # 开发模式（需要 Rust toolchain）
pnpm -C app tauri build    # 打包
```

完整的开发环境、测试与发布流程见 [开发指南](docs/development.md)。

## 文档

- [产品/技术方案](方案-GitHub项目管理应用.md) — 定位、竞品分析、完整需求
- [架构文档](docs/architecture.md) — 进程划分、数据模型、认证与安全
- [开发指南](docs/development.md) — 环境、命令、测试、CI/CD
- [在 Codex / Kimi Code 中打开](docs/open-in-agents.md) — Agent 集成与凭证边界
- [发布流程](.github/RELEASING.md) — 一键发版与自动更新

## License

[MIT](LICENSE)

## 反馈

有建议或 bug 欢迎到 [Issues](https://github.com/coconilu/gitgrove/issues) 提出；推广与反馈汇总见置顶 issue。
