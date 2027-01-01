//! Wry 0.58 disables WebView2's HTML drop target when native path drops are
//! enabled. Use one OLE target for both browser objects and Explorer paths.
//! The renderer hit-tests the actual drop position, never a cached recipient.
use super::{
    dib_to_bmp, format, memory_bytes, ordinary_absolute_file_path, png_payload, read_paths, Handle,
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, MAX_IMAGE, MAX_PATHS,
};
use serde::Serialize;
use std::{
    cell::Cell,
    path::Path,
    ptr,
    sync::{Arc, Mutex, Weak},
};
use tauri::{Emitter, Manager, WebviewWindow};
use windows::{
    core::{implement, Ref, BOOL},
    Win32::{
        Foundation::{HWND, LPARAM, POINT, POINTL},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{CoTaskMemFree, IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{
                IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
                DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{
            Shell::{IShellItemArray, SHCreateShellItemArrayFromDataObject, SIGDN_FILESYSPATH},
            WindowsAndMessaging::EnumChildWindows,
        },
    },
};

#[derive(Default, Serialize)]
struct Position {
    x: i32,
    y: i32,
}

#[derive(Serialize)]
struct Image {
    name: &'static str,
    bytes: Vec<u8>,
}

#[derive(Default, Serialize)]
struct Event {
    #[serde(rename = "type")]
    phase: &'static str,
    position: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    paths: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<Image>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn format_etc(id: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: id as u16,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

// GetData transfers the STGMEDIUM, not necessarily its handle. Always release
// the medium exactly once, including when a format is rejected by the decoder.
fn read<T>(object: &IDataObject, id: u32, decode: impl FnOnce(Handle) -> T) -> Option<T> {
    if id == 0 {
        return None;
    }
    let mut medium = unsafe { object.GetData(&format_etc(id)) }.ok()?;
    let value =
        (medium.tymed == TYMED_HGLOBAL.0 as u32).then(|| decode(unsafe { medium.u.hGlobal.0 }));
    unsafe { ReleaseStgMedium(&mut medium) };
    value
}

// Explorer can omit HDROP for paths over MAX_PATH. Keep the shell-item
// fallback and refuse a mixed list instead of silently sending a subset.
fn shell_paths(object: &IDataObject) -> Option<Result<Vec<String>, String>> {
    let items =
        unsafe { SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(object) }.ok()?;
    let count = unsafe { items.GetCount() }.ok()?;
    if count == 0 {
        return None;
    }
    if count as usize > MAX_PATHS {
        return Some(Err("一次最多拖入 32 项文件或文件夹".into()));
    }
    let mut paths = Vec::new();
    for i in 0..count {
        let item = unsafe { items.GetItemAt(i) }.ok()?;
        let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let text = unsafe { name.to_string() };
        unsafe { CoTaskMemFree(Some(name.0.cast())) };
        let path = text.ok()?;
        if !ordinary_absolute_file_path(Path::new(&path)) {
            return Some(Err("拖入的路径不是普通文件或文件夹".into()));
        }
        paths.push(path);
    }
    Some(Ok(paths))
}

pub(super) fn web_link(bytes: &[u8], wide: bool) -> Option<String> {
    let raw = if wide {
        let units: Vec<_> = bytes
            .chunks_exact(2)
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
            .take_while(|w| *w != 0)
            .collect();
        String::from_utf16(&units).ok()?
    } else {
        std::str::from_utf8(bytes.split(|b| *b == 0).next()?)
            .ok()?
            .to_owned()
    };
    let text = raw.trim();
    if text.is_empty()
        || text.len() > 8192
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let url = tauri::Url::parse(text).ok()?;
    let prefix = text.split_once("://")?.0;
    (matches!(url.scheme(), "http" | "https")
        && prefix.eq_ignore_ascii_case(url.scheme())
        && url.host_str().is_some())
    .then(|| text.to_owned())
}

fn decode(object: &IDataObject, event: &mut Event) -> Result<(), String> {
    if let Some(paths) = read(object, CF_HDROP, read_paths).or_else(|| shell_paths(object)) {
        let paths = paths.map_err(|e| e.replace("粘贴", "拖入").replace("剪贴板", "拖入数据"))?;
        if !paths.is_empty() {
            event.paths = Some(paths);
            return Ok(());
        }
    }
    for id in [format("PNG"), CF_DIBV5, CF_DIB] {
        let Some(Ok(bytes)) = read(object, id, |h| memory_bytes(h, MAX_IMAGE)) else {
            continue;
        };
        let (name, data) = if id == CF_DIB || id == CF_DIBV5 {
            ("drop.bmp", dib_to_bmp(&bytes))
        } else {
            ("drop.png", png_payload(&bytes))
        };
        if let Some(bytes) = data.filter(|b| b.len() <= MAX_IMAGE) {
            event.image = Some(Image { name, bytes });
            return Ok(());
        }
    }
    // Browser tabs, bookmarks and dragged links expose different OLE formats.
    // File paths are never accepted from these textual formats.
    for (id, wide) in [
        (format("UniformResourceLocatorW"), true),
        (CF_UNICODETEXT, true),
        (format("UniformResourceLocator"), false),
    ] {
        if let Some(Ok(bytes)) = read(object, id, |h| memory_bytes(h, 64 * 1024)) {
            if let Some(url) = web_link(&bytes, wide) {
                event.url = Some(url);
                return Ok(());
            }
        }
    }
    Err("请拖入文件、文件夹、图片或一个 http(s) 链接".into())
}

#[implement(IDropTarget)]
struct NativeTarget {
    host: HWND,
    window: Weak<WebviewWindow>,
    effect: Cell<DROPEFFECT>,
}

impl NativeTarget {
    fn emit(&self, mut event: Event, point: Option<&POINTL>) -> bool {
        let Some(window) = self.window.upgrade() else {
            return false;
        };
        if let Some(point) = point {
            let mut pt = POINT {
                x: point.x,
                y: point.y,
            };
            if !unsafe { ScreenToClient(self.host, &mut pt) }.as_bool() {
                let _ = window.emit(
                    "lanpeer://native-drop",
                    &Event {
                        phase: "leave",
                        ..Default::default()
                    },
                );
                return false;
            }
            event.position = Position { x: pt.x, y: pt.y };
        }
        window.emit("lanpeer://native-drop", &event).is_ok()
    }
}

pub(super) fn safe_effect(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else if allowed.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for NativeTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.effect.set(DROPEFFECT_NONE);
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return Ok(());
        };
        let allowed = safe_effect(*effect);
        *effect = DROPEFFECT_NONE;
        let Some(object) = data.as_ref() else {
            return Ok(());
        };
        // Do not read file contents or materialize large bitmaps during hover.
        let offered = [
            CF_HDROP,
            format("Shell IDList Array"),
            format("UniformResourceLocatorW"),
            format("UniformResourceLocator"),
            CF_UNICODETEXT,
            format("PNG"),
            CF_DIBV5,
            CF_DIB,
        ];
        if allowed != DROPEFFECT_NONE
            && offered
                .into_iter()
                .any(|id| id != 0 && unsafe { object.QueryGetData(&format_etc(id)) }.is_ok())
            && self.emit(
                Event {
                    phase: "enter",
                    ..Default::default()
                },
                Some(pt),
            )
        {
            *effect = allowed;
            self.effect.set(allowed);
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        if let Some(effect) = unsafe { effect.as_mut() } {
            *effect = self.effect.get();
            if *effect != DROPEFFECT_NONE {
                self.emit(
                    Event {
                        phase: "over",
                        ..Default::default()
                    },
                    Some(pt),
                );
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if self.effect.replace(DROPEFFECT_NONE) != DROPEFFECT_NONE {
            self.emit(
                Event {
                    phase: "leave",
                    ..Default::default()
                },
                None,
            );
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed = self.effect.replace(DROPEFFECT_NONE);
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return Ok(());
        };
        *effect = DROPEFFECT_NONE;
        if allowed == DROPEFFECT_NONE {
            return Ok(());
        }
        let Some(object) = data.as_ref() else {
            self.emit(
                Event {
                    phase: "leave",
                    ..Default::default()
                },
                None,
            );
            return Ok(());
        };
        let mut event = Event {
            phase: "drop",
            ..Default::default()
        };
        event.error = decode(object, &mut event).err();
        let ok = event.error.is_none();
        if self.emit(event, Some(pt)) && ok {
            *effect = allowed;
        }
        Ok(())
    }
}

// This runs synchronously on the WebView's OLE apartment. Only replace
// existing Wry targets beneath this WebView2 controller, never another window.
// Wry revokes these same HWND registrations at WM_DESTROY.
unsafe extern "system" fn bind(child: HWND, arg: LPARAM) -> BOOL {
    let target = unsafe { &*(arg.0 as *const IDropTarget) };
    if unsafe { RevokeDragDrop(child) }.is_ok() {
        if let Err(err) = unsafe { RegisterDragDrop(child, target) } {
            eprintln!("LanPeer: 无法注册窗口拖放 ({})", err.code());
        }
    }
    BOOL(1)
}

pub(crate) fn configure(app: &tauri::App) {
    let Some(main) = app.get_webview_window("main") else {
        return;
    };
    // OLE may retain a target after a child HWND has gone away. A stale
    // registration must not hold the app alive or deliver to a new window.
    let window = Arc::new(main.clone());
    let weak = Arc::downgrade(&window);
    let lifetime = Mutex::new(Some(window));
    main.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Ok(mut slot) = lifetime.lock() {
                slot.take();
            }
        }
    });
    let _ = main.with_webview(move |webview| {
        let mut host = HWND::default();
        if unsafe { webview.controller().ParentWindow(&mut host) }.is_err() || host.0.is_null() {
            return;
        }
        let target: IDropTarget = NativeTarget {
            host,
            window: weak,
            effect: Cell::new(DROPEFFECT_NONE),
        }
        .into();
        // EnumChildWindows is synchronous, each successful RegisterDragDrop
        // takes its own COM reference before this local target goes away.
        let _ = unsafe {
            EnumChildWindows(
                Some(host),
                Some(bind),
                LPARAM(&target as *const IDropTarget as isize),
            )
        };
    });
}
