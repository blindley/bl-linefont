use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::Error;

/// First character stored in a [`LineFont`]: the space, ASCII 32.
pub const FIRST_CHAR: u8 = 32;
/// Last character stored in a [`LineFont`]: `~`, ASCII 126.
pub const LAST_CHAR: u8 = 126;
/// Number of glyph entries: every printable ASCII character.
pub const GLYPH_COUNT: usize = (LAST_CHAR - FIRST_CHAR) as usize + 1;

/// The `format` marker written to JSON files.
pub const FORMAT_NAME: &str = "linefont";
/// The JSON format version written by this crate. Version 1 files (which mapped each
/// character to its own array) are not supported.
pub const FORMAT_VERSION: u32 = 2;

/// Explains the file layout; stored in the `description` field of JSON files.
pub const DESCRIPTION: &str = "Glyph outlines flattened to line segments. Units are line \
heights: one line of text, leading included, is exactly 1.0 tall, so the next line is drawn \
by adding 1.0 to y. x grows right, y grows down. The line box spans y=0..1 and the baseline \
is at metrics.baseline. x=0 is the glyph origin. vertices is one flat array of floats, four \
per line segment (x0, y0, x1, y1), holding every character in ASCII order. glyphs has one \
entry per character, indexed by character - first_char: its advance width and the start and \
end index (end exclusive) of its floats in vertices.";

/// One character: its advance width and where its vertices live in [`LineFont::vertices`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Glyph {
    /// Distance to move right before the next character, in line heights.
    pub advance: f32,
    /// Index of the glyph's first float in the vertex array.
    pub start: usize,
    /// Index one past the glyph's last float in the vertex array.
    pub end: usize,
}

impl Glyph {
    /// Number of line segments (`(end - start) / 4`).
    pub fn segment_count(&self) -> usize {
        (self.end - self.start) / 4
    }

    /// True if the glyph draws nothing (a space, or a character the font lacks).
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// Which font table supplies ascent, descent and leading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricsSource {
    /// The `hhea` table (the default).
    #[default]
    Hhea,
    /// The typographic metrics in the `OS/2` table.
    Typo,
    /// The Windows ascent and descent in the `OS/2` table (no line gap).
    Win,
}

impl MetricsSource {
    /// The lower-case name used in files and on command lines.
    pub fn as_str(self) -> &'static str {
        match self {
            MetricsSource::Hhea => "hhea",
            MetricsSource::Typo => "typo",
            MetricsSource::Win => "win",
        }
    }
}

impl fmt::Display for MetricsSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MetricsSource {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "hhea" => Ok(MetricsSource::Hhea),
            "typo" => Ok(MetricsSource::Typo),
            "win" => Ok(MetricsSource::Win),
            other => Err(Error::invalid(format!(
                "unknown metrics source {other:?}; expected hhea, typo or win"
            ))),
        }
    }
}

/// Settings for centerline ("skeleton") conversion, which reduces filled strokes to single
/// lines instead of tracing their outlines. A dash becomes one segment rather than a rectangle.
///
/// Each glyph is rasterized, thinned to a one-pixel skeleton, cleaned up (short spurs removed,
/// open ends extended to the outline) and simplified back to line segments. It works best on
/// monoline fonts; serifs and strong stroke contrast leave extra branches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Centerline {
    /// Raster resolution in pixels per line height. Higher is smoother and slower.
    /// Valid range 32 to 2048. Default: 256.
    pub resolution: u32,
    /// Branches that end at a junction and are shorter than this many half-stroke-widths are
    /// removed as spurs (the stubs that corners and serifs create). `0` keeps every branch.
    /// Default: 1.5.
    pub prune: f32,
}

impl Default for Centerline {
    fn default() -> Self {
        Centerline {
            resolution: 256,
            prune: 1.5,
        }
    }
}

/// The settings a font was converted with, plus where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameters {
    /// File name of the source font, when known.
    pub source_font: Option<String>,
    /// Font family name from the `name` table, when present.
    pub family: Option<String>,
    /// Font sub-family (style) name from the `name` table, when present.
    pub subfamily: Option<String>,
    /// Which table the vertical metrics were read from.
    pub metrics_source: MetricsSource,
    /// The leading override that was used, as a fraction of the em. `None` means the font's own.
    pub line_gap_override_em: Option<f32>,
    /// Maximum distance between a curve and its line segments, in line heights.
    pub tolerance: f32,
    /// Decimal places kept in every float.
    pub precision: u32,
    /// The characters the font actually has (a subset of printable ASCII, in order).
    pub charset: String,
    /// Set when the glyphs are centerlines (see [`Centerline`]); `None` for outlines.
    #[serde(default)]
    pub centerline: Option<Centerline>,
}

/// Vertical metrics. Fields ending in `_units` are in font units; the rest are in line heights.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    pub units_per_em: u32,
    /// Ascent in font units.
    pub ascent_units: f32,
    /// Descent in font units, as a positive distance below the baseline.
    pub descent_units: f32,
    /// Leading (line gap) in font units.
    pub line_gap_units: f32,
    /// Line heights per font unit: `1 / (ascent + descent + line gap)`.
    pub scale: f32,
    /// Always 1.0: one line, leading included.
    pub line_height: f32,
    /// Ascent in line heights.
    pub ascent: f32,
    /// Descent in line heights, positive.
    pub descent: f32,
    /// Leading in line heights. Half of it sits above the text and half below.
    pub leading: f32,
    /// Distance from the top of the line box (y = 0) down to the baseline.
    pub baseline: f32,
    /// Size of one em in line heights.
    pub em: f32,
}

/// A font as line segments.
///
/// Units are line heights: one line of text, leading included, is exactly `1.0` tall, so the
/// next line is drawn by adding `1.0` to y. x grows right and y grows **down**. The line box
/// spans `y = 0` to `y = 1` and the baseline is at `metrics.baseline`. x = 0 is the glyph's
/// pen origin; advance to the next character with [`Glyph::advance`].
///
/// The geometry of every character lives in one flat [`vertices`](Self::vertices) array,
/// four floats per segment (`x0, y0, x1, y1`), characters stored one after another in ASCII
/// order. [`glyphs`](Self::glyphs) has one entry per printable ASCII character, indexed by
/// `character - FIRST_CHAR`.
#[derive(Debug, Clone, PartialEq)]
pub struct LineFont {
    pub parameters: Parameters,
    pub metrics: Metrics,
    pub vertices: Vec<f32>,
    pub glyphs: Vec<Glyph>,
}

impl LineFont {
    /// The glyph entry for `ch`, or `None` outside printable ASCII. A character the font
    /// lacks still has an entry: advance 0 and no vertices (see [`has_glyph`](Self::has_glyph)).
    pub fn glyph(&self, ch: char) -> Option<&Glyph> {
        let code = u32::from(ch);
        if !(u32::from(FIRST_CHAR)..=u32::from(LAST_CHAR)).contains(&code) {
            return None;
        }
        self.glyphs.get((code - u32::from(FIRST_CHAR)) as usize)
    }

    /// True if the source font had a glyph for `ch`.
    pub fn has_glyph(&self, ch: char) -> bool {
        self.parameters.charset.contains(ch)
    }

    /// The advance width of `ch`, or `None` outside printable ASCII.
    pub fn advance(&self, ch: char) -> Option<f32> {
        self.glyph(ch).map(|g| g.advance)
    }

    /// The floats of `ch` (four per segment). Empty for spaces and out-of-range characters.
    pub fn glyph_vertices(&self, ch: char) -> &[f32] {
        match self.glyph(ch) {
            Some(g) => &self.vertices[g.start..g.end],
            None => &[],
        }
    }

    /// The line segments of `ch` as `[x0, y0, x1, y1]`.
    pub fn segments(&self, ch: char) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.glyph_vertices(ch)
            .chunks_exact(4)
            .map(|c| [c[0], c[1], c[2], c[3]])
    }

    /// Total number of line segments across all characters.
    pub fn segment_count(&self) -> usize {
        self.vertices.len() / 4
    }

    /// Check the internal consistency of the data (used when loading JSON).
    pub fn validate(&self) -> Result<(), Error> {
        if self.glyphs.len() != GLYPH_COUNT {
            return Err(Error::invalid(format!(
                "expected {GLYPH_COUNT} glyph entries (ASCII {FIRST_CHAR}..={LAST_CHAR}), found {}",
                self.glyphs.len()
            )));
        }
        if self.vertices.len() % 4 != 0 {
            return Err(Error::invalid(
                "vertices length must be a multiple of 4 (x0, y0, x1, y1 per segment)",
            ));
        }
        for (i, g) in self.glyphs.iter().enumerate() {
            let ch = char::from(FIRST_CHAR + i as u8);
            if g.start > g.end || g.end > self.vertices.len() {
                return Err(Error::invalid(format!(
                    "glyph {ch:?} has an invalid range {}..{} for {} vertices",
                    g.start,
                    g.end,
                    self.vertices.len()
                )));
            }
            if (g.end - g.start) % 4 != 0 {
                return Err(Error::invalid(format!(
                    "glyph {ch:?} range {}..{} is not a whole number of segments",
                    g.start, g.end
                )));
            }
        }
        Ok(())
    }
}
