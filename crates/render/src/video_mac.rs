//! Decode packaged MP4 layers using the system AVFoundation codecs.
use crate::{GpuContext, GpuTexture};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGColorSpace, CGContext, CGImage};
use objc2_core_media::CMTime;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::{
    cell::Cell,
    io::Write,
    ptr::{self, NonNull},
};

#[link(name = "AVFoundation", kind = "framework")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits: usize,
        stride: usize,
        space: &CGColorSpace,
        info: u32,
    ) -> *mut CGContext;
}

pub struct VideoTexturePlayer {
    generator: Retained<AnyObject>,
    _file: tempfile::NamedTempFile,
    duration: f64,
    time: Cell<f64>,
    last: Cell<i64>,
}

impl VideoTexturePlayer {
    pub fn from_mp4_bytes(
        gpu: &GpuContext,
        bytes: &[u8],
        flags: u32,
        label: &str,
    ) -> Result<(Self, GpuTexture), String> {
        let mut file = tempfile::Builder::new()
            .suffix(".mp4")
            .tempfile()
            .map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        let path = NSString::from_str(file.path().to_str().ok_or("invalid temporary path")?);
        // SAFETY: AVAsset and AVAssetImageGenerator retain the file URL and asset.
        let (generator, duration) = unsafe {
            let url: Retained<AnyObject> = msg_send![class!(NSURL),fileURLWithPath:&*path];
            let asset: Retained<AnyObject> = msg_send![class!(AVURLAsset),URLAssetWithURL:&*url,options:ptr::null::<AnyObject>()];
            let duration: CMTime = msg_send![&*asset, duration];
            let generator: Retained<AnyObject> =
                msg_send![class!(AVAssetImageGenerator),assetImageGeneratorWithAsset:&*asset];
            let tolerance = CMTime::new(1, 60);
            let _: () = msg_send![&*generator,setRequestedTimeToleranceBefore:tolerance];
            let _: () = msg_send![&*generator,setRequestedTimeToleranceAfter:tolerance];
            (generator, duration.seconds())
        };
        if !duration.is_finite() || duration <= 0. {
            return Err("invalid embedded MP4 duration".into());
        }
        let player = Self {
            generator,
            _file: file,
            duration,
            time: Cell::new(0.),
            last: Cell::new(-1),
        };
        let image = player.image().ok_or("cannot decode first MP4 frame")?;
        let w = CGImage::width(Some(&image));
        let h = CGImage::height(Some(&image));
        let max = gpu.device().limits().max_texture_dimension_2d as usize;
        if w == 0 || h == 0 || w > max || h > max || w * h > 33_554_432 {
            return Err("unsupported MP4 dimensions".into());
        }
        let texture = GpuTexture::video_target(gpu, w as u32, h as u32, flags, label);
        player.upload(gpu, &texture, &image);
        Ok((player, texture))
    }

    fn image(&self) -> Option<CFRetained<CGImage>> {
        // SAFETY: The copy method returns a +1 CGImage, or null on failure.
        unsafe {
            let time = CMTime::with_seconds(self.time.get(), 600);
            let image: *mut CGImage = msg_send![&*self.generator,copyCGImageAtTime:time,actualTime:ptr::null_mut::<CMTime>(),error:ptr::null_mut::<*mut AnyObject>()];
            Some(CFRetained::from_raw(NonNull::new(image)?))
        }
    }
    pub fn request_time(&self, time: f32) {
        self.time.set(f64::from(time).rem_euclid(self.duration));
    }
    pub fn upload_ready(
        &self,
        gpu: &GpuContext,
        _encoder: &mut wgpu::CommandEncoder,
        tex: &GpuTexture,
    ) {
        let tick = (self.time.get() * 60.) as i64;
        if self.last.replace(tick) != tick
            && let Some(image) = self.image()
        {
            self.upload(gpu, tex, &image);
        }
    }
    fn upload(&self, gpu: &GpuContext, tex: &GpuTexture, image: &CGImage) {
        let (w, h) = tex.texture_size;
        let mut data = vec![0u8; w as usize * h as usize * 4];
        let Some(space) = CGColorSpace::new_device_rgb() else {
            return;
        };
        // SAFETY: The context draws premultiplied RGBA8 into the exact stride
        // and dimensions allocated above and is released before reading data.
        unsafe {
            let Some(p) = NonNull::new(CGBitmapContextCreate(
                data.as_mut_ptr(),
                w as usize,
                h as usize,
                8,
                w as usize * 4,
                &space,
                1,
            )) else {
                return;
            };
            let context = CFRetained::from_raw(p);
            CGContext::draw_image(
                Some(&context),
                NSRect::new(NSPoint::default(), NSSize::new(w.into(), h.into())),
                Some(image),
            );
        }
        gpu.queue().write_texture(
            tex.texture.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            tex.texture.size(),
        );
    }
}
