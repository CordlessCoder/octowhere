//! What the display shows, and what a touch does.
//!
//! A screen that has settled is a [`list::List`] of items built from the state, which draws it
//! and gives its damage, over a [`backdrop`]. Its buttons are a table of [`control`]s, drawn and
//! tapped from. Which of these a new screen is decides where it goes:
//!
//! - **A settings page**: a `Cell` in [`panel`] to open it, a [`settings::Page`] for what it shows
//!   and does, and `tap_panel` in `stage/routing.rs` from the one to the other. A setting it
//!   stores is a [`settings::Store`].
//! - **A group screen**: a `Screen` in [`group`], with its arms in `controls` for the buttons and
//!   `view` for the rest, and in `handle` and `step` if it asks something of the mesh.
//! - **A screen of the drawer**: a [`drawer::Child`], with its arms in `controls` and `view`, and
//!   if its rows scroll or open something, in `most` and `tap_row`.
//! - **Anything over or in place of those**: a `Surface` in `stage/surface.rs`, built in
//!   `stage/damage.rs`.
//!
//! Each wants a still in `examples/render`, and a scene in `tools/ui-sim` if it moves.

pub mod always_on;
pub mod backdrop;
pub mod charging;
pub mod clock;
pub mod clock_screen;
pub mod compass_screen;
mod compass_texture;
mod control;
pub mod dirty;
pub mod drawer;
pub mod ease;
pub mod events;
pub mod gesture;
pub mod group;
pub mod help;
pub mod icon;
pub mod identity;
pub mod list;
pub mod members;
pub use octowhere_motion::{compass, fusion, imu};
pub mod motion;
pub mod pager;
pub mod panel;
pub mod parts;
pub mod picker;
pub mod power_off;
pub mod rest;
pub mod reveal;
pub mod scatter;
pub mod screens;
pub mod settings;
pub mod sheet;
pub mod shift;
pub mod slide;
pub mod smooth;
pub mod stage;
pub mod startup;
pub mod stroke;
pub mod text;
