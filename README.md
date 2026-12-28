# Codex Switcher

**Windows 与 macOS 的轻量级 Codex 账号切换、额度监控和 WebDAV 同步工具。** 基于 Rust + GPUI，便于管理自己有权使用的多个 ChatGPT/Codex 账号。

[![Build and Release](https://github.com/Cha-Laban/codex-switcher/actions/workflows/release.yml/badge.svg)](https://github.com/Cha-Laban/codex-switcher/actions/workflows/release.yml)
[查看所有版本与下载安装包](https://github.com/Cha-Laban/codex-switcher/releases)

## 功能

- **一键切换账号**：优先使用本机缓存，检查账号与工作区、备份当前身份、原子替换登录文件，并重启官方桌面端。
- **实时额度与订阅信息**：查看各账号额度、重置时间、套餐，支持定时刷新。
- **账号整理**：官方浏览器授权（最长等待 10 分钟）、本机登录捕获、导入导出、备注、排序、回收站。
- **WebDAV 同步**：手动配置自己的服务地址、目录、用户名和密码，可选择手动或自动同步；支持版本冲突处理、远程备份及并发写入校验。
- **本机安全存储**：Windows DPAPI 与 macOS Keychain + AES-256-GCM；支持 Argon2id + AES-256-GCM 加密备份。
- **平台适配**：系统托盘、开机启动、深色模式；Windows 与 Apple Silicon、Intel Mac。

## 下载安装

请选择 Releases 中与你设备匹配的文件：

| 系统 | 架构 | 安装版 | 便携版 |
|---|---|---|---|
| Windows 10/11 | x86_64 | Setup.exe | ZIP |
| macOS 13+ | Apple Silicon (arm64) | DMG | ZIP |
| macOS 13+ | Intel (x86_64) | DMG | ZIP |
| macOS 13+ | Universal | DMG | ZIP |

macOS 13+ 是 Switcher 的安装目标；[官方 ChatGPT 桌面端要求 macOS 14+](https://help.openai.com/en/articles/9275200-downloading-the-chatgpt-macos-app)。[2027 年 1 月 15 日起结束 Intel Mac 官方支持](https://help.openai.com/en/articles/20001756-end-of-intel-mac-support-for-chatgpt-and-codex)，现有安装不计划主动停用，但后续兼容性不保证。新装或联调建议优先 Apple Silicon。

Windows 运行安装包，或解压 ZIP 后启动 `codex-switcher.exe`。macOS 打开 DMG 或解压 ZIP，将应用拖入 Applications。

本项目为独立开发的公开测试版，不是 OpenAI 官方产品。安装包未提供 Windows Authenticode 签名或 Apple notarization；macOS 为 ad-hoc 签名。请核对 Releases 的 `SHA256SUMS.txt`，不要关闭系统安全保护。Windows ARM64 暂不提供原生包；真实设备与账号切换仍需联调。

## 软件自动更新

在「设置 → 软件更新」中手动检查，或开启每次启动时自动检查一次（默认关闭，下次启动生效）。运行期间不定时轮询。已是最新版时，1 分钟内重复点击复用本次运行的检查结果。检查失败可立即重试。

优先读取本仓库 GitHub Releases 的 Atom 订阅，发现新版后读取对应发行附件 `update.json`。订阅不可用或旧版缺少附件时，再查询 GitHub 公开 Releases API。无需 GitHub 令牌，不上传账号、登录信息或 WebDAV 配置。

点击「下载更新」可看到实际字节数和百分比；下载后同时验证 GitHub 提供的 SHA256 摘要及 Release 校验清单。失败可从设置重试。通过校验后点击「安装并重启」，仅在账号任务完成后替换应用文件，保留账号库及设置。更新程序备份当前应用，替换失败尝试回滚；没有安装目录写权限、系统拦截或无法重启时，可手动下载安装包。Mac 从 DMG 拖入 Applications 后再运行，Windows 使用原始程序文件名。不会后台强制重启、降低版本或修改系统安全设置。

注意：SHA256 校验用于完整性验证，依赖 GitHub HTTPS 及项目发布权限，并非独立的发布者数字签名。当前预览版仍未商业签名/公证。请仅使用本项目官方仓库的下载文件。

## 快速上手

1. 安装并运行一次官方 ChatGPT/Codex 桌面端，确认 Codex 使用文件登录存储（`~/.codex/auth.json`）。
2. 点击「导入账号」，可使用官方浏览器授权、捕获当前登录、导入 `auth.json` 或已有工具的备份。
3. 查看额度，保存正在运行的任务后选择账号切换。如需回退，在设置中点击「恢复登录」。

切换前仅在访问令牌有效期未知、剩余不超过两分钟或上次认证已失效时在线核验。其余情况先核对本地身份，重启后核对登录文件。若另一台设备刚更新凭据，可先手动同步。服务端撤销登录可能要到下一次在线请求时才会发现。

切换后，已开启的自动同步和额度查询按间隔在后台执行，账号库有变更时也会安排同步。正在执行的请求会先完成，以避免并发写入登录文件。账号详情记录本机上次成功切换的耗时，不含排队和后台同步时间。
4. 多设备同步请按下方步骤配置自己的 WebDAV。

### WebDAV 同步

默认服务地址、用户名及密码均为空；自动同步默认关闭，不会自动连接任何服务器。

1. 进入「设置 → WebDAV 同步」，填写自己的 WebDAV 地址、用户名、密码及专用远程目录。
2. 点击「测试连接」，确认读写权限后保存。使用自己的私有 HTTPS 服务，勿使用公共共享文件夹。
3. 点击同步按钮手动同步，或按需要开启自动同步。
4. 另一设备配置相同服务与独立账号库目录。首次同步及冲突时请仔细确认账号和版本。

**安全提醒：** WebDAV 上的账号库与远程备份为包含完整登录凭据的 JSON。仅连接你自己控制的服务器，限制访问权限，不要分享远程目录或账号文件。使用 HTTPS 保护传输；HTTP 会明文传输密码与账号数据。远程备份保留最近十份，切换或同步前请先保存工作。建议手动导出加密备份作为第二份本机副本。

## 数据与隐私

- Windows：`%LOCALAPPDATA%\CodexSwitcher`
- macOS：`~/Library/Application Support/CodexSwitcher`
- 本机账号库加密保存；WebDAV 可选，服务地址由用户自行设置。
- 不内置账号、私人地址、遥测或第三方远程更新服务。仅在明确配置同步后与 WebDAV 通信。
- 明文 JSON 导入导出含登录令牌，请勿上传 GitHub 或发给第三方；跨设备迁移优先建议使用加密备份。
- 额度和订阅信息通过官方 Codex 服务及 ChatGPT 域名获取，接口变化时部分信息可能无法展示。
- 工具会在切换前退出官方桌面客户端，其他共享同一身份文件的应用可能在重新读取时改变登录身份；请勿同时使用多种账号管理工具刷新相同账号。

## 开发与构建

Rust stable。Windows 需要 MSVC C++、Windows SDK 及 NSIS；macOS 需要 Xcode Command Line Tools。

```text
cargo test --locked --release
cargo build --locked --release
```

Windows: `cargo build --locked --release --target x86_64-pc-windows-msvc`，再运行 `makensis installer.nsi`。
macOS: 使用相应架构构建，运行 `bash scripts/package-macos.sh target/release/codex-switcher arm64 1.1.2 dist`（Intel 选择 x86_64）。

GitHub Actions 在原生 Windows x64 / Intel Mac 上运行单元测试，由 Intel Mac 交叉编译 Apple Silicon、构建 Universal，并验证包的架构、签名及完整性。Apple Silicon 测试程序也会在交叉编译阶段编译；原生 ARM 执行测试由独立的 [Apple Silicon Native Tests](https://github.com/Cha-Laban/codex-switcher/actions/workflows/native-arm.yml) 工作流验证。预览版不等待 ARM 主机排队，因此请以原生测试工作流结果为准，不将交叉编译当作设备实测。

## 参考

- [xw-yin/ai-switcher](https://github.com/xw-yin/ai-switcher)：macOS 切换功能参考；本项目独立编写适配实现。
- [OpenAI Codex](https://github.com/openai/codex)：官方 CLI 和 App Server。
- [CC Switch](https://github.com/farion1231/cc-switch)：账号迁移格式参考。

若报告问题，请勿上传真实账号、登录文件、令牌、WebDAV 地址及密码。
