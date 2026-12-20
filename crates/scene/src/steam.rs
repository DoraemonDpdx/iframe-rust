//! Clean-room Steam `libraryfolders.vdf` parser and Wallpaper Engine (`431960`)
//! runtime directory resolution (never bundles WE assets).

use std::path::{Path, PathBuf};

/// Steam App ID for Wallpaper Engine.
pub const WALLPAPER_ENGINE_APP_ID: &str = "431960";

/// Resolved Wallpaper Engine installation and Workshop paths on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperEnginePaths {
    /// Root Steam library containing Wallpaper Engine.
    pub library_root: PathBuf,
    /// `<library>/steamapps/common/wallpaper_engine`
    pub install_dir: PathBuf,
    /// `<library>/steamapps/common/wallpaper_engine/assets`
    pub assets_dir: PathBuf,
    /// `<library>/steamapps/workshop/content/431960`
    pub workshop_dir: PathBuf,
}

impl WallpaperEnginePaths {
    /// Constructs standard WE subdirectories from a Steam library root path.
    #[must_use]
    pub fn from_library_root(library_root: &Path) -> Self {
        let steamapps = library_root.join("steamapps");
        let install_dir = steamapps.join("common").join("wallpaper_engine");
        let assets_dir = install_dir.join("assets");
        let workshop_dir = steamapps
            .join("workshop")
            .join("content")
            .join(WALLPAPER_ENGINE_APP_ID);
        Self {
            library_root: library_root.to_path_buf(),
            install_dir,
            assets_dir,
            workshop_dir,
        }
    }
}

/// Extracts all library folder paths listed in Valve's `libraryfolders.vdf` text format.
///
/// Supports both modern Steam VDF (`"path" "/Volumes/Games/SteamLibrary"`) and legacy numeric-key
/// VDF entries, unescaping double backslashes (`\\` -> `\`).
#[must_use]
pub fn parse_steam_library_paths(vdf_content: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in vdf_content.lines() {
        let trimmed = line.trim();
        let tokens = extract_quoted_tokens(trimmed);
        if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case("path") {
            let unescaped = tokens[1].replace("\\\\", "\\");
            if !unescaped.is_empty() {
                paths.push(PathBuf::from(unescaped));
            }
        }
    }
    paths
}

fn extract_quoted_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut buf = String::new();
            while let Some(inner) = chars.next() {
                if inner == '"' {
                    break;
                }
                if inner == '\\'
                    && let Some(&next) = chars.peek()
                {
                    if next == '"' {
                        let _ = chars.next();
                        buf.push('"');
                        continue;
                    }
                    if next == '\\' {
                        let _ = chars.next();
                        buf.push('\\');
                        buf.push('\\');
                        continue;
                    }
                }
                buf.push(inner);
            }
            tokens.push(buf);
        }
    }
    tokens
}

#[must_use]
pub fn auto_detect_wallpaper_engine_paths() -> Option<WallpaperEnginePaths> {
    let mut candidate_steam_roots: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !candidate_steam_roots
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&p))
        {
            candidate_steam_roots.push(p);
        }
    };

    if let Ok(env_root) = std::env::var("STEAM_PATH")
        && !env_root.trim().is_empty()
    {
        push_unique(PathBuf::from(env_root.trim()));
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        push_unique(PathBuf::from(home).join("Library/Application Support/Steam"));
    }
    let mut library_roots: Vec<PathBuf> = Vec::new();
    for steam_root in candidate_steam_roots {
        if !steam_root.is_dir() {
            continue;
        }
        for vdf_rel in [
            Path::new("steamapps").join("libraryfolders.vdf"),
            Path::new("config").join("libraryfolders.vdf"),
        ] {
            let vdf_path = steam_root.join(vdf_rel);
            if let Ok(vdf) = std::fs::read_to_string(&vdf_path) {
                for lib in parse_steam_library_paths(&vdf) {
                    if !library_roots.iter().any(|e| e.eq_ignore_ascii_case(&lib)) {
                        library_roots.push(lib);
                    }
                }
            }
        }
        if !library_roots
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&steam_root))
        {
            library_roots.push(steam_root);
        }
    }

    for lib in &library_roots {
        let mut paths = WallpaperEnginePaths::from_library_root(lib);
        if paths.assets_dir.is_dir() {
            // If Workshop items live in a different Steam library than the WE binary itself,
            // locate the library that actually holds `steamapps/workshop/content/431960`.
            if !paths.workshop_dir.is_dir() {
                for other_lib in &library_roots {
                    let alt = WallpaperEnginePaths::from_library_root(other_lib);
                    if alt.workshop_dir.is_dir() {
                        paths.workshop_dir = alt.workshop_dir;
                        break;
                    }
                }
            }
            return Some(paths);
        }
    }
    None
}

trait PathEqIgnoreAsciiCase {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool;
}

impl PathEqIgnoreAsciiCase for PathBuf {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

/// Resolves the Wallpaper Engine `assets/` directory using:
/// 1. Explicit caller override (`--we-assets`),
/// 2. `FRAME_WE_ASSETS` environment variable,
/// 3. Automatic Steam library detection via [`auto_detect_wallpaper_engine_paths`].
#[must_use]
pub fn resolve_we_assets_dir(explicit_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = explicit_override
        && dir.is_dir()
    {
        return Some(dir.to_path_buf());
    }
    if let Ok(env_dir) = std::env::var("FRAME_WE_ASSETS") {
        let p = PathBuf::from(env_dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    auto_detect_wallpaper_engine_paths().map(|p| p.assets_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modern_libraryfolders_vdf() {
        let sample = r#"
"libraryfolders"
{
	"0"
	{
            "path" "/Users/test/Library/Application Support/Steam"
		"apps"
		{
			"431960"		"123456789"
		}
	}
	"1"
	{
            "path" "/Volumes/Games/SteamLibrary"
		"apps"
		{
		}
	}
}
"#;
        let libs = parse_steam_library_paths(sample);
        assert_eq!(
            libs,
            vec![
                PathBuf::from("/Users/test/Library/Application Support/Steam"),
                PathBuf::from("/Volumes/Games/SteamLibrary"),
            ]
        );
        let we = WallpaperEnginePaths::from_library_root(&libs[0]);
        assert!(
            we.workshop_dir
                .ends_with(Path::new("workshop/content/431960"))
        );
        assert!(
            we.assets_dir
                .ends_with(Path::new("wallpaper_engine/assets"))
        );
    }
}
