# Codex Switcher v1.0.1

本次更新重点是 macOS 菜单栏体验，并同步提供 Windows x64 与 macOS 的全部安装包。

## 更新内容
- macOS 以菜单栏应用运行，使用支持系统深浅色的单色模板图标。
- 菜单栏显示当前账号的 5 小时及每周剩余额度，切换账号时更新；无有效额度时显示不可用。
- 菜单栏支持打开主窗口与退出；关闭或最小化窗口时可保持后台运行。
- 退出时请求取消正在进行的授权或切换任务，避免直接中断操作。
- 保留现有账号管理、加密本机存储、加密导出及自定义 WebDAV 同步功能；默认不连接任何服务器。WebDAV 远程账号库及备份含明文登录凭据，请仅使用私有 HTTPS 服务。

## 下载与验证
- Windows x64：EXE 安装版、ZIP 便携版。
- macOS：Apple Silicon、Intel、Universal 的 DMG 与 ZIP。
- 发布流程包含 Windows x64、Intel Mac 单元测试和 Apple Silicon 交叉编译验证（含测试程序编译）。Apple Silicon 原生执行测试另见 [独立工作流](https://github.com/Cha-Laban/codex-switcher/actions/workflows/native-arm.yml)，不等同于实际账号联调。

注意：OpenAI 将于 2027 年 1 月 15 日结束 Intel Mac 官方支持；现有安装不计划主动停用，未来兼容性不保证。[官方说明](https://help.openai.com/en/articles/20001756-end-of-intel-mac-support-for-chatgpt-and-codex)。新版官方桌面端要求 macOS 14+。

本版本为公开预览；Windows 未提供 Authenticode 签名，macOS 为 ad-hoc 签名且未公证。真实设备与账号切换仍需联调，请下载后核对 SHA-256。
