//! Frames of one window through ScreenCaptureKit: for every new frame, the time it reached
//! the screen and the rectangle of pixels that changed since the frame before.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCFrameStatus, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamFrameInfoDisplayTime, SCStreamFrameInfoStatus, SCStreamOutput, SCStreamOutputType,
    SCWindow,
};

use crate::clock;

/// The pixel format keylat asks for and reads: 8-bit blue, green, red, alpha.
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// A rectangle of changed pixels, `x0..x1` by `y0..y1`, in frame pixels from the top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Rect {
    pub fn union(self, o: Rect) -> Rect {
        Rect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
}

/// One frame of the window.
#[derive(Debug, Clone)]
pub struct Frame {
    /// When the frame reached the screen, in mach ticks (SCStreamFrameInfoDisplayTime).
    pub display: u64,
    /// When the frame reached this program.
    pub arrived: u64,
    /// The pixels that differ from the frame before, all of them; None for the first frame
    /// and for a frame identical to the one before.
    pub changed: Option<Rect>,
    /// The same pixels as runs of changed pixel rows, top to bottom, with unchanged rows
    /// between them: a title bar and a cursor redrawn in one frame are two runs.
    pub spans: Vec<Rect>,
}

impl Frame {
    pub fn new(display: u64, arrived: u64, spans: Vec<Rect>) -> Frame {
        let changed = spans.iter().copied().reduce(Rect::union);
        Frame {
            display,
            arrived,
            changed,
            spans,
        }
    }
}

struct Sink {
    prev: Vec<u8>,
    width: usize,
    tx: Sender<Frame>,
}

struct Ivars {
    sink: Mutex<Sink>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; FrameSink adds no Drop.
    #[unsafe(super(NSObject))]
    #[name = "KeylatFrameSink"]
    #[ivars = Ivars]
    struct FrameSink;

    // SAFETY: NSObject already conforms; FrameSink changes nothing of it.
    unsafe impl NSObjectProtocol for FrameSink {}

    // SAFETY: the method below has the protocol's selector and argument types.
    unsafe impl SCStreamOutput for FrameSink {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(
            &self,
            _stream: &SCStream,
            buffer: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind == SCStreamOutputType::Screen {
                self.frame(buffer);
            }
        }
    }
);

impl FrameSink {
    fn new(tx: Sender<Frame>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars {
            sink: Mutex::new(Sink {
                prev: Vec::new(),
                width: 0,
                tx,
            }),
        });
        // SAFETY: NSObject's init, on an allocated object whose ivars are set.
        unsafe { msg_send![super(this), init] }
    }

    fn frame(&self, buffer: &CMSampleBuffer) {
        let arrived = clock::now();
        let Some((status, display)) = frame_info(buffer) else {
            return;
        };
        if status != SCFrameStatus::Complete.0 {
            return;
        }
        // SAFETY: the buffer is valid for the duration of the callback.
        let Some(image) = (unsafe { buffer.image_buffer() }) else {
            return;
        };
        if CVPixelBufferGetPixelFormatType(&image) != BGRA {
            return;
        }
        let flags = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: a pixel buffer from ScreenCaptureKit; locked read-only around the reads below.
        if unsafe { CVPixelBufferLockBaseAddress(&image, flags) } != 0 {
            return;
        }
        let base = CVPixelBufferGetBaseAddress(&image) as *const u8;
        let stride = CVPixelBufferGetBytesPerRow(&image);
        let (width, height) = (
            CVPixelBufferGetWidth(&image),
            CVPixelBufferGetHeight(&image),
        );
        let row = width * 4;
        let mut pixels = Vec::with_capacity(row * height);
        if !base.is_null() {
            for y in 0..height {
                // SAFETY: the base address is locked, BGRA, with `height` rows of `stride` bytes,
                // each holding `width` 4-byte pixels.
                pixels.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(base.add(y * stride), row)
                });
            }
        }
        // SAFETY: unlocks the lock taken above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&image, flags) };
        if base.is_null() {
            return;
        }
        let mut sink = self
            .ivars()
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let spans = if sink.width == width && sink.prev.len() == pixels.len() {
            diff(&sink.prev, &pixels, width)
        } else {
            Vec::new()
        };
        sink.prev = pixels;
        sink.width = width;
        let _ = sink.tx.send(Frame::new(display, arrived, spans));
    }
}

/// The frame status and display time from the buffer's attachments.
fn frame_info(buffer: &CMSampleBuffer) -> Option<(isize, u64)> {
    // SAFETY: the buffer is valid for the duration of the callback.
    let array = unsafe { buffer.sample_attachments_array(false) }?;
    // SAFETY: CFArray and NSArray are toll-free bridged; ScreenCaptureKit puts one
    // CFDictionary (bridged to NSDictionary) per sample in it.
    let array: &NSArray<NSDictionary<NSString, AnyObject>> =
        unsafe { &*(std::ptr::from_ref(&*array).cast()) };
    let info = array.firstObject()?;
    // SAFETY: the keys are ScreenCaptureKit's own constants.
    let (status_key, time_key) = unsafe { (SCStreamFrameInfoStatus, SCStreamFrameInfoDisplayTime) };
    let status = info
        .objectForKey(status_key)?
        .downcast::<NSNumber>()
        .ok()?
        .integerValue();
    let display = info
        .objectForKey(time_key)?
        .downcast::<NSNumber>()
        .ok()?
        .unsignedLongLongValue();
    Some((status, display))
}

/// The pixels that differ between two frames of the same size, as runs of changed rows:
/// each run is the rows from one unchanged row to the next, with the columns that changed
/// in them.
pub fn diff(a: &[u8], b: &[u8], width: usize) -> Vec<Rect> {
    let row = width * 4;
    let mut spans: Vec<Rect> = Vec::new();
    let mut open = false;
    for (y, (ra, rb)) in a.chunks_exact(row).zip(b.chunks_exact(row)).enumerate() {
        if ra == rb {
            open = false;
            continue;
        }
        let same = |x: &usize| ra[x * 4..x * 4 + 4] == rb[x * 4..x * 4 + 4];
        let x0 = (0..width).find(|x| !same(x)).unwrap_or(0);
        let x1 = (0..width).rev().find(|x| !same(x)).map_or(width, |x| x + 1);
        let r = Rect {
            x0,
            y0: y,
            x1,
            y1: y + 1,
        };
        match spans.last_mut() {
            Some(last) if open => *last = last.union(r),
            _ => spans.push(r),
        }
        open = true;
    }
    spans
}

/// The shareable windows: on screen, without the desktop.
pub fn windows() -> Result<Vec<Retained<SCWindow>>, String> {
    struct Content(Option<Retained<SCShareableContent>>, Option<String>);
    // SAFETY: SCShareableContent is an immutable snapshot, safe to hand to another thread.
    unsafe impl Send for Content {}
    let (tx, rx) = channel();
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: ScreenCaptureKit passes a valid object or null for each.
            let content = unsafe { Retained::retain(content) };
            // SAFETY: as above.
            let error = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
            let _ = tx.send(Content(content, error));
        },
    );
    // SAFETY: the block matches the completion handler's signature and outlives the call.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &block,
        )
    };
    let Content(content, error) = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "ScreenCaptureKit did not answer".to_string())?;
    let content = content.ok_or_else(|| {
        format!(
            "no access to the screen ({}): grant Screen Recording",
            error.unwrap_or_default()
        )
    })?;
    // SAFETY: a plain getter on a valid object.
    Ok(unsafe { content.windows() }.to_vec())
}

/// A running capture of one window.
pub struct Capture {
    stream: Retained<SCStream>,
    /// Kept for as long as the stream may call it; None only once leaked on purpose.
    sink: Option<Retained<FrameSink>>,
    queue: Option<DispatchRetained<DispatchQueue>>,
    pub frames: Receiver<Frame>,
    /// Pixels per point.
    pub scale: f64,
}

impl Capture {
    pub fn start(window: &SCWindow) -> Result<Capture, String> {
        // SAFETY: plain ScreenCaptureKit constructors and setters on objects made here.
        let (filter, config, scale) = unsafe {
            let filter =
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window);
            let scale = f64::from(filter.pointPixelScale());
            let rect = filter.contentRect();
            let size = (
                (rect.size.width * scale).round() as usize,
                (rect.size.height * scale).round() as usize,
            );
            let config = SCStreamConfiguration::new();
            config.setWidth(size.0);
            config.setHeight(size.1);
            // Faster than any display, so the frame rate is the display's own.
            config.setMinimumFrameInterval(CMTime::new(1, 1000));
            config.setPixelFormat(BGRA);
            config.setShowsCursor(false);
            config.setIgnoreShadowsSingleWindow(true);
            config.setQueueDepth(5);
            (filter, config, scale)
        };
        let (tx, frames) = channel();
        let sink = FrameSink::new(tx);
        let queue = DispatchQueue::new("keylat.frames", None);
        // SAFETY: the filter and configuration are valid; the sink and queue live in Capture,
        // as long as the stream.
        let stream = unsafe {
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                None,
            );
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*sink),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|e| e.localizedDescription().to_string())?;
            stream
        };
        // SAFETY: the stream is valid; ScreenCaptureKit copies the completion handler.
        let started =
            completion(|block| unsafe { stream.startCaptureWithCompletionHandler(Some(block)) });
        if let Err(e) = started {
            if matches!(e, Incomplete::NoAnswer) {
                // The stream may still start and call the sink on its queue: keep them alive.
                std::mem::forget(sink);
                std::mem::forget(queue);
                std::mem::forget(stream);
            }
            return Err(format!("the capture did not start: {e}"));
        }
        Ok(Capture {
            stream,
            sink: Some(sink),
            queue: Some(queue),
            frames,
            scale,
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: the stream is valid; ScreenCaptureKit copies the completion handler.
        let stopped = completion(|block| unsafe {
            self.stream.stopCaptureWithCompletionHandler(Some(block))
        });
        if stopped.is_err() {
            // The stream may still call the sink on its queue: keep both alive for good.
            std::mem::forget(self.sink.take());
            std::mem::forget(self.queue.take());
        }
    }
}

/// Why a ScreenCaptureKit call did not complete.
enum Incomplete {
    Failed(String),
    /// No answer in time: the call may still complete later.
    NoAnswer,
}

impl std::fmt::Display for Incomplete {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Incomplete::Failed(e) => f.write_str(e),
            Incomplete::NoAnswer => f.write_str("no answer in 10 s"),
        }
    }
}

/// Calls `f` with a completion handler and waits for it. ScreenCaptureKit copies the
/// handler, so it may outlive this call.
fn completion(f: impl FnOnce(&block2::DynBlock<dyn Fn(*mut NSError)>)) -> Result<(), Incomplete> {
    let (tx, rx) = channel();
    let block = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: ScreenCaptureKit passes a valid error or null.
        let _ = tx.send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()));
    });
    f(&block);
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(None) => Ok(()),
        Ok(Some(e)) => Err(Incomplete::Failed(e)),
        Err(_) => Err(Incomplete::NoAnswer),
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use objc2_core_foundation::CFRetained;
    use objc2_core_media::{
        CMSampleTimingInfo, CMVideoFormatDescription, CMVideoFormatDescriptionCreateForImageBuffer,
        kCMTimeInvalid,
    };
    use objc2_core_video::{CVPixelBuffer, CVPixelBufferCreate};
    use objc2_foundation::NSMutableDictionary;

    use super::*;

    fn frame(w: usize, h: usize) -> Vec<u8> {
        vec![255; w * h * 4]
    }

    #[test]
    fn same_frames_have_no_change() {
        assert_eq!(diff(&frame(8, 4), &frame(8, 4), 8), []);
    }

    #[test]
    fn the_change_is_bounded_by_the_changed_pixels() {
        let (a, mut b) = (frame(8, 4), frame(8, 4));
        b[(8 + 2) * 4] = 0; // x 2, y 1, blue
        b[(2 * 8 + 5) * 4 + 3] = 0; // x 5, y 2, alpha
        assert_eq!(
            diff(&a, &b, 8),
            [Rect {
                x0: 2,
                y0: 1,
                x1: 6,
                y1: 3
            }]
        );
    }

    #[test]
    fn a_change_in_the_first_or_last_pixel_counts() {
        let (a, mut b) = (frame(8, 4), frame(8, 4));
        b[0] = 0;
        assert_eq!(
            diff(&a, &b, 8),
            [Rect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1
            }]
        );
        let mut c = frame(8, 4);
        c[8 * 4 * 4 - 1] = 0;
        assert_eq!(
            diff(&a, &c, 8),
            [Rect {
                x0: 7,
                y0: 3,
                x1: 8,
                y1: 4
            }]
        );
    }

    #[test]
    fn changes_with_unchanged_rows_between_are_separate_runs() {
        // A title bar and a cursor redrawn in one frame.
        let (a, mut b) = (frame(8, 6), frame(8, 6));
        b[(8 + 1) * 4] = 0; // x 1, y 1
        b[(4 * 8 + 6) * 4] = 0; // x 6, y 4
        b[(5 * 8 + 3) * 4] = 0; // x 3, y 5
        let one = Rect {
            x0: 1,
            y0: 1,
            x1: 2,
            y1: 2,
        };
        let two = Rect {
            x0: 3,
            y0: 4,
            x1: 7,
            y1: 6,
        };
        assert_eq!(diff(&a, &b, 8), [one, two]);
        let f = Frame::new(0, 0, diff(&a, &b, 8));
        assert_eq!(f.changed, Some(one.union(two)));
    }

    /// A sample buffer as ScreenCaptureKit sends it: a BGRA image of `w` × `h` pixels,
    /// white except the pixels `dark` lists, with the frame status and display time attached.
    fn sample(
        w: usize,
        h: usize,
        dark: &[(usize, usize)],
        status: SCFrameStatus,
        display: u64,
    ) -> CFRetained<CMSampleBuffer> {
        // SAFETY: Core Video and Core Media constructors with valid out-pointers; the pixel
        // writes stay inside the locked buffer's rows.
        unsafe {
            let mut image: *mut CVPixelBuffer = std::ptr::null_mut();
            assert_eq!(
                CVPixelBufferCreate(
                    None,
                    w,
                    h,
                    u32::from_be_bytes(*b"BGRA"),
                    None,
                    NonNull::from(&mut image)
                ),
                0
            );
            let image = CFRetained::from_raw(NonNull::new(image).unwrap());
            assert_eq!(
                CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags(0)),
                0
            );
            let base = CVPixelBufferGetBaseAddress(&image) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRow(&image);
            for y in 0..h {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                row.fill(0xAB); // the padding past the row: must not be read as pixels
                row[..w * 4].fill(255);
                for &(x, _) in dark.iter().filter(|d| d.1 == y) {
                    row[x * 4..x * 4 + 3].fill(0);
                }
            }
            CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags(0));
            let mut format: *const CMVideoFormatDescription = std::ptr::null();
            assert_eq!(
                CMVideoFormatDescriptionCreateForImageBuffer(
                    None,
                    &image,
                    NonNull::from(&mut format)
                ),
                0
            );
            let format = CFRetained::from_raw(
                NonNull::new(format as *mut CMVideoFormatDescription).unwrap(),
            );
            let timing = CMSampleTimingInfo {
                duration: kCMTimeInvalid,
                presentationTimeStamp: CMTime::new(0, 1),
                decodeTimeStamp: kCMTimeInvalid,
            };
            let mut buffer: *mut CMSampleBuffer = std::ptr::null_mut();
            assert_eq!(
                CMSampleBuffer::create_ready_with_image_buffer(
                    None,
                    &image,
                    &format,
                    NonNull::from(&timing),
                    NonNull::from(&mut buffer),
                ),
                0
            );
            let buffer = CFRetained::from_raw(NonNull::new(buffer).unwrap());
            let array = buffer.sample_attachments_array(true).unwrap();
            let array: &NSArray<NSMutableDictionary<NSString, AnyObject>> =
                &*(std::ptr::from_ref(&*array).cast());
            let info = array.firstObject().unwrap();
            info.insert(SCStreamFrameInfoStatus, &*NSNumber::new_isize(status.0));
            info.insert(SCStreamFrameInfoDisplayTime, &*NSNumber::new_u64(display));
            buffer
        }
    }

    #[test]
    fn the_sink_reports_each_frame_with_its_display_time_and_the_change() {
        let (tx, rx) = channel();
        let sink = FrameSink::new(tx);
        // 7 pixels wide: Core Video pads the rows, and the padding is not part of the picture.
        sink.frame(&sample(7, 5, &[], SCFrameStatus::Complete, 100));
        let first = rx.try_recv().unwrap();
        assert_eq!((first.display, first.changed), (100, None));
        sink.frame(&sample(
            7,
            5,
            &[(3, 2), (6, 4)],
            SCFrameStatus::Complete,
            200,
        ));
        let second = rx.try_recv().unwrap();
        assert_eq!(second.display, 200);
        assert_eq!(
            second.changed,
            Some(Rect {
                x0: 3,
                y0: 2,
                x1: 7,
                y1: 5
            })
        );
        assert!(second.arrived >= first.arrived);
        sink.frame(&sample(
            7,
            5,
            &[(3, 2), (6, 4)],
            SCFrameStatus::Complete,
            300,
        ));
        assert_eq!(
            rx.try_recv().unwrap().changed,
            None,
            "the same picture again"
        );
    }

    #[test]
    fn frames_that_are_not_complete_are_skipped() {
        let (tx, rx) = channel();
        let sink = FrameSink::new(tx);
        sink.frame(&sample(4, 4, &[], SCFrameStatus::Idle, 100));
        assert!(rx.try_recv().is_err());
        sink.frame(&sample(4, 4, &[], SCFrameStatus::Complete, 200));
        sink.frame(&sample(4, 4, &[(1, 1)], SCFrameStatus::Idle, 300));
        sink.frame(&sample(4, 4, &[(1, 1)], SCFrameStatus::Complete, 400));
        let frames: Vec<Frame> = rx.try_iter().collect();
        assert_eq!(
            frames.iter().map(|f| f.display).collect::<Vec<_>>(),
            [200, 400]
        );
        assert_eq!(
            frames[1].changed,
            Some(Rect {
                x0: 1,
                y0: 1,
                x1: 2,
                y1: 2
            }),
            "compared with the last complete frame"
        );
    }

    #[test]
    fn a_frame_of_another_size_starts_over() {
        let (tx, rx) = channel();
        let sink = FrameSink::new(tx);
        sink.frame(&sample(4, 4, &[], SCFrameStatus::Complete, 100));
        sink.frame(&sample(6, 4, &[(0, 0)], SCFrameStatus::Complete, 200)); // wider
        sink.frame(&sample(6, 4, &[(0, 0)], SCFrameStatus::Complete, 300));
        sink.frame(&sample(6, 7, &[], SCFrameStatus::Complete, 400)); // taller
        sink.frame(&sample(7, 6, &[(1, 1)], SCFrameStatus::Complete, 500)); // as many pixels
        let changed: Vec<_> = rx.try_iter().map(|f| f.changed).collect();
        assert_eq!(changed, [None, None, None, None, None]);
    }
}
