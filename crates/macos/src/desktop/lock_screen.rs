//! Set a user-approved still through NSWorkspace. Never capture the desktop
//! or modify loginwindow, system wallpaper databases or authentication UI.
use super::*;
use block2::RcBlock;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_core_media::CMTime;
use std::{
    fs,
    ptr::{self, NonNull},
};
use tempfile::NamedTempFile;

fn folder() -> Result<PathBuf> {
    Ok(crate::support()?.join("Lock Screen"))
}
fn temporary() -> Result<NamedTempFile> {
    let root = folder()?;
    fs::create_dir_all(&root)?;
    Ok(tempfile::Builder::new()
        .prefix("Frame-")
        .suffix(".png")
        .tempfile_in(root)?)
}
fn current(screen: &AnyObject) -> Option<PathBuf> {
    // SAFETY: The screen comes from the active wallpaper NSWindow.
    unsafe {
        let ws: Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let url: Option<Object> = msg_send![&*ws,desktopImageURLForScreen:screen];
        let url = url?;
        let path: Option<Retained<NSString>> = msg_send![&*url, path];
        Some(PathBuf::from(path?.to_string()))
    }
}
fn set(screen: &AnyObject, path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(
            "Wallpaper file unavailable. Choose a picture in System Settings → Wallpaper.".into(),
        );
    }
    let url = file_url(path)?;
    // SAFETY: The input URL and screen are retained for this synchronous call.
    unsafe {
        let ws: Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let options: Object = msg_send![class!(NSDictionary), dictionary];
        let mut error = ptr::null_mut::<AnyObject>();
        let ok: bool = msg_send![&*ws,setDesktopImageURL:&*url,forScreen:screen,options:&*options,error:&mut error];
        if !ok {
            if let Some(error) = error.as_ref() {
                let description: Retained<NSString> = msg_send![error, localizedDescription];
                return Err(description.to_string().into());
            }
            return Err("macOS did not accept the wallpaper.".into());
        }
    }
    Ok(())
}

fn save_image(image: &AnyObject, path: &Path) -> Result<()> {
    let url = file_url(path)?;
    // SAFETY: NSImage is converted to a single PNG through NSBitmapImageRep.
    unsafe {
        let data: Option<Object> = msg_send![image, TIFFRepresentation];
        let data = data.ok_or("Image has no bitmap representation")?;
        let rep: Option<Object> = msg_send![class!(NSBitmapImageRep),imageRepWithData:&*data];
        let rep = rep.ok_or("Could not decode the wallpaper")?;
        let props: Object = msg_send![class!(NSDictionary), dictionary];
        let png: Option<Object> =
            msg_send![&*rep,representationUsingType:4usize,properties:&*props];
        let png = png.ok_or("PNG conversion failed")?;
        let ok: bool = msg_send![&*png,writeToURL:&*url,atomically:false];
        if !ok {
            return Err("Could not save the wallpaper still".into());
        }
    }
    Ok(())
}

fn video_frame(player: &AnyObject) -> Result<Object> {
    // SAFETY: AVAssetImageGenerator copies an owned CGImage at playback time.
    unsafe {
        let item: Option<Object> = msg_send![player, currentItem];
        let item = item.ok_or("Wait for the video to start")?;
        let asset: Object = msg_send![&*item, asset];
        let time: CMTime = msg_send![&*item, currentTime];
        let generator: Object =
            msg_send![class!(AVAssetImageGenerator),assetImageGeneratorWithAsset:&*asset];
        let _: () = msg_send![&*generator,setAppliesPreferredTrackTransform:true];
        let image: *mut CGImage = msg_send![&*generator,copyCGImageAtTime:time,actualTime:ptr::null_mut::<CMTime>(),error:ptr::null_mut::<*mut AnyObject>()];
        let image =
            CFRetained::from_raw(NonNull::new(image).ok_or("Cannot read this video frame")?);
        Ok(
            msg_send![msg_send![class!(NSImage),alloc],initWithCGImage:&*image,size:NSSize::default()],
        )
    }
}

fn confirm(file: NamedTempFile, screen: &AnyObject) -> Result<()> {
    let url = file_url(file.path())?;
    // SAFETY: Preview and confirmation run on the main thread. Closing the
    // alert without approval drops the temporary file without changing macOS.
    unsafe {
        let preview: Option<Object> =
            msg_send![msg_send![class!(NSImage),alloc],initWithContentsOfURL:&*url];
        let preview = preview.ok_or("Snapshot unavailable")?;
        let alert: Object = msg_send![class!(NSAlert), new];
        let title = NSString::from_str("Use this still as the system wallpaper?");
        let detail = NSString::from_str(
            "macOS may also show it on the Lock Screen. The image stays on disk and may be visible to anyone at this Mac. Frame continues animating on the desktop. Dynamic wallpapers may need to be restored in System Settings.",
        );
        let _: () = msg_send![&*alert,setMessageText:&*title];
        let _: () = msg_send![&*alert,setInformativeText:&*detail];
        let bounds = NSRect::new(NSPoint::default(), NSSize::new(400., 225.));
        let image_view: Object =
            msg_send![msg_send![class!(NSImageView),alloc],initWithFrame:bounds];
        let _: () = msg_send![&*image_view,setImageScaling:3usize];
        let _: () = msg_send![&*image_view,setImage:&*preview];
        let _: () = msg_send![&*alert,setAccessoryView:&*image_view];
        for text in ["Cancel", "Use Still"] {
            let text = NSString::from_str(text);
            let _: Object = msg_send![&*alert,addButtonWithTitle:&*text];
        }
        let result: isize = msg_send![&*alert, runModal];
        if result != 1001 {
            return Ok(());
        }
    }
    let old = current(screen);
    let original = crate::original_wallpaper(&folder()?, old.as_deref())?;
    let record = file.path().with_extension("json");
    if let Some(path) = original {
        fs::write(&record, serde_json::to_vec(&path)?)?;
    }
    if let Err(e) = set(screen, file.path()) {
        let _ = fs::remove_file(record);
        return Err(e);
    }
    file.keep()?;
    Ok(())
}
fn screen(display: &Display) -> Result<Object> {
    // SAFETY: NSWindow.screen is nullable when a display disconnects.
    let screen: Option<Object> = unsafe { msg_send![&*display.window, screen] };
    screen.ok_or_else(|| "Display disconnected".into())
}
pub(super) fn restore(display: &Display) -> Result<()> {
    let screen = screen(display)?;
    let root = folder()?;
    let now = current(&screen);
    let path = now
        .as_deref()
        .filter(|p| crate::managed_still(&root, p))
        .ok_or("Frame is not managing this display’s current system wallpaper.")?;
    let original = crate::original_wallpaper(&root, Some(path))?
        .ok_or("No previous image was available. Use System Settings → Wallpaper.")?;
    set(&screen, &original)
}

pub(super) fn snapshot(display: &mut Display) -> Result<()> {
    let screen = screen(display)?;
    let file = temporary()?;
    match &mut display.playback {
        Playback::Metal(engine) => {
            let w = (display.frame.size.width * display.scale) as u32;
            let h = (display.frame.size.height * display.scale) as u32;
            engine.snapshot(w, h, file.path())?;
        }
        Playback::Image(view) => {
            // SAFETY: Image playback owns an NSImageView.
            let image: Object = unsafe { msg_send![&**view, image] };
            save_image(&image, file.path())?;
        }
        Playback::Video { player, .. } => save_image(&*video_frame(player)?, file.path())?,
        Playback::Web(view) => {
            drop(file);
            // WKWebView returns only its own rendered contents, never the
            // user's Finder icons, desktop windows or other apps.
            let callback = RcBlock::new(move |image: *mut AnyObject, _error: *mut AnyObject| {
                let result = (|| -> Result<()> {
                    // SAFETY: The callback's NSImage is valid until it returns.
                    let image =
                        unsafe { image.as_ref() }.ok_or("WebKit could not capture this page")?;
                    let file = temporary()?;
                    save_image(image, file.path())?;
                    confirm(file, &screen)
                })();
                if let Err(e) = result {
                    super::interface::notice(&e.to_string())
                }
            });
            // SAFETY: WebKit copies the block and calls it on the main thread.
            unsafe {
                let loading: bool = msg_send![&**view, isLoading];
                if loading {
                    return Err("Wait for this page to load before taking a still.".into());
                }
                let _: () = msg_send![&**view,takeSnapshotWithConfiguration:ptr::null::<AnyObject>(),completionHandler:&*callback];
            }
            return Ok(());
        }
    }
    confirm(file, &screen)
}
