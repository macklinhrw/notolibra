//! Media for the Library's checks, made here rather than downloaded: a short
//! H.264 movie written with AVFoundation's `AVAssetWriter` from procedural
//! frames, a WAV tone, and a one-page PDF. Nothing here plays anything.

use std::path::Path;

/// A one-page PDF (200 × 300 points) with a blue square, offsets computed.
pub fn pdf() -> Vec<u8> {
    let stream = "0.2 0.4 0.8 rg 20 20 160 260 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// A mono 16-bit WAV: `seconds` of a quiet 440 Hz tone.
pub fn wav(seconds: f64) -> Vec<u8> {
    let rate = 22_050u32;
    let samples: Vec<i16> = (0..(rate as f64 * seconds) as usize)
        .map(|i| ((i as f64 * 440. * std::f64::consts::TAU / rate as f64).sin() * 3000.) as i16)
        .collect();
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Writes a `frames`-frame, 30 fps H.264 movie of `width × height` to `path`:
/// a blue field with a white bar sweeping across it. Blocks until written.
#[cfg(target_os = "macos")]
pub fn movie(path: &Path, width: usize, height: usize, frames: i64) -> Result<(), String> {
    use objc2::encode::{Encode, Encoding};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CMTime {
        value: i64,
        timescale: i32,
        flags: u32,
        epoch: i64,
    }
    // SAFETY: CoreMedia's layout (`{?=qiIq}`).
    unsafe impl Encode for CMTime {
        const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]);
    }
    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct BufferRef(*mut c_void);
    // SAFETY: a pointer to CoreVideo's opaque `__CVBuffer`.
    unsafe impl Encode for BufferRef {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
    }

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVFileTypeQuickTimeMovie: *const AnyObject;
        static AVMediaTypeVideo: *const AnyObject;
        static AVVideoCodecKey: *const AnyObject;
        static AVVideoCodecTypeH264: *const AnyObject;
        static AVVideoWidthKey: *const AnyObject;
        static AVVideoHeightKey: *const AnyObject;
    }
    #[link(name = "CoreMedia", kind = "framework")]
    unsafe extern "C" {
        fn CMTimeMake(value: i64, timescale: i32) -> CMTime;
    }
    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        fn CVPixelBufferCreate(
            allocator: *const c_void,
            width: usize,
            height: usize,
            format: u32,
            attributes: *const c_void,
            out: *mut *mut c_void,
        ) -> i32;
        fn CVPixelBufferLockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
        fn CVPixelBufferUnlockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
        fn CVPixelBufferGetBaseAddress(buffer: *mut c_void) -> *mut u8;
        fn CVPixelBufferGetBytesPerRow(buffer: *mut c_void) -> usize;
        fn CVPixelBufferRelease(buffer: *mut c_void);
    }
    const BGRA: u32 = 0x4247_5241;

    let _ = std::fs::remove_file(path);
    let path = NSString::from_str(path.to_str().ok_or("path")?);
    // SAFETY: documented AVFoundation, CoreVideo and Foundation calls with
    // their declared types; every pixel buffer is released after appending.
    unsafe {
        let obj = |p: *const AnyObject| &*p;
        let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), fileURLWithPath: &*path];
        let url = url.ok_or("url")?;
        let writer: Option<Retained<AnyObject>> = msg_send![class!(AVAssetWriter), assetWriterWithURL: &*url, fileType: obj(AVFileTypeQuickTimeMovie), error: std::ptr::null_mut::<*mut AnyObject>()];
        let writer = writer.ok_or("writer")?;
        let settings: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), dictionary];
        let w: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInteger: width as isize];
        let h: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInteger: height as isize];
        let _: () = msg_send![&*settings, setObject: obj(AVVideoCodecTypeH264), forKey: obj(AVVideoCodecKey)];
        let _: () = msg_send![&*settings, setObject: &*w, forKey: obj(AVVideoWidthKey)];
        let _: () = msg_send![&*settings, setObject: &*h, forKey: obj(AVVideoHeightKey)];
        let input: Option<Retained<AnyObject>> =
            msg_send![class!(AVAssetWriterInput), assetWriterInputWithMediaType: obj(AVMediaTypeVideo), outputSettings: &*settings];
        let input = input.ok_or("input")?;
        let _: () = msg_send![&*input, setExpectsMediaDataInRealTime: Bool::NO];
        let adaptor: Option<Retained<AnyObject>> = msg_send![class!(AVAssetWriterInputPixelBufferAdaptor), assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*input, sourcePixelBufferAttributes: std::ptr::null::<AnyObject>()];
        let adaptor = adaptor.ok_or("adaptor")?;
        let _: () = msg_send![&*writer, addInput: &*input];
        let started: Bool = msg_send![&*writer, startWriting];
        if !started.as_bool() {
            return Err("startWriting failed".into());
        }
        let _: () = msg_send![&*writer, startSessionAtSourceTime: CMTimeMake(0, 30)];
        for frame in 0..frames {
            for _ in 0..500 {
                let ready: Bool = msg_send![&*input, isReadyForMoreMediaData];
                if ready.as_bool() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let mut buffer = std::ptr::null_mut();
            if CVPixelBufferCreate(std::ptr::null(), width, height, BGRA, std::ptr::null(), &mut buffer) != 0 || buffer.is_null() {
                return Err("CVPixelBufferCreate failed".into());
            }
            CVPixelBufferLockBaseAddress(buffer, 0);
            let base = CVPixelBufferGetBaseAddress(buffer);
            let stride = CVPixelBufferGetBytesPerRow(buffer);
            let bar = (frame as usize * width / frames.max(1) as usize).min(width - 1);
            for y in 0..height {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), width * 4);
                for x in 0..width {
                    let pixel = if x.abs_diff(bar) < width / 16 { [255, 255, 255, 255] } else { [200, 90, 30, 255] };
                    row[x * 4..x * 4 + 4].copy_from_slice(&pixel);
                }
            }
            CVPixelBufferUnlockBaseAddress(buffer, 0);
            let appended: Bool = msg_send![&*adaptor, appendPixelBuffer: BufferRef(buffer), withPresentationTime: CMTimeMake(frame, 30)];
            CVPixelBufferRelease(buffer);
            if !appended.as_bool() {
                return Err(format!("frame {frame} wasn't appended"));
            }
        }
        let _: () = msg_send![&*input, markAsFinished];
        let done = block2::RcBlock::new(|| {});
        let _: () = msg_send![&*writer, finishWritingWithCompletionHandler: &*done];
        for _ in 0..1000 {
            // AVAssetWriterStatusCompleted = 2, Failed = 3.
            let status: isize = msg_send![&*writer, status];
            match status {
                2 => return Ok(()),
                3 => return Err("writing failed".into()),
                _ => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
        Err("writing timed out".into())
    }
}
