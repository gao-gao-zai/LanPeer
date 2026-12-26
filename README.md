# LanPeer

**局域网 · 自由连接** — 面向 Windows 与 Android 的去中心化设备即时通信和文件传输工具，纯局域网，不要求中心服务器。

当前为 **0.1.1 开发预览源码**，不是正式发布版。开发分支包含真实 Rust/Tokio P2P、互相校验设备指纹的 TLS 1.3、SQLite 历史和离线队列、签名群组名单、分块文件传输、BLAKE3 校验、Tauri + React 响应式 UI。

- [已确认需求、实现状态与验收](docs/REQUIREMENTS.md)
- [协议、数据、安全与限制](docs/ARCHITECTURE.md)
- [本地运行与目标平台验证](docs/BUILD.md)

联网仅用于**开发阶段依赖下载**，程序通信不依赖互联网。没有账号/遥测/云中转。首次连接需要双方在可信渠道交换配对码和完整证书指纹；只看到附近广播不代表可信。

开发预览已接入 Android 普通文档流式读取/另存为（仍待实机验证）；还需要 Android 目录提供器、系统分享、后台接收、系统通知、恢复工具、动态群成员、实机窗口/网络/性能与安全验收。不要把预览当作成熟的安全通讯产品。

UI redesign notes: [0.2 design and verification](docs/UI-DESIGN.md).
