//! Commands for one item in a selection. The caller keeps failed items selected.
use super::{err, ApiResult};
use lanpeer_core::{protocol::safe_filename, Node};
use std::{io, path::Path};
use tauri::State;

#[tauri::command]
pub async fn forward_attachment(
    node: State<'_, Node>,
    id: String,
    conversation: String,
) -> ApiResult<String> {
    node.forward_attachment(&id, &conversation)
        .await
        .map_err(err)
}

fn numbered_name(name: &str, number: usize) -> String {
    if number == 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({number}).{ext}"),
        _ => format!("{name} ({number})"),
    }
}

#[tauri::command]
pub async fn save_attachment_to_folder(
    node: State<'_, Node>,
    id: String,
    directory: String,
) -> ApiResult<String> {
    save_in_folder(&node, &id, Path::new(&directory)).await
}

async fn save_in_folder(node: &Node, id: &str, folder: &Path) -> ApiResult<String> {
    let source = node
        .local_file(id)
        .map_err(|_| "找不到本地附件，原文件可能已移动或删除。")?;
    let name = source
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| safe_filename(n))
        .ok_or("无法使用该附件名称。")?;
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("请选择可用的保存目录。".into());
    }
    let folder = folder.canonicalize().map_err(err)?;
    // save_as uses create_new. Retry only a real collision, never overwrite a file
    // or mask a missing source, lack of space, or a permission error.
    for n in 1..=9999 {
        let candidate = numbered_name(name, n);
        match node.save_as(id, folder.join(&candidate)).await {
            Ok(()) => return Ok(candidate),
            Err(e)
                if e.downcast_ref::<io::Error>()
                    .is_some_and(|cause| cause.kind() == io::ErrorKind::AlreadyExists) => {}
            Err(e) => return Err(err(e)),
        }
    }
    Err("目录中同名文件过多，请选择其他目录。".into())
}

#[cfg(test)]
mod tests {
    use super::numbered_name;

    #[test]
    fn name_collisions_keep_original_extensions() {
        assert_eq!(numbered_name("相册.zip", 1), "相册.zip");
        assert_eq!(numbered_name("相册.zip", 2), "相册 (2).zip");
        assert_eq!(numbered_name("产品.原图.JPG", 3), "产品.原图 (3).JPG");
        assert_eq!(numbered_name(".说明", 2), ".说明 (2)");
        assert_eq!(numbered_name("README", 12), "README (12)");
    }
}
