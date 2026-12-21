//! AppKit owns the event loop. All Cocoa calls occur on the initial thread.
use super::{Result, Wallpaper};
use objc2::{
    class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_foundation::{NSRect, NSString};
use std::path::Path;

#[link(name = "AppKit", kind = "framework")]
#[link(name = "AVFoundation", kind = "framework")]
#[link(name = "WebKit", kind = "framework")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
}

type Object = Retained<AnyObject>;

fn file_url(path: &Path) -> Result<Object> {
    let text = NSString::from_str(path.to_str().ok_or("invalid file path")?);
    // SAFETY: NSURL accepts a non-null NSString and returns an object.
    Ok(unsafe { msg_send![class!(NSURL), fileURLWithPath: &*text] })
}

use super::{capture::Capture, engine::Engine};
use frame_scene::{AppRuleAction, AppSettings};
use objc2::{DefinedClass, MainThreadOnly, define_class, runtime::AnyClass, sel};
use objc2_foundation::{NSObject, NSPoint, NSSize};
use std::{cell::RefCell, path::PathBuf, time::Instant};

enum Playback {
    Metal(Box<Engine>),
    Video {
        player: Object,
        _looper: Object,
        speed: f32,
    },
    Web(Object),
    Image(Object),
}

fn javascript(view: &AnyObject, code: &str) {
    let script = NSString::from_str(code);
    // SAFETY: Only WKWebView objects are passed here. No completion block.
    unsafe {
        let _: () = msg_send![view,evaluateJavaScript:&*script,completionHandler:std::ptr::null::<objc2::runtime::AnyObject>()];
    }
}

fn content(
    source: &Wallpaper,
    bounds: NSRect,
    scale: f64,
    key: &Path,
    settings: &AppSettings,
    primary: bool,
) -> Result<(Object, Playback)> {
    let display = settings.display_override_for_path(key);
    // SAFETY: Called on the main thread with 64-bit Cocoa geometry. All views
    // and players are retained through their owners or the returned pair.
    unsafe {
        match source {
            Wallpaper::Scene(_) | Wallpaper::Live2D(_) => {
                let view: Object = msg_send![msg_send![class!(NSView),alloc],initWithFrame:bounds];
                let _: () = msg_send![&*view,setWantsLayer:true];
                let size = (
                    (bounds.size.width * scale) as u32,
                    (bounds.size.height * scale) as u32,
                );
                let engine = Engine::new(view.clone(), source, size, settings, key, primary)?;
                Ok((view, Playback::Metal(Box::new(engine))))
            }
            Wallpaper::Video(path) => {
                let url = file_url(path)?;
                let item: Object = msg_send![class!(AVPlayerItem), playerItemWithURL:&*url];
                let player: Object = msg_send![class!(AVQueuePlayer), new];
                let _: () = msg_send![&*player,setMuted:true];
                let looper: Object = msg_send![class!(AVPlayerLooper),playerLooperWithPlayer:&*player,templateItem:&*item];
                let layer: Object = msg_send![class!(AVPlayerLayer),playerLayerWithPlayer:&*player];
                let gravity = NSString::from_str(match display.alignment.as_str() {
                    "contain" => "AVLayerVideoGravityResizeAspect",
                    "stretch" => "AVLayerVideoGravityResize",
                    _ => "AVLayerVideoGravityResizeAspectFill",
                });
                let _: () = msg_send![&*layer,setVideoGravity:&*gravity];
                let view: Object = msg_send![msg_send![class!(NSView),alloc],initWithFrame:bounds];
                let _: () = msg_send![&*view,setLayer:&*layer];
                let _: () = msg_send![&*view,setWantsLayer:true];

                Ok((
                    view,
                    Playback::Video {
                        player,
                        _looper: looper,
                        speed: display.playback_speed,
                    },
                ))
            }
            Wallpaper::Image(path) => {
                let url = file_url(path)?;
                let image: Option<Object> =
                    msg_send![msg_send![class!(NSImage),alloc],initWithContentsOfURL:&*url];
                let image = image.ok_or("cannot decode image")?;
                let view: Object =
                    msg_send![msg_send![class!(NSImageView),alloc],initWithFrame:bounds];
                let scaling = if display.alignment == "stretch" {
                    1usize
                } else {
                    3usize
                };
                let _: () = msg_send![&*view,setImageScaling:scaling];
                let _: () = msg_send![&*view,setAnimates:true];
                let _: () = msg_send![&*view,setImage:&*image];
                Ok((view.clone(), Playback::Image(view)))
            }
            web => {
                let config: Object = msg_send![class!(WKWebViewConfiguration), new];
                if !matches!(web, Wallpaper::Remote(_)) {
                    let controller: Object = msg_send![&*config, userContentController];
                    let properties = super::properties(key, settings);
                    if matches!(web,Wallpaper::Web(path,_) if path.extension().is_some_and(|e|e.eq_ignore_ascii_case("webm")))
                    {
                        let _: () =
                            msg_send![&*config,setMediaTypesRequiringUserActionForPlayback:0usize];
                        let js = NSString::from_str(
                            "const video=document.querySelector('video');if(video){video.loop=true;video.muted=true;video.controls=false;video.style='position:fixed;inset:0;width:100%;height:100%;object-fit:cover';video.play()}",
                        );
                        let user: Object = msg_send![msg_send![class!(WKUserScript),alloc],initWithSource:&*js,injectionTime:1isize,forMainFrameOnly:true];
                        let _: () = msg_send![&*controller,addUserScript:&*user];
                    }
                    for (when, js) in [
                        (
                            0isize,
                            "window.wallpaperRegisterAudioListener=f=>window.frameAudio=f;"
                                .to_string(),
                        ),
                        (
                            1,
                            format!(
                                "window.wallpaperPropertyListener?.applyUserProperties?.({properties})"
                            ),
                        ),
                    ] {
                        let script = NSString::from_str(&js);
                        let user: Object = msg_send![msg_send![class!(WKUserScript),alloc],initWithSource:&*script,injectionTime:when,forMainFrameOnly:true];
                        let _: () = msg_send![&*controller,addUserScript:&*user];
                    }
                }
                let view: Object = msg_send![msg_send![class!(WKWebView),alloc],initWithFrame:bounds,configuration:&*config];
                let navigation: Option<Object> = match web {
                    Wallpaper::Embedded(html) => {
                        let html = NSString::from_str(html);
                        msg_send![&*view,loadHTMLString:&*html,baseURL:std::ptr::null::<AnyObject>()]
                    }
                    Wallpaper::Remote(input) => {
                        let text = NSString::from_str(input);
                        let url: Option<Object> = msg_send![class!(NSURL),URLWithString:&*text];
                        let url = url.ok_or("invalid URL")?;
                        let request: Object = msg_send![class!(NSURLRequest),requestWithURL:&*url];
                        msg_send![&*view,loadRequest:&*request]
                    }
                    Wallpaper::Web(path, root) => {
                        let url = file_url(path)?;
                        let base = file_url(root)?;
                        msg_send![&*view,loadFileURL:&*url,allowingReadAccessToURL:&*base]
                    }
                    _ => unreachable!(),
                };
                navigation.ok_or("WebKit could not start navigation")?;
                Ok((view.clone(), Playback::Web(view)))
            }
        }
    }
}

struct Display {
    window: Object,
    frame: NSRect,
    scale: f64,
    id: String,
    key: PathBuf,
    playback: Playback,
    previous: Option<(bool, f32)>,
    covered: bool,
    primary: bool,
}
impl Display {
    fn tick(
        &mut self,
        settings: &AppSettings,
        paused: bool,
        mute: bool,
        dt: f32,
        mouse: NSPoint,
        down: bool,
        spectrum: Option<frame_audio::AudioSpectrumSnapshot>,
    ) {
        let (volume, muted) = settings.effective_audio_for_path(&self.key);
        let volume = if muted || mute || !self.primary {
            0.
        } else {
            volume as f32 / 100.
        };
        let change = self.previous != Some((paused, volume));
        self.previous = Some((paused, volume));
        let x = ((mouse.x - self.frame.origin.x) / self.frame.size.width) as f32;
        let y = 1. - ((mouse.y - self.frame.origin.y) / self.frame.size.height) as f32;
        let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
        match &mut self.playback {
            Playback::Metal(engine) => {
                if change {
                    engine.playback(paused, volume)
                }
                if !paused
                    && let Err(e) = engine.frame(
                        dt,
                        (x.clamp(0., 1.), y.clamp(0., 1.)),
                        down && inside,
                        spectrum.unwrap_or_default(),
                    )
                {
                    if change {
                        eprintln!("Render error: {e}");
                    }
                }
            }
            Playback::Video { player, speed, .. } if change => {
                // SAFETY: AVQueuePlayer is retained in Playback.
                unsafe {
                    let _: () = msg_send![&**player,setMuted:volume==0.];
                    let _: () = msg_send![&**player,setVolume:volume];
                    let rate = if paused { 0f32 } else { *speed };
                    let _: () = msg_send![&**player,setRate:rate];
                }
            }
            Playback::Image(view) if change => {
                // SAFETY: This view is an NSImageView.
                unsafe {
                    let _: () = msg_send![&**view,setAnimates:!paused];
                }
            }
            Playback::Web(view) => {
                // SAFETY: Defer playback changes until WKWebView commits the page.
                let loading: bool = unsafe { msg_send![&**view, isLoading] };
                if loading {
                    self.previous = None;
                    return;
                }
                if change {
                    javascript(
                        view,
                        &format!(
                            "window.wallpaperPropertyListener?.setPaused?.({paused});document.getAnimations().forEach(a=>a.{}());document.querySelectorAll('video,audio').forEach(m=>{{m.volume={volume};if({paused}&&!m.paused){{m.dataset.framePaused='1';m.pause()}}else if(!{paused}&&m.dataset.framePaused){{delete m.dataset.framePaused;m.play()}}}})",
                            if paused { "pause" } else { "play" }
                        ),
                    );
                }
                if !paused
                    && !self.key.to_string_lossy().starts_with("https://")
                    && let Some(audio) = spectrum
                {
                    javascript(
                        view,
                        &format!("window.frameAudio?.({:?})", audio.to_we_web_128()),
                    );
                }
            }
            _ => {}
        }
    }
}

struct State {
    displays: Vec<Display>,
    settings: AppSettings,
    capture: Option<Capture>,
    paused: bool,
    session: crate::Session,
    resume_capture: bool,
    policy_pause: bool,
    policy_mute: bool,
    last: Instant,
    policy_time: Instant,
    rotated: Instant,
    target: Option<usize>,
    library: Vec<(String, PathBuf)>,
}
impl State {
    fn save(&self) -> Result<()> {
        self.settings.save(&super::settings_path()?)?;
        Ok(())
    }
    fn current(&self) -> &Path {
        &self.displays[self.target.unwrap_or(0)].key
    }
    fn apply(&mut self, key: PathBuf) -> Result<()> {
        let key = super::import_path(key)?;
        let source = super::resolve(key.to_str().ok_or("Invalid path")?)?;
        let mut pending = Vec::new();
        for (i, d) in self.displays.iter().enumerate() {
            if self.target.is_none_or(|idx| i == idx) {
                let primary = pending.is_empty();
                let (view, playback) = content(
                    &source,
                    NSRect::new(Default::default(), d.frame.size),
                    d.scale,
                    &key,
                    &self.settings,
                    primary,
                )?;
                pending.push((i, view, playback, primary));
            }
        }
        if self.target.is_none() {
            self.settings.monitors.clear();
            self.settings.set_monitor_wallpaper("default", key.clone());
        }
        for (i, view, playback, primary) in pending {
            let d = &mut self.displays[i];
            // SAFETY: The window retains this new content view before the old playback drops.
            unsafe {
                let _: () = msg_send![&*d.window,setContentView:&*view];
            }
            d.key = key.clone();
            d.playback = playback;
            d.previous = None;
            d.primary = primary;
            if self.target.is_some() {
                self.settings.set_monitor_wallpaper(&d.id, key.clone());
            }
        }
        if !self.library.iter().any(|(_, path)| *path == key) {
            self.settings.add_imported_wallpaper(key.clone());
            self.library.push((
                key.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                key,
            ));
        }
        self.rotated = Instant::now();
        self.save()
    }
    fn next(&mut self) -> Result<()> {
        let playlist = self
            .settings
            .playlists
            .iter()
            .find(|p| Some(&p.id) == self.settings.active_playlist_id.as_ref());
        let choices: Vec<_> = self
            .library
            .iter()
            .filter(|(_, p)| {
                (!self.settings.playlist_favorites_only || self.settings.is_favorite(p))
                    && playlist.is_none_or(|list| {
                        list.items
                            .contains(&frame_scene::normalize_wallpaper_key(p))
                    })
            })
            .map(|(_, p)| p)
            .collect();
        if choices.is_empty() {
            return Err("No wallpapers in this playlist".into());
        }
        let pos = choices
            .iter()
            .position(|p| **p == self.current())
            .unwrap_or(choices.len() - 1);
        let step = if self.settings.playlist_shuffle && choices.len() > 1 {
            1 + std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .subsec_nanos() as usize
                % (choices.len() - 1)
        } else {
            1
        };
        self.apply(choices[(pos + step) % choices.len()].clone())
    }
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        if self.policy_time.elapsed().as_secs_f32() >= 0.75 {
            self.policy_time = now;
            self.policy();
        }
        if self.session.inactive() {
            if self.capture.take().is_some() {
                self.resume_capture = true;
            }
            for d in &mut self.displays {
                d.tick(
                    &self.settings,
                    true,
                    true,
                    0.,
                    NSPoint::default(),
                    false,
                    None,
                );
            }
            return;
        }
        if std::mem::take(&mut self.resume_capture) {
            match Capture::start() {
                Ok(tap) => self.capture = Some(tap),
                Err(e) => eprintln!("Could not resume system audio: {e}"),
            }
        }
        let interval = self.settings.playlist_interval_minutes as u64 * 60;
        if !self.paused
            && !self.policy_pause
            && interval > 0
            && self.rotated.elapsed().as_secs() >= interval
        {
            self.rotated = now;
            if let Err(err) = self.next() {
                eprintln!("{err}")
            }
        }
        // SAFETY: NSEvent class access on the main thread.
        let (mouse, buttons): (NSPoint, usize) = unsafe {
            (
                msg_send![class!(NSEvent), mouseLocation],
                msg_send![class!(NSEvent), pressedMouseButtons],
            )
        };
        let spectrum = self.capture.as_mut().map(Capture::snapshot);
        for d in &mut self.displays {
            d.tick(
                &self.settings,
                self.paused || self.policy_pause || d.covered,
                self.policy_mute
                    || (self.settings.mute_on_other_audio
                        && spectrum.is_some_and(|a| a.peak > 0.01)),
                dt,
                mouse,
                buttons & 1 != 0,
                spectrum,
            );
        }
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *mut AnyObject;
    fn IOPSGetProvidingPowerSourceType(info: *const AnyObject) -> *const NSString;
    fn CFRelease(obj: *const AnyObject);
    fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
    fn CGWindowListCopyWindowInfo(options: u32, window: u32) -> *mut AnyObject;
    fn CGRectMakeWithDictionaryRepresentation(dict: *const AnyObject, rect: *mut NSRect) -> bool;
}

fn value(dict: &AnyObject, key: &str) -> Option<Object> {
    let key = NSString::from_str(key);
    // SAFETY: The input is an NSDictionary returned by Core Graphics.
    unsafe { msg_send![dict,objectForKey:&*key] }
}

impl State {
    fn policy(&mut self) {
        let s = &self.settings;
        // SAFETY: System dictionaries and arrays are toll-free bridged to Cocoa.
        // Copy calls return +1 objects, balanced by Retained or CFRelease.
        unsafe {
            let session = Retained::from_raw(CGSessionCopyCurrentDictionary());
            let locked = session
                .as_deref()
                .and_then(|dict| value(dict, "CGSSessionScreenIsLocked"))
                .is_some_and(|v| msg_send![&*v, boolValue]);
            let power = IOPSCopyPowerSourcesInfo();
            let battery = if power.is_null() {
                false
            } else {
                let on_battery = IOPSGetProvidingPowerSourceType(power)
                    .as_ref()
                    .is_some_and(|p| p.to_string() == "Battery Power");
                CFRelease(power);
                on_battery
            };
            let info: Object = msg_send![class!(NSProcessInfo), processInfo];
            let supported: bool = msg_send![&*info,respondsToSelector:sel!(isLowPowerModeEnabled)];
            let low: bool = supported && msg_send![&*info, isLowPowerModeEnabled];
            let workspace: Object = msg_send![class!(NSWorkspace), sharedWorkspace];
            let app: Option<Object> = msg_send![&*workspace, frontmostApplication];
            let name = app
                .as_ref()
                .and_then(|a| {
                    let id: Option<Retained<NSString>> = msg_send![&**a, bundleIdentifier];
                    id
                })
                .map(|v| v.to_string())
                .unwrap_or_default();
            let action = s
                .app_rules
                .iter()
                .find(|r| r.bundle_id.eq_ignore_ascii_case(&name))
                .map(|r| r.action);
            self.session.locked = locked;
            self.policy_pause = self.session.inactive()
                || battery && s.pause_on_battery
                || low && s.pause_on_battery_saver
                || action == Some(AppRuleAction::Pause);
            self.policy_mute = action == Some(AppRuleAction::Mute);
            for d in &mut self.displays {
                d.covered = false
            }
            if action.is_some() || (!s.pause_on_fullscreen && !s.pause_on_maximized) {
                return;
            }
            let Some(list) = Retained::from_raw(CGWindowListCopyWindowInfo(1 | 16, 0)) else {
                return;
            };
            let n: usize = msg_send![&*list, count];
            let top = self.displays[0].frame.size.height;
            for i in 0..n {
                let dict: Object = msg_send![&*list,objectAtIndex:i];
                let Some(layer) = value(&dict, "kCGWindowLayer") else {
                    continue;
                };
                let layer: i32 = msg_send![&*layer, intValue];
                if layer != 0 {
                    continue;
                }
                let Some(bounds) = value(&dict, "kCGWindowBounds") else {
                    continue;
                };
                let mut r = NSRect::default();
                if !CGRectMakeWithDictionaryRepresentation(&*bounds, &mut r) {
                    continue;
                }
                for d in &mut self.displays {
                    let f = d.frame;
                    let x = (r.origin.x + r.size.width).min(f.origin.x + f.size.width)
                        - r.origin.x.max(f.origin.x);
                    let y = (r.origin.y + r.size.height).min(top - f.origin.y)
                        - r.origin.y.max(top - f.origin.y - f.size.height);
                    let fraction = x.max(0.) * y.max(0.) / (f.size.width * f.size.height);
                    d.covered |= if fraction >= 0.998 {
                        s.pause_on_fullscreen
                    } else {
                        s.pause_on_maximized && fraction >= 0.89
                    };
                }
            }
        }
    }
}

fn library(settings: &AppSettings) -> Vec<(String, PathBuf)> {
    let mut items: Vec<_> = super::catalog::list_free_catalog(&Default::default())
        .into_iter()
        .map(|item| (item.title, PathBuf::from(item.id)))
        .collect();
    let mut roots = settings.extra_library_dirs.clone();
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(
            PathBuf::from(home)
                .join("Library/Application Support/Steam/steamapps/workshop/content/431960"),
        );
    }
    if let Ok(base) = super::support() {
        roots.push(base.join("downloads"))
    }
    for entry in
        frame_scene::scan_wallpaper_library(&roots, settings.we_assets_override.as_deref()).entries
    {
        items.push((entry.title, entry.dir));
    }
    for path in settings
        .imported_wallpapers
        .iter()
        .chain(settings.monitors.values().map(|m| &m.wallpaper_path))
    {
        if !items.iter().any(|(_, key)| key == path) {
            items.push((
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path.clone(),
            ));
        }
    }
    items
}
fn make_displays(settings: &AppSettings) -> Result<Vec<Display>> {
    // SAFETY: Screen enumeration and window creation are main-thread only.
    unsafe {
        let screens: Object = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![&*screens, count];
        if count == 0 {
            return Err("No displays".into());
        }
        let mut displays = Vec::new();
        for index in 0..count {
            let screen: Object = msg_send![&*screens,objectAtIndex:index];
            let frame: NSRect = msg_send![&*screen, frame];
            let scale: f64 = msg_send![&*screen, backingScaleFactor];
            let desc: Object = msg_send![&*screen, deviceDescription];
            let id = value(&desc, "NSScreenNumber")
                .map(|v| {
                    let n: u32 = msg_send![&*v, unsignedIntValue];
                    format!("display-{n}")
                })
                .unwrap_or_else(|| format!("index-{index}"));
            let mut key = settings
                .assignment_for_monitor(&id)
                .map(|a| a.wallpaper_path.clone())
                .unwrap_or_else(|| "aurora-borealis".into());
            let bounds = NSRect::new(Default::default(), frame.size);
            let mut primary = !displays.iter().any(|d: &Display| d.key == key);
            let (view, playback) = match super::resolve(&key.to_string_lossy())
                .and_then(|src| content(&src, bounds, scale, &key, &settings, primary))
            {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!("{}: {err}", key.display());
                    key = "aurora-borealis".into();
                    primary = index == 0;
                    content(
                        &super::resolve("aurora-borealis")?,
                        bounds,
                        scale,
                        &key,
                        &settings,
                        primary,
                    )?
                }
            };
            let window: Object = msg_send![msg_send![class!(NSWindow),alloc],initWithContentRect:frame,styleMask:0usize,backing:2usize,defer:false];
            let _: () = msg_send![&*window,setReleasedWhenClosed:false];
            let _: () = msg_send![&*window,setHasShadow:false];
            let _: () = msg_send![&*window,setIgnoresMouseEvents:true];
            let level = CGWindowLevelForKey(2) as isize + 1;
            let _: () = msg_send![&*window,setLevel:level];
            let _: () = msg_send![&*window,setCollectionBehavior:1usize|16|64];
            let _: () = msg_send![&*window,setContentView:&*view];
            let _: () = msg_send![&*window, orderFrontRegardless];
            displays.push(Display {
                window,
                frame,
                scale,
                id,
                key,
                playback,
                previous: None,
                covered: false,
                primary,
            });
        }
        Ok(displays)
    }
}
impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: The NSWindow stays retained through this call.
        unsafe {
            let _: () = msg_send![&*self.window,orderOut:std::ptr::null::<AnyObject>()];
        }
    }
}

pub fn run(settings: AppSettings) -> Result<()> {
    assert!(objc2::MainThreadMarker::new().is_some());
    // SAFETY: All window operations run on the initial AppKit thread.
    autoreleasepool(|_| unsafe {
        let app: Object = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![&*app,setActivationPolicy:0isize];
        let displays = make_displays(&settings)?;
        let now = Instant::now();
        let mut state = State {
            displays,
            library: library(&settings),
            settings,
            capture: None,
            paused: false,
            session: Default::default(),
            resume_capture: false,
            policy_pause: false,
            policy_mute: false,
            last: now,
            policy_time: now,
            rotated: now,
            target: None,
        };
        state.policy();
        state.tick();
        let _controls = picker(state);
        let _: () = msg_send![&*app,activateIgnoringOtherApps:true];
        let _: () = msg_send![&*app, run];
        Ok(())
    })
}
mod interface;
use interface::picker;
mod lock_screen;
