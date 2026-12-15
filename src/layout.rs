//! Laying out a string of text as line segments.

use crate::font::LineFont;

/// Tabs advance by this many spaces.
pub const TAB_WIDTH_IN_SPACES: usize = 4;

/// The character used in place of one the font lacks.
pub const FALLBACK_CHAR: char = '?';

/// Line segments for a block of text. Line `n` is the first line shifted down by `n * 1.0`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    /// `x0, y0, x1, y1` per segment (so two vertices per segment, as `GL_LINES` wants).
    pub vertices: Vec<f32>,
    /// Width of the widest line, in line heights.
    pub width: f32,
    /// Number of lines, in line heights.
    pub height: f32,
    pub line_count: usize,
}

impl LineFont {
    fn space_advance(&self) -> f32 {
        self.advance(' ').unwrap_or(0.5)
    }

    /// Lay out `text` starting at the origin. `\n` starts a new line one unit down, `\t`
    /// advances by four spaces and `\r` is ignored. A character the font lacks is replaced
    /// by `?`, or by a space-width gap if there is no `?` either.
    pub fn layout_text(&self, text: &str) -> TextLayout {
        let mut vertices = Vec::new();
        let mut x = 0.0f32;
        let mut line = 0usize;
        let mut width = 0.0f32;

        for ch in text.chars() {
            match ch {
                '\n' => {
                    width = width.max(x);
                    x = 0.0;
                    line += 1;
                    continue;
                }
                '\t' => {
                    x += self.space_advance() * TAB_WIDTH_IN_SPACES as f32;
                    continue;
                }
                '\r' => continue,
                _ => {}
            }

            let key = if self.has_glyph(ch) {
                ch
            } else if self.has_glyph(FALLBACK_CHAR) {
                FALLBACK_CHAR
            } else {
                x += self.space_advance();
                continue;
            };

            let y = line as f32;
            for [x0, y0, x1, y1] in self.segments(key) {
                vertices.extend_from_slice(&[x0 + x, y0 + y, x1 + x, y1 + y]);
            }
            x += self.advance(key).unwrap_or(0.0);
        }

        TextLayout {
            vertices,
            width: width.max(x),
            height: (line + 1) as f32,
            line_count: line + 1,
        }
    }
}
