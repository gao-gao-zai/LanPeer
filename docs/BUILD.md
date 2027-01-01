# Build and acceptance

## Core (Linux, macOS, Windows Rust stable)
```sh
cargo test --locked -p lanpeer-core
```
The tests start actual independent loopback listeners and TLS clients, use separate device certificates and SQLite data directories, and cover fresh six-digit mutual confirmation, rejection/expiry, erroneous identities, legacy reciprocal trust, offline retry/restart, creator-offline group delivery, file approval/offset resumption/byte equality, folder, pasted file, backup and trust revocation. A file-resumption test seeds a known valid durable prefix to exercise the real offset negotiation; this is not a measured real-device network-loss test.

## UI
```sh
cd app
npm ci
npm run build
npm run dev
```
Opening the Vite site in a browser displays a clearly labelled **UI preview**. Networking, stored messages and files require the native Tauri process. The frontend production build does not prove the native binary has built.

### Chat selection and targeted drop regression

After building the production frontend, run `python scripts/chat-actions-regression.py` from the repository root with Playwright and Chromium installed. Set `CHROMIUM_PATH` for a local Chromium executable. All fixture devices, message IDs and file paths are synthetic. The tests cover desktop and mobile selection, partial failure, confirmation and target identity across navigation at device scale factor 2. The native forwarding test runs as part of `cargo test --locked -p lanpeer-core`.

For native acceptance, use test devices with disposable files. Drag a mixed Explorer selection, browser address, page hyperlink and image onto a private chat and a group at 100% and 150% display scaling. Check the drop highlight, exactly one enqueue per item, and an unchanged draft. Repeat over empty space, a dialog, an untrusted peer and the active chat preview. With and without a legacy direct-send preference, release over the sidebar and verify that nothing is queued. Cancel by button, Escape and Close. Check a second drop while the dialog is open, rapid double confirmation, changed group membership and revoked trust before approval. Confirm only the originally displayed batch once. In Android, save two attachments and cancel the second system picker. Only the unfinished selection should remain.

## Windows 10/11 native
Install Rust stable, Visual Studio Build Tools with C++ desktop workload + Windows SDK, Node 22+, WebView2, then:
```sh
cd app
npm ci
npm run tauri dev
npm run tauri build -- --bundles nsis
```
CI exports unsigned executable and NSIS resources. The owner’s existing self-signed Windows Authenticode certificate is used only outside CI when preparing signed test packages; it is not CA-trusted, and Windows may warn. Never commit private signing material. Default local TCP 45455, UDP 45454, mDNS UDP 5353. Allow only trusted private profiles in Windows firewall. Do not automatically open router ports. Native startup uses the local application data folder; do not delete it to change identities. Tray menu is explicit; full tray/background and OS-level notifications require platform acceptance.

## Android native development
Install JDK 17, Android SDK/NDK and Rust Android targets, export ANDROID_HOME/NDK_HOME:
```sh
cd app
npm ci
npm run tauri android init -- --ci
cd .. && python scripts/android-manifest.py && cd app
npm run tauri android build -- --debug --apk --target aarch64 --ci
```
For a development build, check generated manifest includes INTERNET and network-state permissions. The native Android adapter queries the user-selected URI for its original display name and streams the detached ContentResolver descriptor directly in Rust. Android imports always retain a private copy; ordinary document save-as streams to the system-selected destination. Folder tree URIs, Android backup export and system share still require native adaptation. Actual picker/provider permissions need real-device acceptance. Android background service is not implemented; network delivery cannot be guaranteed with process suspended. For distribution candidates, CI builds the unsigned release APK (omit --debug), verifies package ID/versionCode/target/ABI/non-debuggable status, and exports it for offline signing using the owner’s existing fixed Android release key. Do not put signing keys/passwords into the repo or CI. Debug builds can have a different certificate and cannot overwrite a release install. The foreground multicast lock uses the existing normal permission and is released when the Android Activity stops. The approved logo SVG is preserved, and the Android build generates and installs density-specific adaptive, round, monochrome and legacy launcher resources.

## Manual two-device acceptance checklist
1. No Internet route; keep shared Wi-Fi. Launch both apps, select the other device in nearby discovery and compare all six digits displayed on both screens, then explicitly confirm on each. Verify one-sided confirmation, rejection and unexpected requests do not confer trust, and restart both apps to verify saved trust persists. If discovery is unavailable, try the advanced numeric IP option; use the legacy full-fingerprint/token exchange only with old versions.
2. Send text in both directions; close/relaunch recipient and check local history/search remains; send with peer offline then observe automatic acknowledgement only once reachable.
3. Pair three devices with each other. Create group, close creator. Other two send; return creator and verify its offline copy. Verify per-recipient status.
4. Send a large file, interrupt network, resume; compare BLAKE3, then delete the original and verify retained local copy if enabled. Test trusted auto-receive on/off, pause/cancel, disk safety.
5. Drag file/clipboard/drop on desktop; open images/videos/attachment and save new path, ensure existing destination is not overwritten. Exercise long scrolling, themes, title bar, and screen resize.
6. Revocation: existing messages remain readable; new authenticated data is rejected until reciprocal trust is re-established.
7. Export backup on isolated data, verify manifest and attachment copies. **Restore not yet provided.**
8. Test real Windows and Android separately. Validate background/lockscreen restrictions before advertising notifications or always-on delivery.

Cloud environment for initial work lacked GTK/WebKit dev libraries, Windows toolchain, Android SDK/NDK, and physical devices. Core and browser bundle are locally testable; native builds and manual device acceptance are separate.


### Android target SDK compatibility (0.3.1)
Tauri 2.13 currently generates targetSdk 37 by default. The 0.3.1 Android
prototype deliberately targets 36 (compile SDK unchanged), because Android 17
enforces the new local-network runtime permission for target 37 and this app's
persistent raw UDP/mDNS and TCP protocol needs a complete permission request,
denial/revocation/recovery UX before targeting 37. The official legacy target
compatibility path uses INTERNET and does not declare/request ACCESS_LOCAL_NETWORK.
`scripts/android-manifest.py` applies the pin and suppresses template permission
merging. CI asserts actual APK target SDK 36 and absence of ACCESS_LOCAL_NETWORK.
See https://developer.android.com/privacy-and-security/local-network-permission .
Android 17 physical discovery / manual IP / receiving / reconnect tests remain
required; target-37 adoption requires permission-gated startup and denial recovery.


## 0.3.7 · 聊天传输状态回归

从仓库根目录执行。前端脚本需要 Python Playwright、Chromium 及已完成构建的 app/dist。可使用 CHROMIUM_PATH 指定浏览器，LANPEER_UI_QA_DIR 指向独立的截图目录。

```sh
cargo test --locked -p lanpeer-core --test live_transfer_process -- --nocapture
cargo test --locked -p lanpeer-core --no-fail-fast
(cd app && npm ci && npm run build)
python3 scripts/live-transfer-ui.py
python3 scripts/reliability-regression.py
python3 scripts/chat-actions-regression.py
python3 scripts/ui-regression.py
```

三进程测试启动独立临时设备和环回限速代理，核对同一条消息在传输前、接收、暂停、重连、校验后及群聊部分完成、取消、准备失败时的状态。界面回归脚本使用生产前端与模拟 IPC，不能取代两台真机互传。

手工验收时，先让接收端要求手动接受。发送端向侧栏会话拖入文件，先取消一次，再确认。检查接收前不可打开、暂停后可从传输中心继续、切换会话不重复，再检查最终文件内容。群聊用两名接收者，一台先收、另一台等待或拒收，展开设备列表逐项核对。旧端连接只核对本机统计和最终送达，避免将本机写入进度当作远端回执。
