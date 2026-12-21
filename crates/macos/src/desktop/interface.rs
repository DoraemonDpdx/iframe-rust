//! Rust AppKit controller. Wallpaper WebViews never receive application privileges.
use super::*;
use crate::sources::{self, ExternalWallpaperItem};
use std::sync::mpsc::{self, Receiver};

const WIDTH: f64 = 900.;
const HEIGHT: f64 = 610.;
const PAGES: [&str; 6] = [
    "Wallpapers",
    "Favorites",
    "Discover",
    "Customize",
    "Settings",
    "About",
];
const TABS: [&str; 5] = ["General", "Rendering", "Playback", "Library", "Look & Feel"];
const ROWS: usize = 7;
type Job = ResultMessage;
enum ResultMessage {
    Results(Vec<ExternalWallpaperItem>),
    Downloaded(PathBuf),
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Look {
    appearance: usize,
    tint: usize,
}
fn look_path() -> Result<PathBuf> {
    Ok(crate::support()?.join("appearance.json"))
}

pub(super) struct Interface {
    state: State,
    window: Object,
    page: usize,
    tab: usize,
    offset: usize,
    look: Look,
    timer: Option<Object>,
    pending: Option<Receiver<std::result::Result<Job, String>>>,
    results: Vec<ExternalWallpaperItem>,
    provider: usize,
    search: String,
    _status: Object,
    query: Option<Object>,
    alert: Option<String>,
    lock_display: usize,
    last_key: usize,
    smoke_step: Option<usize>,
}

define_class!(
    // SAFETY: NSObject has no subclass requirements. AppKit retains the
    // controller through the timer and sends actions on the main thread.
    #[unsafe(super=NSObject)]
    #[thread_kind=MainThreadOnly]
    #[ivars=RefCell<Interface>]
    pub(super) struct Controller;
    impl Controller{
        #[unsafe(method(tick:))]
        fn tick(&self,_:&AnyObject){
            let Ok(mut ui)=self.ivars().try_borrow_mut() else{return};
            if let Some(step)=ui.smoke_step {
                if step==10{
                    println!("Frame UI smoke test passed");
                    // SAFETY: A main-thread smoke run has no user documents.
                    unsafe{
                        let app:Object=msg_send![class!(NSApplication),sharedApplication];
                        let _:()=msg_send![&*app,terminate:std::ptr::null::<AnyObject>()];
                    }
                    return;
                }
                ui.page=if step<4 {step} else if step<9 {4} else {5};
                ui.tab=step.saturating_sub(4).min(4);
                ui.smoke_step=Some(step+1);
                ui.render(self);
            }
            let rotated=ui.state.rotated;
            ui.state.tick();
            let mut refresh=rotated!=ui.state.rotated;
            if let Some(rx)=&ui.pending{
                match rx.try_recv(){
                    Err(mpsc::TryRecvError::Empty)=>{}
                    message=>{
                        ui.pending=None;refresh=true;
                        match message.unwrap_or_else(|_|Err("Download worker stopped".into())){
                            Ok(Job::Results(items))=>{ui.results=items;ui.offset=0;}
                            Ok(Job::Downloaded(path))=>{
                                if let Err(e)=ui.state.apply(path){ui.alert=Some(e.to_string())}
                                else{ui.page=0;ui.offset=0;}
                            }
                            Err(e)=>ui.alert=Some(e)
                        }
                    }
                }
            }
            if !ui.state.session.inactive()&&ui.state.settings.global_hotkeys_enabled{
                let tag=hotkey();
                if tag!=0&&tag!=ui.last_key{
                    if let Err(err)=ui.action(tag as isize,None){ui.alert=Some(err.to_string());}
                    refresh=true;
                }
                ui.last_key=tag;
            }
            if refresh{ui.render(self)}
        }
        #[unsafe(method(sessionChanged:))]
        fn session_changed(&self,notification:&AnyObject){
            // SAFETY: NSWorkspace's notification center supplies NSNotification.
            let name:Retained<NSString>=unsafe{msg_send![notification,name]};
            if let Ok(mut ui)=self.ivars().try_borrow_mut(){
                ui.state.session.notify(&name.to_string());
                ui.state.policy();
                ui.state.tick();
            }
        }
        #[unsafe(method(displaysChanged:))]
        fn displays_changed(&self,_:&AnyObject){
            if let Ok(mut ui)=self.ivars().try_borrow_mut(){
                if let Ok(displays)=make_displays(&ui.state.settings){
                    ui.state.displays=displays;
                    ui.state.target=None;
                    ui.lock_display=0;
                    ui.render(self);
                }
            }
        }
        #[unsafe(method(choose:))]
        fn choose(&self,sender:&AnyObject){
            // SAFETY: All action senders implement NSControl.tag.
            let tag:isize=unsafe{msg_send![sender,tag]};
            let Ok(mut ui)=self.ivars().try_borrow_mut() else{return};
            if let Err(err)=ui.action(tag,Some(sender)){ui.alert=Some(err.to_string())}
            if tag==41{ui.schedule(self);}
            ui.render(self);
        }
    }
);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceKeyState(state: i32, code: u16) -> bool;
}
fn hotkey() -> usize {
    // SAFETY: Only poll the configured Control + Option shortcuts.
    unsafe {
        if !(CGEventSourceKeyState(0, 59) && CGEventSourceKeyState(0, 58)) {
            return 0;
        }
        for (key, tag) in [(35, 10), (46, 11), (45, 12)] {
            if CGEventSourceKeyState(0, key) {
                return tag;
            }
        }
        0
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
fn place(parent: &AnyObject, child: &AnyObject, frame: NSRect) {
    // SAFETY: parent and child are NSView subclasses.
    unsafe {
        let _: () = msg_send![child,setFrame:frame];
        let _: () = msg_send![parent,addSubview:child];
    }
}
fn view(frame: NSRect) -> Object {
    // SAFETY: NSView designated initializer, on the main thread.
    unsafe { msg_send![msg_send![class!(NSView),alloc],initWithFrame:frame] }
}
fn text(parent: &AnyObject, title: &str, frame: NSRect, size: f64, bold: bool) {
    // SAFETY: The label retains the string and font.
    unsafe {
        let title = NSString::from_str(title);
        let label: Object = msg_send![class!(NSTextField),labelWithString:&*title];
        let font: Object = if bold {
            msg_send![class!(NSFont),boldSystemFontOfSize:size]
        } else {
            msg_send![class!(NSFont),systemFontOfSize:size]
        };
        let _: () = msg_send![&*label,setFont:&*font];
        let _: () = msg_send![&*label,setLineBreakMode:4usize];
        if size < 13. {
            let color: Object = msg_send![class!(NSColor), secondaryLabelColor];
            let _: () = msg_send![&*label,setTextColor:&*color];
        }
        place(parent, &label, frame);
    }
}
fn panel(parent: &AnyObject, frame: NSRect, radius: f64, glass: bool) -> Object {
    let body = view(rect(0., 0., frame.size.width, frame.size.height));
    // SAFETY: NSGlassEffectView is looked up at runtime on supported systems.
    // Frosted content cards use the older NSVisualEffectView material.
    unsafe {
        if glass && let Some(class) = AnyClass::get(c"NSGlassEffectView") {
            let effect: Object = msg_send![msg_send![class,alloc],initWithFrame:frame];
            let _: () = msg_send![&*effect,setCornerRadius:radius];
            let _: () = msg_send![&*effect,setContentView:&*body];
            place(parent, &effect, frame);
        } else {
            let effect: Object =
                msg_send![msg_send![class!(NSVisualEffectView),alloc],initWithFrame:frame];
            let _: () = msg_send![&*effect,setMaterial:if glass{7isize}else{18isize}];
            let _: () = msg_send![&*effect,setBlendingMode:0isize];
            let _: () = msg_send![&*effect,setWantsLayer:true];
            let layer: Object = msg_send![&*effect, layer];
            let _: () = msg_send![&*layer,setCornerRadius:radius];
            let _: () = msg_send![&*layer,setMasksToBounds:true];
            place(parent, &effect, frame);
            place(
                &effect,
                &body,
                rect(0., 0., frame.size.width, frame.size.height),
            );
        }
    }
    body
}

struct Controls<'a> {
    parent: &'a AnyObject,
    target: &'a Controller,
}
impl Controls<'_> {
    fn attach(&self, c: &AnyObject, tag: isize, r: NSRect) {
        // SAFETY: Controls target the controller's declared Objective-C action.
        unsafe {
            let _: () = msg_send![c,setTag:tag];
            let _: () = msg_send![c,setTarget:self.target];
            let _: () = msg_send![c,setAction:sel!(choose:)];
        }
        place(self.parent, c, r);
    }
    fn button(&self, title: &str, tag: isize, r: NSRect, selected: bool) {
        // SAFETY: Native NSButton has no action until attached below.
        unsafe {
            let b: Object = msg_send![msg_send![class!(NSButton),alloc],initWithFrame:r];
            let title = NSString::from_str(title);
            let _: () = msg_send![&*b,setTitle:&*title];
            let _: () = msg_send![&*b,setBezelStyle:1usize];
            let font: Object = msg_send![class!(NSFont),systemFontOfSize:13.0f64,weight:0.3f64];
            let _: () = msg_send![&*b,setFont:&*font];
            if selected {
                let accent: Object = msg_send![class!(NSColor), controlAccentColor];
                let _: () = msg_send![&*b,setBezelColor:&*accent];
            }
            self.attach(&b, tag, r);
        }
    }
    fn toggle(&self, label: &str, tag: isize, y: f64, on: bool) {
        text(self.parent, label, rect(22., y + 4., 470., 20.), 13., false);
        // SAFETY: NSSwitch is an NSControl on all supported macOS versions.
        unsafe {
            let switch: Object = msg_send![class!(NSSwitch), new];
            let _: () = msg_send![&*switch,setState:on as isize];
            self.attach(&switch, tag, rect(558., y, 46., 28.));
        }
    }
    fn slider(&self, label: &str, tag: isize, y: f64, val: f64, min: f64, max: f64) {
        text(self.parent, label, rect(22., y + 3., 250., 22.), 13., false);
        text(
            self.parent,
            &format!("{val:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.'),
            rect(548., y + 3., 66., 22.),
            13.,
            true,
        );
        // SAFETY: NSSlider is configured before connecting its action.
        unsafe {
            let slider: Object = msg_send![class!(NSSlider), new];
            let _: () = msg_send![&*slider,setMinValue:min];
            let _: () = msg_send![&*slider,setMaxValue:max];
            let _: () = msg_send![&*slider,setDoubleValue:val];
            let _: () = msg_send![&*slider,setContinuous:false];
            let _: () = msg_send![&*slider,setControlSize:3usize];
            self.attach(&slider, tag, rect(270., y, 260., 28.));
        }
    }
    fn menu(&self, options: &[&str], tag: isize, selected: usize, r: NSRect) {
        // SAFETY: NSPopUpButton owns its item strings.
        unsafe {
            let menu: Object =
                msg_send![msg_send![class!(NSPopUpButton),alloc],initWithFrame:r,pullsDown:false];
            for title in options {
                let title = NSString::from_str(title);
                let _: () = msg_send![&*menu,addItemWithTitle:&*title];
            }
            let _: () = msg_send![&*menu,selectItemAtIndex:selected as isize];
            self.attach(&menu, tag, r);
        }
    }
}
fn open_panel(folder: bool) -> Result<Option<PathBuf>> {
    // SAFETY: Modal panel runs only in response to a main-thread UI action.
    unsafe {
        let panel: Object = msg_send![class!(NSOpenPanel), openPanel];
        let _: () = msg_send![&*panel,setCanChooseDirectories:true];
        let _: () = msg_send![&*panel,setCanChooseFiles:!folder];
        let response: isize = msg_send![&*panel, runModal];
        if response != 1 {
            return Ok(None);
        }
        let url: Object = msg_send![&*panel, URL];
        let path: Retained<NSString> = msg_send![&*url, path];
        Ok(Some(PathBuf::from(path.to_string())))
    }
}
fn browse(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS links are supported".into());
    }
    // SAFETY: NSWorkspace opens a validated HTTPS URL in the default browser.
    unsafe {
        let string = NSString::from_str(url);
        let url: Option<Object> = msg_send![class!(NSURL),URLWithString:&*string];
        let url = url.ok_or("Invalid URL")?;
        let ws: Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let opened: bool = msg_send![&*ws,openURL:&*url];
        if !opened {
            return Err("Could not open link".into());
        }
    }
    Ok(())
}
pub(super) fn notice(message: &str) {
    // SAFETY: Runs an informational modal NSAlert on the main thread.
    unsafe {
        let alert: Object = msg_send![class!(NSAlert), new];
        let msg = NSString::from_str(message);
        let _: () = msg_send![&*alert,setMessageText:&*msg];
        let _: isize = msg_send![&*alert, runModal];
    }
}

impl Interface {
    fn schedule(&mut self, target: &Controller) {
        // SAFETY: The main run loop retains the timer and controller.
        unsafe {
            if let Some(timer) = self.timer.take() {
                let _: () = msg_send![&*timer, invalidate];
            }
            let interval = 1. / f64::from(self.state.settings.target_fps.clamp(1, 120));
            self.timer = Some(
                msg_send![class!(NSTimer),scheduledTimerWithTimeInterval:interval,target:target,selector:sel!(tick:),userInfo:std::ptr::null::<AnyObject>(),repeats:true],
            );
        }
    }
    fn job(
        &mut self,
        work: impl FnOnce() -> std::result::Result<Job, String> + Send + 'static,
    ) -> Result<()> {
        if self.pending.is_some() {
            return Err("A download or search is already running".into());
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        Ok(())
    }
    fn entries(&self) -> Vec<usize> {
        self.state
            .library
            .iter()
            .enumerate()
            .filter(|(_, (_, key))| self.page != 1 || self.state.settings.is_favorite(key))
            .map(|(i, _)| i)
            .collect()
    }
    fn properties(&self) -> Vec<(String, serde_json::Value)> {
        let obj = crate::properties(self.state.current(), &self.state.settings);
        let mut props: Vec<_> = obj
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        props.sort_by_key(|(_, p)| p["order"].as_i64().unwrap_or_default());
        props
    }
    fn action(&mut self, tag: isize, sender: Option<&AnyObject>) -> Result<()> {
        // SAFETY: The tag selects a control with the corresponding getter.
        let index = || unsafe {
            let i: isize = msg_send![sender.unwrap(), indexOfSelectedItem];
            i.max(0) as usize
        };
        let number = || unsafe {
            let v: f64 = msg_send![sender.unwrap(), doubleValue];
            v
        };
        let key = self.state.current().to_owned();
        let mut reload = false;
        match tag {
            0..=5 => {
                self.page = tag as usize;
                self.offset = 0;
            }
            6 => {
                if let Some(path) = open_panel(false)? {
                    self.state.apply(path)?;
                    self.page = 0;
                    self.offset = 0;
                }
            }
            7 => self.offset = self.offset.saturating_sub(ROWS),
            8 => self.offset += ROWS,
            9 => self.state.target = index().checked_sub(1),
            10 => self.state.paused = !self.state.paused,
            11 => self.state.settings.muted = !self.state.settings.muted,
            12 => self.state.next()?,
            13 => {
                self.state.settings.toggle_favorite(&key);
            }
            14 => return browse("https://github.com/aliumutidiz/frame-rust"),
            15 => return browse("https://github.com/DoraemonDpdx"),
            16 => self.provider = index(),
            17 => {
                if let Some(field) = &self.query {
                    // SAFETY: query retains the current NSSearchField.
                    let value: Retained<NSString> = unsafe { msg_send![&**field, stringValue] };
                    self.search = value.to_string();
                }
                let query = sources::ExternalSourceQuery {
                    source: ["wallhaven", "nasa", "wikimedia"][self.provider].into(),
                    search: self.search.clone(),
                    sort: String::new(),
                    resolution: String::new(),
                    page: 1,
                    hide_anime: false,
                };
                self.job(move || {
                    let page = sources::fetch_external_source_page(&query, &Default::default());
                    if let Some(err) = page.error {
                        return Err(err);
                    }
                    Ok(Job::Results(page.items))
                })?;
            }
            18 => {
                self.state
                    .settings
                    .set_property_overrides_for_path(&key, Default::default());
                reload = true;
            }
            19 => {
                self.state.capture = if self.state.capture.is_some() {
                    None
                } else {
                    Some(Capture::start()?)
                };
            }
            20..=24 => self.tab = (tag - 20) as usize,
            25 => {
                self.state.settings.pause_on_fullscreen = !self.state.settings.pause_on_fullscreen
            }
            26 => self.state.settings.pause_on_maximized = !self.state.settings.pause_on_maximized,
            27 => self.state.settings.pause_on_battery = !self.state.settings.pause_on_battery,
            28 => {
                self.state.settings.pause_on_battery_saver =
                    !self.state.settings.pause_on_battery_saver
            }
            29 => {
                self.state.settings.global_hotkeys_enabled =
                    !self.state.settings.global_hotkeys_enabled
            }
            30 => {
                self.look.appearance = index();
                self.save_look()?
            }
            31 => {
                self.look.tint = index();
                self.save_look()?
            }
            32 => {
                if let Some(path) = open_panel(true)? {
                    self.state.settings.we_assets_override = Some(path);
                    self.state.library = library(&self.state.settings);
                    reload = true;
                }
            }
            33 => {
                if let Some(path) = open_panel(true)? {
                    if !self.state.settings.extra_library_dirs.contains(&path) {
                        self.state.settings.extra_library_dirs.push(path);
                    }
                    self.state.library = library(&self.state.settings);
                }
            }
            34 => {
                self.state.library = library(&self.state.settings);
            }
            35 => self.state.settings.playlist_interval_minutes = number().round() as u32,
            36 => self.state.settings.playlist_shuffle = !self.state.settings.playlist_shuffle,
            37 => {
                self.state.settings.playlist_favorites_only =
                    !self.state.settings.playlist_favorites_only
            }
            38 | 39 => {
                let d = self.state.settings.display_override_for_path(&key);
                let alignment = if tag == 38 {
                    ["cover", "contain", "stretch", "center"][index()]
                } else {
                    &d.alignment
                };
                self.state.settings.set_display_override_for_path(
                    &key,
                    alignment,
                    if tag == 39 {
                        number() as f32
                    } else {
                        d.playback_speed
                    },
                );
                reload = true;
            }
            40 => self.state.settings.master_volume = number().round() as u8,
            41 => self.state.settings.target_fps = number().round() as u32,
            42..=46 => {
                let s = &mut self.state.settings;
                match tag {
                    42 => s.render_scale_percent = number().round() as u8,
                    43 => s.particle_density_percent = number().round() as u8,
                    44 => s.bloom_enabled = !s.bloom_enabled,
                    45 => s.reflections_enabled = !s.reflections_enabled,
                    _ => s.ssao_enabled = !s.ssao_enabled,
                }
                reload = true;
            }
            47 => {
                self.state.settings.shadow_quality = ["off", "medium", "high"][index()].into();
                reload = true;
            }
            48 => return browse("https://github.com/aliumutidiz/frame-rust/blob/main/LICENSE-MIT"),
            49 => {
                return browse(
                    "https://github.com/aliumutidiz/frame-rust/blob/main/LICENSE-APACHE",
                );
            }
            50 => {
                self.state.settings.active_playlist_id = index()
                    .checked_sub(1)
                    .map(|i| self.state.settings.playlists[i].id.clone());
            }
            51 => {
                self.state.settings.we_assets_override = None;
                self.state.library = library(&self.state.settings);
                reload = true;
            }
            52 => {
                self.state.settings.extra_library_dirs.clear();
                self.state.library = library(&self.state.settings);
            }
            53 => {
                self.state.settings.mute_on_other_audio = !self.state.settings.mute_on_other_audio;
            }
            55 => {
                // SAFETY: Reactivate the main window from the status menu.
                unsafe {
                    let app: Object = msg_send![class!(NSApplication), sharedApplication];
                    let _: () = msg_send![&*app,activateIgnoringOtherApps:true];
                    let _: () =
                        msg_send![&*self.window,makeKeyAndOrderFront:std::ptr::null::<AnyObject>()];
                }
            }
            54 => {
                let enabled = login_item(None)?;
                login_item(Some(!enabled))?;
            }
            56 => self.lock_display = index(),
            57 => return lock_screen::snapshot(&mut self.state.displays[self.lock_display]),
            58 => return lock_screen::restore(&self.state.displays[self.lock_display]),
            100..=106 => {
                let i = self.entries()[self.offset + (tag - 100) as usize];
                self.state.apply(self.state.library[i].1.clone())?;
            }
            110..=116 => {
                let i = self.entries()[self.offset + (tag - 110) as usize];
                self.state
                    .settings
                    .toggle_favorite(&self.state.library[i].1);
            }
            120..=126 => {
                let item = self.results[self.offset + (tag - 120) as usize].clone();
                self.job(move || sources::download_external_wallpaper(&item).map(Job::Downloaded))?;
            }
            130..=136 => {
                return browse(&self.results[self.offset + (tag - 130) as usize].source_url);
            }
            140..=146 => {
                let (name, prop) = self.properties()[self.offset + (tag - 140) as usize].clone();
                let value = match prop["type"].as_str().or(prop["property_type"].as_str()) {
                    Some("slider") => serde_json::json!(number()),
                    Some("bool") => serde_json::json!(!prop["value"].as_bool().unwrap_or_default()),
                    Some("combo") => prop["options"][index()]["value"].clone(),
                    _ => {
                        // SAFETY: Editable properties use NSTextField.
                        let text: Retained<NSString> =
                            unsafe { msg_send![sender.unwrap(), stringValue] };
                        serde_json::json!(text.to_string())
                    }
                };
                let mut props = self.state.settings.property_overrides_for_path(&key);
                props.insert(name, value);
                self.state
                    .settings
                    .set_property_overrides_for_path(&key, props);
                reload = true;
            }
            _ => {}
        }
        if reload {
            let target = self.state.target;
            if target.is_none() && self.state.displays.iter().any(|d| d.key != key) {
                for i in 0..self.state.displays.len() {
                    self.state.target = Some(i);
                    let result = self.state.apply(self.state.displays[i].key.clone());
                    self.state.target = target;
                    result?;
                }
            } else {
                self.state.apply(key)?;
            }
        }
        self.state.save()
    }
    fn save_look(&self) -> Result<()> {
        std::fs::create_dir_all(crate::support()?)?;
        std::fs::write(look_path()?, serde_json::to_vec(&self.look)?)?;
        Ok(())
    }
}

fn icon(parent: &AnyObject, r: NSRect) {
    // SAFETY: NSApplication provides the bundle icon on the main thread.
    unsafe {
        let app: Object = msg_send![class!(NSApplication), sharedApplication];
        let image: Object = msg_send![&*app, applicationIconImage];
        let v: Object = msg_send![msg_send![class!(NSImageView),alloc],initWithFrame:r];
        let _: () = msg_send![&*v,setImage:&*image];
        place(parent, &v, r);
    }
}
impl Interface {
    fn render(&mut self, target: &Controller) {
        let frame = rect(0., 0., WIDTH, HEIGHT);
        let root = view(frame);
        // SAFETY: NSAppearance and NSColor are retained by the main window.
        unsafe {
            let appearance = match self.look.appearance {
                1 | 2 => {
                    let name = NSString::from_str(if self.look.appearance == 1 {
                        "NSAppearanceNameAqua"
                    } else {
                        "NSAppearanceNameDarkAqua"
                    });
                    let obj: Option<Object> =
                        msg_send![class!(NSAppearance),appearanceNamed:&*name];
                    obj
                }
                _ => None,
            };
            let _: () = msg_send![&*self.window,setAppearance:appearance.as_deref()];
            let base: Object = msg_send![class!(NSColor), windowBackgroundColor];
            let tint: Object = match self.look.tint {
                1 => msg_send![class!(NSColor), systemBlueColor],
                2 => msg_send![class!(NSColor), systemGreenColor],
                3 => msg_send![class!(NSColor), systemOrangeColor],
                _ => msg_send![class!(NSColor), systemGrayColor],
            };
            let background: Option<Object> =
                msg_send![&*base,blendedColorWithFraction:0.13f64,ofColor:&*tint];
            let _: () =
                msg_send![&*self.window,setBackgroundColor:background.as_deref().unwrap_or(&base)];
        }
        let side = panel(&root, rect(8., 8., 180., HEIGHT - 16.), 22., true);
        let rail = Controls {
            parent: &side,
            target,
        };
        icon(&side, rect(16., 516., 32., 32.));
        text(&side, "Frame", rect(54., 516., 114., 28.), 18., true);
        for (i, title) in PAGES.iter().enumerate() {
            rail.button(
                title,
                i as isize,
                rect(10., 464. - 40. * i as f64, 160., 33.),
                i == self.page,
            );
        }
        let s = &self.state.settings;
        let now = self
            .state
            .library
            .iter()
            .find(|(_, p)| p == self.state.current())
            .map(|(title, _)| title.as_str())
            .unwrap_or("Frame");
        text(&side, "NOW PLAYING", rect(18., 205., 146., 18.), 11., true);
        text(&side, now, rect(18., 181., 150., 23.), 13., true);
        rail.button(
            if self.state.paused { "Resume" } else { "Pause" },
            10,
            rect(10., 140., 82., 34.),
            self.state.paused,
        );
        rail.button("Next", 12, rect(92., 140., 78., 34.), false);
        rail.button(
            if s.muted { "Unmute" } else { "Mute" },
            11,
            rect(10., 101., 160., 32.),
            s.muted,
        );
        rail.button("＋  Open wallpaper", 6, rect(10., 55., 160., 34.), true);
        // SAFETY: Quit targets NSApplication, independent of the active page.
        unsafe {
            let app: Object = msg_send![class!(NSApplication), sharedApplication];
            let title = NSString::from_str("Quit Frame");
            let quit: Object = msg_send![class!(NSButton),buttonWithTitle:&*title,target:&*app,action:sel!(terminate:)];
            place(&side, &quit, rect(10., 14., 160., 32.));
        }
        text(
            &root,
            PAGES[self.page],
            rect(220., 527., 260., 38.),
            26.,
            true,
        );
        let head = Controls {
            parent: &root,
            target,
        };
        if self.page == 4 {
            let mut x = 362.;
            for (i, title) in TABS.iter().enumerate() {
                let w = [92., 106., 96., 82., 122.][i];
                head.button(title, 20 + i as isize, rect(x, 530., w, 33.), self.tab == i);
                x += w;
            }
        } else if self.page != 5 {
            let mut screens = vec!["All displays".to_owned()];
            screens.extend((1..=self.state.displays.len()).map(|i| format!("Display {i}")));
            head.menu(
                &screens.iter().map(String::as_str).collect::<Vec<_>>(),
                9,
                self.state.target.map_or(0, |v| v + 1),
                rect(680., 532., 170., 30.),
            );
        }
        let card = panel(&root, rect(230., 76., 626., 424.), 18., false);
        let c = Controls {
            parent: &card,
            target,
        };
        let mut total = 0;
        let mut footer = String::new();
        self.query = None;
        match self.page {
            0 | 1 => {
                let entries = self.entries();
                total = entries.len();
                if self.offset >= total {
                    self.offset = 0
                }
                if total == 0 {
                    text(
                        &card,
                        "Choose a star in Wallpapers to add a favorite.",
                        rect(24., 365., 570., 28.),
                        14.,
                        false,
                    )
                }
                for (row, &i) in entries.iter().skip(self.offset).take(ROWS).enumerate() {
                    let (title, path) = &self.state.library[i];
                    let y = 365. - 56. * row as f64;
                    let x = if let Some(svg) =
                        path.to_str().and_then(crate::catalog::catalog_preview)
                    {
                        // SAFETY: Only bundled SVG data is loaded as library artwork.
                        unsafe {
                            let data: Object = msg_send![class!(NSData),dataWithBytes:svg.as_ptr().cast::<std::ffi::c_void>(),length:svg.len()];
                            let image: Option<Object> =
                                msg_send![msg_send![class!(NSImage),alloc],initWithData:&*data];
                            if let Some(image) = image {
                                let thumbnail: Object = msg_send![class!(NSImageView), new];
                                let _: () = msg_send![&*thumbnail,setImage:&*image];
                                place(&card, &thumbnail, rect(18., y - 2., 76., 43.));
                            }
                        }
                        108.
                    } else {
                        24.
                    };
                    text(&card, title, rect(x, y + 14., 405. - x, 23.), 14., true);
                    let detail = if crate::catalog::catalog_html(&path.to_string_lossy()).is_some()
                    {
                        "Built-in  ·  Web".into()
                    } else {
                        path.display().to_string()
                    };
                    text(&card, &detail, rect(x, y - 3., 405. - x, 20.), 11., false);
                    let fav = s.is_favorite(path);
                    c.button(
                        if fav { "★" } else { "☆" },
                        110 + row as isize,
                        rect(416., y, 52., 34.),
                        fav,
                    );
                    let active = path == self.state.current();
                    c.button(
                        if active { "Playing" } else { "Apply" },
                        100 + row as isize,
                        rect(474., y, 130., 34.),
                        active,
                    );
                }
                head.button("Refresh", 34, rect(230., 24., 104., 33.), false);
            }
            2 => {
                c.menu(
                    &["Wallhaven", "NASA", "Wikimedia"],
                    16,
                    self.provider,
                    rect(15., 374., 142., 32.),
                );
                // SAFETY: The retained search control is read only by the search action.
                unsafe {
                    let field: Object = msg_send![class!(NSSearchField), new];
                    let query = NSString::from_str(&self.search);
                    let _: () = msg_send![&*field,setStringValue:&*query];
                    c.attach(&field, 17, rect(166., 378., 316., 26.));
                    self.query = Some(field);
                }
                c.button("Search", 17, rect(490., 374., 120., 32.), true);
                total = self.results.len();
                if total == 0 {
                    text(
                        &card,
                        "Search for a wallpaper, then open its source or download it.",
                        rect(22., 300., 580., 32.),
                        13.,
                        false,
                    );
                }
                for (i, item) in self.results.iter().skip(self.offset).take(ROWS).enumerate() {
                    let y = 320. - 49. * i as f64;
                    text(&card, &item.title, rect(22., y + 12., 335., 20.), 13., true);
                    text(
                        &card,
                        &item.author,
                        rect(22., y - 5., 335., 18.),
                        11.,
                        false,
                    );
                    c.button(
                        "Source ↗",
                        130 + i as isize,
                        rect(362., y, 102., 32.),
                        false,
                    );
                    c.button(
                        "Download",
                        120 + i as isize,
                        rect(470., y, 138., 32.),
                        false,
                    );
                }
                if self.pending.is_some() {
                    footer = "Working…".into()
                }
            }
            3 => {
                let props = self.properties();
                total = props.len();
                if self.offset >= total {
                    self.offset = 0
                }
                if total == 0 {
                    text(
                        &card,
                        "This wallpaper has no editable project properties.",
                        rect(22., 355., 550., 26.),
                        14.,
                        false,
                    )
                }
                for (i, (key, p)) in props.iter().skip(self.offset).take(ROWS).enumerate() {
                    let label = p["text"].as_str().filter(|s| !s.is_empty()).unwrap_or(key);
                    let y = 368. - 55. * i as f64;
                    let tag = 140 + i as isize;
                    let val = &p["value"];
                    match p["type"].as_str().or(p["property_type"].as_str()) {
                        Some("slider") => c.slider(
                            label,
                            tag,
                            y,
                            val.as_f64().unwrap_or(0.),
                            p["min"].as_f64().unwrap_or(0.),
                            p["max"].as_f64().unwrap_or(100.),
                        ),
                        Some("bool") => c.toggle(label, tag, y, val.as_bool().unwrap_or(false)),
                        Some("combo") => {
                            text(&card, label, rect(22., y, 255., 24.), 13., false);
                            if let Some(options) = p["options"].as_array()
                                && !options.is_empty()
                            {
                                let names: Vec<_> = options
                                    .iter()
                                    .map(|o| o["label"].as_str().unwrap_or("Option"))
                                    .collect();
                                c.menu(
                                    &names,
                                    tag,
                                    options
                                        .iter()
                                        .position(|o| o["value"] == *val)
                                        .unwrap_or_default(),
                                    rect(294., y, 300., 30.),
                                );
                            }
                        }
                        _ => {
                            text(&card, label, rect(22., y, 255., 24.), 13., false);
                            // SAFETY: NSTextField sends its action when editing finishes.
                            unsafe {
                                let field: Object = msg_send![class!(NSTextField), new];
                                let string = NSString::from_str(val.as_str().unwrap_or_default());
                                let _: () = msg_send![&*field,setStringValue:&*string];
                                c.attach(&field, tag, rect(294., y, 300., 26.));
                            }
                        }
                    }
                }
                head.button("Reset properties", 18, rect(230., 24., 162., 32.), false);
            }
            4 => self.settings_page(&c),
            _ => {
                icon(&card, rect(267., 303., 92., 92.));
                text(
                    &card,
                    "Frame for macOS",
                    rect(221., 267., 284., 31.),
                    22.,
                    true,
                );
                text(
                    &card,
                    concat!(
                        "Version ",
                        env!("CARGO_PKG_VERSION"),
                        "   ·   Apple Silicon"
                    ),
                    rect(232., 245., 246., 22.),
                    12.,
                    false,
                );
                text(
                    &card,
                    "ORIGINAL PROJECT",
                    rect(25., 204., 400., 20.),
                    11.,
                    true,
                );
                text(
                    &card,
                    "frame-rust by aliumutidiz",
                    rect(25., 180., 400., 22.),
                    15.,
                    true,
                );
                text(
                    &card,
                    "All original project code and almost the entire backend are his work.",
                    rect(25., 157., 480., 22.),
                    12.,
                    false,
                );
                c.button("GitHub ↗", 14, rect(484., 170., 120., 34.), false);
                text(
                    &card,
                    "MACOS VERSION",
                    rect(25., 120., 400., 20.),
                    11.,
                    true,
                );
                text(&card, "Dpdx", rect(25., 96., 400., 22.), 15., true);
                text(
                    &card,
                    "I adapted the UI and platform-specific code and built the DMG installer.",
                    rect(25., 73., 470., 22.),
                    12.,
                    false,
                );
                c.button("Dpdx ↗", 15, rect(484., 86., 120., 34.), false);
                c.button("MIT license ↗", 48, rect(20., 18., 145., 32.), false);
                c.button("Apache 2.0 ↗", 49, rect(172., 18., 155., 32.), false);
            }
        }
        if total > ROWS {
            text(
                &root,
                &format!(
                    "{}–{} of {}",
                    self.offset + 1,
                    (self.offset + ROWS).min(total),
                    total
                ),
                rect(522., 26., 140., 24.),
                12.,
                false,
            );
            if self.offset > 0 {
                head.button("Previous", 7, rect(654., 24., 100., 32.), false);
            }
            if self.offset + ROWS < total {
                head.button("Next", 8, rect(756., 24., 100., 32.), false);
            }
        }
        if !footer.is_empty() {
            text(&root, &footer, rect(232., 24., 270., 26.), 13., false)
        }
        // SAFETY: NSWindow retains its replacement view hierarchy.
        unsafe {
            let _: () = msg_send![&*self.window,setContentView:&*root];
        }
        if let Some(error) = self.alert.take() {
            notice(&error)
        }
    }
}

impl Interface {
    fn settings_page(&self, c: &Controls<'_>) {
        let s = &self.state.settings;
        let p = c.parent;
        let title = |title: &str, y: f64| text(p, title, rect(22., y, 560., 22.), 14., true);
        let caption = |msg: &str, y: f64| text(p, msg, rect(22., y, 580., 20.), 12., false);
        match self.tab {
            0 => {
                title("Pause wallpapers", 383.);
                c.toggle(
                    "When a fullscreen app covers the display",
                    25,
                    333.,
                    s.pause_on_fullscreen,
                );
                c.toggle(
                    "When a maximized window covers the display",
                    26,
                    282.,
                    s.pause_on_maximized,
                );
                c.toggle("On battery power", 27, 231., s.pause_on_battery);
                c.toggle("In Low Power Mode", 28, 180., s.pause_on_battery_saver);
                if let Ok(on) = login_item(None) {
                    c.toggle("Launch Frame at login", 54, 134., on);
                }
                title("Keyboard shortcuts", 97.);
                c.toggle("Global shortcuts", 29, 59., s.global_hotkeys_enabled);
                caption(
                    "Control + Option + P to pause, M to mute, or N for the next wallpaper.",
                    22.,
                );
            }
            1 => {
                title("Metal renderer", 382.);
                c.slider("Frame rate", 41, 333., s.target_fps as f64, 1., 120.);
                c.slider(
                    "Render scale (%)",
                    42,
                    287.,
                    s.render_scale_percent as f64,
                    50.,
                    100.,
                );
                c.slider(
                    "Particle density (%)",
                    43,
                    241.,
                    s.particle_density_percent as f64,
                    25.,
                    100.,
                );
                c.toggle("Bloom", 44, 193., s.bloom_enabled);
                c.toggle("Reflections", 45, 145., s.reflections_enabled);
                c.toggle("Ambient occlusion", 46, 97., s.ssao_enabled);
                text(p, "Shadow quality", rect(22., 44., 260., 24.), 13., false);
                c.menu(
                    &["Off", "Medium", "High"],
                    47,
                    match s.shadow_quality.as_str() {
                        "off" => 0,
                        "medium" => 1,
                        _ => 2,
                    },
                    rect(380., 40., 218., 32.),
                );
            }
            2 => {
                title("Audio", 381.);
                c.slider("Volume", 40, 338., s.master_volume as f64, 0., 100.);
                c.toggle("Mute wallpapers", 11, 294., s.muted);
                c.toggle(
                    "Use system audio for reactive wallpapers",
                    19,
                    250.,
                    self.state.capture.is_some(),
                );
                c.toggle(
                    "Mute when captured audio is playing",
                    53,
                    206.,
                    s.mute_on_other_audio,
                );
                caption(
                    "Audio capture requires macOS 14.2 or later and resets when you quit.",
                    179.,
                );
                title("Current wallpaper", 134.);
                let d = s.display_override_for_path(self.state.current());
                c.slider("Playback speed", 39, 82., d.playback_speed as f64, 0.25, 2.);
                text(p, "Alignment", rect(22., 34., 170., 24.), 13., false);
                c.menu(
                    &["Cover", "Contain", "Stretch", "Center"],
                    38,
                    ["cover", "contain", "stretch", "center"]
                        .iter()
                        .position(|v| *v == d.alignment)
                        .unwrap_or(0),
                    rect(376., 32., 220., 32.),
                );
            }
            3 => {
                title("Folders", 383.);
                caption(
                    &s.we_assets_override
                        .as_ref()
                        .map_or("Find Wallpaper Engine assets in Steam".into(), |p| {
                            p.display().to_string()
                        }),
                    344.,
                );
                c.button(
                    "Select assets folder…",
                    32,
                    rect(18., 296., 190., 34.),
                    false,
                );
                c.button("Auto-detect", 51, rect(213., 296., 135., 34.), false);
                c.button("Add library…", 33, rect(18., 251., 155., 34.), false);
                c.button(
                    "Clear extra folders",
                    52,
                    rect(178., 251., 180., 34.),
                    false,
                );
                caption(
                    &format!("{} additional folders", s.extra_library_dirs.len()),
                    225.,
                );
                title("Playlist", 182.);
                let mut names = vec!["All wallpapers"];
                names.extend(s.playlists.iter().map(|item| item.name.as_str()));
                c.menu(
                    &names,
                    50,
                    s.playlists
                        .iter()
                        .position(|item| Some(&item.id) == s.active_playlist_id.as_ref())
                        .map_or(0, |i| i + 1),
                    rect(330., 177., 260., 32.),
                );
                c.slider(
                    "Minutes per wallpaper (0 off)",
                    35,
                    126.,
                    s.playlist_interval_minutes as f64,
                    0.,
                    120.,
                );
                c.toggle("Shuffle", 36, 76., s.playlist_shuffle);
                c.toggle("Favorites only", 37, 26., s.playlist_favorites_only);
            }
            _ => {
                title("Appearance", 375.);
                c.menu(
                    &["System", "Light", "Dark"],
                    30,
                    self.look.appearance,
                    rect(20., 320., 580., 36.),
                );
                title("Window tint", 250.);
                c.menu(
                    &["Graphite", "Ocean", "Aurora", "Sunset"],
                    31,
                    self.look.tint,
                    rect(20., 195., 580., 36.),
                );
                title("Lock Screen", 142.);
                let screens = (1..=self.state.displays.len())
                    .map(|i| format!("Display {i}"))
                    .collect::<Vec<_>>();
                c.menu(
                    &screens.iter().map(String::as_str).collect::<Vec<_>>(),
                    56,
                    self.lock_display,
                    rect(410., 140., 190., 30.),
                );
                caption(
                    "Use a still of Frame as the system wallpaper. macOS controls its Lock Screen appearance.",
                    106.,
                );
                caption(
                    "The image stays in place when Frame quits. Playback pauses automatically on lock.",
                    82.,
                );
                c.button(
                    "Preview current still…",
                    57,
                    rect(18., 24., 218., 36.),
                    true,
                );
                c.button(
                    "Restore previous picture",
                    58,
                    rect(244., 24., 224., 36.),
                    false,
                );
            }
        }
    }
}
pub(super) fn picker(state: State) -> Retained<Controller> {
    let look = look_path()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    // SAFETY: Native window and controller initialized once on the main thread.
    unsafe {
        let frame = rect(0., 0., WIDTH, HEIGHT);
        let window: Object = msg_send![msg_send![class!(NSWindow),alloc],initWithContentRect:frame,styleMask:5usize|(1usize<<15),backing:2usize,defer:false];
        let _: () = msg_send![&*window,setTitlebarAppearsTransparent:true];
        let _: () = msg_send![&*window,setMovableByWindowBackground:true];
        let bar: Object = msg_send![class!(NSStatusBar), systemStatusBar];
        let status: Object = msg_send![&*bar,statusItemWithLength:-1.0f64];
        let ui = Interface {
            state,
            _status: status.clone(),
            window: window.clone(),
            page: 0,
            tab: 0,
            offset: 0,
            look,
            timer: None,
            pending: None,
            results: vec![],
            provider: 0,
            search: String::new(),
            query: None,
            alert: None,
            lock_display: 0,
            last_key: 0,
            smoke_step: std::env::var_os("FRAME_UI_SMOKE").map(|_| 0),
        };
        let controller =
            Controller::alloc(objc2::MainThreadMarker::new().unwrap()).set_ivars(RefCell::new(ui));
        let controller: Retained<Controller> = msg_send![super(controller), init];
        menus(&controller, &status);
        let workspace: Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let notifications: Object = msg_send![&*workspace, notificationCenter];
        for event in crate::Session::EVENTS {
            let name = NSString::from_str(event);
            let _: () = msg_send![&*notifications,addObserver:&*controller,selector:sel!(sessionChanged:),name:&*name,object:std::ptr::null::<AnyObject>()];
        }
        let center: Object = msg_send![class!(NSNotificationCenter), defaultCenter];
        let changed = NSString::from_str("NSApplicationDidChangeScreenParametersNotification");
        let _: () = msg_send![&*center,addObserver:&*controller,selector:sel!(displaysChanged:),name:&*changed,object:std::ptr::null::<AnyObject>()];
        controller.ivars().borrow_mut().render(&controller);
        controller.ivars().borrow_mut().schedule(&controller);
        let _: () = msg_send![&*window, center];
        let _: () = msg_send![&*window,makeKeyAndOrderFront:std::ptr::null::<AnyObject>()];
        controller
    }
}

// Load ServiceManagement only where its native main-app login service exists.
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}
fn login_item(change: Option<bool>) -> Result<bool> {
    let class = AnyClass::get(c"SMAppService").ok_or("Login items require macOS 13 or later")?;
    // SAFETY: Both operations target this app's SMAppService. The system
    // handles approval, and registration changes only on a user action.
    unsafe {
        let service: Object = msg_send![class, mainAppService];
        if let Some(enabled) = change {
            let mut error = std::ptr::null_mut::<AnyObject>();
            let ok: bool = if enabled {
                msg_send![&*service,registerAndReturnError:&mut error]
            } else {
                msg_send![&*service,unregisterAndReturnError:&mut error]
            };
            if !ok {
                return Err("Could not update login item. Install Frame in Applications and check System Settings → General → Login Items.".into());
            }
        }
        let status: isize = msg_send![&*service, status];
        if change == Some(true) && status == 2 {
            return Err("Approve Frame in System Settings → General → Login Items.".into());
        }
        Ok(status == 1 || status == 2)
    }
}

fn menus(controller: &Controller, status: &AnyObject) {
    // SAFETY: AppKit retains menus and items. Controller lives for the
    // application run loop. Standard edit actions use the responder chain.
    unsafe {
        let app: Object = msg_send![class!(NSApplication), sharedApplication];
        let main: Object = msg_send![class!(NSMenu), new];
        let add = |menu: &AnyObject, label: &str, action: objc2::runtime::Sel, key: &str| {
            let name = NSString::from_str(label);
            let key = NSString::from_str(key);
            let item: Object =
                msg_send![menu,addItemWithTitle:&*name,action:action,keyEquivalent:&*key];
            item
        };
        for title in ["Frame", "Edit", "Status"] {
            let name = NSString::from_str(title);
            let menu: Object = msg_send![msg_send![class!(NSMenu),alloc],initWithTitle:&*name];
            if title == "Status" {
                let button: Object = msg_send![status, button];
                let label = NSString::from_str("Frame");
                let _: () = msg_send![&*button,setTitle:&*label];
                let _: () = msg_send![status,setMenu:&*menu];
            } else {
                let item: Object = msg_send![class!(NSMenuItem), new];
                let _: () = msg_send![&*main,addItem:&*item];
                let _: () = msg_send![&*item,setSubmenu:&*menu];
            }
            if title == "Edit" {
                for (label, action, key) in [
                    ("Cut", sel!(cut:), "x"),
                    ("Copy", sel!(copy:), "c"),
                    ("Paste", sel!(paste:), "v"),
                    ("Select All", sel!(selectAll:), "a"),
                ] {
                    add(&menu, label, action, key);
                }
            } else {
                for (label, tag, key) in [
                    ("Show Frame", 55isize, ""),
                    ("Open Wallpaper…", 6, "o"),
                    ("Pause or Resume", 10, ""),
                    ("Mute or Unmute", 11, ""),
                    ("Next Wallpaper", 12, ""),
                    ("Settings…", 4, ","),
                ] {
                    let item = add(&menu, label, sel!(choose:), key);
                    let _: () = msg_send![&*item,setTarget:controller];
                    let _: () = msg_send![&*item,setTag:tag];
                }
                add(&menu, "Quit Frame", sel!(terminate:), "q");
            }
        }
        let _: () = msg_send![&*app,setMainMenu:&*main];
    }
}
