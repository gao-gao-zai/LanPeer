//! Metadata only. Do not read, copy or archive a path until the user confirms.
use std::path::Path;

pub(crate) fn inspect(paths: Vec<String>) -> Result<Vec<&'static str>, String> {
    if paths.is_empty() || paths.len() > 32 {
        return Err("一次请拖入 1 至 32 项文件或文件夹。".into());
    }
    paths.iter().map(|raw| classify(Path::new(raw))).collect()
}

fn classify(path: &Path) -> Result<&'static str, String> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err("请选择普通文件或文件夹。".into());
    }
    #[cfg(windows)]
    if !crate::windows_files::ordinary_absolute_file_path(path) {
        return Err("请选择普通文件或文件夹。".into());
    }
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|_| "无法读取拖入项的信息，请确认文件位置和访问权限。")?;
    if metadata.is_dir() {
        return Ok("folder");
    }
    if !metadata.is_file() {
        return Err("仅支持普通文件和文件夹，不能发送符号链接。".into());
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    Ok(match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif" | "heif" | "heic" | "tif"
        | "tiff" | "svg" | "ico" => "image",
        _ => "file",
    })
}

#[cfg(test)]
mod tests {
    use super::inspect;
    use std::fs;

    #[test]
    fn mixed_selection_keeps_order_and_checks_directories_before_extensions() {
        let root = std::env::temp_dir().join(format!("lp-preview-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let paths: Vec<_> = ["a.txt", "照片.JpG", "目录.png", "empty"]
            .iter()
            .map(|name| root.join(name))
            .collect();
        for (i, path) in paths.iter().enumerate() {
            if i == 2 {
                fs::create_dir(path).unwrap();
            } else {
                fs::write(path, []).unwrap();
            }
        }
        let names: Vec<_> = paths
            .iter()
            .map(|p| p.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            inspect(names.clone()).unwrap(),
            ["file", "image", "folder", "file"]
        );
        assert!(inspect(vec![names[0].clone(); 33]).is_err());
        fs::remove_file(&paths[0]).unwrap();
        assert!(inspect(names).is_err());
        fs::remove_file(&paths[1]).unwrap();
        fs::remove_dir(&paths[2]).unwrap();
        fs::remove_file(&paths[3]).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn no_guessing_for_absent_or_relative_paths() {
        assert!(inspect(Vec::new()).is_err());
        assert!(inspect(vec!["relative.jpg".into()]).is_err());
    }
}
