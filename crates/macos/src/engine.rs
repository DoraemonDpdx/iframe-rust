//! One Metal swap chain per AppKit wallpaper window.
use super::{Result, Wallpaper};
use frame_audio::{AudioSpectrumSnapshot, SceneSoundPlayer};
use frame_render::{
    GpuContext, GpuContextConfig, Live2DRenderer, SceneAlignment, SceneAssetSource,
    SceneMonitorSurface, SceneQualityConfig, SceneRenderer,
};
use frame_scene::AppSettings;
use objc2::{rc::Retained, runtime::AnyObject};
use raw_window_handle::{AppKitDisplayHandle, AppKitWindowHandle};
use std::{path::Path, ptr::NonNull};

enum Renderer {
    Scene(Box<SceneRenderer>, Option<SceneSoundPlayer>),
    Model(Box<Live2DRenderer>),
}
pub struct Engine {
    renderer: Renderer,
    surface: SceneMonitorSurface,
    gpu: GpuContext,
    // Rust drops the surface before its underlying NSView.
    _view: Retained<AnyObject>,
    elapsed: f32,
    speed: f32,
    pressed: bool,
    drawn: bool,
}

impl Engine {
    pub fn new(
        view: Retained<AnyObject>,
        source: &Wallpaper,
        size: (u32, u32),
        settings: &AppSettings,
        key: &Path,
        primary: bool,
    ) -> Result<Self> {
        let config = GpuContextConfig::default();
        let instance = GpuContext::create_instance(config);
        let handle = AppKitWindowHandle::new(NonNull::from(&*view).cast());
        // SAFETY: The NSView is retained in Engine and all creation and drawing
        // stays on the AppKit main thread. The view outlives its surface.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(AppKitDisplayHandle::new().into()),
                raw_window_handle: handle.into(),
            })?
        };
        let gpu = GpuContext::new(instance, Some(&surface), config)?;
        let surface = SceneMonitorSurface::new(&gpu, surface, size.0, size.1)?;
        let display = settings.display_override_for_path(key);
        let alignment = SceneAlignment::parse(&display.alignment);
        let renderer = match source {
            Wallpaper::Scene(path) => {
                let mut overrides = frame_scene::WallpaperProject::load_from_dir(key)
                    .map(|p| p.preset_overrides())
                    .unwrap_or_default();
                overrides.extend(settings.property_overrides_for_path(key));
                let assets = SceneAssetSource::open(path, settings.we_assets_override.as_deref())?
                    .with_user_property_overrides(overrides);
                let mut quality = SceneQualityConfig::from_settings(settings);
                quality.alignment = alignment;
                let mut scene = SceneRenderer::load_for_viewport_with_quality(
                    &gpu,
                    &assets,
                    surface.format(),
                    Some(size),
                    quality,
                )?;
                let specs = scene.take_sound_specs();
                let sound = (primary && !specs.is_empty())
                    .then(|| SceneSoundPlayer::start(specs, 0., true));
                Renderer::Scene(Box::new(scene), sound)
            }
            Wallpaper::Live2D(path) => {
                let mut model =
                    Live2DRenderer::load(&gpu, path, surface.format(), [0.05, 0.07, 0.12], None)?;
                model.set_alignment(alignment);
                Renderer::Model(Box::new(model))
            }
            _ => return Err("not a Metal wallpaper".into()),
        };
        Ok(Self {
            renderer,
            surface,
            gpu,
            _view: view,
            elapsed: 0.,
            speed: display.playback_speed,
            pressed: false,
            drawn: false,
        })
    }

    pub fn snapshot(&mut self, w: u32, h: u32, path: &Path) -> Result<()> {
        match &mut self.renderer {
            Renderer::Scene(scene, _) => {
                scene.render_to_png(&self.gpu, w, h, self.elapsed, None, path)?
            }
            Renderer::Model(model) => model.render_to_png(&self.gpu, w, h, path)?,
        }
        Ok(())
    }
    pub fn playback(&mut self, paused: bool, volume: f32) {
        if let Renderer::Scene(_, Some(sound)) = &mut self.renderer {
            sound.set_paused(paused);
            sound.set_master_volume(volume);
        }
    }
    pub fn frame(
        &mut self,
        delta: f32,
        (x, y): (f32, f32),
        pressed: bool,
        audio: AudioSpectrumSnapshot,
    ) -> Result<()> {
        let dt = delta.min(0.1) * self.speed;
        self.elapsed += dt;
        let down = pressed && !self.pressed;
        let up = !pressed && self.pressed;
        self.pressed = pressed;
        match &mut self.renderer {
            Renderer::Scene(scene, sound) => {
                if self.drawn && scene.is_strictly_static() {
                    return Ok(());
                }
                scene.set_audio_spectrum(audio);
                scene.set_pointer_buttons(pressed, down);
                if down {
                    scene.dispatch_cursor_down(x, y)
                }
                if up {
                    scene.dispatch_cursor_up(x, y)
                }
                if scene.needs_cursor_tracking() {
                    scene.dispatch_cursor_move(x, y)
                }
                self.surface
                    .render_scene_frame(&self.gpu, scene, self.elapsed, Some((x, y)))?;
                for name in scene.take_sound_triggers() {
                    if let Some(s) = sound {
                        s.trigger_layer(&name);
                    }
                }
            }
            Renderer::Model(model) => {
                model.set_mouse_norm(x, y);
                if down {
                    model.dispatch_cursor_down(x, y)
                }
                model.step(dt);
                self.surface.render_live2d_frame(&self.gpu, model)?;
            }
        }
        self.drawn = true;
        Ok(())
    }
}
