//! Drawing for small RGB565 panels: a [`Framebuffer`], the damage each step did to it
//! ([`RowSpans`]), and antialiased text, over embedded-graphics' `DrawTarget`.
//!
//! Nothing here knows a board, a screen or a font. Whoever uses it gives the panel's size as const
//! parameters, the fonts as a slice baked by `fontdue_macros`, and the largest raster its glyphs
//! need, and usually names the result once with type aliases. [`RowSpans`] compiles only for sizes
//! even both ways and at most 510 wide, and [`Recording`] for at most 511 each way.
//!
//! A redraw goes through [`Clip`], which lands only on damaged pixels. A panel with one
//! framebuffer repaints each step's damage and sends it before the next step draws. With two in
//! turn, each was last drawn a step earlier, so it repaints that step's damage as well.
#![cfg_attr(not(test), no_std)]
#![cfg_attr(feature = "allocator-api", feature(allocator_api))]
#![deny(clippy::mem_forget)]
#![warn(unused_must_use)]
extern crate alloc;

pub use fontdue;

mod color;
mod dirty;
pub mod framebuffer;
mod recording;
mod target;
mod text;

pub use color::{RgbColorExt, color_from_hex, color_from_rgb};
pub use dirty::{Rectangles, RowSpans};
pub use framebuffer::Framebuffer;
pub use recording::{Part, Recording};
pub use target::{Clip, CoverageTarget, Knockout, OnBackground, Window};
pub use text::{FontdueRenderer, FontdueRendererCtx, fits};
