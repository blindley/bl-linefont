mod common;

use bl_linefont::{Error, LineFont, MetricsSource, Options, FIRST_CHAR, GLYPH_COUNT};
use common::{approx, default_fixture, fixture, BASELINE, SCALE};

#[test]
fn line_height_is_one_and_baseline_is_placed() {
    let m = default_fixture().metrics;
    assert_eq!(m.line_height, 1.0);
    assert!(approx(m.ascent + m.descent + m.leading, 1.0, 1e-4));
    assert!(approx(m.baseline, BASELINE, 1e-5));
    assert_eq!(m.units_per_em, 1000);
    assert!(approx(m.scale, SCALE, 1e-9));
    assert!(approx(m.em, 1000.0 * SCALE, 1e-5));
}

#[test]
fn square_glyph_is_scaled_and_y_is_flipped() {
    let font = default_fixture();
    let segments: Vec<[f32; 4]> = font.segments('A').collect();
    assert_eq!(segments.len(), 4); // four edges

    let xs: Vec<f32> = segments.iter().flat_map(|s| [s[0], s[2]]).collect();
    let ys: Vec<f32> = segments.iter().flat_map(|s| [s[1], s[3]]).collect();
    let min = |v: &[f32]| v.iter().cloned().fold(f32::INFINITY, f32::min);
    let max = |v: &[f32]| v.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

    assert!(approx(min(&xs), 100.0 * SCALE, 1e-5));
    assert!(approx(max(&xs), 500.0 * SCALE, 1e-5));
    // The baseline is at y = BASELINE; the top of the glyph (700 units up) is smaller y.
    assert!(approx(max(&ys), BASELINE, 1e-5));
    assert!(approx(min(&ys), BASELINE - 700.0 * SCALE, 1e-5));
}

#[test]
fn contours_are_closed_and_chained() {
    let font = default_fixture();
    for ch in ['A', 'B'] {
        let segments: Vec<[f32; 4]> = font.segments(ch).collect();
        for pair in segments.windows(2) {
            assert_eq!(&pair[0][2..], &pair[1][..2], "edges chain end to start");
        }
        assert_eq!(
            &segments.last().unwrap()[2..],
            &segments[0][..2],
            "closed contour"
        );
    }
}

#[test]
fn advances_are_scaled() {
    let font = default_fixture();
    assert!(approx(font.advance('A').unwrap(), 600.0 * SCALE, 1e-5));
    assert!(approx(font.advance(' ').unwrap(), 300.0 * SCALE, 1e-5));
    assert!(font.glyph_vertices(' ').is_empty());
}

#[test]
fn only_glyphs_the_font_has_are_present() {
    let font = default_fixture();
    assert_eq!(font.parameters.charset, " AB");
    assert!(font.has_glyph('A') && !font.has_glyph('Z'));
    assert_eq!(font.glyphs.len(), GLYPH_COUNT);

    // 'Z' is missing: advance 0 and an empty range, but still indexable.
    let z = font.glyph('Z').unwrap();
    assert_eq!(z.advance, 0.0);
    assert!(z.is_empty());
    // Outside printable ASCII there is no entry at all.
    assert!(font.glyph('é').is_none() && font.glyph('\n').is_none());
}

#[test]
fn glyph_ranges_tile_the_vertex_array() {
    let font = default_fixture();
    let mut cursor = 0;
    for (i, g) in font.glyphs.iter().enumerate() {
        assert_eq!(g.start, cursor, "glyph {} starts where the last ended", i);
        assert_eq!((g.end - g.start) % 4, 0);
        cursor = g.end;
    }
    assert_eq!(cursor, font.vertices.len());
    assert_eq!(font.segment_count() * 4, font.vertices.len());
    font.validate().unwrap();
    assert_eq!(char::from(FIRST_CHAR), ' ');
}

#[test]
fn metadata_is_recorded() {
    let font = default_fixture();
    let p = &font.parameters;
    assert_eq!(p.source_font.as_deref(), Some("TestFont.ttf"));
    assert_eq!(p.family.as_deref(), Some("Test Font"));
    assert_eq!(p.subfamily.as_deref(), Some("Regular"));
    assert_eq!(p.metrics_source, MetricsSource::Hhea);
    assert_eq!(p.line_gap_override_em, None);
    assert_eq!(p.tolerance, 0.001);
    assert_eq!(p.precision, 5);
}

#[test]
fn curves_are_flattened_and_tolerance_controls_the_count() {
    let coarse = fixture(&Options {
        tolerance: 0.05,
        ..Options::default()
    });
    let fine = fixture(&Options {
        tolerance: 0.0005,
        ..Options::default()
    });
    let count = |f: &LineFont| f.glyph('B').unwrap().segment_count();
    assert!(count(&fine) > count(&coarse));
    assert!(count(&coarse) > 3); // 3 would be a triangle with no curve
}

fn distance_to_segment(p: (f32, f32), s: &[f32; 4]) -> f32 {
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq == 0.0 {
        0.0
    } else {
        (((p.0 - s[0]) * dx + (p.1 - s[1]) * dy) / len_sq).clamp(0.0, 1.0)
    };
    ((p.0 - (s[0] + t * dx)).powi(2) + (p.1 - (s[1] + t * dy)).powi(2)).sqrt()
}

#[test]
fn curve_stays_within_tolerance() {
    let tolerance = 0.002;
    let font = fixture(&Options {
        tolerance,
        ..Options::default()
    });
    let segments: Vec<[f32; 4]> = font.segments('B').collect();
    // Exact quadratic: P0=(0,0), P1=(250,600), P2=(500,0) in font units.
    for i in 0..=1000 {
        let t = i as f32 / 1000.0;
        let x = (2.0 * (1.0 - t) * t * 250.0 + t * t * 500.0) * SCALE;
        let y = BASELINE - (2.0 * (1.0 - t) * t * 600.0) * SCALE;
        let nearest = segments
            .iter()
            .map(|s| distance_to_segment((x, y), s))
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest <= tolerance + 1e-4,
            "t={t}: {nearest} > {tolerance}"
        );
    }
}

#[test]
fn line_gap_override_changes_the_scale() {
    let font = fixture(&Options {
        line_gap_em: Some(0.0),
        ..Options::default()
    });
    assert_eq!(font.metrics.leading, 0.0);
    assert!(approx(font.metrics.scale, 1.0 / 1000.0, 1e-9));
    assert!(approx(font.metrics.baseline, 0.8, 1e-5));
    assert_eq!(font.parameters.line_gap_override_em, Some(0.0));
}

#[test]
fn alternate_metrics_sources() {
    let win = fixture(&Options {
        metrics: MetricsSource::Win,
        ..Options::default()
    });
    assert_eq!(win.metrics.ascent_units, 900.0); // usWinAscent
    assert_eq!(win.metrics.descent_units, 300.0); // usWinDescent
    assert_eq!(win.metrics.line_height, 1.0);

    let typo = fixture(&Options {
        metrics: MetricsSource::Typo,
        ..Options::default()
    });
    assert_eq!(typo.metrics.line_gap_units, 200.0);
}

#[test]
fn precision_rounds_every_float() {
    let font = fixture(&Options {
        precision: 2,
        ..Options::default()
    });
    for &v in &font.vertices {
        assert!(
            approx((v * 100.0).round() / 100.0, v, 1e-6),
            "{v} has more than 2 decimals"
        );
    }
}

#[test]
fn invalid_options_are_rejected() {
    for options in [
        Options {
            tolerance: 0.0,
            ..Options::default()
        },
        Options {
            tolerance: f32::NAN,
            ..Options::default()
        },
        Options {
            precision: 10,
            ..Options::default()
        },
        Options {
            line_gap_em: Some(f32::INFINITY),
            ..Options::default()
        },
    ] {
        let err = LineFont::from_ttf_file(common::FIXTURE, &options).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
    }
}

#[test]
fn bad_input_is_reported() {
    assert!(matches!(
        LineFont::from_ttf_bytes(b"definitely not a font", &Options::default()),
        Err(Error::Font(_))
    ));
    assert!(matches!(
        LineFont::from_ttf_file("tests/data/missing.ttf", &Options::default()),
        Err(Error::Io(_))
    ));
    let bytes = std::fs::read(common::FIXTURE).unwrap();
    let font = LineFont::from_ttf_bytes(&bytes, &Options::default()).unwrap();
    assert_eq!(font.parameters.source_font, None); // bytes carry no file name
}
