//! The D3 settings pages, with the zone picker in `picker`.

use core::fmt::Write as _;

use embedded_graphics::{
    draw_target::DrawTarget as _,
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::String;
use octowhere_sound::Volume;

use super::{
    backdrop::{self, Pattern},
    compass::CompassSensor,
    gesture::{GestureEvent, Micros},
    icon::{Glyph, Tile},
    panel,
    picker::Picker,
    rest::{AlwaysOn, Timeout},
    reveal::{Reveal, draw_revealed},
    screens::{PeripheralState, Radio},
    startup::Replay,
    text::{self, style},
};
use crate::chrome::{
    self, Color, CoverageTarget, FontdueRenderer, MONO, MONO_BOLD, MONO_HEAVY, OnBackground, Window,
};

const CENTER: Point = Point::new(233, 233);
/// The top cap: a tap anywhere in it presses the button.
const TOP_CAP: i32 = 150;
pub const BUTTON: Rectangle = Rectangle::new(Point::new(83, 96), Size::new(100, 44));
pub const ICON: Tile = Tile {
    corner: Point::new(330, 92),
    module: 6,
    padding: 3,
};
/// The field's rules, and the rows between them where a tap or drag acts on it.
const FIELD_TAPS: core::ops::Range<i32> = 186..330;
/// The column the field's text starts on, as on the clock face.
pub const TEXT_LEFT: i32 = 96;
const ICON_ROW: Micros = 30_000;
const HINT_REVEAL: Micros = 160_000;

const CLEAR: Glyph = [0b10001, 0b01010, 0b00100, 0b01010, 0b10001];
/// A loudspeaker, and what comes out of it.
const SPEAKER: Glyph = [0b00100, 0b01101, 0b11101, 0b01101, 0b00100];

/// A setting to store, and what it takes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Store {
    Brightness(u8),
    ManualZone(super::clock::ZoneId),
    AutomaticZone,
    Timeout(Timeout),
    AlwaysOn(AlwaysOn),
    Sound(Volume),
    /// Erase every stored setting and go back to the defaults.
    Clear,
}

/// Names the zone, since a `ZoneId` changes when the zone data is rebuilt.
#[cfg(feature = "defmt")]
impl defmt::Format for Store {
    fn format(&self, f: defmt::Formatter) {
        match self {
            Self::Brightness(level) => defmt::write!(f, "Brightness({})", level),
            Self::ManualZone(zone) => {
                defmt::write!(
                    f,
                    "ManualZone({=str})",
                    crate::tz::DATABASE.zone(*zone).name
                );
            }
            Self::AutomaticZone => defmt::write!(f, "AutomaticZone"),
            Self::Timeout(timeout) => defmt::write!(f, "Timeout({=str})", timeout.label()),
            Self::AlwaysOn(choice) => defmt::write!(f, "AlwaysOn({=str})", &*choice_label(*choice)),
            Self::Sound(volume) => defmt::write!(f, "Sound({=str})", volume.label()),
            Self::Clear => defmt::write!(f, "Clear"),
        }
    }
}

/// What a second-level screen asks of the stage in one step.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Effects {
    /// Show the display at this level now.
    pub brightness: Option<u8>,
    pub store: Option<Store>,
    pub mesh: Option<super::group::view::Request>,
    /// Forget the compass's calibration and start it again.
    pub recalibrate: bool,
}

/// Where a second-level screen goes after a step.
#[derive(Debug)]
pub enum Next {
    Stay,
    Panel,
    Open(alloc::boxed::Box<Page>),
    /// Close the panel and play the start-up again, as chosen.
    ReplayStartUp(Replay),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Page {
    Brightness(Brightness),
    Device(Device),
    Clear(Clear),
    Picker(Picker),
    Replay(ReplayChooser),
    Timeout(TimeoutChooser),
    AlwaysOn(AlwaysOnChooser),
    Sound(SoundChooser),
    /// The group screens, which the stage steps and draws itself, since they need the mesh.
    Group(super::group::Flow),
}

/// How far a second-level screen's icon and hint have come in since it opened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Accents {
    pub icon_rows: u8,
    pub hint: u8,
}

impl Accents {
    pub const FULL: Self = Self {
        icon_rows: 5,
        hint: u8::MAX,
    };

    #[must_use]
    pub fn at(opened: Micros, now: Micros) -> Self {
        let elapsed = now.saturating_sub(opened);
        Self {
            icon_rows: (elapsed / ICON_ROW + 1).min(5) as u8,
            hint: (elapsed.min(HINT_REVEAL) * 255 / HINT_REVEAL) as u8,
        }
    }
}

impl Page {
    /// Handles a gesture. A cover is the stage's, and never reaches a page.
    pub fn handle(
        &mut self,
        event: &GestureEvent,
        peripherals: &PeripheralState,
        effects: &mut Effects,
    ) -> Next {
        match self {
            Self::Brightness(editor) => editor.handle(event, effects),
            Self::Device(page) => page.handle(event, peripherals),
            Self::Clear(confirm) => confirm.handle(event, effects),
            Self::Replay(chooser) => chooser.handle(event),
            Self::Timeout(chooser) => chooser.handle(event, effects),
            Self::AlwaysOn(chooser) => chooser.handle(event, effects),
            Self::Sound(chooser) => chooser.handle(event, effects),
            Self::Picker(picker) => picker.handle(event, peripherals, effects),
            Self::Group(_) => Next::Stay,
        }
    }

    /// Discards anything unfinished, as leaving by cover does.
    pub fn discard(&self, effects: &mut Effects) {
        if let Self::Brightness(editor) = self {
            editor.restore(effects);
        }
    }

    /// Advances anything that moves on its own, and says whether it still does.
    pub fn step(
        &mut self,
        now: Micros,
        peripherals: &PeripheralState,
        font: &FontdueRenderer<'static, Color>,
    ) -> bool {
        match self {
            Self::Picker(picker) => picker.step(now, peripherals, font),
            _ => false,
        }
    }

    /// When something that holds still starts to move again on its own.
    #[must_use]
    pub fn next_change(&self) -> Option<Micros> {
        match self {
            Self::Picker(picker) => picker.next_change(),
            _ => None,
        }
    }

    /// The areas that alone differ from `before`, when a scrolling line is all that moved.
    #[must_use]
    pub fn scroll_damage(&self, before: &Self) -> Option<&'static [Rectangle; 2]> {
        match (self, before) {
            (Self::Picker(picker), Self::Picker(before)) => picker.scroll_damage(before),
            _ => None,
        }
    }

    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        peripherals: &PeripheralState,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        match self {
            Self::Brightness(editor) => editor.draw(accents, font, target),
            Self::Device(page) => page.draw(peripherals, accents, font, target),
            Self::Clear(confirm) => confirm.draw(accents, font, target),
            Self::Replay(chooser) => chooser.draw(accents, font, target),
            Self::Timeout(chooser) => chooser.draw(accents, font, target),
            Self::AlwaysOn(chooser) => chooser.draw(accents, font, target),
            Self::Sound(chooser) => chooser.draw(accents, font, target),
            Self::Picker(picker) => picker.draw(peripherals, accents, font, target),
            Self::Group(_) => Ok(()),
        }
    }
}

pub fn hint_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    style(font, chrome::GRAY, 14, MONO)
}

/// The settings' backdrop, and the common title, page label, action and status icon.
pub fn draw_cap<D: CoverageTarget<Color = Color>>(
    section: &str,
    button: &str,
    glyph: &Glyph,
    icon: Color,
    accents: Accents,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    draw_cap_around_icon(section, button, font, target)?;
    ICON.draw(glyph, icon, accents.icon_rows, target)
}

/// [`draw_cap`] without its icon, for a screen that draws something else there.
pub fn draw_cap_around_icon<D: CoverageTarget<Color = Color>>(
    section: &str,
    button: &str,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    backdrop::draw(Pattern::Barcode, target)?;
    draw_heading("SETTINGS", section, font, target)?;
    draw_button(button, BUTTON, false, font, target)
}

/// The title, the section under it and the cap's rules.
pub fn draw_heading<D: CoverageTarget<Color = Color>>(
    title: &str,
    section: &str,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    let style = style(font, chrome::WHITE, 27, crate::chrome::DISPLAY);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, title, CENTER.x as f32),
        text::baseline_for_ink_top(&style, title, 29),
    );
    style.draw_on_baseline(
        title,
        pen,
        &mut OnBackground::new(&mut *target, chrome::BLACK),
    )?;
    let style = hint_style(font);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, section, CENTER.x as f32),
        text::baseline_for_ink_top(&style, section, 65),
    );
    style.draw_on_baseline(
        section,
        pen,
        &mut OnBackground::new(&mut *target, chrome::BLACK),
    )?;
    for y in [83, 145] {
        target.fill_solid(
            &Rectangle::new(Point::new(83, y), Size::new(300, 1)),
            chrome::shade(chrome::GRAY, 145),
        )?;
    }
    Ok(())
}

pub fn draw_footer<D: CoverageTarget<Color = Color>>(
    label: &str,
    accents: Accents,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    target.fill_solid(
        &Rectangle::new(Point::new(83, 370), Size::new(300, 1)),
        chrome::shade(chrome::GRAY, 145),
    )?;
    let style = hint_style(font);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, label, CENTER.x as f32),
        text::baseline_for_ink_top(&style, label, 398),
    );
    draw_revealed(
        &style,
        label,
        pen,
        Reveal::of(accents.hint, label.len()),
        &mut OnBackground::new(target, chrome::BLACK),
    )
}

/// A box with a label: outlined for navigation, filled for AUTO.
pub fn draw_button<D: CoverageTarget<Color = Color>>(
    label: &str,
    bounds: Rectangle,
    filled: bool,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    target.fill_solid(&bounds, if filled { chrome::WHITE } else { chrome::GRAY })?;
    let (inside, color) = if filled {
        (chrome::WHITE, chrome::BLACK)
    } else {
        target.fill_solid(&bounds.offset(-2), chrome::BLACK)?;
        (chrome::BLACK, chrome::WHITE)
    };
    let style = style(font, color, 16, MONO_BOLD);
    let middle = bounds.top_left + Point::new(bounds.size.width as i32, bounds.size.height as i32);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, label, (bounds.top_left.x + middle.x) as f32 / 2.0),
        text::baseline_for_ink_middle(&style, label, (bounds.top_left.y + middle.y) as f32 / 2.0),
    );
    style.draw_on_baseline(label, pen, &mut OnBackground::new(&mut *target, inside))
}

fn draw_action_button<D: CoverageTarget<Color = Color>>(
    label: &str,
    bounds: Rectangle,
    color: Color,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    target.fill_solid(&bounds, color)?;
    target.fill_solid(&bounds.offset(-1), chrome::BLACK)?;
    let style = style(font, color, 16, MONO_BOLD);
    let middle =
        bounds.top_left + Point::new(bounds.size.width as i32 / 2, bounds.size.height as i32 / 2);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, label, middle.x as f32),
        text::baseline_for_ink_middle(&style, label, middle.y as f32),
    );
    style.draw_on_baseline(label, pen, &mut OnBackground::new(target, chrome::BLACK))
}

/// The former editor field, retained for the orange clear confirmation.
pub fn draw_field<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
    for rows in [198..202, 314..318] {
        let reach = 233.0 + super::shift::REACH as f32;
        super::smooth::disc_rows(field, rows, CENTER, reach, chrome::WHITE)?;
    }
    for x in [TEXT_LEFT - 14, 400] {
        for top in [202, 302] {
            target.fill_solid(
                &Rectangle::new(Point::new(x, top), Size::new(3, 12)),
                chrome::WHITE,
            )?;
        }
    }
    Ok(())
}

pub fn draw_slab<D: CoverageTarget<Color = Color>>(
    top: i32,
    bottom: i32,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    target.fill_solid(
        &Rectangle::new(Point::new(83, top), Size::new(300, (bottom - top) as u32)),
        color,
    )
}

pub fn in_top_cap(point: Point) -> bool {
    point.y < TOP_CAP
}

fn in_field(point: Point) -> bool {
    FIELD_TAPS.contains(&point.y)
}

/// The brightness editor: any whole percentage from 10 to 100, each shown on the display as the
/// finger reaches it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Brightness {
    opened: u8,
    level: u8,
}

const TRACK_LEFT: i32 = 66;
const TRACK_RIGHT: i32 = 400;
const TRACK_TOP: i32 = 299;
const TRACK_HEIGHT: u32 = 19;
const STEPS: i32 = 10;
/// The lowest level, which keeps the screen readable enough to undo.
const FLOOR_PERCENT: i32 = 10;
/// The display's level at [`FLOOR_PERCENT`].
pub const FLOOR_LEVEL: u8 = super::rest::level_of(FLOOR_PERCENT as u8);

impl Brightness {
    #[must_use]
    pub fn new(level: u8) -> Self {
        Self {
            opened: level,
            level,
        }
    }

    /// The display's level for `percent` of full.
    #[must_use]
    pub fn level_of(percent: i32) -> u8 {
        super::rest::level_of(percent as u8)
    }

    /// The percentage under column `x`: the track runs from nothing at its left end to full at
    /// its right, and stops at the floor.
    fn percent_at(x: i32) -> i32 {
        let across = (x - TRACK_LEFT) as f32 / (TRACK_RIGHT - TRACK_LEFT) as f32;
        (libm::roundf(across * 100.0) as i32).clamp(FLOOR_PERCENT, 100)
    }

    fn restore(&self, effects: &mut Effects) {
        if self.level != self.opened {
            effects.brightness = Some(self.opened);
        }
    }

    fn handle(&mut self, event: &GestureEvent, effects: &mut Effects) -> Next {
        match *event {
            GestureEvent::DragStart(drag)
            | GestureEvent::DragMove(drag)
            | GestureEvent::DragEnd(drag)
                if in_field(drag.start) =>
            {
                let level = Self::level_of(Self::percent_at(drag.current.x));
                if level != self.level {
                    self.level = level;
                    effects.brightness = Some(level);
                }
                Next::Stay
            }
            GestureEvent::Tap(point) if in_top_cap(point) => {
                self.restore(effects);
                Next::Panel
            }
            GestureEvent::Tap(_) => {
                effects.store = Some(Store::Brightness(self.level));
                Next::Panel
            }
            _ => Next::Stay,
        }
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        draw_cap(
            "BRIGHTNESS / 02",
            "CANCEL",
            &panel::BRIGHTNESS,
            chrome::VIOLET,
            accents,
            font,
            target,
        )?;
        draw_slab(187, 269, chrome::VIOLET, target)?;
        let percent = panel::percent(self.level);
        let mut level = String::<4>::new();
        _ = write!(level, "{percent}%");
        let big = style(font, chrome::BLACK, 54, MONO_HEAVY);
        let pen = Point::new(
            text::pen_x_for_ink_left(&big, &level, TEXT_LEFT),
            text::baseline_for_ink_middle(&big, &level, 228.0),
        );
        big.draw_on_baseline(
            &level,
            pen,
            &mut OnBackground::new(&mut *target, chrome::VIOLET),
        )?;
        let small = hint_style(font);
        for (label, x, y) in [
            ("DRAG TO SET", 91, 157),
            ("WHOLE PERCENT / 10-100", 88, 273),
        ] {
            let pen = Point::new(x, text::baseline_for_ink_top(&small, label, y));
            small.draw_on_baseline(
                label,
                pen,
                &mut OnBackground::new(&mut *target, chrome::BLACK),
            )?;
        }
        let live = style(font, chrome::BLACK, 14, MONO_BOLD);
        let pen = Point::new(
            text::pen_x_for_ink_right(&live, "LIVE", 365),
            text::baseline_for_ink_top(&live, "LIVE", 239),
        );
        live.draw_on_baseline(
            "LIVE",
            pen,
            &mut OnBackground::new(&mut *target, chrome::VIOLET),
        )?;
        // Each cell is a tenth of full; the selected cell fills by its remaining percentage.
        for step in 0..STEPS {
            let left = 88 + step * 30;
            let cell = Rectangle::new(Point::new(left, TRACK_TOP), Size::new(24, TRACK_HEIGHT));
            let filled = (i32::from(percent) - 10 * step).clamp(0, 10);
            target.fill_solid(&cell, chrome::shade(chrome::GRAY, 100))?;
            target.fill_solid(&cell.offset(-1), chrome::BLACK)?;
            if filled > 0 {
                let reach = libm::roundf(23.0 * filled as f32 / 10.0) as u32;
                target.fill_solid(
                    &Rectangle::new(cell.top_left, Size::new(reach, TRACK_HEIGHT)),
                    chrome::VIOLET,
                )?;
            }
        }
        let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
        let low = Point::new(
            text::pen_x_for_ink_left(&small, "10", 88),
            text::baseline_for_ink_top(&small, "10", 329),
        );
        small.draw_on_baseline("10", low, field)?;
        let high = Point::new(
            text::pen_x_for_ink_right(&small, "100", 382),
            text::baseline_for_ink_top(&small, "100", 329),
        );
        small.draw_on_baseline("100", high, field)?;
        draw_footer("DRAG TO PREVIEW / TAP TO KEEP", accents, font, target)
    }
}

/// The device page: what the device reports, the data's attribution, and the ways to set
/// the sound, replay the start-up and clear settings, in a list that scrolls under the top cap.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Device {
    scroll: i32,
    /// The scroll when the current drag started.
    grabbed: Option<i32>,
}

const LIST_TOP: i32 = 150;
const LIST_BOTTOM: i32 = 370;
const FIRST_ROW: i32 = 161;
const ROW_PITCH: i32 = 55;
/// At this many percent and below, off USB, the battery is low.
pub const BATTERY_LOW: u8 = 20;
const ROW_KEY_LEFT: i32 = 89;
const ROW_VALUE_RIGHT: i32 = 377;
const ROWS: usize = 7;
/// The rows that say what works, which fill the page before it scrolls.
const HEALTH: usize = 4;
const ATTRIBUTION: usize = 5;
const LINE_PITCH: i32 = 23;
const CLEAR_LEFT: i32 = 83;
const CLEAR_WIDTH: u32 = 300;
const CLEAR_HEIGHT: u32 = 42;
const BOX_GAP: i32 = 12;
/// The boxes that end the list: SOUND, REPLAY START-UP and CLEAR SETTINGS.
const BOXES: i32 = 3;
const LIST_END: i32 = 370;

impl Device {
    fn row_top(index: usize) -> i32 {
        FIRST_ROW + ROW_PITCH * index as i32 + if index >= HEALTH { 36 } else { 0 }
    }

    fn attribution_top() -> i32 {
        Self::row_top(ROWS) + 10
    }

    /// The page scrolled to its boxes, as a screen opened from one goes back to it.
    fn at_end() -> Self {
        Self {
            scroll: Self::max_scroll(),
            grabbed: None,
        }
    }

    fn boxes_top() -> i32 {
        Self::attribution_top() + LINE_PITCH * ATTRIBUTION as i32 + 5
    }

    /// Box `index` of the [`BOXES`].
    fn action_box(&self, index: i32) -> Rectangle {
        let top = Self::boxes_top() + index * (CLEAR_HEIGHT as i32 + BOX_GAP) - self.scroll;
        Rectangle::new(
            Point::new(CLEAR_LEFT, top),
            Size::new(CLEAR_WIDTH, CLEAR_HEIGHT),
        )
    }

    fn sound_box(&self) -> Rectangle {
        self.action_box(0)
    }

    fn replay_box(&self) -> Rectangle {
        self.action_box(1)
    }

    fn clear_box(&self) -> Rectangle {
        self.action_box(2)
    }

    fn max_scroll() -> i32 {
        let end = Self::boxes_top() + BOXES * CLEAR_HEIGHT as i32 + (BOXES - 1) * BOX_GAP;
        (end - LIST_END).max(0)
    }

    fn handle(&mut self, event: &GestureEvent, peripherals: &PeripheralState) -> Next {
        match *event {
            GestureEvent::DragStart(drag) if !drag.is_horizontal() => {
                self.grabbed = Some(self.scroll);
                self.scroll = (self.scroll - drag.offset().y).clamp(0, Self::max_scroll());
            }
            GestureEvent::DragStart(_) => self.grabbed = None,
            GestureEvent::DragMove(drag) | GestureEvent::DragEnd(drag) => {
                if let Some(from) = self.grabbed {
                    self.scroll = (from - drag.offset().y).clamp(0, Self::max_scroll());
                }
                if matches!(event, GestureEvent::DragEnd(_)) {
                    self.grabbed = None;
                }
            }
            GestureEvent::Tap(point) if in_top_cap(point) => return Next::Panel,
            GestureEvent::Tap(point)
                if (LIST_TOP..=LIST_BOTTOM).contains(&point.y)
                    && self.clear_box().contains(point) =>
            {
                return Next::Open(alloc::boxed::Box::new(Page::Clear(Clear::default())));
            }
            GestureEvent::Tap(point)
                if (LIST_TOP..=LIST_BOTTOM).contains(&point.y)
                    && self.replay_box().contains(point) =>
            {
                return Next::Open(alloc::boxed::Box::new(Page::Replay(
                    ReplayChooser::default(),
                )));
            }
            GestureEvent::Tap(point)
                if (LIST_TOP..=LIST_BOTTOM).contains(&point.y)
                    && self.sound_box().contains(point) =>
            {
                return Next::Open(alloc::boxed::Box::new(Page::Sound(SoundChooser::new(
                    peripherals.volume,
                ))));
            }
            _ => {}
        }
        Next::Stay
    }

    /// Each row's name, value and the value's colour: first what works and what does not.
    fn rows(peripherals: &PeripheralState) -> [(&'static str, String<20>, Color); ROWS] {
        let text = |value: core::fmt::Arguments<'_>| {
            let mut text = String::new();
            _ = text.write_fmt(value);
            text
        };
        let battery = match peripherals.battery {
            Some(battery) if battery.present => text(format_args!(
                "{} {}%",
                if battery.usb { "USB" } else { "BAT" },
                battery.percent.min(100)
            )),
            Some(_) => text(format_args!("NONE")),
            None => text(format_args!("--")),
        };
        let power = match peripherals.battery {
            Some(battery) => match (battery.usb, battery.charging) {
                (true, true) => text(format_args!(
                    "CHG  {}.{:02} V",
                    battery.millivolts / 1000,
                    battery.millivolts % 1000 / 10
                )),
                (true, false) => text(format_args!(
                    "USB  {}.{:02} V",
                    battery.millivolts / 1000,
                    battery.millivolts % 1000 / 10
                )),
                (false, true) => text(format_args!(
                    "CHG  {}.{:02} V",
                    battery.millivolts / 1000,
                    battery.millivolts % 1000 / 10
                )),
                (false, false) => text(format_args!(
                    "BAT  {}.{:02} V",
                    battery.millivolts / 1000,
                    battery.millivolts % 1000 / 10
                )),
            },
            None => text(format_args!("--")),
        };
        let gnss = &peripherals.gnss;
        let position = if gnss.health.recovering {
            (text(format_args!("NOT ANSWERING")), chrome::RED)
        } else if gnss.fix {
            (text(format_args!("FIX")), chrome::BLUE)
        } else {
            (text(format_args!("NO FIX YET")), chrome::ORANGE)
        };
        let view = &peripherals.compass;
        let compass = match (view.live, view.stopped) {
            (_, Some(CompassSensor::Magnetometer)) => {
                (text(format_args!("NO MAGNETOMETER")), chrome::RED)
            }
            (_, Some(CompassSensor::Motion)) => {
                (text(format_args!("NO MOTION SENSOR")), chrome::RED)
            }
            (false, None) => (text(format_args!("NO DATA")), chrome::RED),
            (true, None) if view.calibration_percent < 100 => (
                text(format_args!("CAL {}%", view.calibration_percent)),
                chrome::ORANGE,
            ),
            (true, None) if view.disturbed => (text(format_args!("INTERFERENCE")), chrome::ORANGE),
            (true, None) => (text(format_args!("READY")), chrome::WHITE),
        };
        let radio = match peripherals.radio {
            Radio::Fault => (text(format_args!("NO RADIO")), chrome::RED),
            Radio::NoGroup => (text(format_args!("READY / NO GROUP")), chrome::WHITE),
            Radio::Unheard => (text(format_args!("NOBODY HEARD YET")), chrome::ORANGE),
            Radio::Heard(seconds) => (
                text(format_args!(
                    "HEARD {} AGO",
                    super::drawer::age(u64::from(seconds) * 1_000_000)
                )),
                if u64::from(seconds) * 1_000_000 < super::members::RECENT {
                    chrome::WHITE
                } else {
                    chrome::ORANGE
                },
            ),
        };
        let battery_color = match peripherals.battery {
            Some(battery) if battery.present && !battery.usb && battery.percent <= BATTERY_LOW => {
                chrome::ORANGE
            }
            _ => chrome::WHITE,
        };
        [
            ("POSITION", position.0, position.1),
            ("COMPASS", compass.0, compass.1),
            ("RADIO", radio.0, radio.1),
            ("BATTERY", battery, battery_color),
            (
                "SATELLITES",
                text(format_args!("{} OF {}", gnss.in_use, gnss.in_view)),
                chrome::WHITE,
            ),
            ("POWER", power, chrome::WHITE),
            (
                "VERSION",
                text(format_args!("{}", peripherals.firmware)),
                chrome::WHITE,
            ),
        ]
    }

    fn attribution() -> [String<40>; ATTRIBUTION] {
        let upper = |parts: &[&str]| {
            let mut line = String::new();
            for part in parts {
                for c in part.chars() {
                    _ = line.push(c.to_ascii_uppercase());
                }
            }
            line
        };
        let database = &crate::tz::DATABASE;
        [
            upper(&["TIME ZONE BOUNDARIES:"]),
            upper(&["TIMEZONE-BOUNDARY-BUILDER ", database.boundary_release()]),
            upper(&["\u{a9} OPENSTREETMAP CONTRIBUTORS"]),
            upper(&["ODBL 1.0"]),
            upper(&["ZONE RULES: IANA TZDATA ", database.tzdata_release()]),
        ]
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        peripherals: &PeripheralState,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        // The cap draws the backdrop, which keeps clear of the list.
        draw_cap(
            "DEVICE / 08",
            "BACK",
            &panel::DEVICE,
            chrome::BLUE,
            accents,
            font,
            target,
        )?;
        {
            let clip =
                Rectangle::with_corners(Point::new(0, LIST_TOP), Point::new(465, LIST_BOTTOM));
            let list = &mut Window::new(&mut *target, Point::zero(), clip);
            let key_style = style(font, chrome::GRAY, 14, MONO_BOLD);
            let rule = chrome::shade(chrome::GRAY, 145);
            for (i, (key, value, color)) in Self::rows(peripherals).into_iter().enumerate() {
                let top = Self::row_top(i) - self.scroll;
                let field = &mut OnBackground::new(&mut *list, chrome::BLACK);
                let pen = Point::new(
                    ROW_KEY_LEFT,
                    text::baseline_for_ink_top(&key_style, key, top),
                );
                key_style.draw_on_baseline(key, pen, field)?;
                let value_style = style(font, color, 16, MONO_BOLD);
                let pen = Point::new(
                    text::pen_x_for_ink_right(&value_style, &value, ROW_VALUE_RIGHT - 1),
                    text::baseline_for_ink_top(&value_style, &value, top),
                );
                value_style.draw_on_baseline(&value, pen, field)?;
                let line = Rectangle::new(Point::new(83, top + 37), Size::new(300, 1));
                list.fill_solid(&line, rule)?;
            }
            let small = hint_style(font);
            let mut top = Self::attribution_top() - self.scroll;
            for line in Self::attribution() {
                let pen = Point::new(
                    text::pen_x_for_ink_centre(&small, &line, CENTER.x as f32),
                    text::baseline_for_ink_top(&small, &line, top),
                );
                small.draw_on_baseline(
                    &line,
                    pen,
                    &mut OnBackground::new(&mut *list, chrome::BLACK),
                )?;
                top += LINE_PITCH;
            }
            let mut sound = String::<16>::new();
            _ = write!(sound, "SOUND / {}", peripherals.volume.label());
            draw_action_button(&sound, self.sound_box(), chrome::VIOLET, font, list)?;
            draw_action_button(
                "REPLAY START-UP",
                self.replay_box(),
                chrome::VIOLET,
                font,
                list,
            )?;
            draw_action_button(
                "CLEAR SETTINGS",
                self.clear_box(),
                chrome::ORANGE,
                font,
                list,
            )?;
        }
        let footer = if self.scroll == Self::max_scroll() {
            "END OF DEVICE"
        } else {
            "DRAG FOR DETAILS"
        };
        draw_footer(footer, accents, font, target)
    }
}

/// A list stepped by a vertical drag and chosen by a tap below the top cap: the layout of
/// round 3's timeout screen, which the replay chooser shares.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Stepper {
    index: usize,
    /// The index when the current drag started, and how far the finger had already moved.
    grabbed: Option<(usize, i32)>,
}

/// What a gesture did to a [`Stepper`].
enum Step {
    Stay,
    Cancel,
    Choose(usize),
}

#[derive(Clone, Copy)]
enum StepperKind {
    Replay,
    /// A setting kept by a tap.
    Keep,
}

impl StepperKind {
    fn footer(self) -> &'static str {
        match self {
            Self::Replay => "DRAG TO CHOOSE / TAP TO REPLAY",
            Self::Keep => "DRAG TO CHOOSE / TAP TO KEEP",
        }
    }
}

/// A few words about the active choice, at the right of its slab in `accent`.
fn draw_slab_note<D: CoverageTarget<Color = Color>>(
    text: &str,
    accent: Color,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    let note = style(font, chrome::BLACK, 12, MONO_BOLD);
    let pen = Point::new(
        text::pen_x_for_ink_right(&note, text, 370),
        text::baseline_for_ink_top(&note, text, 249),
    );
    note.draw_on_baseline(text, pen, &mut OnBackground::new(&mut *target, accent))?;
    Ok(())
}

/// Travel per step of the choices, as the zone picker's.
const CHOICE_TRAVEL: f32 = 40.0;
/// Travel per step of the always-on levels, finer than the other choices' for their number.
const LEVEL_TRAVEL: f32 = 20.0;
const CHOICE_MIDDLE: f32 = 242.0;
const CHOICE_NEIGHBOURS: [f32; 2] = [166.0, 307.0];

impl Stepper {
    fn at(index: usize) -> Self {
        Self {
            index,
            grabbed: None,
        }
    }

    fn stepped(from: usize, travel: i32, per_step: f32, len: usize) -> usize {
        let steps = libm::truncf(-travel as f32 / per_step) as isize;
        (from as isize + steps).clamp(0, len as isize - 1) as usize
    }

    fn handle(&mut self, event: &GestureEvent, len: usize) -> Step {
        self.handle_by(event, len, CHOICE_TRAVEL, false)
    }

    /// As [`handle`](Self::handle), `per_step` pixels a choice. `from_drag` counts the travel
    /// from where the drag began rather than the touch, for steps finer than the tap slop,
    /// which would otherwise skip the first choices.
    fn handle_by(
        &mut self,
        event: &GestureEvent,
        len: usize,
        per_step: f32,
        from_drag: bool,
    ) -> Step {
        match *event {
            GestureEvent::DragStart(drag) if drag.is_horizontal() => self.grabbed = None,
            GestureEvent::DragStart(drag) => {
                let before = if from_drag { drag.offset().y } else { 0 };
                self.grabbed = Some((self.index, before));
                self.index = Self::stepped(self.index, drag.offset().y - before, per_step, len);
            }
            GestureEvent::DragMove(drag) | GestureEvent::DragEnd(drag) => {
                if let Some((from, before)) = self.grabbed {
                    self.index = Self::stepped(from, drag.offset().y - before, per_step, len);
                }
                if matches!(event, GestureEvent::DragEnd(_)) {
                    self.grabbed = None;
                }
            }
            GestureEvent::Tap(point) if in_top_cap(point) => return Step::Cancel,
            GestureEvent::Tap(_) => return Step::Choose(self.index),
            _ => {}
        }
        Step::Stay
    }

    /// Draws the active choice, its neighbours and the footer.
    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        len: usize,
        label: impl Fn(usize) -> String<16>,
        kind: StepperKind,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let replay = matches!(kind, StepperKind::Replay);
        let failure = replay && self.index > 0;
        let accent = if failure {
            chrome::ORANGE
        } else {
            chrome::VIOLET
        };
        draw_slab(207, 277, accent, target)?;
        let chosen = Self::display_label(self.index, &label, replay);
        let size = if failure {
            25
        } else if replay {
            36
        } else {
            43
        };
        let big = style(font, chrome::BLACK, size, MONO_HEAVY);
        let pen = Point::new(
            text::pen_x_for_ink_left(&big, &chosen, TEXT_LEFT),
            text::baseline_for_ink_middle(&big, &chosen, CHOICE_MIDDLE),
        );
        big.draw_on_baseline(&chosen, pen, &mut OnBackground::new(&mut *target, accent))?;
        if replay && !failure {
            draw_slab_note("SUCCESSFUL BOOT", accent, font, target)?;
        }
        let small = style(font, chrome::GRAY, if replay { 20 } else { 23 }, MONO_BOLD);
        let neighbours = if replay {
            [
                Some((self.index + len - 1) % len),
                Some((self.index + 1) % len),
            ]
        } else {
            [
                self.index.checked_sub(1),
                Some(self.index + 1).filter(|&next| next < len),
            ]
        };
        for (neighbour, row) in neighbours.into_iter().zip(CHOICE_NEIGHBOURS) {
            if let Some(index) = neighbour {
                let line = Self::display_label(index, &label, replay);
                let pen = Point::new(
                    text::pen_x_for_ink_left(&small, &line, TEXT_LEFT),
                    text::baseline_for_ink_middle(&small, "G", row),
                );
                small.draw_on_baseline(
                    &line,
                    pen,
                    &mut OnBackground::new(&mut *target, chrome::BLACK),
                )?;
            }
        }
        let mut position = String::<20>::new();
        if failure {
            _ = write!(position, "DEMO / {:02} OF {:02}", self.index, len - 1);
        } else if !replay {
            _ = write!(position, "{:02} / {:02}", self.index + 1, len);
        }
        if !position.is_empty() {
            let color = if failure {
                chrome::ORANGE
            } else {
                chrome::GRAY
            };
            let style = style(font, color, 12, MONO);
            let pen = Point::new(
                text::pen_x_for_ink_right(&style, &position, 371),
                text::baseline_for_ink_top(&style, &position, 337),
            );
            style.draw_on_baseline(
                &position,
                pen,
                &mut OnBackground::new(&mut *target, chrome::BLACK),
            )?;
        }
        draw_footer(kind.footer(), accents, font, target)
    }

    fn display_label(
        index: usize,
        label: &impl Fn(usize) -> String<16>,
        replay: bool,
    ) -> String<24> {
        let mut text = String::new();
        if replay && index > 0 {
            _ = write!(text, "{:02} ", index);
        }
        _ = text.push_str(&label(index));
        text
    }
}

/// The replay chooser: a good start-up or one part failing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReplayChooser {
    stepper: Stepper,
}

impl ReplayChooser {
    fn handle(&mut self, event: &GestureEvent) -> Next {
        match self.stepper.handle(event, Replay::ALL.len()) {
            Step::Stay => Next::Stay,
            Step::Cancel => Next::Open(alloc::boxed::Box::new(Page::Device(Device::default()))),
            Step::Choose(index) => Next::ReplayStartUp(Replay::ALL[index]),
        }
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let choice = Replay::ALL[self.stepper.index];
        // The captions count the choices and BACK.
        const _: () = assert!(Replay::ALL.len() + 1 == 9);
        let section = if choice.glyph().is_some() {
            "FAILURE DEMO / 09"
        } else {
            "REPLAY / 09"
        };
        let icon_color = if choice.glyph().is_some() {
            chrome::ORANGE
        } else {
            chrome::VIOLET
        };
        match Replay::ALL[self.stepper.index].glyph() {
            Some(glyph) => draw_cap(section, "BACK", glyph, icon_color, accents, font, target)?,
            None => {
                draw_cap_around_icon(section, "BACK", font, target)?;
                super::startup::draw_mark_icon(ICON.bounds(), icon_color, target)?;
            }
        }
        self.stepper.draw(
            Replay::ALL.len(),
            |index| fixed(Replay::ALL[index].label()),
            StepperKind::Replay,
            accents,
            font,
            target,
        )
    }
}

/// The timeout screen: a timeout from the five, kept by a tap below the top cap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeoutChooser {
    stepper: Stepper,
}

impl TimeoutChooser {
    #[must_use]
    pub fn new(timeout: Timeout) -> Self {
        let index = Timeout::ALL
            .iter()
            .position(|&each| each == timeout)
            .unwrap_or(0);
        Self {
            stepper: Stepper::at(index),
        }
    }

    fn handle(&mut self, event: &GestureEvent, effects: &mut Effects) -> Next {
        match self.stepper.handle(event, Timeout::ALL.len()) {
            Step::Stay => Next::Stay,
            Step::Cancel => Next::Panel,
            Step::Choose(index) => {
                effects.store = Some(Store::Timeout(Timeout::ALL[index]));
                Next::Panel
            }
        }
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        draw_cap(
            "TIMEOUT / 03",
            "CANCEL",
            &panel::TIMEOUT,
            chrome::VIOLET,
            accents,
            font,
            target,
        )?;
        self.stepper.draw(
            Timeout::ALL.len(),
            |index| fixed(Timeout::ALL[index].label()),
            StepperKind::Keep,
            accents,
            font,
            target,
        )
    }
}

fn fixed(label: &str) -> String<16> {
    String::try_from(label).unwrap_or_default()
}

/// How the always-on setting reads, on its screen and in the panel.
#[must_use]
pub fn choice_label(choice: AlwaysOn) -> String<16> {
    let mut text = String::new();
    match choice {
        AlwaysOn::Off => _ = text.push_str("OFF"),
        AlwaysOn::Dim => _ = text.push_str("DIM"),
        AlwaysOn::Percent(percent) => _ = write!(text, "{percent}%"),
    }
    text
}

/// The always-on screen: off, the dim level, or a fixed level, kept by a tap below the top
/// cap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlwaysOnChooser {
    stepper: Stepper,
}

impl AlwaysOnChooser {
    #[must_use]
    pub fn new(choice: AlwaysOn) -> Self {
        Self {
            stepper: Stepper::at(choice.index()),
        }
    }

    fn handle(&mut self, event: &GestureEvent, effects: &mut Effects) -> Next {
        match self
            .stepper
            .handle_by(event, AlwaysOn::CHOICES, LEVEL_TRAVEL, true)
        {
            Step::Stay => Next::Stay,
            Step::Cancel => Next::Panel,
            Step::Choose(index) => {
                effects.store = Some(Store::AlwaysOn(AlwaysOn::choice(index)));
                Next::Panel
            }
        }
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        draw_cap(
            "ALWAYS ON / 04",
            "CANCEL",
            &panel::ALWAYS_ON,
            chrome::VIOLET,
            accents,
            font,
            target,
        )?;
        self.stepper.draw(
            AlwaysOn::CHOICES,
            |index| choice_label(AlwaysOn::choice(index)),
            StepperKind::Keep,
            accents,
            font,
            target,
        )
    }
}

/// The sound screen: how loud the device is, kept by a tap below the top cap, which plays a sound
/// at that volume.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SoundChooser {
    stepper: Stepper,
}

impl SoundChooser {
    #[must_use]
    pub fn new(volume: Volume) -> Self {
        Self {
            stepper: Stepper::at(usize::from(volume.byte())),
        }
    }

    fn handle(&mut self, event: &GestureEvent, effects: &mut Effects) -> Next {
        match self.stepper.handle(event, Volume::ALL.len()) {
            Step::Stay => return Next::Stay,
            Step::Cancel => {}
            Step::Choose(index) => effects.store = Some(Store::Sound(Volume::ALL[index])),
        }
        Next::Open(alloc::boxed::Box::new(Page::Device(Device::at_end())))
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        draw_cap(
            "SOUND / 08",
            "CANCEL",
            &SPEAKER,
            chrome::VIOLET,
            accents,
            font,
            target,
        )?;
        self.stepper.draw(
            Volume::ALL.len(),
            |index| fixed(Volume::ALL[index].label()),
            StepperKind::Keep,
            accents,
            font,
            target,
        )?;
        if Volume::ALL[self.stepper.index] == Volume::Off {
            draw_slab_note("HELP CALLS STILL RING", chrome::VIOLET, font, target)?;
        }
        Ok(())
    }
}

/// A handle dragged along a rail to a target at its far end, which confirms what a screen asks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Slide {
    /// The handle's left edge past its start, while a drag that started on it holds it.
    dragged: Option<i32>,
}

/// Where a [`Slide`]'s handle starts and how far it travels to the target.
pub struct Rail {
    pub handle: Rectangle,
    pub travel: i32,
    /// Where a drag must start to take the handle: wider than the handle, which is small to land
    /// a finger on.
    pub grab: Rectangle,
}

impl Rail {
    #[must_use]
    pub fn handle_at(&self, travel: i32) -> Rectangle {
        Rectangle::new(
            self.handle.top_left + Point::new(travel, 0),
            self.handle.size,
        )
    }

    #[must_use]
    pub fn target(&self) -> Rectangle {
        self.handle_at(self.travel)
    }
}

const HANDLE: i32 = 64;
const RAIL_LEFT: i32 = 62;
const RAIL_RIGHT: i32 = 404;
/// The rows CLEAR's slide takes.
pub const CLEAR_ROWS: Rectangle = Rectangle::new(
    Point::new(RAIL_LEFT, 226),
    Size::new((RAIL_RIGHT - RAIL_LEFT) as u32, HANDLE as u32),
);
const CLEAR_RAIL: Rail = Rail {
    handle: Rectangle::new(Point::new(RAIL_LEFT, 226), Size::new_equal(HANDLE as u32)),
    travel: RAIL_RIGHT - HANDLE - RAIL_LEFT,
    grab: Rectangle::new(Point::new(30, 186), Size::new(140, 144)),
};

impl Slide {
    /// Follows a drag that starts on the handle, and returns whether it let go at the target.
    /// A drag whose end never came is let go by the next contact.
    pub fn handle(&mut self, rail: &Rail, event: &GestureEvent) -> bool {
        match *event {
            GestureEvent::Down(_) => self.dragged = None,
            GestureEvent::DragStart(drag) => {
                self.dragged = rail
                    .grab
                    .contains(drag.start)
                    .then(|| drag.offset().x.clamp(0, rail.travel));
            }
            GestureEvent::DragMove(drag) if self.dragged.is_some() => {
                self.dragged = Some(drag.offset().x.clamp(0, rail.travel));
            }
            GestureEvent::DragEnd(drag) if self.dragged.is_some() => {
                self.dragged = None;
                // The handle's middle over the target counts as reaching it.
                let half = rail.handle.size.width as i32 / 2;
                return drag.offset().x.clamp(0, rail.travel) + half >= rail.travel;
            }
            _ => {}
        }
        false
    }

    /// Shows the handle at the target, for a screen that has been confirmed.
    pub fn arrive(&mut self, rail: &Rail) {
        self.dragged = Some(rail.travel);
    }

    /// How far the handle is past its start.
    #[must_use]
    pub fn travel(&self) -> i32 {
        self.dragged.unwrap_or(0)
    }

    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        color: Color,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let top = CLEAR_RAIL.handle.top_left.y;
        let middle = top + HANDLE / 2;
        target.fill_solid(
            &Rectangle::new(
                Point::new(RAIL_LEFT, middle - 1),
                Size::new((RAIL_RIGHT - RAIL_LEFT) as u32, 2),
            ),
            chrome::GRAY,
        )?;
        let goal = CLEAR_RAIL.target();
        target.fill_solid(&goal, chrome::GRAY)?;
        target.fill_solid(&goal.offset(-2), chrome::BLACK)?;
        let travel = self.travel();
        let handle = CLEAR_RAIL.handle_at(travel);
        if travel > 0 {
            let swept = Rectangle::with_corners(
                Point::new(RAIL_LEFT, top),
                Point::new(handle.top_left.x + HANDLE - 1, top + HANDLE - 1),
            );
            target.fill_solid(&swept, color)?;
        }
        target.fill_solid(&handle, color)?;
        let arrow = handle.top_left + Point::new(16, HANDLE / 2);
        target.fill_solid(
            &Rectangle::new(arrow - Point::new(0, 3), Size::new(26, 6)),
            chrome::BLACK,
        )?;
        for k in 0..4 {
            let chevron = Rectangle::new(
                arrow + Point::new(18 + 3 * k, -12 + 3 * k),
                Size::new(3, (24 - 6 * k) as u32),
            );
            target.fill_solid(&chevron, chrome::BLACK)?;
        }
        Ok(())
    }
}

/// The clear confirm: the slide erases the settings.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Clear {
    slide: Slide,
}

const WARNING: [&str; 3] = [
    "ERASES ZONE, LAST FIX ZONE,",
    "BRIGHTNESS, TIMEOUT,",
    "ALWAYS ON AND SOUND",
];

impl Clear {
    fn handle(&mut self, event: &GestureEvent, effects: &mut Effects) -> Next {
        if self.slide.handle(&CLEAR_RAIL, event) {
            effects.store = Some(Store::Clear);
            return Next::Panel;
        }
        match *event {
            GestureEvent::Tap(point) if in_top_cap(point) => {
                Next::Open(alloc::boxed::Box::new(Page::Device(Device::default())))
            }
            _ => Next::Stay,
        }
    }

    fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        accents: Accents,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        // The cap in full, but on the backdrop of what gives something up.
        backdrop::draw(Pattern::Hazard, target)?;
        draw_heading("SETTINGS", "CLEAR / 08", font, target)?;
        draw_button("CANCEL", BUTTON, false, font, target)?;
        ICON.draw(&CLEAR, chrome::ORANGE, accents.icon_rows, target)?;
        draw_field(target)?;
        self.slide.draw(chrome::ORANGE, target)?;
        let small = hint_style(font);
        let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
        for (line, top) in WARNING.into_iter().zip([338, 356, 374]) {
            let pen = Point::new(
                text::pen_x_for_ink_centre(&small, line, CENTER.x as f32),
                text::baseline_for_ink_top(&small, line, top),
            );
            small.draw_on_baseline(line, pen, field)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::gesture::Drag;

    #[test]
    fn a_drag_sets_any_percentage_from_ten_to_full() {
        assert_eq!(Brightness::level_of(10), 26);
        assert_eq!(Brightness::level_of(47), 120);
        assert_eq!(Brightness::level_of(100), 255);
        assert_eq!(
            [60, 66, 99, 223, 400, 460].map(Brightness::percent_at),
            [10, 10, 10, 47, 100, 100]
        );
    }

    #[test]
    fn a_slide_cut_short_follows_no_later_drag() {
        let drag = |from: Point, to: Point| Drag {
            start: from,
            current: to,
            velocity: (0.0, 0.0),
            lasted: 0,
        };
        let start = CLEAR_RAIL.handle.center();
        let reach = Point::new(CLEAR_RAIL.travel, 0);
        let mut slide = Slide::default();
        slide.handle(&CLEAR_RAIL, &GestureEvent::DragStart(drag(start, start)));
        slide.handle(
            &CLEAR_RAIL,
            &GestureEvent::DragMove(drag(start, start + reach / 2)),
        );
        // Its end went elsewhere; a drag from off the handle follows.
        let elsewhere = Point::new(start.x, start.y + 120);
        let later = drag(elsewhere, elsewhere + reach);
        slide.handle(&CLEAR_RAIL, &GestureEvent::DragStart(later));
        slide.handle(&CLEAR_RAIL, &GestureEvent::DragMove(later));
        assert!(!slide.handle(&CLEAR_RAIL, &GestureEvent::DragEnd(later)));
    }

    #[test]
    fn the_device_list_scrolls_to_its_end() {
        let end = Device::at_end();
        assert_eq!(
            end.clear_box().bottom_right().map(|corner| corner.y),
            Some(LIST_END - 1)
        );
        assert_eq!(end.replay_box().top_left.y, 274);
        assert_eq!(end.sound_box().top_left.y, 220);
    }
}
