// SPDX-License-Identifier: GPL-3.0-only
//! The dock's action icons: one set, drawn to match the title bar's
//! symbolic icons (16 px grid, solid 2 px strokes, one colour). The desktop's
//! own icon theme is not used because it has no drawing for half of these.
//!
//! Keep straight edges on whole pixels of the 16-box so they stay sharp.

use cosmic::iced::Color;
use cosmic::widget::svg;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockIcon {
    Bold,
    Italic,
    Mark,
    Code,
    Table,
    H1,
    H2,
    Bullet,
    Todo,
    Quote,
    Link,
    Tag,
    Rule,
    Plus,
    Image,
    Capture,
    Correct,
    /// An empty tick box, and putting something back: the review list.
    Box,
    Undo,
}

impl DockIcon {
    #[cfg(test)]
    const ALL: [DockIcon; 19] = [
        DockIcon::Bold,
        DockIcon::Italic,
        DockIcon::Mark,
        DockIcon::Code,
        DockIcon::Table,
        DockIcon::H1,
        DockIcon::H2,
        DockIcon::Bullet,
        DockIcon::Todo,
        DockIcon::Quote,
        DockIcon::Link,
        DockIcon::Tag,
        DockIcon::Rule,
        DockIcon::Plus,
        DockIcon::Image,
        DockIcon::Capture,
        DockIcon::Correct,
        DockIcon::Box,
        DockIcon::Undo,
    ];

    /// The SVG body, in a 16 x 16 box.
    fn body(self) -> &'static str {
        match self {
            DockIcon::Bold => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round"><path d="M4.25 3.25h4.25a2.375 2.375 0 0 1 0 4.75H4.25zM4.25 8h5.25a2.375 2.375 0 0 1 0 4.75H4.25z"/></g>"#
            }
            DockIcon::Italic => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M7 3h6M3 13h6M10 3L6 13"/></g>"#
            }
            DockIcon::Mark => {
                r#"<path fill="currentColor" d="M10.5 1L15 5.5 8.5 11H5V7.5zM1 13h14v2H1z"/>"#
            }
            DockIcon::Code => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M5 3.5L1.5 8 5 12.5M11 3.5L14.5 8 11 12.5"/></g>"#
            }
            DockIcon::Table => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M2 3h12v10H2zM2 8h12M8 3v10"/></g>"#
            }
            DockIcon::H1 => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M2 3v10M8 3v10M2 8h6M11 8.8L13.5 7v7"/></g>"#
            }
            DockIcon::H2 => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M2 3v10M8 3v10M2 8h6M11 9a1.7 1.7 0 1 1 3 1L11.3 13H15.3"/></g>"#
            }
            DockIcon::Bullet => {
                r#"<path fill="currentColor" d="M2 2h2v2H2zM2 7h2v2H2zM2 12h2v2H2zM6 2h9v2H6zM6 7h9v2H6zM6 12h9v2H6z"/>"#
            }
            DockIcon::Todo => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M3 2h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1zM5 8l2.2 2.2L11 6.2"/></g>"#
            }
            DockIcon::Box => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M3 2h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z"/></g>"#
            }
            DockIcon::Undo => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M6 2L3 5l3 3M3 5h6.5a3.500 3.500 0 0 1 0 7.500H5"/></g>"#
            }
            DockIcon::Quote => {
                r#"<path fill="currentColor" d="M1 3h6v5.5C7 11 5.5 12.6 2.5 13v-2C4 10.7 4.7 10 4.8 9H1zM9 3h6v5.5c0 2.5-1.5 4.1-4.5 4.5v-2c1.5-.3 2.2-1 2.3-2H9z"/>"#
            }
            DockIcon::Link => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" transform="rotate(-45 8 8)"><path d="M6.5 5H4a3 3 0 0 0 0 6h2.5M9.5 5H12a3 3 0 0 1 0 6H9.5M5.5 8h5"/></g>"#
            }
            DockIcon::Tag => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M6.2 2L4.8 14M11.2 2L9.8 14M2 5.5h12.5M1.5 10.5H14"/></g>"#
            }
            DockIcon::Rule => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M2 8h12"/></g>"#
            }
            DockIcon::Plus => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M8 3v10M3 8h10"/></g>"#
            }
            DockIcon::Image => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M3 2h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z"/></g><path fill="currentColor" d="M4 12V10.5L6.5 7.5 9 10.2 10.2 9 12 10.8V12zM9 5h2v2H9z"/>"#
            }
            // An underlined letter with a spark: spelling, by the model.
            DockIcon::Correct => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M1.5 12L5 3L8.5 12M2.8 9h4.4"/></g><path fill="currentColor" d="M1 14h9v2H1zM12 0.5C12.6 3.6 13 4.200 16 5 13 5.800 12.600 6.400 12 9.500 11.400 6.400 11 5.800 8 5 11 4.200 11.400 3.600 12 .5z"/>"#
            }
            DockIcon::Capture => {
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M4.5 10a3 3 0 0 1-.3-5.9 4 4 0 0 1 7.6.2A2.9 2.9 0 0 1 11.5 10M8 7v7M5.3 11.5L8 14.2 10.7 11.5"/></g>"#
            }
        }
    }

    /// An SVG of the icon in `color`.
    fn svg(self, color: Color) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">{}</svg>",
            self.body().replace("currentColor", &hex(color))
        )
    }

    /// A cached renderer handle for the icon in `color`: the same handle
    /// every frame, so the renderer keeps its rasterisation.
    pub fn handle(self, color: Color) -> svg::Handle {
        static CACHE: OnceLock<Mutex<HashMap<(DockIcon, [u8; 3]), svg::Handle>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut cache = cache.lock().expect("dock icon cache");
        cache
            .entry((self, rgb(color)))
            .or_insert_with(|| svg::Handle::from_memory(self.svg(color).into_bytes()))
            .clone()
    }
}

fn rgb(c: Color) -> [u8; 3] {
    [
        (c.r * 255.0).round() as u8,
        (c.g * 255.0).round() as u8,
        (c.b * 255.0).round() as u8,
    ]
}

fn hex(c: Color) -> String {
    let [r, g, b] = rgb(c);
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dock_icon_is_its_own_drawing_in_the_given_colour() {
        let mut seen = std::collections::HashSet::new();
        for icon in DockIcon::ALL {
            assert!(seen.insert(icon.body()), "{icon:?} repeats a drawing");
            let svg = icon.svg(Color::WHITE);
            assert!(svg.contains("#ffffff"), "{icon:?}");
            assert!(!svg.contains("currentColor"), "{icon:?}");
        }
    }
}
