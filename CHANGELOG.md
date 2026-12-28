# Codex Switcher v1.1.0

- 设置新增「软件更新」：显示当前版本、发现新版本、实际下载字节数/进度条及更新说明。
- 可选启动后自动检查 GitHub Releases（默认关闭）；支持取消下载、校验、失败重试。
- SHA256 双重校验（GitHub 发行资产摘要和校验清单），拒绝不匹配的文件或低版本。
- 下载完成并确认后关闭 Switcher，备份应用文件、替换并自动重启；保留账号库、设置及 WebDAV 配置。安装失败提供提示及回滚路径。
- 保留 macOS 菜单栏及 Windows 原生功能。

Windows x64 和 macOS arm64、Intel、Universal 安装版及 ZIP。此版本为公开预览；真实设备更新和账号切换需联调；Apple Silicon 原生测试以独立工作流为准。Windows 未商业签名、Mac 未公证，SHA256 并非独立发布者签名。建议使用 Apple Silicon；Intel Mac 官方 ChatGPT/Codex 支持将于 2027 年 1 月 15 日结束。
