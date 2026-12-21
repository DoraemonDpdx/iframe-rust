#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
compile_error!("frame-macos requires Apple Silicon");
#[allow(dead_code)]
mod archive;
#[cfg(target_os = "macos")]
mod capture;
#[allow(dead_code)]
mod catalog;
#[cfg(target_os = "macos")]
mod desktop;
#[cfg(target_os = "macos")]
mod engine;
#[allow(dead_code)]
mod sources;

use std::{
    error::Error,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Debug, PartialEq)]
enum Wallpaper {
    Embedded(&'static str),
    Web(PathBuf, PathBuf),
    Video(PathBuf),
    Image(PathBuf),
    Remote(String),
    Scene(PathBuf),
    Live2D(PathBuf),
}

fn support() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("HOME").ok_or("HOME missing")?)
            .join("Library/Application Support/frame-rust"),
    )
}
fn settings_path() -> Result<PathBuf> {
    Ok(support()?.join("settings.json"))
}

fn import_path(path: PathBuf) -> Result<PathBuf> {
    if path.is_file() && archive::is_supported_archive(&path) {
        let imported =
            archive::extract_wallpaper_archive_into(&path, &support()?.join("downloads"))?;
        return Ok(imported.wallpaper_dir);
    }
    Ok(path)
}

fn resolve(input: &str) -> Result<Wallpaper> {
    resolve_inner(input, 0)
}
fn resolve_inner(input: &str, depth: u8) -> Result<Wallpaper> {
    if depth > 5 {
        return Err("Circular or deeply nested project reference".into());
    }
    if let Some(html) = catalog::catalog_html(input) {
        return Ok(Wallpaper::Embedded(html));
    }
    if input.starts_with("https://") {
        return Ok(Wallpaper::Remote(input.into()));
    }
    let path = Path::new(input).canonicalize()?;
    let root = if path.is_dir() {
        path.clone()
    } else {
        path.parent().ok_or("missing parent")?.to_owned()
    };
    let file = if path.is_dir() || path.ends_with("project.json") {
        if !root.join("project.json").is_file() {
            for name in ["scene.pkg", "scene.json", "index.html"] {
                let candidate = root.join(name);
                if candidate.is_file() {
                    return resolve_inner(candidate.to_str().ok_or("invalid path")?, depth + 1);
                }
            }
            let models = std::fs::read_dir(&root)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".model3.json")
                })
                .collect::<Vec<_>>();
            if models.len() == 1 {
                return Ok(Wallpaper::Live2D(models[0].clone()));
            }
        }
        let mut project = frame_scene::WallpaperProject::load_or_infer_from_dir(&root)
            .ok_or("Could not identify wallpaper project")?;
        if project.wallpaper_type() == frame_scene::WallpaperType::Preset {
            let id = project.preset_target().ok_or("Missing preset dependency")?;
            if !id.bytes().all(|c| c.is_ascii_digit()) {
                return Err("Expected a Workshop item ID".into());
            }
            let sibling = root.parent().ok_or("Missing Workshop library")?.join(id);
            if !sibling.is_dir() {
                return Err(format!("Install Workshop dependency {id} next to this preset").into());
            }
            return resolve_inner(sibling.to_str().ok_or("invalid preset path")?, depth + 1);
        }
        project.file = project.file.replace('\\', "/");
        let mut entry = project.resolve_entry_path(&root)?;
        if !entry.exists() && project.wallpaper_type() == frame_scene::WallpaperType::Scene {
            entry = if entry.with_extension("pkg").is_file() {
                entry.with_extension("pkg")
            } else {
                root.join("scene.pkg")
            };
        }
        let entry = entry.canonicalize()?;
        if !entry.starts_with(&root) {
            return Err("project entry escapes its folder".into());
        }
        if project.wallpaper_type() == frame_scene::WallpaperType::Scene
            && entry.is_file()
            && entry
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Ok(Wallpaper::Scene(entry));
        }
        entry
    } else {
        path
    };
    if !file.is_file() {
        return Err("expected a wallpaper file".into());
    }
    Ok(
        match file
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "pkg" => Wallpaper::Scene(file),
            "json"
                if file
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with(".model3.json") =>
            {
                Wallpaper::Live2D(file)
            }
            "json" if file.ends_with("scene.json") => Wallpaper::Scene(file),
            "htm" | "html" | "webm" => Wallpaper::Web(file, root),
            "mp4" | "m4v" | "mov" => Wallpaper::Video(file),
            "png" | "bmp" | "jpg" | "jpeg" | "gif" | "heic" | "tiff" | "webp" => {
                Wallpaper::Image(file)
            }
            _ => return Err("unsupported wallpaper format on macOS".into()),
        },
    )
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut settings = frame_scene::AppSettings::load_or_default(&settings_path()?)?;
    let arg = args.next().filter(|s| !s.starts_with("-psn_"));
    let input = arg.clone().unwrap_or_default();
    if input == "--search" || input == "--download" {
        let provider = args.next().ok_or("expected wallhaven, nasa or wikimedia")?;
        let search = args.next().unwrap_or_default();
        let query = sources::ExternalSourceQuery {
            source: provider,
            search,
            sort: String::new(),
            resolution: String::new(),
            hide_anime: false,
            page: 1,
        };
        let page = sources::fetch_external_source_page(&query, &Default::default());
        if let Some(err) = page.error {
            return Err(err.into());
        }
        if input == "--search" {
            for item in page.items {
                println!("{}  {}  {}", item.id, item.title, item.source_url)
            }
        } else {
            let id = args.next().ok_or("expected result ID")?;
            let item = page
                .items
                .iter()
                .find(|i| i.id == id)
                .ok_or("ID missing from current results")?;
            let path = sources::download_external_wallpaper(item)?;
            println!("{}", path.display());
        }
        return Ok(());
    }
    if args.next().is_some() {
        return Err("expected one wallpaper source".into());
    }
    match input.as_str() {
        "--library" => {
            for entry in frame_scene::scan_wallpaper_library(
                &settings.extra_library_dirs,
                settings.we_assets_override.as_deref(),
            )
            .entries
            {
                println!(
                    "{}  {}  {}",
                    entry.type_label(),
                    entry.title,
                    entry.dir.display()
                );
            }
            return Ok(());
        }
        "--list" => {
            for item in catalog::list_free_catalog(&Default::default()) {
                println!("{:25} {}", item.id, item.title)
            }
            return Ok(());
        }
        "--help" | "-h" => {
            println!(
                "frame-macos [--list | --library | CATALOG_ID | FILE | PROJECT_FOLDER | HTTPS_URL]\nframe-macos --search PROVIDER QUERY\nframe-macos --download PROVIDER QUERY ID\nRestores saved wallpapers or starts with aurora-borealis."
            );
            return Ok(());
        }
        _ => {}
    }
    if let Some(input) = arg {
        let key = if input.starts_with("https://") || catalog::catalog_html(&input).is_some() {
            PathBuf::from(input)
        } else {
            import_path(Path::new(&input).canonicalize()?)?
        };
        resolve(key.to_str().ok_or("Invalid path")?)?;
        settings.monitors.clear();
        settings.set_monitor_wallpaper("default", key);
    }
    #[cfg(target_os = "macos")]
    return desktop::run(settings);
    #[cfg(not(target_os = "macos"))]
    {
        drop(settings);
        Err("desktop playback requires macOS".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_and_limits() -> Result<()> {
        let root = std::env::temp_dir().join(format!("frame-presets-{}", std::process::id()));
        let first = root.join("1");
        let second = root.join("2");
        std::fs::create_dir_all(&first)?;
        std::fs::create_dir_all(&second)?;
        std::fs::write(
            first.join("project.json"),
            r#"{"title":"first","type":"preset","dependency":"2"}"#,
        )?;
        std::fs::write(
            second.join("project.json"),
            r#"{"title":"second","type":"preset","dependency":"1"}"#,
        )?;
        let input = first.to_str().unwrap();
        assert!(resolve(input).is_err());
        std::fs::write(
            second.join("project.json"),
            r#"{"title":"base","type":"web","file":"index.html"}"#,
        )?;
        std::fs::write(second.join("index.html"), "")?;
        assert!(matches!(resolve(input)?, Wallpaper::Web(..)));
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
    #[test]
    fn catalog_overrides() {
        let key = Path::new("aurora-borealis");
        let mut settings = frame_scene::AppSettings::default();
        settings.set_property_overrides_for_path(
            key,
            [("speed".to_owned(), serde_json::json!(2))].into(),
        );
        let props = properties(key, &settings);
        assert_eq!(props["speed"]["type"], "slider");
        assert_eq!(props["speed"]["value"], 2);
        assert_eq!(props["stars"]["value"], 120);
    }
    #[test]
    fn scene_and_model() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("frame-scenes-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let dir = dir.canonicalize()?;
        let model = dir.join("avatar.model3.json");
        std::fs::write(&model, "{}")?;
        assert_eq!(resolve(dir.to_str().unwrap())?, Wallpaper::Live2D(model));
        let pkg = dir.join("scene.pkg");
        std::fs::write(&pkg, "")?;
        std::fs::write(
            dir.join("project.json"),
            r#"{"title":"test","type":"scene","file":"scene.json"}"#,
        )?;
        assert_eq!(resolve(dir.to_str().unwrap())?, Wallpaper::Scene(pkg));
        let loose = dir.join("custom.json");
        std::fs::write(&loose, "{}")?;
        std::fs::write(
            dir.join("project.json"),
            r#"{"title":"test","type":"scene","file":"custom.json"}"#,
        )?;
        assert_eq!(resolve(dir.to_str().unwrap())?, Wallpaper::Scene(loose));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn sources() -> Result<()> {
        for item in catalog::list_free_catalog(&Default::default()) {
            assert!(
                matches!(resolve(&item.id)?,Wallpaper::Embedded(html) if html.contains("<script>"))
            );
        }
        assert!(matches!(
            resolve("https://example.org")?,
            Wallpaper::Remote(_)
        ));
        let dir = std::env::temp_dir().join(format!("frame-test-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let dir = dir.canonicalize()?;
        let manifest = dir.join("project.json");
        for (name, expected) in [
            (
                "page.HTML",
                Wallpaper::Web(dir.join("page.HTML"), dir.clone()),
            ),
            ("clip.mov", Wallpaper::Video(dir.join("clip.mov"))),
            ("still.png", Wallpaper::Image(dir.join("still.png"))),
        ] {
            std::fs::write(dir.join(name), "")?;
            std::fs::write(
                &manifest,
                format!(r#"{{"title":"test","type":"web","file":"{name}"}}"#),
            )?;
            assert_eq!(resolve(dir.to_str().unwrap())?, expected);
        }
        std::fs::write(
            manifest,
            r#"{"title":"test","type":"web","file":"../outside.html"}"#,
        )?;
        assert!(resolve(dir.to_str().unwrap()).is_err());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

#[cfg(any(target_os = "macos", test))]
fn properties(key: &Path, settings: &frame_scene::AppSettings) -> serde_json::Value {
    let project = key
        .to_str()
        .and_then(catalog::catalog_project)
        .and_then(|s| frame_scene::WallpaperProject::parse_str(s).ok())
        .or_else(|| {
            frame_scene::WallpaperProject::load_from_dir(if key.is_dir() {
                key
            } else {
                key.parent()?
            })
            .ok()
        });
    let mut result = serde_json::json!({});
    if let Some(project) = project {
        for (name, property) in project.all_properties() {
            result[name] = serde_json::json!(property);
        }
    }
    for (name, value) in settings.property_overrides_for_path(key) {
        result[&name]["value"] = value;
    }
    result
}

#[cfg(any(test, target_os = "macos"))]
fn managed_still(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root)
        && path.extension().is_some_and(|ext| ext == "png")
        && path
            .file_name()
            .is_some_and(|f| f.to_string_lossy().starts_with("Frame-"))
}

#[cfg(any(test, target_os = "macos"))]
fn original_wallpaper(root: &Path, current: Option<&Path>) -> Result<Option<PathBuf>> {
    let Some(path) = current else { return Ok(None) };
    if !managed_still(root, path) {
        return Ok(Some(path.to_owned()));
    }
    match std::fs::read(path.with_extension("json")) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(any(test, target_os = "macos"))]
#[derive(Default)]
struct Session {
    locked: bool,
    asleep: bool,
    switched: bool,
}
#[cfg(any(test, target_os = "macos"))]
impl Session {
    const EVENTS: [&'static str; 4] = [
        "NSWorkspaceScreensDidSleepNotification",
        "NSWorkspaceScreensDidWakeNotification",
        "NSWorkspaceSessionDidResignActiveNotification",
        "NSWorkspaceSessionDidBecomeActiveNotification",
    ];
    fn notify(&mut self, name: &str) {
        match Self::EVENTS.iter().position(|&s| s == name) {
            Some(0) => self.asleep = true,
            Some(1) => self.asleep = false,
            Some(2) => self.switched = true,
            Some(3) => self.switched = false,
            _ => {}
        }
    }
    fn inactive(&self) -> bool {
        self.locked || self.asleep || self.switched
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    #[test]
    fn waking_cannot_resume_a_locked_or_switched_session() {
        let mut state = Session {
            locked: true,
            ..Default::default()
        };
        state.notify(Session::EVENTS[0]);
        state.notify(Session::EVENTS[1]);
        assert!(state.inactive());
        state.notify(Session::EVENTS[2]);
        state.locked = false;
        assert!(state.inactive());
        state.notify(Session::EVENTS[3]);
        assert!(!state.inactive());
    }

    #[test]
    fn repeated_snapshots_keep_the_original_picture() -> Result<()> {
        let root = std::env::temp_dir().join(format!("frame-restore-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let still = root.join("Frame-test.png");
        let picture = Path::new("/Users/test/Pictures/Coast.jpg");
        assert!(!managed_still(&root, Path::new("/tmp/Frame-test.png")));
        assert_eq!(
            original_wallpaper(&root, Some(picture))?.as_deref(),
            Some(picture)
        );
        assert_eq!(original_wallpaper(&root, Some(&still))?, None);
        std::fs::write(still.with_extension("json"), serde_json::to_vec(picture)?)?;
        assert_eq!(
            original_wallpaper(&root, Some(&still))?.as_deref(),
            Some(picture)
        );
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
