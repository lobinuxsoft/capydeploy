use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use capydeploy_protocol::{ShortcutConfig, ShortcutInfo};
use crc32fast::Hasher;

use crate::SteamError;
use crate::paths::{ArtworkType, Paths};
use crate::vdf_tree;

/// Handles Steam shortcut operations and artwork management.
pub struct ShortcutManager {
    paths: Paths,
}

impl ShortcutManager {
    /// Creates a new `ShortcutManager` with auto-detected Steam paths.
    pub fn new() -> Result<Self, SteamError> {
        Ok(Self {
            paths: Paths::new()?,
        })
    }

    /// Creates a `ShortcutManager` with custom paths.
    pub fn with_paths(paths: Paths) -> Self {
        Self { paths }
    }

    /// Returns the shortcuts.vdf path for a user.
    pub fn shortcuts_path(&self, user_id: &str) -> String {
        self.paths
            .shortcuts_path(user_id)
            .to_string_lossy()
            .into_owned()
    }

    /// Returns the grid artwork directory for a user.
    pub fn grid_dir(&self, user_id: &str) -> String {
        self.paths.grid_dir(user_id).to_string_lossy().into_owned()
    }

    /// Creates the grid directory if it doesn't exist.
    pub fn ensure_grid_dir(&self, user_id: &str) -> Result<(), SteamError> {
        self.paths.ensure_grid_dir(user_id)
    }

    /// Returns all artwork paths for a shortcut.
    pub fn artwork_paths(&self, user_id: &str, app_id: u32) -> HashMap<ArtworkType, String> {
        let mut map = HashMap::new();
        for &art_type in ArtworkType::all() {
            let path = self.paths.artwork_path(user_id, app_id, art_type, "png");
            map.insert(art_type, path.to_string_lossy().into_owned());
        }
        map
    }

    /// Finds existing artwork files for an app ID.
    pub fn find_existing_artwork(
        &self,
        user_id: &str,
        app_id: u32,
    ) -> Result<HashMap<ArtworkType, String>, SteamError> {
        let grid_dir = self.paths.grid_dir(user_id);
        let mut result = HashMap::new();

        let extensions = ["png", "jpg", "jpeg", "ico"];
        let art_types = [
            (ArtworkType::Grid, format!("{app_id}")),
            (ArtworkType::Hero, format!("{app_id}_hero")),
            (ArtworkType::Logo, format!("{app_id}_logo")),
            (ArtworkType::Icon, format!("{app_id}_icon")),
            (ArtworkType::Portrait, format!("{app_id}p")),
        ];

        for (art_type, base_name) in &art_types {
            for ext in &extensions {
                let path = grid_dir.join(format!("{base_name}.{ext}"));
                if path.exists() {
                    result.insert(*art_type, path.to_string_lossy().into_owned());
                    break;
                }
            }
        }

        Ok(result)
    }

    /// Saves artwork data to the appropriate path.
    pub fn save_artwork(
        &self,
        user_id: &str,
        app_id: u32,
        art_type: ArtworkType,
        data: &[u8],
        ext: &str,
    ) -> Result<(), SteamError> {
        self.write_artwork(user_id, app_id, art_type, data, ext)
            .map(|_| ())
    }

    /// Writes a shortcut's icon to `{appid}_icon.<ext>` and returns its path.
    ///
    /// The icon is not a `SetCustomArtworkForApp` slot (#271): Steam reads it
    /// from this file through the `icon` field set by [`Self::set_shortcut_icon`].
    pub fn save_icon(
        &self,
        user_id: &str,
        app_id: u32,
        data: &[u8],
        ext: &str,
    ) -> Result<PathBuf, SteamError> {
        self.write_artwork(user_id, app_id, ArtworkType::Icon, data, ext)
    }

    /// Points the shortcut's `icon` field in shortcuts.vdf at `icon_path`.
    ///
    /// Returns `Ok(false)` when shortcuts.vdf or the shortcut is not on disk
    /// yet: Steam flushes a new shortcut late, so callers retry.
    pub fn set_shortcut_icon(
        &self,
        user_id: &str,
        app_id: u32,
        icon_path: &str,
    ) -> Result<bool, SteamError> {
        let vdf_path = self.paths.shortcuts_path(user_id);
        let data = match fs::read(&vdf_path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(SteamError::Io(format!("failed to read shortcuts.vdf: {e}"))),
        };
        let mut tree = vdf_tree::parse_tree(&data)?;
        if !vdf_tree::set_shortcut_icon(&mut tree, app_id, icon_path) {
            return Ok(false);
        }

        // Write next to it and rename, so Steam never reads a half-written file.
        let tmp = vdf_path.with_extension("vdf.capydeploy-tmp");
        fs::write(&tmp, vdf_tree::write_tree(&tree))
            .map_err(|e| SteamError::Io(format!("failed to write shortcuts.vdf: {e}")))?;
        fs::rename(&tmp, &vdf_path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            SteamError::Io(format!("failed to replace shortcuts.vdf: {e}"))
        })?;
        Ok(true)
    }

    fn write_artwork(
        &self,
        user_id: &str,
        app_id: u32,
        art_type: ArtworkType,
        data: &[u8],
        ext: &str,
    ) -> Result<PathBuf, SteamError> {
        self.ensure_grid_dir(user_id)?;

        let ext = ext.trim_start_matches('.');
        let ext = if ext.is_empty() { "png" } else { ext };

        let path = self.paths.artwork_path(user_id, app_id, art_type, ext);
        fs::write(&path, data)
            .map_err(|e| SteamError::Io(format!("failed to write artwork: {e}")))?;
        Ok(path)
    }

    /// Removes all artwork for an app ID.
    pub fn delete_artwork(&self, user_id: &str, app_id: u32) -> Result<(), SteamError> {
        let existing = self.find_existing_artwork(user_id, app_id)?;
        for path in existing.values() {
            if let Err(e) = fs::remove_file(path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(SteamError::Io(format!("failed to remove {path}: {e}")));
            }
        }
        Ok(())
    }
}

/// Generates a Steam shortcut app ID from executable path and name.
///
/// Matches Steam's algorithm: `CRC32(exe + name) | 0x80000000 | 0x02000000`.
pub fn generate_app_id(exe: &str, name: &str) -> u32 {
    let key = format!("{exe}{name}");
    let mut hasher = Hasher::new();
    hasher.update(key.as_bytes());
    let crc = hasher.finalize();
    (crc | 0x80000000) | 0x02000000
}

/// Converts a `ShortcutConfig` to a `ShortcutInfo`.
pub fn convert_to_shortcut_info(cfg: &ShortcutConfig) -> ShortcutInfo {
    ShortcutInfo {
        app_id: generate_app_id(&cfg.exe, &cfg.name),
        name: cfg.name.clone(),
        exe: cfg.exe.clone(),
        start_dir: cfg.start_dir.clone(),
        launch_options: cfg.launch_options.clone(),
        tags: cfg.tags.clone(),
        last_played: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_app_id_deterministic() {
        let id1 = generate_app_id("/usr/bin/game", "My Game");
        let id2 = generate_app_id("/usr/bin/game", "My Game");
        assert_eq!(id1, id2);
    }

    #[test]
    fn generate_app_id_high_bits_set() {
        let id = generate_app_id("/bin/test", "Test");
        // Must have bits 0x80000000 and 0x02000000 set
        assert_ne!(id & 0x80000000, 0);
        assert_ne!(id & 0x02000000, 0);
    }

    #[test]
    fn generate_app_id_different_inputs() {
        let id1 = generate_app_id("/bin/a", "Game A");
        let id2 = generate_app_id("/bin/b", "Game B");
        assert_ne!(id1, id2);
    }

    /// Minimal shortcuts.vdf with one shortcut.
    fn shortcuts_vdf(app_id: u32) -> Vec<u8> {
        let mut d = vec![0x00];
        d.extend_from_slice(b"shortcuts\0");
        d.push(0x00);
        d.extend_from_slice(b"0\0");
        d.push(0x02);
        d.extend_from_slice(b"appid\0");
        d.extend_from_slice(&(app_id as i32).to_le_bytes());
        d.push(0x01);
        d.extend_from_slice(b"AppName\0Game\0");
        d.extend_from_slice(&[0x08, 0x08, 0x08]);
        d
    }

    fn temp_manager(name: &str) -> (ShortcutManager, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("capydeploy-steam-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("userdata/1/config")).unwrap();
        (ShortcutManager::with_paths(Paths::with_base(&base)), base)
    }

    #[test]
    fn icon_goes_to_file_and_vdf() {
        let (sm, base) = temp_manager("icon");
        let app_id = 0x9234_5678;
        let vdf = base.join("userdata/1/config/shortcuts.vdf");

        // Steam has not flushed the shortcut yet.
        assert!(!sm.set_shortcut_icon("1", app_id, "/x.png").unwrap());
        fs::write(&vdf, shortcuts_vdf(0x8000_0001)).unwrap();
        assert!(!sm.set_shortcut_icon("1", app_id, "/x.png").unwrap());

        fs::write(&vdf, shortcuts_vdf(app_id)).unwrap();
        let path = sm.save_icon("1", app_id, b"img", "png").unwrap();
        assert!(path.ends_with(format!("grid/{app_id}_icon.png")));
        assert_eq!(fs::read(&path).unwrap(), b"img");

        let icon = path.to_string_lossy().into_owned();
        assert!(sm.set_shortcut_icon("1", app_id, &icon).unwrap());
        let tree = vdf_tree::parse_tree(&fs::read(&vdf).unwrap()).unwrap();
        let Some(vdf_tree::VdfValue::Map(sc)) = vdf_tree::get(&tree, "shortcuts") else {
            panic!("no shortcuts");
        };
        let Some((_, vdf_tree::VdfValue::Map(entry))) = sc.first() else {
            panic!("no entry");
        };
        assert_eq!(
            vdf_tree::get(entry, "icon"),
            Some(&vdf_tree::VdfValue::Str(icon.into_bytes()))
        );
        assert_eq!(
            vdf_tree::get(entry, "AppName"),
            Some(&vdf_tree::VdfValue::Str(b"Game".to_vec()))
        );
        // The landscape slot (`{appid}.png`) is never touched.
        assert!(
            !base
                .join(format!("userdata/1/config/grid/{app_id}.png"))
                .exists()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn convert_to_shortcut_info_basic() {
        let cfg = ShortcutConfig {
            name: "Test".into(),
            exe: "/bin/test".into(),
            start_dir: "/home".into(),
            launch_options: "--fullscreen".into(),
            tags: vec!["RPG".into()],
            artwork: None,
        };
        let info = convert_to_shortcut_info(&cfg);
        assert_eq!(info.name, "Test");
        assert_eq!(info.exe, "/bin/test");
        assert_eq!(info.app_id, generate_app_id("/bin/test", "Test"));
        assert_eq!(info.tags, vec!["RPG"]);
        assert_eq!(info.last_played, 0);
    }
}
