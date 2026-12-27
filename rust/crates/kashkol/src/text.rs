//! Shaping (rustybuzz), right-to-left order (unicode-bidi) and drawing of text.
//!
//! The Latin and Bengali fonts stay loaded. The Urdu Nastaliq font is read when
//! Urdu text is first drawn and dropped after a screen without any.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ab_glyph_rasterizer::{Point, Rasterizer, point};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use rustybuzz::{Direction, Face, UnicodeBuffer, script};
use unicode_bidi::{BidiInfo, Level};

use crate::canvas::Canvas;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub px: f32,
    pub weight: Weight,
    pub ink: u8,
}

impl Style {
    pub const fn new(px: f32) -> Self {
        Style {
            px,
            weight: Weight::Regular,
            ink: 0,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.weight = Weight::Bold;
        self
    }

    pub const fn ink(mut self, ink: u8) -> Self {
        self.ink = ink;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Script {
    Latin,
    Bengali,
    Arabic,
}

fn script_of(c: char) -> Option<Script> {
    match u32::from(c) {
        0x0980..=0x09ff => Some(Script::Bengali),
        0x0600..=0x06ff | 0x0750..=0x077f | 0x08a0..=0x08ff | 0xfb50..=0xfdff | 0xfe70..=0xfeff => {
            Some(Script::Arabic)
        }
        _ if c.is_alphabetic() => Some(Script::Latin),
        // Spaces, digits, punctuation and joiners follow their neighbours.
        _ => None,
    }
}

/// Splits a run of one direction into pieces of one script, in reading order.
fn script_runs(text: &str) -> Vec<(Script, Range<usize>)> {
    let first = text.chars().find_map(script_of).unwrap_or(Script::Latin);
    let mut runs: Vec<(Script, Range<usize>)> = Vec::new();
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let kind = script_of(c);
        match runs.last_mut() {
            Some((current, range)) if kind.is_none_or(|k| k == *current) => range.end = end,
            _ => runs.push((kind.unwrap_or(first), at..end)),
        }
    }
    runs
}

struct FontFile(Vec<u8>);

impl FontFile {
    fn load(path: &Path) -> io::Result<Self> {
        let data = std::fs::read(path)?;
        if Face::from_slice(&data, 0).is_none() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a font"));
        }
        Ok(FontFile(data))
    }

    fn face(&self) -> Face<'_> {
        // Checked when it was loaded.
        Face::from_slice(&self.0, 0).expect("a checked font")
    }
}

pub struct Fonts {
    folder: PathBuf,
    regular: FontFile,
    bold: FontFile,
    /// Only with Literata; Kashkol Serif has the Bengali letters itself.
    bengali: Option<(FontFile, FontFile)>,
    urdu: Option<FontFile>,
    urdu_used: bool,
    urdu_missing: bool,
}

/// One shaped line, ready to draw.
struct Glyph {
    script: Script,
    id: u16,
    x: f32,
    y: f32,
}

pub struct Line {
    glyphs: Vec<Glyph>,
    pub width: f32,
    pub ascent: f32,
    pub height: f32,
    pub rtl: bool,
}

impl Fonts {
    /// Uses Kashkol Serif if it is in `folder`, else Literata and Noto Serif Bengali.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let named = |name: &str| FontFile::load(&folder.join(name));
        let kashkol = (
            named("KashkolSerif-Regular.ttf"),
            named("KashkolSerif-Bold.ttf"),
        );
        let (regular, bold, bengali) = match kashkol {
            (Ok(regular), Ok(bold)) => (regular, bold, None),
            _ => (
                named("Literata-Regular.ttf")?,
                named("Literata-Bold.ttf")?,
                Some((
                    named("NotoSerifBengali-Regular.ttf")?,
                    named("NotoSerifBengali-Bold.ttf")?,
                )),
            ),
        };
        Ok(Fonts {
            folder: folder.to_owned(),
            regular,
            bold,
            bengali,
            urdu: None,
            urdu_used: false,
            urdu_missing: false,
        })
    }

    pub fn start_screen(&mut self) {
        self.urdu_used = false;
    }

    pub fn end_screen(&mut self) {
        if !self.urdu_used {
            self.urdu = None;
        }
    }

    pub fn urdu_loaded(&self) -> bool {
        self.urdu.is_some()
    }

    fn need(&mut self, text: &str) {
        if !text.chars().any(|c| script_of(c) == Some(Script::Arabic)) {
            return;
        }
        self.urdu_used = true;
        if self.urdu.is_none() && !self.urdu_missing {
            match FontFile::load(&self.folder.join("NotoNastaliqUrdu-Regular.ttf")) {
                Ok(font) => self.urdu = Some(font),
                // Shown as empty boxes rather than ending the program.
                Err(_) => self.urdu_missing = true,
            }
        }
    }

    fn file(&self, script: Script, weight: Weight) -> &FontFile {
        let pick = |regular, bold| match weight {
            Weight::Regular => regular,
            Weight::Bold => bold,
        };
        match (script, &self.urdu, &self.bengali) {
            (Script::Arabic, Some(urdu), _) => urdu,
            (Script::Bengali, _, Some((regular, bold))) => pick(regular, bold),
            _ => pick(&self.regular, &self.bold),
        }
    }

    /// Nastaliq hangs far below its baseline and looks large, so it is set smaller.
    fn size(script: Script, px: f32) -> f32 {
        if script == Script::Arabic {
            px * 0.85
        } else {
            px
        }
    }

    fn shape_run(&self, text: &str, kind: Script, rtl: bool, style: Style, line: &mut Line) {
        let face = self.file(kind, style.weight).face();
        let px = Self::size(kind, style.px);
        let scale = px / face.units_per_em() as f32;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buffer.set_script(match kind {
            Script::Latin => script::LATIN,
            Script::Bengali => script::BENGALI,
            Script::Arabic => script::ARABIC,
        });
        if kind == Script::Arabic
            && let Ok(urdu) = "ur".parse()
        {
            buffer.set_language(urdu);
        }
        let shaped = rustybuzz::shape(&face, &[], buffer);
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            line.glyphs.push(Glyph {
                script: kind,
                id: info.glyph_id as u16,
                x: line.width + position.x_offset as f32 * scale,
                y: -(position.y_offset as f32) * scale,
            });
            line.width += position.x_advance as f32 * scale;
        }
        // The merged font's own metrics leave far too much room, so only
        // Nastaliq, which needs it, is measured.
        if kind == Script::Arabic {
            let ascent = f32::from(face.ascender()) * scale;
            let descent = -f32::from(face.descender()) * scale;
            let below = (line.height - line.ascent).max(descent);
            line.ascent = line.ascent.max(ascent);
            line.height = line.ascent + below;
        }
    }

    /// Shapes `range` of a paragraph in the order it appears on the screen.
    fn line(&self, bidi: &BidiInfo, range: Range<usize>, style: Style) -> Line {
        let mut line = Line {
            glyphs: Vec::new(),
            width: 0.0,
            ascent: style.px,
            height: style.px * 1.4,
            rtl: false,
        };
        let Some(paragraph) = bidi.paragraphs.first() else {
            return line;
        };
        line.rtl = paragraph.level.is_rtl();
        if range.is_empty() {
            return line;
        }
        let (levels, runs): (Vec<Level>, _) = bidi.visual_runs(paragraph, range);
        for run in runs {
            let rtl = levels[run.start].is_rtl();
            let mut pieces = script_runs(&bidi.text[run.clone()]);
            if rtl {
                pieces.reverse();
            }
            for (kind, piece) in pieces {
                let text = &bidi.text[run.start + piece.start..run.start + piece.end];
                self.shape_run(text, kind, rtl, style, &mut line);
            }
        }
        line
    }

    pub fn single(&mut self, text: &str, style: Style) -> Line {
        self.need(text);
        let bidi = BidiInfo::new(text, None);
        self.line(&bidi, 0..text.len(), style)
    }

    /// Breaks `text` into at most `max_lines` lines no wider than `width`, ending
    /// with an ellipsis if text is left over.
    pub fn wrap(&mut self, text: &str, style: Style, width: f32, max_lines: usize) -> Vec<Line> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            if lines.len() >= max_lines {
                break;
            }
            let paragraph = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
            if paragraph.is_empty() {
                continue;
            }
            self.need(&paragraph);
            let left = max_lines - lines.len();
            self.wrap_paragraph(&paragraph, style, width, left, &mut lines);
        }
        lines
    }

    fn wrap_paragraph(
        &self,
        text: &str,
        style: Style,
        width: f32,
        max_lines: usize,
        lines: &mut Vec<Line>,
    ) {
        let bidi = BidiInfo::new(text, None);
        let measure = |range: Range<usize>| self.line(&bidi, range, style).width;
        let space = self.line(&BidiInfo::new(" ", None), 0..1, style).width;
        let mut start = 0;
        let mut made = 0;
        while start < text.len() && made < max_lines {
            let mut end = start;
            let mut used = 0.0;
            for word in text[start..].split_inclusive(' ') {
                let trimmed = word.trim_end();
                let advance = measure(end..end + trimmed.len());
                if used + advance > width {
                    break;
                }
                used += advance + space;
                end += word.len();
            }
            if end == start {
                // One word wider than the line: cut it between syllables.
                let word = text[start..].split(' ').next().unwrap_or_default();
                for at in break_points(word) {
                    if measure(start..start + at) > width && end > start {
                        break;
                    }
                    end = start + at;
                }
            }
            made += 1;
            let shown = start + text[start..end].trim_end().len();
            if made == max_lines && end < text.len() {
                lines.push(self.ellipsis(&text[start..shown], style, width));
                return;
            }
            lines.push(self.line(&bidi, start..shown, style));
            start = end;
        }
    }

    fn ellipsis(&self, text: &str, style: Style, width: f32) -> Line {
        let mut cuts = break_points(text);
        loop {
            let end = cuts.pop().unwrap_or(0);
            let cut = format!("{}…", text[..end].trim_end());
            let line = self.line(&BidiInfo::new(&cut, None), 0..cut.len(), style);
            if line.width <= width || end == 0 {
                return line;
            }
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, line: &Line, x: f32, baseline: f32, style: Style) {
        let mut rasterizer = Rasterizer::new(1, 1);
        for glyph in &line.glyphs {
            let face = self.file(glyph.script, style.weight).face();
            let scale = Self::size(glyph.script, style.px) / face.units_per_em() as f32;
            let Some(bounds) = face.glyph_bounding_box(GlyphId(glyph.id)) else {
                continue;
            };
            let (gx, gy) = (x + glyph.x, baseline + glyph.y);
            let left = (gx + f32::from(bounds.x_min) * scale).floor();
            let top = (gy - f32::from(bounds.y_max) * scale).floor();
            let w = (gx + f32::from(bounds.x_max) * scale).ceil() - left;
            let h = (gy - f32::from(bounds.y_min) * scale).ceil() - top;
            // A broken font must not ask for a huge buffer.
            if !(w >= 1.0 && h >= 1.0 && w <= 512.0 && h <= 512.0) {
                continue;
            }
            rasterizer.reset(w as usize, h as usize);
            let mut outline = Outline {
                rasterizer: &mut rasterizer,
                scale,
                dx: gx - left,
                dy: gy - top,
                start: point(0.0, 0.0),
                at: point(0.0, 0.0),
            };
            face.outline_glyph(GlyphId(glyph.id), &mut outline);
            rasterizer.for_each_pixel_2d(|px, py, coverage| {
                let coverage = (coverage.clamp(0.0, 1.0) * 255.0) as u8;
                if coverage > 0 {
                    let (cx, cy) = (left as i32 + px as i32, top as i32 + py as i32);
                    canvas.blend(cx, cy, style.ink, coverage);
                }
            });
        }
    }

    /// Draws wrapped lines inside `x..x+width`, starting at `y`, and returns the
    /// bottom. Lines that would pass `bottom` are left out. Right-to-left lines
    /// hug the right edge unless centred.
    #[allow(clippy::too_many_arguments)]
    pub fn paragraph(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        style: Style,
        (x, y): (i32, i32),
        width: i32,
        bottom: i32,
        centred: bool,
    ) -> i32 {
        let height = (bottom - y).max(0) as f32 + 1.0;
        let room = (height / (style.px * 1.4)) as usize;
        let mut lines = self.wrap(text, style, width as f32, room);
        // Some scripts need taller lines: wrap again to what fits, so that the
        // last one shown ends with the ellipsis.
        let mut total = 0.0;
        let fitting = lines
            .iter()
            .take_while(|line| {
                total += line.height;
                total <= height
            })
            .count();
        if fitting < lines.len() {
            lines = self.wrap(text, style, width as f32, fitting);
        }
        let mut top = y as f32;
        for line in &lines {
            let left = x as f32
                + match (centred, line.rtl) {
                    (true, _) => (width as f32 - line.width) / 2.0,
                    (false, true) => width as f32 - line.width,
                    (false, false) => 0.0,
                };
            self.draw(canvas, line, left, top + line.ascent, style);
            top += line.height;
        }
        top.ceil() as i32
    }

    /// One line with its left end at `x`, its baseline at `y`.
    pub fn label(&mut self, canvas: &mut Canvas, text: &str, style: Style, x: i32, y: i32) {
        let line = self.single(text, style);
        self.draw(canvas, &line, x as f32, y as f32, style);
    }

    pub fn label_centred(&mut self, canvas: &mut Canvas, text: &str, style: Style, x: i32, y: i32) {
        let line = self.single(text, style);
        self.draw(canvas, &line, x as f32 - line.width / 2.0, y as f32, style);
    }
}

/// Byte offsets where a word may be cut: not before a combining mark or a joiner,
/// nor after a Bengali hasanta.
fn break_points(word: &str) -> Vec<usize> {
    let mut points = Vec::new();
    let mut previous = None;
    for (at, c) in word.char_indices() {
        let joined = matches!(u32::from(c),
            0x0300..=0x036f | 0x064b..=0x065f | 0x0670 | 0x06d6..=0x06ed
            | 0x0981..=0x0983 | 0x09bc | 0x09be..=0x09cd | 0x09d7 | 0x200c | 0x200d);
        if at > 0 && !joined && !matches!(previous, Some('\u{09cd}' | '\u{200d}')) {
            points.push(at);
        }
        previous = Some(c);
    }
    points.push(word.len());
    points
}

struct Outline<'a> {
    rasterizer: &'a mut Rasterizer,
    scale: f32,
    dx: f32,
    dy: f32,
    start: Point,
    at: Point,
}

impl Outline<'_> {
    fn point(&self, x: f32, y: f32) -> Point {
        point(x * self.scale + self.dx, self.dy - y * self.scale)
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.start = self.at;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.rasterizer.draw_line(self.at, to);
        self.at = to;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (control, to) = (self.point(x1, y1), self.point(x, y));
        self.rasterizer.draw_quad(self.at, control, to);
        self.at = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.rasterizer.draw_cubic(self.at, a, b, to);
        self.at = to;
    }

    fn close(&mut self) {
        self.rasterizer.draw_line(self.at, self.start);
        self.at = self.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_split_and_neutrals_stay_with_their_neighbour() {
        let runs = script_runs("প্রজেক্ট Hail, اردو");
        let kinds: Vec<Script> = runs.iter().map(|r| r.0).collect();
        assert_eq!(kinds, [Script::Bengali, Script::Latin, Script::Arabic]);
    }

    #[test]
    fn words_are_not_cut_inside_a_syllable() {
        // ক্ষি is one syllable.
        assert_eq!(break_points("ক্ষিক"), [12, 15]);
    }
}
