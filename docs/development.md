# 开发指南

## 环境要求

- **Node.js 24**（CI 基线）
- **pnpm 10.24.0**（`packageManager` 字段锁定，建议 `corepack enable`）
- **Rust stable**（无 `rust-toolchain.toml`，用工具链默认 stable；edition 2021）
- Tauri 2 系统依赖：Windows 需 WebView2（Win10/11 自带）；macOS 需 Xcode Command Line Tools
- 本机已安装 **git**（应用直接调用用户 git 二进制）

## 常用命令

```powershell
pnpm -C app install          # 安装依赖
pnpm -C app tauri dev        # 开发模式（自动起 vite + Tauri 窗口，devUrl localhost:1420）
pnpm -C app tauri build      # 打包当前平台安装器（Windows NSIS / macOS dmg+app）

pnpm -C app dev              # 仅前端 vite dev server
pnpm -C app build            # 前端构建（tsc && vite build）
pnpm -C app test             # 前端单测（node --test tests/*.test.mjs）
pnpm -C app lint             # Biome 检查整个仓库
pnpm -C app lint:fix         # Biome 自动修复
```

Rust 侧：

```powershell
cargo check --manifest-path app/src-tauri/Cargo.toml
cargo test  --manifest-path app/src-tauri/Cargo.toml --lib
```

## 仓库结构

```
app/src/            React 渲染层（组件、zustand store、invoke 封装）
app/src-tauri/      Rust 主进程（git/GitHub API/fs/Agent 集成）
app/tests/          前端单测（node --test）
.github/scripts/    发版脚本（bump-version、gen-latest-json、prepare-release，均带测试）
.github/workflows/  ci.yml / release.yml
docs/               技术文档与 GitHub Pages 站点
方案-GitHub项目管理应用.md   产品/技术方案（定位、竞品、需求）
```

## 测试

- 前端：`app/tests/*.test.mjs` 直接 import TS 源，覆盖 `navigation.ts` 纯函数和 `updates.ts` 更新状态机；
- 发版脚本：`.github/scripts/*.test.mjs`；
- Rust：`cargo test --lib`（含 workflow metadata parser、agents 模块）；
- Agent 集成的真实 GUI 验收（默认不跑，需本机装好 Codex/Kimi Code）：

```powershell
$env:GITGROVE_AGENT_TARGET = 'C:\existing-project'
$env:GITGROVE_AGENT_TOOL = 'codex'   # 或 kimi
cargo test --manifest-path app/src-tauri/Cargo.toml --lib agents::tests::desktop_open -- --ignored --exact --nocapture
```

更多边界说明见 [open-in-agents.md](open-in-agents.md#可重复验收)。

## CI / CD

**ci.yml**（PR 与 master push，windows-latest）：pnpm 安装 → Biome lint → 前端 build → 发版脚本测试 → 前端单测 → `cargo check` → `cargo test --lib`；另有 macos-latest 的 `check-macos` 运行 `cargo check` 与 `agents::desktop_tests`，覆盖跨平台编译和 macOS 桌面入口的参数、安装检测与失败处理。

**release.yml**（一键发版）：只有手动 `workflow_dispatch`（patch/minor/major/none）一个触发器，`workflow_run` 与 `issues: [closed]` 都已删除。流程为 prepare（bump 版本 + 自动合并版本 PR；master HEAD 已有绿 CI 时走快速通道，命中分支保护的 405 拒绝则回退等待该 PR 的 CI）→ version（校验提交与 CI）→ build（Windows + macOS 矩阵打包）→ publish（生成 updater manifest `latest.json`、创建并发布 GitHub Release）。两个 workflow 的 Rust job 都挂 `Swatinem/rust-cache@v2`，但 `gitgrove-CI-*` 与 `gitgrove-Release-*` 是互不相通的缓存命名空间，首次发版仍是冷缓存。详细操作、提速说明与发版时长基准见 [.github/RELEASING.md](../.github/RELEASING.md)。

应用使用 `tauri-plugin-updater` 从 `releases/latest/download/latest.json` 检查更新。「设置 → 关于」和更新提示共用同一任务。清单检查超时 15 秒，每次安装包下载请求超时 360 秒。临时网络故障、HTTP 408、429 或 5xx 最多自动重试 3 次，默认等待 2、4、8 秒。如服务器指定更长的等待秒数，会尊重该值，超过 360 秒时提示稍后手动重试。

Rust 命令 `install_update` 从当前窗口的更新句柄取得下载地址和签名，将未完成的文件保存在应用缓存目录的 `updates` 子目录。重试或重启后再次点击更新时，只有版本、地址和签名一致才从原偏移继续。服务器不支持续传时重新下载。完整包通过内置公钥验证后，才把同一份字节交给 Tauri 安装。缓存读写、签名和安装失败不会自动重试。

常规 `cargo test --lib` 使用回环 HTTP 服务模拟断流、限流和异常响应。需要验证真实发布链路时，在仓库根目录运行 `cargo test --locked --manifest-path app/src-tauri/Cargo.toml --lib updater::tests::live_release_resumes_and_verifies -- --ignored --nocapture`。它从 GitHub 获取已发布的包，在临时目录中模拟中断并验签，不启动安装程序。

## 提交约定

- commit/PR 标题用 conventional commits（`feat:` / `fix:` / `chore:` / `ci:` / `test:`）；
- master 受分支保护，改动一律走 PR，CI 绿了才合并；
- Windows 下新增子进程调用必须 `CREATE_NO_WINDOW`，禁止弹窗打断用户。
