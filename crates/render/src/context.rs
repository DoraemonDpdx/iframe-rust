//! `wgpu` instance, adapter, device, and presentation strategy management.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::error::{RenderError, Result};

/// GPU adapter power preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuPowerProfile {
    /// Prefer integrated / low-power GPU (e.g., AMD Radeon 780M / Intel iGPU) to avoid
    /// waking a laptop's discrete GPU for wallpapers. Default for maximum efficiency.
    LowPower,
    /// Prefer discrete / high-performance GPU (opt-in for heavy 3D scene wallpapers).
    HighPerformance,
}

/// Configuration for creating a `GpuContext`.
#[derive(Debug, Clone, Copy)]
pub struct GpuContextConfig {
    /// Preferred GPU power class.
    pub power_profile: GpuPowerProfile,
    /// Allow falling back to software rasterizer (WARP) when no hardware adapter matches.
    pub allow_software_fallback: bool,
}

impl Default for GpuContextConfig {
    fn default() -> Self {
        Self {
            power_profile: GpuPowerProfile::LowPower,
            allow_software_fallback: true,
        }
    }
}

/// Metadata about the active GPU adapter.
#[derive(Debug, Clone)]
pub struct AdapterSummary {
    /// Adapter human-readable name.
    pub name: String,
    /// Active graphics backend.
    pub backend: wgpu::Backend,
    /// Device class (`IntegratedGpu`, `DiscreteGpu`, `Cpu`, ...).
    pub device_type: wgpu::DeviceType,
}

/// Shared GPU context (`wgpu::Instance`, `Adapter`, `Device`, `Queue`) serving all monitors.
pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    summary: AdapterSummary,
    device_lost: Arc<AtomicBool>,
}

impl GpuContext {
    /// Creates a Metal instance.
    #[must_use]
    pub fn create_instance(_config: GpuContextConfig) -> wgpu::Instance {
        let backends = wgpu::Backends::METAL;
        let backend_options = wgpu::BackendOptions::default();
        let desc = wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options,
            display: None,
        };
        wgpu::Instance::new(desc)
    }

    /// Creates a `wgpu::Surface<'static>` from any window exposing `HasWindowHandle` + `HasDisplayHandle`.
    ///
    /// # Safety
    /// The caller must ensure the underlying AppKit view outlives the returned `wgpu::Surface<'static>`.
    pub unsafe fn create_surface_for_window<W>(
        instance: &wgpu::Instance,
        window: &W,
    ) -> Result<wgpu::Surface<'static>>
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        let raw_window_handle = window
            .window_handle()
            .map_err(|e| RenderError::InvalidWindowHandle(e.to_string()))?
            .as_raw();
        let raw_display_handle = window
            .display_handle()
            .map_err(|e| RenderError::InvalidWindowHandle(e.to_string()))?
            .as_raw();

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display_handle),
            raw_window_handle,
        };

        // SAFETY: Caller guarantees the native view outlives the returned `wgpu::Surface<'static>`.
        unsafe { instance.create_surface_unsafe(target) }
            .map_err(|e| RenderError::SurfaceCreation(e.to_string()))
    }

    /// Initializes a `GpuContext`, optionally ensuring adapter compatibility with `compatible_surface`.
    pub fn new(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        config: GpuContextConfig,
    ) -> Result<Self> {
        let power_preference = match config.power_profile {
            GpuPowerProfile::LowPower => wgpu::PowerPreference::LowPower,
            GpuPowerProfile::HighPerformance => wgpu::PowerPreference::HighPerformance,
        };

        let adapter_res =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                compatible_surface,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }));

        let adapter = match adapter_res {
            Ok(a) => a,
            Err(primary_err) if config.allow_software_fallback => {
                tracing::warn!(
                    error = %primary_err,
                    "primary GPU adapter unavailable; falling back to software rasterizer"
                );
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference,
                    compatible_surface,
                    force_fallback_adapter: true,
                    apply_limit_buckets: false,
                }))
                .map_err(|e| RenderError::AdapterNotFound(e.to_string()))?
            }
            Err(err) => return Err(RenderError::AdapterNotFound(err.to_string())),
        };

        let info = adapter.get_info();
        tracing::info!(
            adapter = %info.name,
            backend = ?info.backend,
            device_type = ?info.device_type,
            "initialized wgpu adapter"
        );

        let mut required_features = wgpu::Features::empty();
        if adapter
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        {
            required_features |= wgpu::Features::TEXTURE_COMPRESSION_BC;
        }

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("frame-rust-device"),
            required_features,
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            default_queue: wgpu::QueueDescriptor {
                label: Some("frame-rust-queue"),
            },
            memory_hints: wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: (4 * 1024 * 1024)..(8 * 1024 * 1024),
            },
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        }))
        .map_err(|e| RenderError::DeviceRequest(e.to_string()))?;

        let device_lost = Arc::new(AtomicBool::new(false));
        let lost_flag = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |reason, message| {
            tracing::error!(?reason, %message, "GPU device lost");
            lost_flag.store(true, Ordering::Release);
        });

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            summary: AdapterSummary {
                name: info.name,
                backend: info.backend,
                device_type: info.device_type,
            },
            device_lost,
        })
    }

    /// Returns the underlying `wgpu::Instance`.
    #[must_use]
    pub const fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// Returns the active `wgpu::Adapter`.
    #[must_use]
    pub const fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Returns the active `wgpu::Device`.
    #[must_use]
    pub const fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Returns the active `wgpu::Queue`.
    #[must_use]
    pub const fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Returns metadata about the selected GPU adapter.
    #[must_use]
    pub const fn summary(&self) -> &AdapterSummary {
        &self.summary
    }

    /// Returns `true` if `DXGI_ERROR_DEVICE_REMOVED` / `DeviceLost` has been observed.
    #[must_use]
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    /// Drains in-flight GPU submissions cleanly (bounded wait) so completed command buffers
    /// and transient staging memory can be reclaimed when pausing for fullscreen apps.
    pub fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_millis(200)),
        });
    }

    /// Returns `true` if the active GPU device supports hardware BC1/BC2/BC3 texture compression.
    #[must_use]
    pub fn supports_bc_compression(&self) -> bool {
        self.device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
    }

    /// Builds a low-latency `SurfaceConfiguration` preferring non-sRGB `Unorm` formats
    /// (`Bgra8Unorm` / `Rgba8Unorm`), matching Wallpaper Engine's sRGB-space scene shaders.
    pub fn build_unorm_surface_config(
        &self,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration> {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|fmt| {
                matches!(
                    fmt,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.first().copied())
            .ok_or(RenderError::UnsupportedSurface)?;

        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|&m| m == wgpu::CompositeAlphaMode::Opaque)
            .or_else(|| caps.alpha_modes.first().copied())
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        Ok(wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        })
    }

    /// Builds a low-latency, memory-efficient `SurfaceConfiguration` for a monitor surface.
    pub fn build_surface_config(
        &self,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration> {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|fmt| {
                matches!(
                    fmt,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )
            })
            .or_else(|| caps.formats.first().copied())
            .ok_or(RenderError::UnsupportedSurface)?;

        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|&m| m == wgpu::CompositeAlphaMode::Opaque)
            .or_else(|| caps.alpha_modes.first().copied())
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        Ok(wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            // Fifo is VSync-paced and guarantees low GPU/power usage on desktop wallpapers.
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        })
    }
}
