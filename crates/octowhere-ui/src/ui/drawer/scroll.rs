//! A list that scrolls: its rows one under the other, drawn, measured and tapped from the one
//! iterator that places them.

use embedded_graphics::{prelude::Point, primitives::Rectangle};

use super::parts;
use crate::ui::group::layout::List;

/// How far under its viewport's top a list's first row starts, unscrolled.
const FIRST: i32 = 4;

/// An item, how far its row starts below its viewport's top, unscrolled, and the row's height.
pub type Row<T> = (T, i32, i32);

/// `items` in rows one under the other, each as high as `height` says.
pub fn rows<T>(
    items: impl Iterator<Item = T>,
    height: impl Fn(&T) -> i32,
) -> impl Iterator<Item = Row<T>> {
    let mut top = FIRST;
    items.map(move |item| {
        let row = (top, height(&item));
        top += row.1;
        (item, row.0, row.1)
    })
}

/// How tall the list of `rows` is.
pub fn height<T>(rows: impl Iterator<Item = Row<T>>) -> i32 {
    rows.last().map_or(0, |(_, top, height)| top + height)
}

/// The item whose row `point` falls on, in `viewport` scrolled by `offset`.
pub fn at<T>(
    mut rows: impl Iterator<Item = Row<T>>,
    viewport: Rectangle,
    offset: i32,
    point: Point,
) -> Option<T> {
    let y = point.y - viewport.top_left.y + offset;
    rows.find(|&(_, top, height)| viewport.contains(point) && (top..top + height).contains(&y))
        .map(|(item, ..)| item)
}

/// Whether a row at `top` on the screen, `height` high, shows in `viewport`.
pub fn visible(viewport: Rectangle, top: i32, height: i32) -> bool {
    top < viewport.top_left.y + viewport.size.height as i32 && top + height > viewport.top_left.y
}

/// Has `row` draw each of `rows` that shows in `viewport` scrolled by `offset`, given its top on
/// the screen and its height, and draws the scroll arc.
pub fn show<T>(
    list: &mut List,
    viewport: Rectangle,
    offset: i32,
    rows: impl Iterator<Item = Row<T>>,
    mut row: impl FnMut(&mut List, T, i32, i32),
) {
    let mut content = 0;
    list.clip(Some(viewport));
    for (item, top, height) in rows {
        content = top + height;
        let top = viewport.top_left.y + top - offset;
        if visible(viewport, top, height) {
            row(list, item, top, height);
        }
    }
    list.clip(None);
    parts::scroll_arc(list, content, viewport.size.height as i32, offset);
}
