# Codex Switcher v0.5.0 — 跨平台公开测试版

### 新增
- macOS Apple Silicon、Intel 与 Universal 应用包（DMG / ZIP）。
- Windows x64 安装版与便携版。
- macOS 本机应用定位、安全退出与重启，以及钥匙串保护的本地加密存储。
- GitHub Actions 构建、单元测试、架构验证、版本化发布和 SHA-256 校验。

### 安全与隐私
- 移除私人 WebDAV 地址、旧远程同步及自动上传账号功能。
- 保留本机账号库、加密备份、回收站、排序和恢复登录。
- 原始安装包、个人数据、账号凭据以及旧 Git 历史不纳入发布。
- 用户需使用自己的账号登录；首次运行不包含任何预设账号。

### 说明
这是公开测试版。安装包在各自 GitHub Actions 系统上编译并执行单元测试，但实际账号切换仍需在真实设备上进行联调。
Windows 未提供 Authenticode 签名，macOS 为 ad-hoc 签名、未公证。请校验下载文件，不要禁用系统安全保护。
