# Codex Switcher v1.0.0

首个公开测试版，让 Windows 和 macOS 用户在一个工具中管理自己的 Codex 账号。

- Windows x64 安装程序和便携 ZIP。
- macOS Apple Silicon、Intel 与 Universal DMG 和 ZIP。
- 浏览器授权、本机登录捕获、一键切换及恢复。
- 多账号额度、订阅信息、自动刷新、备注、排序和回收站。
- 自定义 WebDAV 服务，支持手动/自动同步、冲突处理及远程备份；默认不连接。
- 本机加密存储、加密备份及系统托盘。

构建验证：Windows x64 与 Intel Mac 原生单元测试；Apple Silicon 通过 Intel Mac 交叉编译（包括测试程序编译），并验证 Apple Silicon 与 Universal 包的二进制架构和完整性。原生 Apple Silicon 的执行测试由独立 [Apple Silicon Native Tests](https://github.com/Cha-Laban/codex-switcher/actions/workflows/native-arm.yml) 工作流验证，预览版不保证该测试已经完成。

请查看 README 中的安装及隐私说明。各平台真实账号操作尚需设备联调；Windows 未提供 Authenticode 签名，macOS 为 ad-hoc 签名且未公证。下载后请核对 SHA-256。
