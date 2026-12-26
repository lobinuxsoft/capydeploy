//! File dialog Tauri commands.

use crate::types::ArtworkFileResultDto;

#[tauri::command]
pub async fn select_folder(app: tauri::AppHandle) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    let path = app.dialog().file().blocking_pick_folder();

    match path {
        Some(p) => Ok(p.to_string()),
        None => Ok(String::new()),
    }
}

#[tauri::command]
pub async fn select_artwork_file(app: tauri::AppHandle) -> Result<ArtworkFileResultDto, String> {
    use tauri_plugin_dialog::DialogExt;
    let path = app
        .dialog()
        .file()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "ico"])
        .blocking_pick_file();

    match path {
        Some(p) => {
            let path = p.to_string();
            let image = read_local_image(&path).await?;
            Ok(ArtworkFileResultDto {
                path,
                data_uri: image.data_uri(),
                content_type: image.content_type.into(),
                size: image.data.len() as u64,
            })
        }
        None => Err("no file selected".into()),
    }
}

/// An image picked from this computer.
pub(super) struct LocalImage {
    content_type: &'static str,
    data: Vec<u8>,
}

impl LocalImage {
    pub(super) fn data_uri(&self) -> String {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&self.data);
        format!("data:{};base64,{b64}", self.content_type)
    }
}

/// Reads an artwork file, refusing anything that isn't one of the image types
/// the file picker offers.
pub(super) async fn read_local_image(path: &str) -> Result<LocalImage, String> {
    let content_type = image_content_type(path).ok_or("not a supported image")?;
    let data = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    Ok(LocalImage { content_type, data })
}

/// Content type from the file extension, whatever its case.
fn image_content_type(path: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "ico" => Some("image/vnd.microsoft.icon"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_type_ignores_the_case_and_refuses_other_files() {
        assert_eq!(image_content_type("/a/COVER.PNG"), Some("image/png"));
        assert_eq!(image_content_type("/a/b.jpeg"), Some("image/jpeg"));
        assert_eq!(image_content_type("/a/.ssh/id_ed25519"), None);
        assert_eq!(image_content_type("/a/notes.txt"), None);
    }

    #[test]
    fn the_frontend_gets_the_field_name_it_reads() {
        let dto = ArtworkFileResultDto {
            path: "/a.png".into(),
            data_uri: "data:x".into(),
            content_type: "image/png".into(),
            size: 1,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["dataURI"], "data:x");
        assert_eq!(json["contentType"], "image/png");
    }
}
