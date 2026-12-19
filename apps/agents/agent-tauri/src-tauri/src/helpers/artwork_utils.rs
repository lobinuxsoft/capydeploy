/// Parses an artwork type string ("grid", "hero", etc.) into the crate enum.
///
/// The Hub's names and the Steam crate's names are crossed: the Hub sends
/// `grid` for the vertical cover (600x900) and `banner` for the landscape
/// capsule, while `ArtworkType::Portrait` writes `{appid}p.<ext>` (vertical)
/// and `ArtworkType::Grid` writes `{appid}.<ext>` (landscape). Same mapping as
/// `artwork_type_to_cef_asset` and the Decky plugin (#283).
pub(crate) fn parse_artwork_type(s: &str) -> Option<capydeploy_steam::ArtworkType> {
    match s {
        "grid" | "portrait" => Some(capydeploy_steam::ArtworkType::Portrait),
        "banner" => Some(capydeploy_steam::ArtworkType::Grid),
        "hero" => Some(capydeploy_steam::ArtworkType::Hero),
        "logo" => Some(capydeploy_steam::ArtworkType::Logo),
        "icon" => Some(capydeploy_steam::ArtworkType::Icon),
        _ => None,
    }
}

/// Extracts a file extension from an image MIME type.
pub(crate) fn ext_from_content_type(ct: &str) -> &str {
    match ct {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        _ => "png",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capydeploy_steam::{ArtworkType, Paths};

    /// File name the filesystem path writes in `config/grid/` for a Hub type.
    fn filename_for(hub_type: &str) -> String {
        let art = parse_artwork_type(hub_type).expect("known artwork type");
        Paths::with_base("/steam")
            .artwork_path("1", 42, art, "png")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn hub_grid_is_the_vertical_cover() {
        assert_eq!(parse_artwork_type("grid"), Some(ArtworkType::Portrait));
        assert_eq!(filename_for("grid"), "42p.png");
    }

    #[test]
    fn hub_banner_is_the_landscape_capsule() {
        assert_eq!(parse_artwork_type("banner"), Some(ArtworkType::Grid));
        assert_eq!(filename_for("banner"), "42.png");
    }

    #[test]
    fn other_types_keep_their_suffix() {
        assert_eq!(filename_for("portrait"), "42p.png");
        assert_eq!(filename_for("hero"), "42_hero.png");
        assert_eq!(filename_for("logo"), "42_logo.png");
        assert_eq!(filename_for("icon"), "42_icon.png");
        assert_eq!(parse_artwork_type("unknown"), None);
    }

    #[test]
    fn filesystem_and_cef_agree() {
        // grid → vertical in both paths; banner → landscape in both paths.
        assert_eq!(capydeploy_steam::artwork_type_to_cef_asset("grid"), Some(0));
        assert_eq!(filename_for("grid"), "42p.png");
        assert_eq!(
            capydeploy_steam::artwork_type_to_cef_asset("banner"),
            Some(3)
        );
        assert_eq!(filename_for("banner"), "42.png");
    }
}
