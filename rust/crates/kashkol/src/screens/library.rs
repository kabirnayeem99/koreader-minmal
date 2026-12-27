//! The grid of covers, scrolled in whole rows.

use crate::canvas::{BLACK, Canvas, DARK, HEIGHT, LIGHT, Rect, WHITE, WIDTH};
use crate::library::{Card, Info};
use crate::screens::{Context, EXIT, HEADER, Outcome, Refresh, Screen, button, header};
use crate::text::{Fonts, Style};

// The Paperwhite 4's figures at 300 ppi.
const MARGIN: i32 = 60;
const GAP: i32 = 32;
const MIN_COVER: i32 = 214;
pub const COLUMNS: usize = ((WIDTH as i32 - 2 * MARGIN + GAP) / (MIN_COVER + GAP)) as usize;
const COVER_WIDTH: i32 = (WIDTH as i32 - 2 * MARGIN - (COLUMNS as i32 - 1) * GAP) / COLUMNS as i32;
pub const COVER: (usize, usize) = (COVER_WIDTH as usize, COVER_WIDTH as usize * 3 / 2);
pub const ROWS: usize = 3;
const ROW_HEIGHT: i32 = (HEIGHT as i32 - HEADER) / ROWS as i32;
const TITLE: Style = Style::new(25.0);
pub const TEST: Rect = Rect::new(WIDTH as i32 - 360, 18, 156, 74);
/// A full refresh after this many scrolls.
const FULL_EVERY: u32 = 6;

#[derive(Default)]
pub struct LibraryScreen {
    top_row: usize,
    /// The visible books whose covers are still to be read.
    pending: Vec<usize>,
    scrolls: u32,
}

impl LibraryScreen {
    fn rows(total: usize) -> usize {
        total.div_ceil(COLUMNS)
    }

    fn last_top(total: usize) -> usize {
        Self::rows(total).saturating_sub(ROWS)
    }

    pub fn top_row(&self) -> usize {
        self.top_row
    }

    fn cover_area(slot: usize) -> Rect {
        let x = MARGIN + (slot % COLUMNS) as i32 * (COVER_WIDTH + GAP);
        let y = HEADER + (slot / COLUMNS) as i32 * ROW_HEIGHT + 4;
        Rect::new(x, y, COVER.0 as i32, COVER.1 as i32)
    }

    fn draw_book(canvas: &mut Canvas, fonts: &mut Fonts, slot: usize, card: &Card) {
        let area = Self::cover_area(slot);
        canvas.fill(area, WHITE);
        match &card.cover {
            Some(pixels) => canvas.image(area.x, area.y, COVER.0 as u32, pixels),
            None => Self::title_cover(canvas, fonts, area, &card.info),
        }
        canvas.frame(area, 1, DARK);
        let below = Rect::new(
            area.x - GAP / 2 + 2,
            area.y + area.h,
            area.w + GAP - 4,
            ROW_HEIGHT - area.h - 4,
        );
        canvas.fill(below, WHITE);
        fonts.paragraph(
            canvas,
            &card.info.title,
            TITLE,
            (below.x, below.y + 8),
            below.w,
            // Two lines at most.
            below.y + 8 + (2.0 * 1.4 * TITLE.px) as i32,
            true,
        );
    }

    fn title_cover(canvas: &mut Canvas, fonts: &mut Fonts, area: Rect, info: &Info) {
        let inner = Rect::new(area.x + 12, area.y + 12, area.w - 24, area.h - 24);
        canvas.frame(inner, 3, BLACK);
        let title = Style::new(28.0).bold();
        fonts.paragraph(
            canvas,
            &info.title,
            title,
            (inner.x + 10, inner.y + 36),
            inner.w - 20,
            inner.y + 36 + (2.0 * 1.4 * title.px) as i32,
            true,
        );
        let author = Style::new(22.0);
        fonts.paragraph(
            canvas,
            &info.authors,
            author,
            (inner.x + 10, inner.y + inner.h - 62),
            inner.w - 20,
            // One line: there is no room for a second.
            inner.y + inner.h - 4,
            true,
        );
    }

    fn scroll_bar(&self, canvas: &mut Canvas, total: usize) {
        let rows = Self::rows(total);
        if rows <= ROWS {
            return;
        }
        let track = HEIGHT as i32 - HEADER - 8;
        let thumb = (track * ROWS as i32 / rows as i32).max(30);
        let offset = (track - thumb) * self.top_row as i32 / Self::last_top(total) as i32;
        let x = WIDTH as i32 - 9;
        canvas.fill(Rect::new(x + 2, HEADER + 4, 2, track), LIGHT);
        canvas.fill(Rect::new(x, HEADER + 4 + offset, 6, thumb), BLACK);
    }
}

impl Screen for LibraryScreen {
    fn draw(&mut self, canvas: &mut Canvas, context: &mut Context) {
        let total = context.library.books.len();
        self.top_row = self.top_row.min(Self::last_top(total));
        header(canvas, context.fonts, "Kashkol", 36);
        button(canvas, context.fonts, TEST, "Test");
        let count = format!("{total} books");
        context
            .fonts
            .label(canvas, &count, Style::new(28.0).ink(DARK), 260, 68);
        if total == 0 {
            let message = context.library.error.unwrap_or("There are no books here.");
            context
                .fonts
                .label_centred(canvas, message, Style::new(36.0), WIDTH as i32 / 2, 600);
        }
        self.pending.clear();
        let first = self.top_row * COLUMNS;
        for (slot, index) in (first..total).take(COLUMNS * ROWS).enumerate() {
            let card = context.library.cached(index, COVER).unwrap_or_else(|| {
                self.pending.push(index);
                Card {
                    info: context.library.name_only(index),
                    cover: None,
                }
            });
            Self::draw_book(canvas, context.fonts, slot, &card);
        }
        self.scroll_bar(canvas, total);
    }

    fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    fn work(&mut self, canvas: &mut Canvas, context: &mut Context) {
        if !self.pending.is_empty() {
            let index = self.pending.remove(0);
            if let Some(card) = context.library.card(index, COVER) {
                let slot = index - self.top_row * COLUMNS;
                Self::draw_book(canvas, context.fonts, slot, &card);
            }
        }
    }

    fn tap(&mut self, x: i32, y: i32, _: &mut Context) -> Outcome {
        if EXIT.contains(x, y) {
            Outcome::Exit
        } else if TEST.contains(x, y) {
            Outcome::Test
        } else {
            // Book details come next.
            Outcome::Nothing
        }
    }

    fn swipe(&mut self, dy: i32, context: &mut Context) -> Outcome {
        let rows = ((dy.abs() + ROW_HEIGHT / 2) / ROW_HEIGHT).clamp(1, ROWS as i32) as usize;
        let last = Self::last_top(context.library.books.len());
        let top = if dy < 0 {
            (self.top_row + rows).min(last)
        } else {
            self.top_row.saturating_sub(rows)
        };
        if top == self.top_row {
            return Outcome::Nothing;
        }
        self.top_row = top;
        self.scrolls += 1;
        Outcome::Redraw(if self.scrolls.is_multiple_of(FULL_EVERY) {
            Refresh::Full
        } else {
            Refresh::Partial
        })
    }
}
