//! Video and audio in the viewer (`<video controls>` and `<audio controls>`
//! in `Viewer.tsx`), through AVFoundation: an `AVPlayer` for the file and,
//! for video, an `AVPlayerItemVideoOutput` whose frames (IOSurface-backed
//! `420f` pixel buffers) gpui draws as a surface, so playback costs the UI
//! thread a buffer swap a frame. Seeking is frame-exact.
//!
//! Verification runs never make a sound: every player there is muted at
//! volume 0, and unmuting is ignored.

use std::path::Path;

/// Whether this run is a hidden verification run, whose players stay silent.
fn silent() -> bool {
    std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some()
}

#[cfg(target_os = "macos")]
pub use mac::Player;

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use objc2_core_foundation::CFRetained;
    use objc2_core_video::CVPixelBuffer;
    use objc2_foundation::NSString;
    use std::ffi::c_void;
    use std::ptr::NonNull;

    /// CoreMedia's `CMTime`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CMTime {
        value: i64,
        timescale: i32,
        flags: u32,
        epoch: i64,
    }

    // SAFETY: CoreMedia's layout; the struct is anonymous in its headers (`{?=qiIq}`).
    unsafe impl Encode for CMTime {
        const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]);
    }
    // SAFETY: as above.
    unsafe impl RefEncode for CMTime {
        const ENCODING_REF: Encoding = Encoding::Pointer(&<Self as Encode>::ENCODING);
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    // SAFETY: CoreGraphics' `CGSize` on 64-bit platforms.
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    /// A `CVPixelBufferRef` as message sends return it.
    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct BufferRef(*mut c_void);

    // SAFETY: a pointer to CoreVideo's opaque `__CVBuffer`.
    unsafe impl Encode for BufferRef {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
    }

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "CoreMedia", kind = "framework")]
    unsafe extern "C" {
        fn CMTimeGetSeconds(time: CMTime) -> f64;
        fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CMTime;
        static kCMTimeZero: CMTime;
    }

    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        static kCVPixelBufferPixelFormatTypeKey: *const c_void;
        static kCVPixelBufferMetalCompatibilityKey: *const c_void;
        static kCVPixelBufferIOSurfacePropertiesKey: *const c_void;
    }

    /// `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`, the format gpui's surfaces draw.
    const FORMAT_420F: u32 = 0x3432_3066;
    /// `AVPlayerItemStatusReadyToPlay`.
    const READY: isize = 1;

    pub struct Player {
        player: Retained<AnyObject>,
        item: Retained<AnyObject>,
        output: Option<Retained<AnyObject>>,
        frame: Option<CFRetained<CVPixelBuffer>>,
        speed: f32,
        silent: bool,
    }

    fn key(raw: *const c_void) -> &'static AnyObject {
        // SAFETY: CoreVideo's constant CFStrings live for the process and are
        // toll-free bridged to NSString.
        unsafe { &*(raw as *const AnyObject) }
    }

    impl Player {
        /// A paused player for the media file at `path`; `video` also takes its frames.
        pub fn open(path: &Path, video: bool) -> Option<Self> {
            let path = NSString::from_str(path.to_str()?);
            // SAFETY: documented AVFoundation and Foundation messages with their
            // declared argument types; every object is retained by `Retained`.
            unsafe {
                let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), fileURLWithPath: &*path];
                let item: Option<Retained<AnyObject>> = msg_send![class!(AVPlayerItem), playerItemWithURL: &*url?];
                let item = item?;
                let output = if video {
                    let attributes: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
                    let format: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithUnsignedInt: FORMAT_420F];
                    let metal: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: Bool::YES];
                    let surface: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
                    let _: () = msg_send![&*attributes, setObject: &*format, forKey: key(kCVPixelBufferPixelFormatTypeKey)];
                    let _: () = msg_send![&*attributes, setObject: &*metal, forKey: key(kCVPixelBufferMetalCompatibilityKey)];
                    let _: () = msg_send![&*attributes, setObject: &*surface, forKey: key(kCVPixelBufferIOSurfacePropertiesKey)];
                    let output: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
                    let output: Option<Retained<AnyObject>> = msg_send![output, initWithPixelBufferAttributes: &*attributes];
                    let output = output?;
                    let _: () = msg_send![&*item, addOutput: &*output];
                    Some(output)
                } else {
                    None
                };
                let player: Option<Retained<AnyObject>> = msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
                let player = player?;
                let silent = silent();
                if silent {
                    let _: () = msg_send![&*player, setMuted: Bool::YES];
                    let _: () = msg_send![&*player, setVolume: 0f32];
                }
                Some(Player { player, item, output, frame: None, speed: 1., silent })
            }
        }

        /// The item is loaded: its duration and size are known.
        pub fn ready(&self) -> bool {
            // SAFETY: a property of a live item.
            let status: isize = unsafe { msg_send![&*self.item, status] };
            status == READY
        }

        pub fn play(&self) {
            // SAFETY: `setRate:` starts playback at the chosen speed.
            unsafe {
                let _: () = msg_send![&*self.player, setRate: self.speed];
            }
        }

        pub fn pause(&self) {
            // SAFETY: a message to a live player.
            unsafe {
                let _: () = msg_send![&*self.player, pause];
            }
        }

        pub fn playing(&self) -> bool {
            // SAFETY: a property of a live player.
            let rate: f32 = unsafe { msg_send![&*self.player, rate] };
            rate != 0.
        }

        pub fn toggle(&self) {
            if self.playing() { self.pause() } else { self.play() }
        }

        pub fn speed(&self) -> f32 {
            self.speed
        }

        /// The playback speed, kept while paused (`playbackRate`).
        pub fn set_speed(&mut self, speed: f32) {
            self.speed = speed;
            if self.playing() {
                self.play();
            }
        }

        pub fn muted(&self) -> bool {
            // SAFETY: a property of a live player.
            let muted: Bool = unsafe { msg_send![&*self.player, isMuted] };
            muted.as_bool()
        }

        pub fn set_muted(&self, muted: bool) {
            // SAFETY: as above; verification runs stay muted.
            unsafe {
                let _: () = msg_send![&*self.player, setMuted: Bool::new(muted || self.silent)];
            }
        }

        pub fn volume(&self) -> f32 {
            // SAFETY: a property of a live player.
            unsafe { msg_send![&*self.player, volume] }
        }

        pub fn set_volume(&self, volume: f32) {
            let volume = if self.silent { 0. } else { volume.clamp(0., 1.) };
            // SAFETY: as above.
            unsafe {
                let _: () = msg_send![&*self.player, setVolume: volume];
            }
        }

        /// Seconds into the item.
        pub fn position(&self) -> f64 {
            // SAFETY: a property of a live item and a CoreMedia conversion.
            let time: CMTime = unsafe { msg_send![&*self.item, currentTime] };
            let seconds = unsafe { CMTimeGetSeconds(time) };
            if seconds.is_finite() { seconds } else { 0. }
        }

        /// The length in seconds, once known.
        pub fn duration(&self) -> Option<f64> {
            if !self.ready() {
                return None;
            }
            // SAFETY: as above.
            let time: CMTime = unsafe { msg_send![&*self.item, duration] };
            let seconds = unsafe { CMTimeGetSeconds(time) };
            (seconds.is_finite() && seconds > 0.).then_some(seconds)
        }

        /// The video's size in points, once known.
        pub fn size(&self) -> Option<(f64, f64)> {
            // SAFETY: a property of a live item.
            let size: CGSize = unsafe { msg_send![&*self.item, presentationSize] };
            (size.width > 0. && size.height > 0.).then_some((size.width, size.height))
        }

        /// Moves to `seconds`, frame-exact.
        pub fn seek(&self, seconds: f64) {
            let seconds = seconds.max(0.);
            // SAFETY: documented message with CoreMedia times.
            unsafe {
                let time = CMTimeMakeWithSeconds(seconds, 600);
                let _: () = msg_send![&*self.player, seekToTime: time, toleranceBefore: kCMTimeZero, toleranceAfter: kCMTimeZero];
            }
        }

        /// The frame to show now: a new one if the output has it, else the last.
        pub fn frame(&mut self) -> Option<CFRetained<CVPixelBuffer>> {
            if let Some(output) = &self.output {
                // SAFETY: documented messages; `copyPixelBuffer…` returns a +1 buffer
                // that `CFRetained` takes over.
                unsafe {
                    let time: CMTime = msg_send![&*self.item, currentTime];
                    let fresh: Bool = msg_send![&**output, hasNewPixelBufferForItemTime: time];
                    if fresh.as_bool() {
                        let buffer: BufferRef = msg_send![&**output, copyPixelBufferForItemTime: time, itemTimeForDisplay: std::ptr::null_mut::<CMTime>()];
                        if let Some(buffer) = NonNull::new(buffer.0.cast::<CVPixelBuffer>()) {
                            self.frame = Some(CFRetained::from_raw(buffer));
                        }
                    }
                }
            }
            self.frame.clone()
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            self.pause();
            // SAFETY: lets the player release the item and its decoder now.
            unsafe {
                let _: () = msg_send![&*self.player, replaceCurrentItemWithPlayerItem: std::ptr::null::<AnyObject>()];
            }
        }
    }
}

/// `m:ss` (or `h:mm:ss`), as the media controls show times.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.).floor() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clocks_read_as_media_controls_do() {
        assert_eq!(super::clock(0.), "0:00");
        assert_eq!(super::clock(65.9), "1:05");
        assert_eq!(super::clock(3723.), "1:02:03");
    }
}
