//! Kitty graphics as the VT stores them. libghostty-vt parses the
//! protocol and keeps images and placements; this module copies them out
//! as owned values so the client can re-emit them to the host terminal.
//! Virtual (Unicode placeholder) placements are not reported yet.
//!
//! Safety of the calls below: every handle comes from this `Vt`'s own
//! terminal, out-pointers point at locals, and borrowed C memory (image
//! pixels) is copied before any call that could mutate the terminal.

use std::ffi::c_void;
use std::ptr;

use crate::Error;
use crate::ffi;
use crate::vt::Vt;

/// Bytes of image data one pane keeps (all images of one screen).
const STORAGE_LIMIT_BYTES: u64 = 64 * 1024 * 1024;
/// Largest APC sequence the parser accepts: a direct upload of a big
/// image arrives as one logical command.
const APC_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Pixel layout of [`KittyImage::data`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KittyFormat {
    Rgb,
    Rgba,
}

/// What identifies a stored image's pixels, without the pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KittyImageInfo {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub format: KittyFormat,
    /// Changes whenever the pixels change.
    pub generation: u64,
}

/// One stored image, pixels copied out of the VT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KittyImage {
    pub info: KittyImageInfo,
    pub data: Vec<u8>,
}

/// A visible, non-virtual placement. Geometry is relative to the
/// viewport; `col`/`row` are negative when the placement starts above or
/// left of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KittyPlacement {
    pub image_id: u32,
    pub placement_id: u32,
    pub z: i32,
    pub col: i32,
    pub row: i32,
    pub cols: u32,
    pub rows: u32,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub x_offset: u32,
    pub y_offset: u32,
}

fn check(rc: i32) -> Result<(), Error> {
    (rc == ffi::SUCCESS).then_some(()).ok_or(Error::Ghostty(rc))
}

/// Frees the placement iterator on every exit path.
struct PlacementGuard(ffi::PlacementIterator);

impl Drop for PlacementGuard {
    fn drop(&mut self) {
        unsafe { ffi::ghostty_kitty_graphics_placement_iterator_free(self.0) };
    }
}

impl Vt {
    /// Accept kitty graphics commands from the program.
    pub fn enable_kitty_graphics(&mut self) -> Result<(), Error> {
        crate::png_decode::install_once();
        let limit = STORAGE_LIMIT_BYTES;
        let apc = APC_MAX_BYTES;
        unsafe {
            for (opt, value) in [
                (
                    ffi::OPT_KITTY_IMAGE_STORAGE_LIMIT,
                    (&raw const limit).cast::<c_void>(),
                ),
                (ffi::OPT_APC_MAX_BYTES, (&raw const apc).cast()),
                (ffi::OPT_APC_MAX_BYTES_KITTY, (&raw const apc).cast()),
            ] {
                check(ffi::ghostty_terminal_set(self.raw, opt, value))?;
            }
        }
        // Placement sizes need the terminal's pixel geometry, which a new
        // terminal only learns from a resize with a cell size.
        self.kitty_graphics = true;
        // A resize ends synchronized output and can emit a size report, so
        // a terminal that already has this pitch must not get another.
        if self.applied_cell == Some(self.cell_px()) {
            return Ok(());
        }
        self.apply_cell_px()
    }

    /// Whether this terminal stores kitty images.
    pub fn kitty_graphics_enabled(&self) -> bool {
        self.kitty_graphics
    }

    /// Stop accepting kitty graphics: stored images go and programs see a
    /// terminal without image support again.
    pub fn disable_kitty_graphics(&mut self) -> Result<(), Error> {
        let none: u64 = 0;
        check(unsafe {
            ffi::ghostty_terminal_set(
                self.raw,
                ffi::OPT_KITTY_IMAGE_STORAGE_LIMIT,
                (&raw const none).cast(),
            )
        })?;
        self.kitty_graphics = false;
        Ok(())
    }

    /// Pushes the cell pitch into the terminal's pixel geometry. A new
    /// terminal only learns it from a resize; the grid stays as it is.
    pub(crate) fn apply_cell_px(&mut self) -> Result<(), Error> {
        let (cols, rows) = self.size()?;
        let (width, height) = self.cell_px();
        check(unsafe { ffi::ghostty_terminal_resize(self.raw, cols, rows, width, height) })?;
        self.applied_cell = Some((width, height));
        Ok(())
    }

    fn kitty_graphics_handle(&self) -> Result<ffi::KittyGraphics, Error> {
        let mut graphics: ffi::KittyGraphics = ptr::null_mut();
        let rc = unsafe {
            ffi::ghostty_terminal_get(
                self.raw,
                ffi::DATA_KITTY_GRAPHICS,
                (&raw mut graphics).cast(),
            )
        };
        check(rc)?;
        Ok(graphics)
    }

    /// Visible placements, back to front by iteration order.
    pub fn kitty_placements(&self) -> Result<Vec<KittyPlacement>, Error> {
        let graphics = self.kitty_graphics_handle()?;
        let mut raw = ptr::null_mut();
        check(unsafe {
            ffi::ghostty_kitty_graphics_placement_iterator_new(ptr::null(), &mut raw)
        })?;
        let iter = PlacementGuard(raw);
        check(unsafe {
            ffi::ghostty_kitty_graphics_get(
                graphics,
                ffi::KG_PLACEMENT_ITERATOR,
                (&raw mut raw).cast(),
            )
        })?;
        let mut out = Vec::new();
        while unsafe { ffi::ghostty_kitty_graphics_placement_next(iter.0) } {
            if let Some(placement) = self.read_placement(graphics, iter.0)? {
                out.push(placement);
            }
        }
        Ok(out)
    }

    fn read_placement(
        &self,
        graphics: ffi::KittyGraphics,
        iter: ffi::PlacementIterator,
    ) -> Result<Option<KittyPlacement>, Error> {
        fn get<T: Default>(iter: ffi::PlacementIterator, key: i32) -> Result<T, Error> {
            let mut value = T::default();
            check(unsafe {
                ffi::ghostty_kitty_graphics_placement_get(iter, key, (&raw mut value).cast())
            })?;
            Ok(value)
        }
        if get::<bool>(iter, ffi::PL_IS_VIRTUAL)? {
            return Ok(None);
        }
        let image_id: u32 = get(iter, ffi::PL_IMAGE_ID)?;
        let image = unsafe { ffi::ghostty_kitty_graphics_image(graphics, image_id) };
        if image.is_null() {
            return Ok(None);
        }
        let mut info = ffi::PlacementRenderInfo {
            size: size_of::<ffi::PlacementRenderInfo>(),
            ..Default::default()
        };
        check(unsafe {
            ffi::ghostty_kitty_graphics_placement_render_info(iter, image, self.raw, &mut info)
        })?;
        if !info.viewport_visible {
            return Ok(None);
        }
        Ok(Some(KittyPlacement {
            image_id,
            placement_id: get(iter, ffi::PL_PLACEMENT_ID)?,
            z: get(iter, ffi::PL_Z)?,
            col: info.viewport_col,
            row: info.viewport_row,
            cols: info.grid_cols,
            rows: info.grid_rows,
            pixel_width: info.pixel_width,
            pixel_height: info.pixel_height,
            source_x: info.source_x,
            source_y: info.source_y,
            source_width: info.source_width,
            source_height: info.source_height,
            x_offset: get(iter, ffi::PL_X_OFFSET)?,
            y_offset: get(iter, ffi::PL_Y_OFFSET)?,
        }))
    }

    /// Size, format and generation of the stored image with this id.
    pub fn kitty_image_info(&self, id: u32) -> Option<KittyImageInfo> {
        let image = self.kitty_image_handle(id)?;
        read_info(image, id)
    }

    /// Borrows the stored image's raw pixels for the duration of `f` without
    /// copying them out of libghostty.
    pub fn with_kitty_image_bytes<R>(
        &self,
        id: u32,
        f: impl FnOnce(KittyImageInfo, &[u8]) -> R,
    ) -> Option<R> {
        let image = self.kitty_image_handle(id)?;
        let info = read_info(image, id)?;
        let mut pixels: *const u8 = ptr::null();
        let len: usize = image_get(image, ffi::IMG_DATA_LEN)?;
        let rc = unsafe {
            ffi::ghostty_kitty_graphics_image_get(
                image,
                ffi::IMG_DATA_PTR,
                (&raw mut pixels).cast(),
            )
        };
        if rc != ffi::SUCCESS || pixels.is_null() {
            return None;
        }
        // SAFETY: `self` is borrowed immutably for the entire call to `f`, so
        // no mutating terminal call can invalidate libghostty's pixel storage.
        let data = unsafe { std::slice::from_raw_parts(pixels, len) };
        Some(f(info, data))
    }

    /// The stored image with this id, if it is resident with pixels.
    pub fn kitty_image(&self, id: u32) -> Option<KittyImage> {
        self.with_kitty_image_bytes(id, |info, data| KittyImage {
            info,
            data: data.to_vec(),
        })
    }

    fn kitty_image_handle(&self, id: u32) -> Option<ffi::KittyImage> {
        let graphics = self.kitty_graphics_handle().ok()?;
        let image = unsafe { ffi::ghostty_kitty_graphics_image(graphics, id) };
        (!image.is_null()).then_some(image)
    }
}

fn image_get<T: Default>(image: ffi::KittyImage, key: i32) -> Option<T> {
    let mut value = T::default();
    let rc = unsafe { ffi::ghostty_kitty_graphics_image_get(image, key, (&raw mut value).cast()) };
    (rc == ffi::SUCCESS).then_some(value)
}

fn read_info(image: ffi::KittyImage, id: u32) -> Option<KittyImageInfo> {
    let format = match image_get::<i32>(image, ffi::IMG_FORMAT)? {
        ffi::FORMAT_RGB => KittyFormat::Rgb,
        ffi::FORMAT_RGBA => KittyFormat::Rgba,
        // libghostty also holds gray formats; none arrives today, because
        // PNGs decode to RGBA and kitty's raw formats are RGB and RGBA.
        _ => return None,
    };
    Some(KittyImageInfo {
        id,
        width: image_get(image, ffi::IMG_WIDTH)?,
        height: image_get(image, ffi::IMG_HEIGHT)?,
        format,
        generation: image_get(image, ffi::IMG_GENERATION)?,
    })
}
