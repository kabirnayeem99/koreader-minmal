//! A screen draws itself onto the canvas and reacts to taps and swipes. A reading
//! screen is another implementation: it copies its page's 8-bit grey picture
//! with `Canvas::image` and needs nothing from the library screen.

pub mod library;
pub mod test_page;

use crate::canvas::{BLACK, Canvas, Rect, WHITE, WIDTH};
use crate::library::Library;
use crate::text::{Fonts, Style};

/// How the panel should show a new picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Quick, for scrolling and filling in covers.
    Partial,
    /// Flashing, clears ghosts.
    Full,
}

/// What a touch asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    Redraw(Refresh),
    Test,
    Back,
    Exit,
}

/// Facts shown on the test page.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub mode: String,
    pub memory: String,
    pub screen: String,
    pub start_ms: Option<u64>,
    pub first_screen_ms: Option<u64>,
    pub scroll_ms: Option<u64>,
    pub full_ms: Option<u64>,
    pub touch: Option<(i32, i32)>,
}

pub struct Context<'a> {
    pub fonts: &'a mut Fonts,
    pub library: &'a mut Library,
    pub stats: &'a Stats,
}

pub trait Screen {
    fn draw(&mut self, canvas: &mut Canvas, context: &mut Context);
    fn tap(&mut self, x: i32, y: i32, context: &mut Context) -> Outcome;

    fn swipe(&mut self, _dy: i32, _context: &mut Context) -> Outcome {
        Outcome::Nothing
    }

    /// Whether there is deferred work.
    fn busy(&self) -> bool {
        false
    }

    /// Does one small piece of deferred work and draws its result.
    fn work(&mut self, _canvas: &mut Canvas, _context: &mut Context) {}
}

pub const HEADER: i32 = 110;
pub const EXIT: Rect = Rect::new(WIDTH as i32 - 180, 18, 156, 74);

pub fn button(canvas: &mut Canvas, fonts: &mut Fonts, area: Rect, label: &str) {
    canvas.fill(area, WHITE);
    canvas.frame(area, 3, BLACK);
    fonts.label_centred(
        canvas,
        label,
        Style::new(34.0).bold(),
        area.x + area.w / 2,
        area.y + area.h / 2 + 12,
    );
}

/// The title bar with the Exit button every screen carries.
pub fn header(canvas: &mut Canvas, fonts: &mut Fonts, title: &str, left: i32) {
    fonts.label(canvas, title, Style::new(44.0).bold(), left, 70);
    button(canvas, fonts, EXIT, "Exit");
    canvas.fill(Rect::new(0, HEADER - 4, WIDTH as i32, 2), BLACK);
}
