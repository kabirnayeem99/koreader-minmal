//! What can only be learned on the device: screen facts, timings and touch.

use crate::canvas::{BLACK, Canvas, Rect, WIDTH};
use crate::screens::{Context, EXIT, HEADER, Outcome, Refresh, Screen, button, header};
use crate::text::Style;

const BACK: Rect = Rect::new(12, 18, 120, 74);
const FULL: Rect = Rect::new(36, 760, 360, 80);

#[derive(Default)]
pub struct TestPage;

fn ms(value: Option<u64>) -> String {
    value.map_or_else(|| "not measured yet".into(), |v| format!("{v} ms"))
}

impl Screen for TestPage {
    fn draw(&mut self, canvas: &mut Canvas, context: &mut Context) {
        let stats = context.stats;
        header(canvas, context.fonts, "Test page", 160);
        button(canvas, context.fonts, BACK, "Back");
        let touch = stats
            .touch
            .map_or_else(|| "none yet".into(), |(x, y)| format!("{x}, {y}"));
        let lines = [
            format!("Start mode: {}", stats.mode),
            format!("Memory: {}", stats.memory),
            format!("Start to first screen: {}", ms(stats.start_ms)),
            format!("First screen (app): {}", ms(stats.first_screen_ms)),
            format!("Last scroll: {}", ms(stats.scroll_ms)),
            format!("Last full refresh: {}", ms(stats.full_ms)),
            format!("Screen: {}", stats.screen),
            format!("Last touch: {touch}"),
            "Tap the corners: the dot must be under your finger.".to_owned(),
        ];
        for (row, line) in lines.iter().enumerate() {
            let y = HEADER + 70 + row as i32 * 58;
            context.fonts.label(canvas, line, Style::new(30.0), 36, y);
        }
        button(canvas, context.fonts, FULL, "Full refresh");
        // The 16 greys.
        for level in 0..16 {
            let x = 36 + level * 62;
            canvas.fill(Rect::new(x, 900, 62, 100), (level * 17) as u8);
        }
        canvas.frame(Rect::new(36, 900, 992, 100), 2, BLACK);
        context.fonts.label(
            canvas,
            "বাংলা: ক্ষুদ্র কর্ণফুলী   اردو: کتابوں کی دنیا",
            Style::new(40.0),
            36,
            1100,
        );
        if let Some((x, y)) = stats.touch {
            canvas.dot(x, y, 12, BLACK);
        }
    }

    fn tap(&mut self, x: i32, y: i32, _: &mut Context) -> Outcome {
        if EXIT.contains(x, y) && x < WIDTH as i32 {
            Outcome::Exit
        } else if BACK.contains(x, y) {
            Outcome::Back
        } else if FULL.contains(x, y) {
            Outcome::Redraw(Refresh::Full)
        } else {
            Outcome::Redraw(Refresh::Partial)
        }
    }
}
