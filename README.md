# LanPeer

**局域网 · 自由连接** — 面向 Windows 与 Android 的去中心化设备即时通信和文件传输工具，纯局域网，不要求中心服务器。

> 当前为 **0.3.x 开发预览**，尚未完成 Windows / Android 物理设备的全面验收，不应视为成熟的安全通讯产品。

当前开发版 [0.3.7](docs/CHANGELOG-0.3.7.md) 在聊天中显示双端传输进度，保留 [0.3.6](docs/CHANGELOG-0.3.6.md) 的侧栏拖放确认，沿用 [0.3.5](docs/CHANGELOG-0.3.5.md) 的批量发送、任务恢复和历史分页修复。以下版本链接指向以前的发行资产。

## 下载与版本

[GitHub Releases · v0.3.3 预览版](https://github.com/gao-gao-zai/LanPeer/releases/tag/v0.3.3)。下面的旧版下载链接对应各自标注的发行版本。

| 平台 | 下载 | 对应源码及签名 |
| --- | --- | --- |
| Windows x64 | [0.3.3 简体中文安装包](https://github.com/gao-gao-zai/LanPeer/releases/download/v0.3.3/LanPeer-0.3.3-x64-Setup-zh-CN-Signed.exe) | [v0.3.3 / 199bcfe](https://github.com/gao-gao-zai/LanPeer/commit/199bcfee0c4ff2ef0fdfb3e0876925fca4c6fb8e)，Windows 自签名证书；并非 Windows 默认信任的商业证书 |
| Android ARM64 | [0.3.2 正式签名 APK](https://github.com/gao-gao-zai/LanPeer/releases/download/v0.3.3/LanPeer-0.3.2-arm64-release.apk) | [0.3.2 / 22b1c04](https://github.com/gao-gao-zai/LanPeer/commit/22b1c044166c6c8b5d96c13a913417cdbdd6001c)，versionCode 3002，固定 Android 签名 |

Android 安装包并非由 0.3.3 标签直接构建。旧临时调试签名 Android 版本无法直接覆盖安装，请先妥善备份重要数据。两个发行资产均已从 GitHub 下载并完成 SHA-256 一致性校验。签名私钥和密码不随仓库或发行包分发。

## 这份开发源码中的聊天操作

- **多选记录**　点击聊天标题栏的多选图标，或在任意一条的“消息操作”中选“多选”。电脑上也能按住 Ctrl 点击第一条、Shift 点击另一条选连续范围。在多选模式按空格切换焦点行，Ctrl+A 选中已加载的记录，Esc 退出。搜索结果同样可选。
- **批量操作**　转发按原顺序生成独立消息，附件内容与历史记录不一致时会提示失败。复制得到文本和附件名。保存只处理附件，Windows 选择一次目录，重名自动编号，Android 由系统逐项选择保存位置。部分失败时保留失败项供重试。删除需要确认，默认只删本机记录，另行勾选才会删除应用保存的副本。
- **Windows 快捷发送**　把文件、文件夹、图片或单个 HTTP(S) 链接拖到左侧的设备或群聊。高亮后松手，核对接收设备或群成员、内容和数量，点击“确认发送”后才会加入队列。取消、按 Esc 或关闭弹窗都会放弃本次拖放。旧版直发偏好不再生效。当前聊天和草稿保持不变，聊天内容区仍会先预览。
- **拖放范围**　一次最多 32 个路径，目录按 ZIP 归档。拖入的原始位图或 PNG 上限为 16 MiB，较大的图片可从资源管理器拖入图片文件。浏览器只提供图片网址时发送该网址，不主动访问网络下载图片。加入队列后仍需等待对端确认送达。

## 项目概况

开发源码包含真实 Rust/Tokio P2P、互相校验设备指纹的 TLS 1.3、SQLite 历史和离线队列、签名群组名单、分块文件传输、BLAKE3 校验、Tauri + React 响应式 UI。

- [已确认需求、实现状态与验收](docs/REQUIREMENTS.md)
- [协议、数据、安全与限制](docs/ARCHITECTURE.md)
- [本地运行与目标平台验证](docs/BUILD.md)

联网仅用于**开发阶段依赖下载**，程序通信不依赖互联网。没有账号/遥测/云中转。开发版 0.3.7 首次连接：两台设备打开 LanPeer，在附近设备中选择对方，核对两端显示的六位数字并分别确认。无需交换 IP 或长令牌；发现失败、旧版本互联可使用高级配对。只看到附近广播不代表可信；若数字不同或不认识对方，请拒绝。已有可信设备继续使用之前保存的证书。上方 GitHub Release 仍为先前发布版本。

开发预览已接入 Android 普通文档流式读取/另存为（仍待实机验证）；还需要 Android 目录提供器、系统分享、后台接收、系统通知、恢复工具、动态群成员、实机窗口/网络/性能与安全验收。不要把预览当作成熟的安全通讯产品。

历史 UI 设计说明：[0.2 设计与验证](docs/UI-DESIGN.md)。0.3.x 包含后续线描动效及 Windows 附件和窗口交互改进，实际更新见上方发行说明。

## 许可证

LanPeer 自有源码和原创素材采用 [MIT 许可证](LICENSE)。使用、修改和分发时请保留版权声明和许可文本。第三方组件分别遵循各自的授权，详见[第三方许可与归属](THIRD_PARTY_NOTICES.md)。
