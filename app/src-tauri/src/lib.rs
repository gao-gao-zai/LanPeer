use lanpeer_core::{Config, Node, Settings};
use std::path::PathBuf;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;
type ApiResult<T> = Result<T, String>;
#[cfg(not(target_os = "android"))]
mod drop_preview;
mod message_actions;
#[cfg(target_os = "windows")]
mod windows_files;
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum ClipboardContent {
    None,
    Text { text: String },
    Files { paths: Vec<String> },
    Image { name: String, bytes: Vec<u8> },
}

#[cfg(target_os = "windows")]
mod windows_chrome;
#[cfg(target_os = "android")]
mod documents {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::os::fd::FromRawFd;
    struct AndroidDocuments(tauri::plugin::PluginHandle<tauri::Wry>);
    #[derive(Serialize)]
    struct DocumentArgs<'a> {
        uri: &'a str,
    }
    #[derive(Deserialize)]
    struct Opened {
        fd: i32,
        name: String,
    }
    #[derive(Deserialize)]
    struct Created {
        fd: i32,
    }
    pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
        tauri::plugin::Builder::new("lanpeer-documents")
            .setup(|app, api| {
                let handle =
                    api.register_android_plugin("com.gaozai.lanpeer", "LanPeerDocumentsPlugin")?;
                app.manage(AndroidDocuments(handle));
                Ok(())
            })
            .build()
    }
    #[derive(Serialize)]
    struct PreviewArgs {
        uris: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Preview {
        names: Vec<String>,
    }
    pub async fn names(app: tauri::AppHandle, uris: Vec<String>) -> ApiResult<Vec<String>> {
        let result: Preview = app
            .state::<AndroidDocuments>()
            .0
            .run_mobile_plugin_async("previewDocuments", PreviewArgs { uris })
            .await
            .map_err(err)?;
        Ok(result.names)
    }
    pub async fn open(app: tauri::AppHandle, uri: String) -> ApiResult<(String, std::fs::File)> {
        let opened: Opened = app
            .state::<AndroidDocuments>()
            .0
            .run_mobile_plugin_async("openDocument", DocumentArgs { uri: &uri })
            .await
            .map_err(err)?;
        if opened.fd < 0 {
            return Err("文档描述符无效".into());
        }
        // Kotlin detachFd transfers ownership to this process; File owns/closes it.
        let file = unsafe { std::fs::File::from_raw_fd(opened.fd) };
        Ok((opened.name, file))
    }
    pub async fn create(app: tauri::AppHandle, uri: String) -> ApiResult<std::fs::File> {
        let created: Created = app
            .state::<AndroidDocuments>()
            .0
            .run_mobile_plugin_async("saveDocument", DocumentArgs { uri: &uri })
            .await
            .map_err(err)?;
        if created.fd < 0 {
            return Err("保存描述符无效".into());
        }
        Ok(unsafe { std::fs::File::from_raw_fd(created.fd) })
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[tauri::command]
fn snapshot(node: State<'_, Node>) -> ApiResult<lanpeer_core::Snapshot> {
    node.snapshot().map_err(err)
}
#[tauri::command]
fn discoveries(node: State<'_, Node>) -> (Vec<lanpeer_core::Discovery>, Option<String>) {
    (node.discoveries(), node.discovery_error())
}
#[tauri::command]
fn local_addresses(node: State<'_, Node>) -> Vec<String> {
    node.local_addresses()
}
#[tauri::command]
fn revoke_peer(node: State<'_, Node>, id: String) -> ApiResult<()> {
    node.revoke_peer(&id).map_err(err)
}
#[tauri::command]
async fn start_pairing(
    node: State<'_, Node>,
    expected_id: String,
    address: String,
    port: u16,
) -> ApiResult<lanpeer_core::PairSession> {
    node.start_pairing(&expected_id, &address, port).map_err(err)
}
#[tauri::command]
fn pairing_sessions(node: State<'_, Node>) -> Vec<lanpeer_core::PairSession> {
    node.pairing_sessions()
}
#[tauri::command]
fn decide_pairing(node: State<'_, Node>, session_id: String, accept: bool) -> ApiResult<()> {
    node.decide_pairing(&session_id, accept).map_err(err)
}
#[tauri::command]
fn pairing_code(node: State<'_, Node>) -> ApiResult<String> {
    node.pair_code().map_err(err)
}
#[tauri::command]
fn pairing_preview(
    node: State<'_, Node>,
    code: String,
    ip: String,
) -> ApiResult<lanpeer_core::PairPreview> {
    node.pairing_preview(&code, &ip).map_err(err)
}
#[tauri::command]
fn confirm_pair(
    node: State<'_, Node>,
    code: String,
    ip: String,
    confirmed_id: String,
) -> ApiResult<lanpeer_core::Peer> {
    node.confirm_pair(&code, &ip, &confirmed_id).map_err(err)
}
#[tauri::command]
fn update_peer_ip(node: State<'_, Node>, id: String, ip: String, port: u16) -> ApiResult<()> {
    node.update_peer_ip(&id, &ip, port).map_err(err)
}
#[tauri::command]
fn save_settings(node: State<'_, Node>, settings: Settings) -> ApiResult<()> {
    node.settings(settings).map_err(err)
}
#[tauri::command]
fn create_group(node: State<'_, Node>, title: String, members: Vec<String>) -> ApiResult<String> {
    node.create_group(&title, members).map_err(err)
}
#[tauri::command]
fn history(
    node: State<'_, Node>,
    conversation: String,
    before: Option<i64>,
    limit: usize,
    query: String,
) -> ApiResult<Vec<lanpeer_core::MessageView>> {
    node.history(&conversation, before, limit, &query)
        .map_err(err)
}
#[tauri::command]
fn send_text(node: State<'_, Node>, conversation: String, text: String) -> ApiResult<String> {
    node.send_text(&conversation, &text).map_err(err)
}
#[tauri::command]
async fn inspect_drop_paths(paths: Vec<String>) -> ApiResult<Vec<&'static str>> {
    #[cfg(not(target_os = "android"))]
    {
        tauri::async_runtime::spawn_blocking(move || drop_preview::inspect(paths))
            .await
            .map_err(err)?
    }
    #[cfg(target_os = "android")]
    {
        let _ = paths;
        Err("侧栏文件拖放仅用于桌面端。".into())
    }
}
#[tauri::command]
async fn document_names(_app: tauri::AppHandle, uris: Vec<String>) -> ApiResult<Vec<String>> {
    if uris.len() > 32 || !uris.iter().all(|u| u.starts_with("content://")) {
        return Err("请选择至多 32 份系统文档".into());
    }
    #[cfg(target_os = "android")]
    {
        documents::names(_app, uris).await
    }
    #[cfg(not(target_os = "android"))]
    Err("系统文档预览仅支持 Android。".into())
}
#[tauri::command]
async fn send_file(
    _app: tauri::AppHandle,
    node: State<'_, Node>,
    conversation: String,
    path: String,
    keep_copy: bool,
) -> ApiResult<String> {
    if path.starts_with("content://") {
        #[cfg(target_os = "android")]
        {
            let (name, file) = documents::open(_app, path).await?;
            return node
                .send_reader(&conversation, name, file)
                .await
                .map_err(err);
        }
        #[cfg(not(target_os = "android"))]
        return Err("系统文档 URI 仅支持 Android。".into());
    }
    node.send_file(&conversation, PathBuf::from(path), keep_copy)
        .await
        .map_err(err)
}
#[tauri::command]
async fn send_pasted(
    node: State<'_, Node>,
    conversation: String,
    name: String,
    bytes: Vec<u8>,
) -> ApiResult<String> {
    node.send_pasted(&conversation, name, bytes)
        .await
        .map_err(err)
}
#[tauri::command]
async fn resend_rejected(node: State<'_, Node>, id: String, peer: String) -> ApiResult<String> {
    node.resend_rejected(&id, &peer).await.map_err(err)
}
#[tauri::command]
fn transfer_control(
    node: State<'_, Node>,
    id: String,
    peer: String,
    action: String,
) -> ApiResult<()> {
    node.control_transfer(&id, &peer, &action).map_err(err)
}
#[tauri::command]
fn decide_offer(node: State<'_, Node>, id: String, approve: bool) -> ApiResult<()> {
    node.decide_offer(&id, approve).map_err(err)
}
#[tauri::command]
fn open_attachment(
    app: tauri::AppHandle,
    node: State<'_, Node>,
    id: String,
    allow_risky: bool,
) -> ApiResult<()> {
    let path = node.local_file(&id).map_err(err)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if [
        "exe", "msi", "bat", "cmd", "ps1", "vbs", "js", "jse", "wsf", "wsh", "lnk", "scr", "com",
        "reg", "hta", "url", "apk", "sh", "desktop",
    ]
    .contains(&ext.as_str())
        && !allow_risky
    {
        return Err("需要确认才能打开潜在可执行文件".into());
    }
    app.opener()
        .open_path(path.to_str().ok_or("文件路径不是 UTF-8")?, None::<&str>)
        .map_err(err)
}
#[tauri::command]
async fn save_attachment(
    _app: tauri::AppHandle,
    node: State<'_, Node>,
    id: String,
    path: String,
) -> ApiResult<()> {
    if path.starts_with("content://") {
        #[cfg(target_os = "android")]
        {
            let file = documents::create(_app, path).await?;
            return node.save_to_writer(&id, file).await.map_err(err);
        }
        #[cfg(not(target_os = "android"))]
        return Err("系统文档 URI 仅支持 Android。".into());
    }
    node.save_as(&id, PathBuf::from(path)).await.map_err(err)
}
// These commands require explicit local user interaction. Outbound file operations
// accept a message ID, resolve it against the database, and never accept an
// arbitrary source pathname from the renderer.
#[tauri::command]
async fn read_windows_clipboard() -> ApiResult<ClipboardContent> {
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(windows_files::read).await.map_err(err)?
    }
    #[cfg(not(target_os = "windows"))]
    Ok(ClipboardContent::None)
}
#[cfg(target_os = "windows")]
async fn on_windows_ui<T: Send + 'static>(
    app: tauri::AppHandle,
    run: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || { let _ = tx.send(run()); }).map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(err)).await.map_err(err)??
}
#[tauri::command]
async fn copy_attachment_file(
    app: tauri::AppHandle,
    node: State<'_, Node>,
    id: String,
) -> ApiResult<()> {
    let path = node.local_file(&id).map_err(err)?;
    #[cfg(target_os = "windows")]
    {
        let ui = app.clone();
        return on_windows_ui(app, move || {
            let window = ui.get_webview_window("main").ok_or("无法取得主窗口")?;
            let hwnd = window.hwnd().map_err(err)?.0 as *mut std::ffi::c_void;
            windows_files::copy_file(hwnd, &path)
        }).await;
    }
    #[cfg(not(target_os = "windows"))]
    { let _ = (app, path); Err("复制本地文件仅支持 Windows。".into()) }
}
#[tauri::command]
async fn reveal_attachment(
    app: tauri::AppHandle,
    node: State<'_, Node>,
    id: String,
) -> ApiResult<()> {
    let path = node.local_file(&id).map_err(err)?;
    #[cfg(target_os = "windows")]
    {
        return on_windows_ui(app, move || windows_files::reveal(&path)).await;
    }
    #[cfg(not(target_os = "windows"))]
    { let _ = (app, path); Err("此系统暂不支持定位附件。".into()) }
}
#[tauri::command]
async fn drag_attachment(
    app: tauri::AppHandle,
    node: State<'_, Node>,
    id: String,
) -> ApiResult<String> {
    let path = node.local_file(&id).map_err(err)?;
    #[cfg(target_os = "windows")]
    {
        return on_windows_ui(app, move || windows_files::drag_file(&path)).await;
    }
    #[cfg(not(target_os = "windows"))]
    { let _ = (app, path); Err("此系统暂不支持拖出附件。".into()) }
}
#[tauri::command]
fn delete_message(node: State<'_, Node>, id: String, delete_owned_file: bool) -> ApiResult<()> {
    node.delete_message(&id, delete_owned_file).map_err(err)
}
#[tauri::command]
async fn export_backup(node: State<'_, Node>, path: String) -> ApiResult<()> {
    if path.starts_with("content://") {
        return Err("Android 文档保存适配尚未完成。".into());
    }
    node.export_backup(PathBuf::from(path)).await.map_err(err)
}
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(documents::init());
    builder
        .setup(|app| {
            let root = app.path().app_data_dir()?.join("lanpeer");
            let node = tauri::async_runtime::block_on(Node::start(root, Config::default()))?;
            // Coalesce byte checkpoints and whole bursts of tiny files. The
            // event carries no peer, path or filename and polling remains a fallback.
            let mut changes = node.transfer_events();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                use tauri::Emitter;
                while changes.changed().await.is_ok() {
                    tokio::time::sleep(std::time::Duration::from_millis(65)).await;
                    let revision = *changes.borrow_and_update();
                    let _ = handle.emit("lanpeer://transfer-changed", revision);
                    tokio::time::sleep(std::time::Duration::from_millis(
                        if cfg!(target_os = "android") { 520 } else { 310 },
                    )).await;
                }
            });
            app.manage(node);
            #[cfg(target_os = "windows")]
            {
                windows_chrome::configure(app);
                windows_files::incoming::configure(app);
            }
            // No hidden daemon or startup registration. Explicit tray actions on desktop.
            #[cfg(desktop)]
            {
                use tauri::{
                    menu::{Menu, MenuItem},
                    tray::TrayIconBuilder,
                };
                let show = MenuItem::with_id(app, "show", "显示 LanPeer", true, None::<&str>)?;
                let hide = MenuItem::with_id(app, "hide", "隐藏到托盘", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show, &hide, &quit])?;
                let mut tray = TrayIconBuilder::new()
                    .menu(&menu)
                    .tooltip("LanPeer")
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "show" => {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                        "hide" => {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.hide();
                            }
                        }
                        "quit" => {
                            app.state::<Node>().stop();
                            app.exit(0);
                        }
                        _ => {}
                    });
                if let Some(icon) = app.default_window_icon().cloned() {
                    tray = tray.icon(icon);
                }
                tray.build(app)?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            discoveries,
            local_addresses,
            revoke_peer,
            start_pairing,
            pairing_sessions,
            decide_pairing,
            pairing_code,
            pairing_preview,
            confirm_pair,
            update_peer_ip,
            save_settings,
            create_group,
            history,
            send_text,
            inspect_drop_paths,
            document_names,
            send_file,
            send_pasted,
            read_windows_clipboard,
            copy_attachment_file,
            reveal_attachment,
            drag_attachment,
            transfer_control,
            resend_rejected,
            decide_offer,
            open_attachment,
            save_attachment,
            message_actions::forward_attachment,
            message_actions::save_attachment_to_folder,
            delete_message,
            export_backup
        ])
        .run(tauri::generate_context!())
        .expect("LanPeer startup failed; check port 45455 / local storage");
}
