//! FFT spectrum extraction matching
//! Wallpaper Engine's 128-band stereo audio array format.

pub mod fft;
pub mod media;
pub mod sound;

pub use fft::{AudioSpectrumSnapshot, BANDS_PER_CHANNEL, FFT_SIZE, SpectrumAnalyzer};
pub use media::{MediaMetadataSnapshot, MediaPlaybackState};
pub use sound::{SceneSoundPlayer, SoundLayerSpec, SoundPlaybackMode};

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-audio"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-audio");
    }
}
