# Codex Switcher

轻量级 Codex 账号切换与额度监控工具，基于 Rust + GPUI。面向 Windows 和 macOS 的本地账号管理；仅用于你本人有权使用的 ChatGPT/Codex 账号。

[![Build and Release](https://github.com/Cha-Laban/codex-switcher/actions/workflows/release.yml/badge.svg)](https://github.com/Cha-Laban/codex-switcher/actions/workflows/release.yml)
[GitHub Releases 下载](https://github.com/Cha-Laban/codex-switcher/releases)

## 下载与安装

| 平台 | 推荐格式 | 版本 |
| --- | --- | --- |
| Windows 10/11 x64 | Setup .exe / 便携 .zip | x86_64 |
| macOS 13+ Apple Silicon | .dmg / .zip | arm64 |
| macOS 13+ Intel | .dmg / .zip | x86_64 |
| macOS 13+ 通用 | .dmg / .zip | Universal |

所有安装包以 Releases 中实际生成的文件为准；Windows ARM64 未提供原生版本。首个跨平台公开版本是测试版，尚未完成真实账号、所有系统版本及硬件的端到端联调。Windows 安装包未提供 Authenticode 签名；macOS 构建使用 ad-hoc 签名，未进行 Apple notarization。请核对同版本的 `SHA256SUMS.txt`。不要关闭系统安全保护。

Windows 运行安装包或解压 ZIP 后启动 `codex-switcher.exe`。macOS 打开 DMG 后将 Codex Switcher.app 拖入 Applications；ZIP 解压后也请移入 Applications。安装、启动前请先保存官方客户端工作。

## 功能

- 浏览器官方授权、捕获当前登录、导入已有授权文件。
- 额度查询、刷新频率、账号备注、排序、回收站、系统托盘。
- 一键切换时核验本地登录、关闭官方桌面端、备份并原子替换登录文件、重启客户端。
- Windows 本地数据使用 DPAPI；macOS 使用登录钥匙串保存随机密钥，对本地账号库 AES-256-GCM 加密。
- 加密备份通过 Argon2id + AES-256-GCM；支持手动迁移，默认不向其他服务发送账号数据。
- 兼容原有 Codex auth.json、CC Switch、Cockpit Tools、ai-switcher 等导入格式。登录令牌可能轮换，不建议同时运行多个管理工具。

## 使用流程

1. 安装官方 ChatGPT/Codex 桌面端并启动一次，确保其使用文件登录存储（`~/.codex/auth.json`）。Windows 通过官方 Codex 应用包和本地 app-server；macOS 从 Applications 下包含 Codex CLI 的官方 ChatGPT/Codex 应用定位。
2. 点击「导入账号」选择浏览器授权、捕获当前或导入备份。仅导入自己有权使用的账号。
3. 查看额度，确认目标账号；保存正在进行的任务，再切换。工具会退出官方桌面端。若检测到多个 macOS 实例或无法正常退出，会停止写入登录文件。
4. 回退使用「设置 → 恢复登录」。切换会影响使用同一登录文件的其他客户端，下次运行时其登录可能随之变化。
5. 跨电脑迁移时，推荐加密备份，不要传输明文令牌文件。

## 隐私

公开版本移除旧版的 WebDAV/NAS 同步、默认服务地址及账号配置。升级时旧远程配置字段不再加载或保存；过去已经上传到其他服务的文件不受本程序控制，请在自己的服务上单独检查并清理。原有 Windows 本地账号库读取方式保留。

本地数据目录：Windows `%LOCALAPPDATA%\CodexSwitcher`；macOS `~/Library/Application Support/CodexSwitcher`。请勿把 `local.dat`、`auth.json`、导出文件、Keychain 密钥或运行日志上传 GitHub。明文 JSON 导出包括可用于登录的身份凭据，只有确有迁移需求时才导出。不要将它们发送给他人。官方客户端自身的 auth.json、明确导出的明文文件不由本工具加密。

额度/订阅信息仅与官方 Codex 服务及 ChatGPT 官方域名通信；不提供远程账号库、遥测或第三方自动更新服务。订阅状态接口变化可能导致有效期无法显示。

## 本地构建

Rust stable，Windows 需 MSVC C++、Windows SDK 和 NSIS；macOS 需 Xcode Command Line Tools。

```text
cargo test --locked --release
cargo build --locked --release
```

Windows 安装包：先用 `cargo build --locked --release --target x86_64-pc-windows-msvc` 构建，再运行 `makensis installer.nsi`。
macOS: 在对应架构执行构建，再用 `bash scripts/package-macos.sh target/release/codex-switcher arm64 0.5.0 dist` （Intel 使用 x86_64）。

版本发布由 GitHub Actions 构建、执行单元测试，再打包 Windows 与三个 macOS 架构，生成校验清单，并创建 GitHub Release。检查通过之前不会发布安装包。发布时同步更新 Cargo.toml、Cargo.lock、安装器版本和更新日志。

## 参考及归属

- [xw-yin/ai-switcher](https://github.com/xw-yin/ai-switcher)：macOS 应用定位及切换功能的参考；本项目的 macOS 实现独立编写，没有直接复制该仓库源码或素材。
- [Codex](https://github.com/openai/codex)：官方 CLI 和 App Server。
- [CC Switch](https://github.com/farion1231/cc-switch)：账号迁移格式参考。

本项目不是 OpenAI 官方产品。使用受服务条款约束。请对安全问题进行负责任的报告；勿在公开 Issues 中附带真实账号信息、令牌、登录文件或私密配置。
