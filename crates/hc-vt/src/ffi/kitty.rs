//! Kitty graphics ABI at the pinned Ghostty submodule revision. Layouts
//! and ordinals come from `vendor/ghostty/include/ghostty/vt/
//! {kitty_graphics,sys,allocator}.h`.
use std::ffi::c_void;

use super::Terminal;

pub type KittyGraphics = *mut c_void;
pub type KittyImage = *mut c_void;
pub type PlacementIterator = *mut c_void;

// GhosttyTerminalOption / GhosttyTerminalData.
pub const OPT_APC_MAX_BYTES: i32 = 19;
pub const OPT_APC_MAX_BYTES_KITTY: i32 = 20;
pub const DATA_KITTY_GRAPHICS: i32 = 30;

// GhosttyKittyGraphicsData.
pub const KG_PLACEMENT_ITERATOR: i32 = 1;

// GhosttyKittyGraphicsPlacementData.
pub const PL_IMAGE_ID: i32 = 1;
pub const PL_PLACEMENT_ID: i32 = 2;
pub const PL_IS_VIRTUAL: i32 = 3;
pub const PL_X_OFFSET: i32 = 4;
pub const PL_Y_OFFSET: i32 = 5;
pub const PL_Z: i32 = 12;

// GhosttyKittyGraphicsImageData.
pub const IMG_WIDTH: i32 = 3;
pub const IMG_HEIGHT: i32 = 4;
pub const IMG_FORMAT: i32 = 5;
pub const IMG_DATA_PTR: i32 = 7;
pub const IMG_DATA_LEN: i32 = 8;
pub const IMG_GENERATION: i32 = 9;

// GhosttyKittyImageFormat.
pub const FORMAT_RGB: i32 = 0;
pub const FORMAT_RGBA: i32 = 1;

// GhosttySysOption.
pub const SYS_OPT_DECODE_PNG: i32 = 1;

/// `GhosttyKittyGraphicsPlacementRenderInfo` (sized struct).
#[repr(C)]
#[derive(Default)]
pub struct PlacementRenderInfo {
    pub size: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub grid_cols: u32,
    pub grid_rows: u32,
    pub viewport_col: i32,
    pub viewport_row: i32,
    pub viewport_visible: bool,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
}

/// `GhosttySysImage` — a decoded RGBA image handed back to the library.
#[repr(C)]
pub struct SysImage {
    pub width: u32,
    pub height: u32,
    pub data: *mut u8,
    pub data_len: usize,
}

pub type DecodePngFn = extern "C" fn(
    userdata: *mut c_void,
    allocator: *const c_void,
    data: *const u8,
    data_len: usize,
    out: *mut SysImage,
) -> bool;

unsafe extern "C" {
    pub fn ghostty_sys_set(option: i32, value: *const c_void) -> i32;
    pub fn ghostty_alloc(allocator: *const c_void, len: usize) -> *mut u8;

    pub fn ghostty_kitty_graphics_get(g: KittyGraphics, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_kitty_graphics_image(g: KittyGraphics, image_id: u32) -> KittyImage;
    pub fn ghostty_kitty_graphics_image_get(img: KittyImage, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_kitty_graphics_placement_iterator_new(
        allocator: *const c_void,
        out: *mut PlacementIterator,
    ) -> i32;
    pub fn ghostty_kitty_graphics_placement_iterator_free(it: PlacementIterator);
    pub fn ghostty_kitty_graphics_placement_next(it: PlacementIterator) -> bool;
    pub fn ghostty_kitty_graphics_placement_get(
        it: PlacementIterator,
        data: i32,
        out: *mut c_void,
    ) -> i32;
    pub fn ghostty_kitty_graphics_placement_render_info(
        it: PlacementIterator,
        image: KittyImage,
        terminal: Terminal,
        out: *mut PlacementRenderInfo,
    ) -> i32;
}
