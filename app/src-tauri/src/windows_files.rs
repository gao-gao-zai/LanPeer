//! Explicit native Windows clipboard and shell-file operations. No clipboard
//! monitoring, arbitrary IPC path exports, elevation, or global FS permission.
pub(crate) mod incoming;
use super::ClipboardContent;
use std::{
    ffi::{c_void, OsStr},
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
    ptr, slice,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, String>;
type Handle = *mut c_void;
type HResult = i32;
const CF_HDROP: u32 = 15;
const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;
const GMEM_MOVEABLE: u32 = 2;
const MAX_IMAGE: usize = 16 * 1024 * 1024;
const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_PATHS: usize = 32;
const COPY_EFFECT: u32 = 1;
const DRAGDROP_S_DROP: HResult = 0x00040100;
const DRAGDROP_S_CANCEL: HResult = 0x00040101;
const DRAGDROP_S_USEDEFAULTCURSORS: HResult = 0x00040102;
const E_NOINTERFACE: HResult = 0x80004002u32 as i32;
const E_POINTER: HResult = 0x80004003u32 as i32;

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(owner: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: Handle) -> Handle;
    fn GetAsyncKeyState(key: i32) -> i16;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalSize(memory: Handle) -> usize;
    fn GlobalLock(memory: Handle) -> Handle;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalFree(memory: Handle) -> Handle;
}
#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(reserved: Handle) -> HResult;
    fn OleUninitialize();
    fn CoTaskMemFree(p: Handle);
    fn DoDragDrop(data: Handle, source: Handle, allowed_effect: u32, effect: *mut u32) -> HResult;
}
#[link(name = "shell32")]
extern "system" {
    fn DragQueryFileW(drop: Handle, index: u32, name: *mut u16, len: u32) -> u32;
    fn SHParseDisplayName(name: *const u16, context: Handle, id: *mut Handle, attrs_in: u32, attrs_out: *mut u32) -> HResult;
    fn ILFindLastID(id: Handle) -> Handle;
    fn SHCreateDataObject(parent: Handle, count: u32, files: *const Handle, inner: Handle, iid: *const Guid, data: *mut Handle) -> HResult;
    fn SHOpenFolderAndSelectItems(parent: Handle, count: u32, items: *const Handle, flags: u32) -> HResult;
}

fn error(operation: &str) -> String {
    format!("{operation}: {}", std::io::Error::last_os_error())
}
fn hr_error(operation: &str, code: HResult) -> String {
    format!("{operation}: HRESULT 0x{:08X}", code as u32)
}
struct ClipboardGuard;
impl ClipboardGuard {
    fn open(hwnd: Handle) -> Result<Self> {
        // Other programs frequently hold the clipboard for a few milliseconds.
        for i in 0..6 {
            if unsafe { OpenClipboard(hwnd) } != 0 {
                return Ok(Self);
            }
            if i < 5 { thread::sleep(Duration::from_millis(12)); }
        }
        Err(error("打开 Windows 剪贴板失败，请稍后再粘贴"))
    }
}
impl Drop for ClipboardGuard {
    fn drop(&mut self) { unsafe { CloseClipboard(); } }
}
fn wide(s: &OsStr) -> Result<Vec<u16>> {
    let mut units: Vec<u16> = s.encode_wide().collect();
    if units.contains(&0) || units.len() > 32767 {
        return Err("文件路径超出 Windows Shell 支持范围".into());
    }
    units.push(0);
    Ok(units)
}
// Windows canonical paths may include a verbatim path prefix that Explorer
// doesn't generally accept. Use the equivalent ordinary filesystem spelling.
fn shell_path(path: &Path) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStringExt;
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    let result = if units.starts_with(&unc) {
        let mut plain = vec![92, 92];
        plain.extend_from_slice(&units[unc.len()..]);
        std::ffi::OsString::from_wide(&plain)
    } else if units.starts_with(&verbatim) {
        std::ffi::OsString::from_wide(&units[verbatim.len()..])
    } else {
        path.as_os_str().to_owned()
    };
    wide(&result)
}
fn available(format: u32) -> bool {
    format != 0 && unsafe { IsClipboardFormatAvailable(format) != 0 }
}
fn format(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}
fn get_clip(format: u32) -> Result<Handle> {
    let h = unsafe { GetClipboardData(format) };
    if h.is_null() { Err(error("读取 Windows 剪贴板数据失败")) } else { Ok(h) }
}
fn memory_bytes(h: Handle, maximum: usize) -> Result<Vec<u8>> {
    let n = unsafe { GlobalSize(h) };
    if n == 0 || n > maximum { return Err("剪贴板数据过大或无效，请使用文件选择/拖入".into()); }
    let p = unsafe { GlobalLock(h) };
    if p.is_null() { return Err(error("锁定剪贴板共享内存失败")); }
    // The clipboard remains open throughout this copy. The handle is owned
    // by Windows; we only unlock; never free it.
    let result = unsafe { slice::from_raw_parts(p.cast::<u8>(), n).to_vec() };
    unsafe { GlobalUnlock(h); }
    Ok(result)
}
pub(crate) fn ordinary_absolute_file_path(path: &Path) -> bool {
    if !path.is_absolute() { return false; }
    let mut parts = path.components();
    let prefix = match parts.next() {
        Some(Component::Prefix(p)) => p.kind(),
        _ => return false,
    };
    if !matches!(prefix, Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_,_) | Prefix::VerbatimUNC(_,_)) {
        return false; // excludes DeviceNS, GLOBALROOT, Volume GUID and all other verbatim namespaces
    }
    for component in parts {
        if let Component::Normal(name) = component {
            let name = name.to_string_lossy();
            if name.contains(':') { return false; } // NTFS alternate stream, not an ordinary file
            let base = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
            if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                || ["COM","LPT"].iter().any(|prefix| base.strip_prefix(*prefix).is_some_and(|suffix| {
                    matches!(suffix, "1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")
                }))
            {
                return false;
            }
        }
    }
    true
}
fn read_paths(h: Handle) -> Result<Vec<String>> {
    let count = unsafe { DragQueryFileW(h, u32::MAX, ptr::null_mut(), 0) } as usize;
    if count > MAX_PATHS { return Err("一次最多粘贴 32 项文件或文件夹".into()); }
    let mut paths = Vec::with_capacity(count);
    let mut total = 0usize;
    for i in 0..count {
        let n = unsafe { DragQueryFileW(h, i as u32, ptr::null_mut(), 0) } as usize;
        if n == 0 || n > 32767 { return Err("剪贴板包含无效或过长文件路径".into()); }
        total += n;
        if total > 1024 * 1024 { return Err("剪贴板文件路径总长度过大".into()); }
        let mut buf = vec![0u16; n + 1];
        let copied = unsafe { DragQueryFileW(h, i as u32, buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if copied != n { return Err("剪贴板文件列表已失效，请重新复制".into()); }
        let path = String::from_utf16(&buf[..n]).map_err(|_| "文件名不是有效 Unicode，无法通过界面传输")?;
        if !ordinary_absolute_file_path(Path::new(&path)) {
            return Err("剪贴板包含非普通文件路径".into());
        }
        paths.push(path);
    }
    Ok(paths)
}
fn get_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off+4)?.try_into().ok()?))
}
fn get_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off+2)?.try_into().ok()?))
}
fn png_payload(data: &[u8]) -> Option<Vec<u8>> {
    if data.get(..8)? != b"\x89PNG\r\n\x1a\n" || data.get(12..16)? != b"IHDR" { return None; }
    let width = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 16_000_000 { return None; }
    // Copy only the PNG through its IEND; GlobalSize may include allocator padding.
    let mut cursor = 8usize;
    loop {
        let len = u32::from_be_bytes(data.get(cursor..cursor+4)?.try_into().ok()?) as usize;
        let tag = data.get(cursor+4..cursor+8)?;
        let end = cursor.checked_add(12)?.checked_add(len)?;
        if end > data.len() || end > MAX_IMAGE { return None; }
        if tag == b"IEND" && len == 0 { return Some(data[..end].to_vec()); }
        cursor = end;
    }
}
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let header = get_u32(dib, 0)? as usize;
    if ![40, 52, 56, 108, 124].contains(&header) || dib.len() < header { return None; }
    let width = get_u32(dib, 4)? as i32;
    let height = get_u32(dib, 8)? as i32;
    let bpp = get_u16(dib, 14)? as usize;
    let compression = get_u32(dib, 16)?;
    if width <= 0 || height == 0 || get_u16(dib, 12)? != 1
        || ![1,4,8,16,24,32].contains(&bpp)
        || !(compression == 0 || ([3,6].contains(&compression) && [16,32].contains(&bpp))) {
        return None;
    }
    let height = height.unsigned_abs() as usize;
    let width = width as usize;
    if width.checked_mul(height)? > 16_000_000 { return None; }
    let clr_used = get_u32(dib, 32)? as usize;
    let palette = if bpp <= 8 {
        if clr_used > (1usize << bpp) { return None; }
        if clr_used == 0 { 1usize << bpp } else { clr_used }
    } else { clr_used };
    if palette > 256 { return None; }
    let masks = if header == 40 && compression == 3 { 12 } else if header == 40 && compression == 6 { 16 } else { 0 };
    let offset = header.checked_add(masks)?.checked_add(palette.checked_mul(4)?)?;
    let stride = width.checked_mul(bpp)?.checked_add(31)? / 32 * 4;
    let end = offset.checked_add(stride.checked_mul(height)?)?;
    if end > dib.len() || end.checked_add(14)? > MAX_IMAGE { return None; }
    // Drop embedded/linked ICC profiles: the latter may cause unwanted reads
    // of an external path. Packed clipboard DIB pixels immediately follow metadata.
    if header == 124 {
        let profile = get_u32(dib, 112)? as usize;
        let size = get_u32(dib, 116)? as usize;
        if size != 0 && profile < end { return None; }
    }
    let len = end + 14;
    let mut bmp = Vec::with_capacity(len);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(len as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&((offset+14) as u32).to_le_bytes());
    bmp.extend_from_slice(&dib[..end]);
    if header == 124 {
        // LCS_sRGB: remove any external profile reference from output.
        bmp[14+56..14+60].copy_from_slice(&0x73524742u32.to_le_bytes());
        bmp[14+112..14+120].fill(0);
    }
    Some(bmp)
}
pub fn read() -> Result<ClipboardContent> {
    let _clipboard = ClipboardGuard::open(ptr::null_mut())?;
    if available(CF_HDROP) {
        let paths = read_paths(get_clip(CF_HDROP)?)?;
        if !paths.is_empty() { return Ok(ClipboardContent::Files { paths }); }
    }
    // Windows synthesizes CF_DIB for many CF_BITMAP producers. Prefer a
    // native PNG when present to preserve colors/alpha.
    let p = format("PNG");
    let mut image_seen = false;
    if available(p) {
        image_seen = true;
        if let Ok(bytes) = get_clip(p).and_then(|h| memory_bytes(h, MAX_IMAGE)) {
            if let Some(bytes) = png_payload(&bytes) {
                return Ok(ClipboardContent::Image { name: "clipboard.png".into(), bytes });
            }
        }
    }
    for f in [CF_DIBV5, CF_DIB] {
        if available(f) {
            image_seen = true;
            if let Ok(bytes) = get_clip(f).and_then(|h| memory_bytes(h, MAX_IMAGE)) {
                if let Some(bytes) = dib_to_bmp(&bytes) {
                    return Ok(ClipboardContent::Image { name: "clipboard.bmp".into(), bytes });
                }
            }
        }
    }
    if available(CF_UNICODETEXT) {
        // Ordinary text is the fallback after explicit file/image formats.
        let bytes = memory_bytes(get_clip(CF_UNICODETEXT)?, MAX_TEXT)?;
        let words = bytes.chunks_exact(2).map(|x| u16::from_le_bytes([x[0],x[1]])).take_while(|v| *v != 0).collect::<Vec<_>>();
        let text = String::from_utf16(&words).map_err(|_| "剪贴板文本不是有效 Unicode")?;
        if !text.is_empty() { return Ok(ClipboardContent::Text { text }); }
    }
    if image_seen { return Err("剪贴板图片格式不支持或超过 16 MB，请保存为图片文件后拖入".into()); }
    Ok(ClipboardContent::None)
}
fn hdrop_payload(path: &Path) -> Result<Vec<u8>> {
    let units = shell_path(path)?;
    // DROPFILES: pFiles=20, POINT(0,0), fNC=FALSE, fWide=TRUE.
    let mut payload = vec![0u8; 20];
    payload[..4].copy_from_slice(&20u32.to_le_bytes());
    payload[16..20].copy_from_slice(&1u32.to_le_bytes());
    for word in units.into_iter().chain(Some(0)) { payload.extend_from_slice(&word.to_le_bytes()); }
    Ok(payload)
}
struct OwnedGlobal(Handle);
impl OwnedGlobal {
    fn new(data: &[u8]) -> Result<Self> {
        let h = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) };
        if h.is_null() { return Err(error("分配剪贴板内存失败")); }
        let guard = Self(h);
        let dest = unsafe { GlobalLock(h) };
        if dest.is_null() { return Err(error("锁定剪贴板内存失败")); }
        unsafe { ptr::copy_nonoverlapping(data.as_ptr(), dest.cast::<u8>(), data.len()); GlobalUnlock(h); }
        Ok(guard)
    }
    fn publish(mut self, format: u32) -> Result<()> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err(error("写入 Windows 剪贴板失败"));
        }
        self.0 = ptr::null_mut(); // ownership transferred to Clipboard
        Ok(())
    }
}
impl Drop for OwnedGlobal {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { GlobalFree(self.0); } } }
}
pub fn copy_file(hwnd: Handle, path: &Path) -> Result<()> {
    if hwnd.is_null() { return Err("无法取得窗口句柄".into()); }
    let files = OwnedGlobal::new(&hdrop_payload(path)?)?;
    let effect = OwnedGlobal::new(&COPY_EFFECT.to_le_bytes())?;
    let preferred = format("Preferred DropEffect");
    let _clipboard = ClipboardGuard::open(hwnd)?;
    if unsafe { EmptyClipboard() } == 0 { return Err(error("清空 Windows 剪贴板失败")); }
    files.publish(CF_HDROP)?;
    if preferred != 0 { let _ = effect.publish(preferred); } // CF_HDROP remains usable if optional format fails
    Ok(())
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const fn ole_guid(d1: u32) -> Guid {
    Guid { d1, d2: 0, d3: 0, d4: [0xc0, 0,0,0,0,0,0,0x46] }
}
const IID_IUNKNOWN: Guid = ole_guid(0);
const IID_IDROPSOURCE: Guid = ole_guid(0x121);
const IID_IDATAOBJECT: Guid = ole_guid(0x10e);
struct Ole;
impl Ole {
    fn init() -> Result<Self> {
        let hr = unsafe { OleInitialize(ptr::null_mut()) };
        if hr < 0 { return Err(hr_error("初始化 Windows OLE 失败", hr)); }
        Ok(Self)
    }
}
impl Drop for Ole { fn drop(&mut self) { unsafe { OleUninitialize(); } } }
struct Pidl(Handle);
impl Pidl {
    fn from_path(path: &Path) -> Result<Self> {
        let w = shell_path(path)?;
        let mut id = ptr::null_mut();
        let hr = unsafe { SHParseDisplayName(w.as_ptr(), ptr::null_mut(), &mut id, 0, ptr::null_mut()) };
        if hr < 0 || id.is_null() { return Err(hr_error("解析文件 Shell 路径失败", hr)); }
        Ok(Self(id))
    }
}
impl Drop for Pidl { fn drop(&mut self) { unsafe { CoTaskMemFree(self.0); } } }
#[repr(C)]
struct UnknownVtbl {
    query: unsafe extern "system" fn(Handle,*const Guid,*mut Handle)->HResult,
    add: unsafe extern "system" fn(Handle)->u32,
    release: unsafe extern "system" fn(Handle)->u32,
}
// IDataObject's vtable follows IUnknown with these five methods; use SetData
// to guarantee the standard CF_HDROP for ordinary non-Shell drop targets.
#[repr(C)]
struct FormatEtc {
    format: u16, target_device: Handle, aspect: u32, index: i32, medium: u32,
}
#[repr(C)]
struct StgMedium {
    medium: u32, global: Handle, release: Handle,
}
#[repr(C)]
struct DataObjectVtbl {
    base: UnknownVtbl,
    get_data: unsafe extern "system" fn(Handle, *const FormatEtc, *mut StgMedium) -> HResult,
    get_data_here: unsafe extern "system" fn(Handle, *const FormatEtc, *mut StgMedium) -> HResult,
    query_get_data: unsafe extern "system" fn(Handle, *const FormatEtc) -> HResult,
    canonical: unsafe extern "system" fn(Handle, *const FormatEtc, *mut FormatEtc) -> HResult,
    set_data: unsafe extern "system" fn(Handle, *const FormatEtc, *mut StgMedium, i32) -> HResult,
}
struct ComObject(Handle);
impl ComObject {
    fn add_clipboard_data(&self, format: u32, bytes: &[u8]) -> Result<()> {
        let mut memory = OwnedGlobal::new(bytes)?;
        let fmt = FormatEtc {
            format: format.try_into().map_err(|_| "拖放格式编号无效")?,
            target_device: ptr::null_mut(), aspect: 1, index: -1, medium: 1,
        }; // DVASPECT_CONTENT, TYMED_HGLOBAL
        let mut med = StgMedium { medium: 1, global: memory.0, release: ptr::null_mut() };
        let vtbl = unsafe { *self.0.cast::<*const DataObjectVtbl>() };
        let hr = unsafe { ((*vtbl).set_data)(self.0, &fmt, &mut med, 1) };
        if hr >= 0 {
            memory.0 = ptr::null_mut(); // IDataObject owns the medium now
            return Ok(());
        }
        if unsafe { ((*vtbl).query_get_data)(self.0, &fmt) } >= 0 {
            return Ok(()); // the Shell already provides this format
        }
        Err(hr_error("设置文件拖放格式失败，请尝试复制文件", hr))
    }
}
impl Drop for ComObject {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe {
            let vtable = *self.0.cast::<*const UnknownVtbl>();
            ((*vtable).release)(self.0);
        } }
    }
}
#[repr(C)]
struct DropSourceVtbl {
    base: UnknownVtbl,
    query_continue: unsafe extern "system" fn(Handle,i32,u32)->HResult,
    feedback: unsafe extern "system" fn(Handle,u32)->HResult,
}
#[repr(C)]
struct DropSource {
    vtbl: &'static DropSourceVtbl,
    refs: AtomicU32,
}
unsafe extern "system" fn source_query(this: Handle, iid: *const Guid, out: *mut Handle) -> HResult {
    if out.is_null() { return E_POINTER; }
    *out = ptr::null_mut();
    if iid.is_null() { return E_POINTER; }
    if *iid == IID_IUNKNOWN || *iid == IID_IDROPSOURCE {
        source_add(this); *out = this; 0
    } else { E_NOINTERFACE }
}
unsafe extern "system" fn source_add(this: Handle) -> u32 {
    (*this.cast::<DropSource>()).refs.fetch_add(1, Ordering::Relaxed) + 1
}
unsafe extern "system" fn source_release(this: Handle) -> u32 {
    let previous = (*this.cast::<DropSource>()).refs.fetch_sub(1, Ordering::AcqRel);
    if previous == 1 { drop(Box::from_raw(this.cast::<DropSource>())); }
    previous - 1
}
unsafe extern "system" fn source_continue(_this: Handle, escape: i32, keys: u32) -> HResult {
    if escape != 0 { DRAGDROP_S_CANCEL }
    else if keys & 1 == 0 { DRAGDROP_S_DROP } // MK_LBUTTON released
    else { 0 }
}
unsafe extern "system" fn source_feedback(_this: Handle, _effect: u32) -> HResult {
    DRAGDROP_S_USEDEFAULTCURSORS
}
static DROP_VTBL: DropSourceVtbl = DropSourceVtbl {
    base: UnknownVtbl { query: source_query, add: source_add, release: source_release },
    query_continue: source_continue, feedback: source_feedback,
};
pub fn reveal(path: &Path) -> Result<()> {
    let _ole = Ole::init()?;
    let parent = Pidl::from_path(path.parent().ok_or("附件目录无效")?)?;
    let file = Pidl::from_path(path)?;
    let child = unsafe { ILFindLastID(file.0) };
    let hr = unsafe { SHOpenFolderAndSelectItems(parent.0, 1, &child, 0) };
    if hr < 0 { return Err(hr_error("在资源管理器中定位文件失败", hr)); }
    Ok(())
}
pub fn drag_file(path: &Path) -> Result<String> {
    // IPC may be delayed until the user has already released the button.
    // Never start an unexpected system drag after that point.
    if unsafe { GetAsyncKeyState(1) } >= 0 { return Ok("cancelled".into()); }
    let _ole = Ole::init()?;
    let parent = Pidl::from_path(path.parent().ok_or("附件目录无效")?)?;
    let file = Pidl::from_path(path)?;
    let child = unsafe { ILFindLastID(file.0) };
    let mut object = ptr::null_mut();
    let hr = unsafe { SHCreateDataObject(parent.0, 1, &child, ptr::null_mut(), &IID_IDATAOBJECT, &mut object) };
    if hr < 0 || object.is_null() { return Err(hr_error("创建文件拖放对象失败，请尝试复制文件", hr)); }
    let data = ComObject(object);
    data.add_clipboard_data(CF_HDROP, &hdrop_payload(path)?)?;
    let preferred = format("Preferred DropEffect");
    if preferred != 0 { let _ = data.add_clipboard_data(preferred, &COPY_EFFECT.to_le_bytes()); }
    let source = ComObject(Box::into_raw(Box::new(DropSource {
        vtbl: &DROP_VTBL, refs: AtomicU32::new(1),
    })).cast());
    if unsafe { GetAsyncKeyState(1) } >= 0 { return Ok("cancelled".into()); }
    let mut effect = 0;
    // Only copy is offered: never delete or move the managed attachment.
    let hr = unsafe { DoDragDrop(data.0, source.0, COPY_EFFECT, &mut effect) };
    if hr == DRAGDROP_S_CANCEL || (hr == DRAGDROP_S_DROP && effect & COPY_EFFECT == 0) {
        Ok("cancelled".into())
    } else if hr == DRAGDROP_S_DROP && effect & COPY_EFFECT != 0 {
        Ok("copied".into())
    } else if hr < 0 {
        Err(hr_error("拖放文件失败，请尝试复制文件", hr))
    } else {
        Ok("cancelled".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropped_links_accept_only_a_single_web_address() {
        fn utf16(text: &str) -> Vec<u8> {
            text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect()
        }
        let https = "https://example.invalid/文件?key=5#段落";
        assert_eq!(incoming::web_link(&utf16(https), true).as_deref(), Some(https));
        let http = "http://example.invalid/sample?a=1&b=2";
        assert_eq!(incoming::web_link(http.as_bytes(), false).as_deref(), Some(http));
        for text in ["", "a note", r"C:\资料\本地.txt", "file:///C:/local.txt",
                     "http:", "https://", "https://example.invalid/\nhttps://other.invalid"] {
            assert!(incoming::web_link(&utf16(text), true).is_none());
        }
    }
    #[test]
    fn incoming_drag_never_requests_a_move() {
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
        assert_eq!(incoming::safe_effect(DROPEFFECT_COPY | DROPEFFECT_MOVE), DROPEFFECT_COPY);
        assert_eq!(incoming::safe_effect(DROPEFFECT_LINK), DROPEFFECT_LINK);
        assert_eq!(incoming::safe_effect(DROPEFFECT_MOVE), DROPEFFECT_NONE);
    }
    #[test]
    fn dib_bounds_and_header() {
        let mut dib = vec![0; 48];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(get_u32(&bmp, 10), Some(54));
        assert_eq!(bmp.len(), 62);
        assert!(dib_to_bmp(&dib[..47]).is_none());
        dib[8..12].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(dib_to_bmp(&dib).is_none());
    }
    #[test]
    fn paths_reject_device_namespaces_and_streams() {
        for path in [r"C:\Users\共享\图片.png", r"\\server\share\note.txt",
                     r"\\?\C:\Users\note.txt", r"\\?\UNC\server\share\note.txt"] {
            assert!(ordinary_absolute_file_path(Path::new(path)), "{path}");
        }
        for path in [r"relative.txt", r"C:relative.txt", r"\\.\C:\file",
                     r"\\?\GLOBALROOT\Device\HarddiskVolume1\file",
                     r"\\?\Volume{00000000-0000-0000-0000-000000000000}\file",
                     r"C:\Users\NUL.txt", r"C:\Users\file.txt:stream"] {
            assert!(!ordinary_absolute_file_path(Path::new(path)), "{path}");
        }
    }
    #[test]
    fn hdrop_unicode_copy_format() {
        let p = Path::new(r"C:\Users\共享\图片.png");
        let bytes = hdrop_payload(p).unwrap();
        assert_eq!(get_u32(&bytes,0),Some(20));
        assert_eq!(get_u32(&bytes,16),Some(1));
        let words: Vec<u16> = bytes[20..].chunks_exact(2).map(|x| u16::from_le_bytes([x[0],x[1]])).collect();
        assert_eq!(&words[words.len()-2..], &[0,0]);
        assert_eq!(String::from_utf16(&words[..words.len()-2]).unwrap(), p.to_str().unwrap());
    }
    #[test]
    fn native_drag_query_file_reads_multiple_folder_and_file_paths() {
        // DragQueryFileW reads a real Windows HDROP HGLOBAL. Do not modify
        // the runner's actual clipboard or touch any filesystem contents.
        let fixture = [r"C:\用户\照片.png", r"D:\测试目录\folder"];
        let mut payload = vec![0u8; 20];
        payload[..4].copy_from_slice(&20u32.to_le_bytes());
        payload[16..20].copy_from_slice(&1u32.to_le_bytes());
        for p in fixture {
            for u in p.encode_utf16().chain(Some(0)) {
                payload.extend_from_slice(&u.to_le_bytes());
            }
        }
        payload.extend_from_slice(&0u16.to_le_bytes());
        let memory = OwnedGlobal::new(&payload).unwrap();
        assert_eq!(read_paths(memory.0).unwrap(), fixture.map(str::to_string));
    }
    #[test]
    fn drag_source_does_not_offer_move() {
        let source = ComObject(Box::into_raw(Box::new(DropSource { vtbl: &DROP_VTBL, refs: AtomicU32::new(1) })).cast());
        unsafe {
            assert_eq!(source_continue(source.0,1,1),DRAGDROP_S_CANCEL);
            assert_eq!(source_continue(source.0,0,1),0);
            assert_eq!(source_continue(source.0,0,0),DRAGDROP_S_DROP);
        }
        assert_eq!(COPY_EFFECT,1);
    }
}
