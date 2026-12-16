//! Converting TrueType (and OpenType/CFF) fonts into a [`LineFont`].

use std::path::Path;

use ttf_parser::{Face, OutlineBuilder};

use crate::centerline::skeleton_segments;
use crate::error::Error;
use crate::font::{
    Centerline, Glyph, LineFont, Metrics, MetricsSource, Parameters, FIRST_CHAR, GLYPH_COUNT,
    LAST_CHAR,
};

/// Safety cap so a pathological curve can never explode into millions of segments.
const MAX_STEPS_PER_CURVE: f64 = 512.0;

/// The largest `precision` accepted. An `f32` carries about 7 significant digits.
pub const MAX_PRECISION: u32 = 9;

/// Settings for converting a font. They are recorded in [`LineFont::parameters`].
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Which table supplies ascent, descent and leading. Default: `hhea`.
    pub metrics: MetricsSource,
    /// Override the font's leading, as a fraction of the em (for example `0.2`).
    /// `None` uses the font's own line gap.
    pub line_gap_em: Option<f32>,
    /// Maximum distance between a curve and its line segments, in line heights.
    /// Smaller means smoother curves and more segments. Default: `0.001`.
    pub tolerance: f32,
    /// Decimal places kept in every float (at most [`MAX_PRECISION`]). Default: `5`.
    pub precision: u32,
    /// Which font to use inside a `.ttc` collection. Default: `0`.
    pub face_index: u32,
    /// Trace the centre of each stroke instead of its outline. `None` (the default) produces
    /// outlines. See [`Centerline`].
    pub centerline: Option<Centerline>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            metrics: MetricsSource::Hhea,
            line_gap_em: None,
            tolerance: 0.001,
            precision: 5,
            face_index: 0,
            centerline: None,
        }
    }
}

impl Options {
    fn validate(&self) -> Result<(), Error> {
        if !(self.tolerance.is_finite() && self.tolerance > 0.0) {
            return Err(Error::invalid("tolerance must be greater than zero"));
        }
        if self.precision > MAX_PRECISION {
            return Err(Error::invalid(format!(
                "precision must be at most {MAX_PRECISION}"
            )));
        }
        if let Some(gap) = self.line_gap_em {
            if !gap.is_finite() {
                return Err(Error::invalid("line gap must be a finite number"));
            }
        }
        if let Some(c) = &self.centerline {
            if !(32..=2048).contains(&c.resolution) {
                return Err(Error::invalid(
                    "centerline resolution must be between 32 and 2048",
                ));
            }
            if !(c.prune.is_finite() && (0.0..=20.0).contains(&c.prune)) {
                return Err(Error::invalid("centerline prune must be between 0 and 20"));
            }
        }
        Ok(())
    }
}

impl LineFont {
    /// Convert the font file at `path`. The file name is recorded as
    /// [`Parameters::source_font`].
    pub fn from_ttf_file(path: impl AsRef<Path>, options: &Options) -> Result<LineFont, Error> {
        let path = path.as_ref();
        let data = std::fs::read(path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        convert(&data, name, options)
    }

    /// Convert font data already in memory. `source_font` is left unset; assign
    /// `font.parameters.source_font` yourself if you want it recorded.
    pub fn from_ttf_bytes(data: &[u8], options: &Options) -> Result<LineFont, Error> {
        convert(data, None, options)
    }
}

/// Ascent, descent (positive) and line gap, in font units.
struct VerticalMetrics {
    ascent: f64,
    descent: f64,
    line_gap: f64,
}

impl VerticalMetrics {
    fn line_height(&self) -> f64 {
        self.ascent + self.descent + self.line_gap
    }
}

fn vertical_metrics(
    face: &Face,
    options: &Options,
    units_per_em: f64,
) -> Result<VerticalMetrics, Error> {
    let (ascent, descent, font_line_gap) = match options.metrics {
        MetricsSource::Hhea => {
            let hhea = &face.tables().hhea;
            (hhea.ascender, -hhea.descender, hhea.line_gap)
        }
        MetricsSource::Typo => {
            let os2 = os2_table(face)?;
            (
                os2.typographic_ascender(),
                -os2.typographic_descender(),
                os2.typographic_line_gap(),
            )
        }
        MetricsSource::Win => {
            let os2 = os2_table(face)?;
            (os2.windows_ascender(), -os2.windows_descender(), 0)
        }
    };

    let line_gap = match options.line_gap_em {
        Some(em_fraction) => f64::from(em_fraction) * units_per_em,
        None => f64::from(font_line_gap),
    };

    let metrics = VerticalMetrics {
        ascent: f64::from(ascent),
        descent: f64::from(descent),
        line_gap: line_gap.max(0.0),
    };
    if metrics.line_height() <= 0.0 {
        return Err(Error::invalid("font reports a non-positive line height"));
    }
    Ok(metrics)
}

fn os2_table<'a>(face: &Face<'a>) -> Result<ttf_parser::os2::Table<'a>, Error> {
    face.tables()
        .os2
        .ok_or_else(|| Error::invalid("font has no OS/2 table; use hhea metrics"))
}

fn name_lookup(face: &Face, id: u16) -> Option<String> {
    let mut first = None;
    for name in face.names() {
        if name.name_id != id || !name.is_unicode() {
            continue;
        }
        let Some(text) = name.to_string() else {
            continue;
        };
        if name.language_id == 0x0409 {
            return Some(text); // English (United States) wins
        }
        if first.is_none() {
            first = Some(text);
        }
    }
    first
}

/// Round to `precision` decimal places, as an `f32`, without ever producing `-0.0`.
fn round_to(value: f64, precision: u32) -> f32 {
    let factor = 10f64.powi(precision as i32);
    let rounded = (value * factor).round() / factor;
    if rounded == 0.0 {
        0.0
    } else {
        rounded as f32
    }
}

fn convert(data: &[u8], source_font: Option<String>, options: &Options) -> Result<LineFont, Error> {
    options.validate()?;
    let face = Face::parse(data, options.face_index)?;

    let units_per_em = face.units_per_em();
    let upem = f64::from(units_per_em);
    let vm = vertical_metrics(&face, options, upem)?;

    // One line (ascent + descent + leading) maps to exactly 1.0. The leading is split
    // evenly above and below the text.
    let scale = 1.0 / vm.line_height();
    let baseline = (vm.line_gap / 2.0 + vm.ascent) * scale;
    let precision = options.precision;

    let mut vertices: Vec<f32> = Vec::new();
    let mut glyphs: Vec<Glyph> = Vec::with_capacity(GLYPH_COUNT);
    let mut charset = String::new();

    for code in FIRST_CHAR..=LAST_CHAR {
        let ch = char::from(code);
        let start = vertices.len();

        // Glyph 0 is .notdef: treat it as "the font has no glyph for this character".
        let Some(glyph_id) = face.glyph_index(ch).filter(|id| id.0 != 0) else {
            glyphs.push(Glyph {
                advance: 0.0,
                start,
                end: start,
            });
            continue;
        };
        charset.push(ch);

        // Centerline mode rasterizes the outline, so flatten it finer than a pixel.
        let flatten_tolerance = match &options.centerline {
            Some(c) => f64::from(options.tolerance).min(0.25 / f64::from(c.resolution)),
            None => f64::from(options.tolerance),
        };
        let mut builder = SegmentBuilder::new(scale, baseline, flatten_tolerance);
        // `None` just means the glyph has no outline (a space).
        let _ = face.outline_glyph(glyph_id, &mut builder);

        let segments = match &options.centerline {
            Some(c) => skeleton_segments(&builder.segments, c, f64::from(options.tolerance)),
            None => std::mem::take(&mut builder.segments),
        };
        for segment in &segments {
            let rounded = segment.map(|v| round_to(v, precision));
            if rounded[0] == rounded[2] && rounded[1] == rounded[3] {
                continue; // collapsed to a point after rounding
            }
            vertices.extend_from_slice(&rounded);
        }

        let advance = face.glyph_hor_advance(glyph_id).map_or(0.0, f64::from) * scale;
        glyphs.push(Glyph {
            advance: round_to(advance, precision),
            start,
            end: vertices.len(),
        });
    }

    let parameters = Parameters {
        source_font,
        family: name_lookup(&face, ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
            .or_else(|| name_lookup(&face, ttf_parser::name_id::FAMILY)),
        subfamily: name_lookup(&face, ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY)
            .or_else(|| name_lookup(&face, ttf_parser::name_id::SUBFAMILY)),
        metrics_source: options.metrics,
        line_gap_override_em: options.line_gap_em,
        tolerance: options.tolerance,
        precision,
        charset,
        centerline: options.centerline,
    };

    let metrics = Metrics {
        units_per_em: u32::from(units_per_em),
        ascent_units: vm.ascent as f32,
        descent_units: vm.descent as f32,
        line_gap_units: vm.line_gap as f32,
        scale: scale as f32,
        line_height: 1.0,
        ascent: round_to(vm.ascent * scale, precision),
        descent: round_to(vm.descent * scale, precision),
        leading: round_to(vm.line_gap * scale, precision),
        baseline: round_to(baseline, precision),
        em: round_to(upem * scale, precision),
    };

    Ok(LineFont {
        parameters,
        metrics,
        vertices,
        glyphs,
    })
}

// ------------------------------------------------------------------------ flattening

type Point = (f64, f64);

/// Segments needed so a uniform flattening of a quadratic stays within `tolerance`.
fn quad_steps(p0: Point, p1: Point, p2: Point, tolerance: f64) -> usize {
    let deviation = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1);
    (deviation / (4.0 * tolerance))
        .sqrt()
        .ceil()
        .clamp(1.0, MAX_STEPS_PER_CURVE) as usize
}

/// Segments needed so a uniform flattening of a cubic stays within `tolerance`.
fn cubic_steps(p0: Point, p1: Point, p2: Point, p3: Point, tolerance: f64) -> usize {
    let d0 = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1);
    let d1 = (p1.0 - 2.0 * p2.0 + p3.0).hypot(p1.1 - 2.0 * p2.1 + p3.1);
    (0.75 * d0.max(d1) / tolerance)
        .sqrt()
        .ceil()
        .clamp(1.0, MAX_STEPS_PER_CURVE) as usize
}

/// An outline builder that flattens curves into line segments.
///
/// Font-unit points are mapped to output coordinates immediately (scaled, y flipped,
/// offset so the baseline lands at `baseline`), so the tolerance is in line heights.
struct SegmentBuilder {
    scale: f64,
    baseline: f64,
    tolerance: f64,
    segments: Vec<[f64; 4]>,
    start: Point,
    current: Point,
    open: bool,
}

impl SegmentBuilder {
    fn new(scale: f64, baseline: f64, tolerance: f64) -> Self {
        SegmentBuilder {
            scale,
            baseline,
            tolerance,
            segments: Vec::new(),
            start: (0.0, 0.0),
            current: (0.0, 0.0),
            open: false,
        }
    }

    fn map(&self, x: f32, y: f32) -> Point {
        (
            f64::from(x) * self.scale,
            self.baseline - f64::from(y) * self.scale,
        )
    }

    fn add(&mut self, a: Point, b: Point) {
        if a != b {
            self.segments.push([a.0, a.1, b.0, b.1]);
        }
    }
}

impl OutlineBuilder for SegmentBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.map(x, y);
        self.current = self.start;
        self.open = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = self.map(x, y);
        self.add(self.current, end);
        self.current = end;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.current;
        let p1 = self.map(x1, y1);
        let p2 = self.map(x, y);
        let steps = quad_steps(p0, p1, p2, self.tolerance);
        let mut previous = p0;
        for i in 1..=steps {
            let point = if i == steps {
                p2 // land exactly on the end point
            } else {
                let t = i as f64 / steps as f64;
                let u = 1.0 - t;
                (
                    u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                    u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
                )
            };
            self.add(previous, point);
            previous = point;
        }
        self.current = p2;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.current;
        let p1 = self.map(x1, y1);
        let p2 = self.map(x2, y2);
        let p3 = self.map(x, y);
        let steps = cubic_steps(p0, p1, p2, p3, self.tolerance);
        let mut previous = p0;
        for i in 1..=steps {
            let point = if i == steps {
                p3
            } else {
                let t = i as f64 / steps as f64;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                (
                    a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                    a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
                )
            };
            self.add(previous, point);
            previous = point;
        }
        self.current = p3;
    }

    fn close(&mut self) {
        // Outlines are closed contours: draw the final edge back to the start.
        if self.open {
            self.add(self.current, self.start);
            self.current = self.start;
            self.open = false;
        }
    }
}
