// Derived from herdr-core crates/ghostty-vt/src/lib.rs (Apache-2.0).
//! The PNG decoder libghostty-vt calls for `f=100` kitty uploads. The
//! library accepts PNG only when the embedder installs one.

use std::ffi::c_void;
use std::io::Cursor;
use std::panic::catch_unwind;
use std::sync::Once;

use crate::ffi;

/// Largest decoded image accepted, in RGBA bytes. Bounds the allocation
/// a hostile PNG header can request.
const MAX_RGBA_BYTES: u64 = 64 * 1024 * 1024;

static INSTALL: Once = Once::new();

/// Installs the decoder process-wide; later calls do nothing. It runs
/// before the first graphics-enabled terminal exists, so no terminal
/// parses an upload while the library setting changes.
pub(crate) fn install_once() {
    INSTALL.call_once(|| unsafe {
        let rc = ffi::ghostty_sys_set(
            ffi::SYS_OPT_DECODE_PNG,
            decode_trampoline as ffi::DecodePngFn as *const c_void,
        );
        assert_eq!(rc, ffi::SUCCESS, "installing the PNG decoder failed ({rc})");
    });
}

struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

extern "C" fn decode_trampoline(
    _userdata: *mut c_void,
    allocator: *const c_void,
    data: *const u8,
    data_len: usize,
    out: *mut ffi::SysImage,
) -> bool {
    // No panic may cross the FFI boundary.
    catch_unwind(|| {
        if data.is_null() || out.is_null() {
            return None;
        }
        // SAFETY: the library passes `data_len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(data, data_len) };
        let image = decode_rgba(bytes)?;
        // SAFETY: the buffer is allocated with the library's allocator and
        // sized exactly as reported, so the library can free it.
        unsafe {
            let buffer = ffi::ghostty_alloc(allocator, image.pixels.len());
            if buffer.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(image.pixels.as_ptr(), buffer, image.pixels.len());
            *out = ffi::SysImage {
                width: image.width,
                height: image.height,
                data: buffer,
                data_len: image.pixels.len(),
            };
        }
        Some(())
    })
    .ok()
    .flatten()
    .is_some()
}

fn decode_rgba(bytes: &[u8]) -> Option<Rgba> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Expands palettes and low bit depths, narrows 16-bit to 8-bit.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    if u64::from(width) * u64::from(height) * 4 > MAX_RGBA_BYTES {
        return None;
    }
    let mut frame = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut frame).ok()?;
    frame.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => frame,
        png::ColorType::Rgb => frame
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::Grayscale => frame.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => frame
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        // EXPAND turns palettes into RGB(A); an indexed result is a bug.
        png::ColorType::Indexed => return None,
    };
    Rgba {
        width: info.width,
        height: info.height,
        pixels,
    }
    .checked()
}

impl Rgba {
    /// `sys.h` promises the library a non-empty image whose buffer holds
    /// exactly `width * height * 4` bytes; anything else is refused.
    fn checked(self) -> Option<Rgba> {
        let expected = u64::from(self.width) * u64::from(self.height) * 4;
        let consistent = self.width > 0
            && self.height > 0
            && u64::try_from(self.pixels.len()).ok() == Some(expected);
        consistent.then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, len: usize) -> Rgba {
        Rgba {
            width,
            height,
            pixels: vec![0; len],
        }
    }

    #[test]
    fn an_image_whose_buffer_matches_its_size_passes() {
        assert!(image(2, 3, 24).checked().is_some());
    }

    #[test]
    fn an_empty_or_mis_sized_image_is_refused() {
        assert!(image(0, 3, 0).checked().is_none());
        assert!(image(2, 0, 0).checked().is_none());
        assert!(image(2, 3, 23).checked().is_none());
        assert!(image(2, 3, 25).checked().is_none());
    }
}
