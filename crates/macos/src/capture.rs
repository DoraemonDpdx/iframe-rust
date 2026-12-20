//! Opt-in stereo system playback tap (macOS 14.2+). No microphone or disk recording.
use super::Result;
use frame_audio::{AudioSpectrumSnapshot, SpectrumAnalyzer};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
use objc2_foundation::NSString;
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Mutex,
};
type Object = Retained<AnyObject>;
type Create = unsafe extern "C" fn(&AnyObject, *mut u32) -> i32;
type Destroy = unsafe extern "C" fn(u32) -> i32;

// Single system tap. A bounded queue keeps allocations and FFT work off the I/O thread.
static SAMPLES: Mutex<Vec<f32>> = Mutex::new(Vec::new());
unsafe extern "C-unwind" fn receive(
    _: u32,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: *mut c_void,
) -> i32 {
    let Ok(mut samples) = SAMPLES.try_lock() else {
        return 0;
    };
    // SAFETY: CoreAudio supplies a variable-length AudioBufferList valid for
    // this callback. The tap format was checked before starting the device.
    unsafe {
        let list = input.as_ref();
        let buffers =
            std::slice::from_raw_parts(list.mBuffers.as_ptr(), list.mNumberBuffers as usize);
        let free = samples.capacity() - samples.len();
        match buffers {
            [b] if b.mNumberChannels == 2 && !b.mData.is_null() => {
                let n = (b.mDataByteSize as usize / 4).min(free) & !1;
                samples.extend_from_slice(std::slice::from_raw_parts(b.mData.cast::<f32>(), n));
            }
            [l, r]
                if !l.mData.is_null()
                    && !r.mData.is_null()
                    && l.mNumberChannels == 1
                    && r.mNumberChannels == 1 =>
            {
                let n = (l.mDataByteSize.min(r.mDataByteSize) as usize / 4).min(free / 2);
                for i in 0..n {
                    samples.push(*l.mData.cast::<f32>().add(i));
                    samples.push(*r.mData.cast::<f32>().add(i));
                }
            }
            _ => {}
        }
    }
    0
}
pub struct Capture {
    tap: u32,
    device: u32,
    callback: AudioDeviceIOProcID,
    destroy: Destroy,
    fft: SpectrumAnalyzer,
}
fn check(code: i32) -> Result<()> {
    if code != 0 {
        return Err(format!("Core Audio error {code}. Check System Settings → Privacy & Security → Screen & System Audio Recording.").into());
    }
    Ok(())
}
impl Capture {
    pub fn start() -> Result<Self> {
        let unavailable = "System sound requires macOS 14.2 or later";
        let class = AnyClass::get(c"CATapDescription").ok_or(unavailable)?;
        // SAFETY: Resolve both versioned symbols before use so the app can
        // still launch on older systems. CoreAudio is linked by the audio crate.
        unsafe {
            let create = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"AudioHardwareCreateProcessTap".as_ptr(),
            );
            let destroy = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"AudioHardwareDestroyProcessTap".as_ptr(),
            );
            if create.is_null() || destroy.is_null() {
                return Err(unavailable.into());
            }
            let create = std::mem::transmute::<*mut c_void, Create>(create);
            let destroy = std::mem::transmute::<*mut c_void, Destroy>(destroy);
            let mut process = 0u32;
            let pid = std::process::id() as i32;
            let mut property = AudioObjectPropertyAddress {
                mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: 0,
            };
            let mut bytes = size_of::<u32>() as u32;
            let result = AudioObjectGetPropertyData(
                kAudioObjectSystemObject as u32,
                NonNull::from(&mut property),
                size_of::<i32>() as u32,
                ptr::from_ref(&pid).cast(),
                NonNull::from(&mut bytes),
                NonNull::from(&mut process).cast(),
            );
            let excluded: Object = if result == 0 && process != 0 {
                let id: Object = msg_send![class!(NSNumber),numberWithUnsignedInt:process];
                msg_send![class!(NSArray),arrayWithObject:&*id]
            } else {
                msg_send![class!(NSArray), array]
            };
            let desc: Object =
                msg_send![msg_send![class,alloc],initStereoGlobalTapButExcludeProcesses:&*excluded];
            let _: () = msg_send![&*desc,setPrivate:true];
            let id: Object = msg_send![&*desc, UUID];
            let uid: Retained<NSString> = msg_send![&*id, UUIDString];
            let mut state = Self {
                tap: 0,
                device: 0,
                callback: None,
                destroy,
                fft: SpectrumAnalyzer::new(48000),
            };
            check(create(&desc, &mut state.tap))?;
            let mut address = AudioObjectPropertyAddress {
                mSelector: kAudioTapPropertyFormat,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: 0,
            };
            let mut format: AudioStreamBasicDescription = std::mem::zeroed();
            let mut size = size_of::<AudioStreamBasicDescription>() as u32;
            check(AudioObjectGetPropertyData(
                state.tap,
                NonNull::from(&mut address),
                0,
                ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut format).cast(),
            ))?;
            if format.mFormatID != u32::from_be_bytes(*b"lpcm")
                || format.mFormatFlags & 1 == 0
                || format.mBitsPerChannel != 32
                || format.mChannelsPerFrame != 2
            {
                return Err("Unsupported tap format".into());
            }
            state.fft = SpectrumAnalyzer::new(format.mSampleRate as u32);
            let json=serde_json::json!({"name":"Frame Audio","uid":format!("frame-{}",uid),"private":true,"tapautostart":true,"taps":[{"uid":uid.to_string(),"drift":true}]}).to_string();
            let data: Object = msg_send![class!(NSData),dataWithBytes:json.as_ptr().cast::<c_void>(),length:json.len()];
            let dict: Option<Object> = msg_send![class!(NSJSONSerialization),JSONObjectWithData:&*data,options:0usize,error:ptr::null_mut::<*mut AnyObject>()];
            let dict = dict.ok_or("Invalid audio configuration")?;
            // NSDictionary and CFDictionary are toll-free bridged.
            check(AudioHardwareCreateAggregateDevice(
                &*ptr::from_ref(&*dict).cast(),
                NonNull::from(&mut state.device),
            ))?;
            *SAMPLES.lock().unwrap() = Vec::with_capacity(32768);
            check(AudioDeviceCreateIOProcID(
                state.device,
                Some(receive),
                ptr::null_mut(),
                NonNull::from(&mut state.callback),
            ))?;
            check(AudioDeviceStart(state.device, state.callback))?;
            Ok(state)
        }
    }
    pub fn snapshot(&mut self) -> AudioSpectrumSnapshot {
        let mut samples = SAMPLES.lock().unwrap();
        if samples.is_empty() {
            return self.fft.decay_silence();
        }
        self.fft.push_stereo(&samples);
        samples.clear();
        drop(samples);
        self.fft.compute_snapshot()
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: Only stop successfully created resources, in reverse order.
        unsafe {
            if self.callback.is_some() {
                AudioDeviceStop(self.device, self.callback);
                AudioDeviceDestroyIOProcID(self.device, self.callback);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.tap != 0 {
                (self.destroy)(self.tap);
            }
        }
    }
}
