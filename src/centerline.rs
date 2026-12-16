//! Centerline ("skeleton") extraction: reduce filled strokes to single lines.
//!
//! The pipeline, per glyph:
//!
//! 1. **Rasterize** the flattened outline (non-zero winding) into a bitmap.
//! 2. **Thin** the bitmap to a one-pixel-wide skeleton (Guo-Hall thinning).
//! 3. Turn the skeleton into a **graph**: end points and junctions are nodes, the pixel chains
//!    between them are edges. Tiny blobs (dots) become a short chord instead.
//! 4. **Prune** short spurs, the stubs that corners and serifs create next to a junction.
//! 5. **Extend** open ends out to the outline (thinning stops about half a stroke short).
//! 6. **Simplify** each chain to a few straight segments (Ramer-Douglas-Peucker).

use crate::font::Centerline;

type P = (f64, f64);

/// Neighbours clockwise from north, as (dx, dy) with y pointing down.
const RING: [(isize, isize); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

/// Empty border around the glyph so every neighbour lookup stays in range.
const PAD: usize = 3;

/// Convert the directed outline `edges` (x0, y0, x1, y1 in line heights, y down) into the line
/// segments of its centerline. `simplify_tolerance` is in line heights.
pub(crate) fn skeleton_segments(
    edges: &[[f64; 4]],
    settings: &Centerline,
    simplify_tolerance: f64,
) -> Vec<[f64; 4]> {
    if edges.is_empty() {
        return Vec::new();
    }
    let res = f64::from(settings.resolution);

    // --- grid covering the glyph's bounding box, in pixels
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for e in edges {
        min_x = min_x.min(e[0]).min(e[2]);
        max_x = max_x.max(e[0]).max(e[2]);
        min_y = min_y.min(e[1]).min(e[3]);
        max_y = max_y.max(e[1]).max(e[3]);
    }
    let origin = (min_x - PAD as f64 / res, min_y - PAD as f64 / res);
    let w = ((max_x - min_x) * res).ceil() as usize + 2 * PAD + 1;
    let h = ((max_y - min_y) * res).ceil() as usize + 2 * PAD + 1;

    let px_edges: Vec<[f64; 4]> = edges
        .iter()
        .map(|e| {
            [
                (e[0] - origin.0) * res,
                (e[1] - origin.1) * res,
                (e[2] - origin.0) * res,
                (e[3] - origin.1) * res,
            ]
        })
        .collect();

    let grid = Grid {
        w,
        h,
        mask: rasterize(&px_edges, w, h),
    };
    let radius = radius_map(&grid.mask, w, h);

    // --- skeleton
    let mut skel = grid.mask.clone();
    thin(&mut skel, w, h);
    remove_staircase_corners(&mut skel, w, h);

    let mut out_px: Vec<[f64; 4]> = Vec::new(); // segments in pixel coordinates
    let blobs = take_blobs(&mut skel, &grid, &radius);
    out_px.extend(blobs);

    let (mut nodes, mut edges) = build_graph(&skel, w, h, &radius);
    prune_spurs(&mut nodes, &mut edges, f64::from(settings.prune));
    merge_degree_two(&mut nodes, &mut edges);

    // --- extend open ends, simplify, and emit
    let degree = degrees(nodes.len(), &edges);
    let epsilon = (simplify_tolerance * res).max(1.0);
    for edge in &edges {
        let mut poly = edge.polyline(&nodes);
        if poly.len() < 2 {
            continue;
        }
        if let Some(a) = edge.a {
            if degree[a] == 1 {
                poly.reverse();
                extend_tip(&mut poly, &grid, nodes[a].radius);
                poly.reverse();
            }
        }
        if let Some(b) = edge.b {
            if degree[b] == 1 {
                extend_tip(&mut poly, &grid, nodes[b].radius);
            }
        }
        let simplified = simplify(&poly, epsilon);
        for pair in simplified.windows(2) {
            out_px.push([pair[0].0, pair[0].1, pair[1].0, pair[1].1]);
        }
    }

    out_px
        .into_iter()
        .map(|s| {
            [
                origin.0 + s[0] / res,
                origin.1 + s[1] / res,
                origin.0 + s[2] / res,
                origin.1 + s[3] / res,
            ]
        })
        .collect()
}

// ------------------------------------------------------------------------- bitmap

struct Grid {
    w: usize,
    h: usize,
    mask: Vec<bool>,
}

impl Grid {
    fn at(&self, x: i64, y: i64) -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < self.w
            && (y as usize) < self.h
            && self.mask[y as usize * self.w + x as usize]
    }

    /// Is the point (in pixel coordinates; pixel `i` covers `i..i+1`) inside the glyph?
    fn inside(&self, p: P) -> bool {
        self.at(p.0.floor() as i64, p.1.floor() as i64)
    }
}

/// Fill the polygon edges with the non-zero winding rule, sampling pixel centres.
fn rasterize(edges: &[[f64; 4]], w: usize, h: usize) -> Vec<bool> {
    let mut mask = vec![false; w * h];
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for iy in 0..h {
        let yc = iy as f64 + 0.5;
        crossings.clear();
        for e in edges {
            let dir = if e[1] <= yc && yc < e[3] {
                1
            } else if e[3] <= yc && yc < e[1] {
                -1
            } else {
                continue;
            };
            let t = (yc - e[1]) / (e[3] - e[1]);
            crossings.push((e[0] + t * (e[2] - e[0]), dir));
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut winding = 0;
        let mut start = 0.0;
        for &(x, dir) in &crossings {
            let before = winding;
            winding += dir;
            if before == 0 && winding != 0 {
                start = x;
            } else if before != 0 && winding == 0 {
                let from = (start - 0.5).ceil().max(0.0) as usize;
                let to = ((x - 0.5).ceil().max(0.0) as usize).min(w);
                for ix in from..to {
                    mask[iy * w + ix] = true;
                }
            }
        }
    }
    mask
}

/// Approximate distance in pixels from each pixel centre to the glyph boundary (a 3-4 chamfer
/// distance transform). On a skeleton this is the local half stroke width.
fn radius_map(mask: &[bool], w: usize, h: usize) -> Vec<f32> {
    let big = u32::MAX / 4;
    let mut d: Vec<u32> = mask.iter().map(|&m| if m { big } else { 0 }).collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if d[i] == 0 {
                continue;
            }
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + 3);
            }
            if y > 0 {
                v = v.min(d[i - w] + 3);
                if x > 0 {
                    v = v.min(d[i - w - 1] + 4);
                }
                if x + 1 < w {
                    v = v.min(d[i - w + 1] + 4);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if d[i] == 0 {
                continue;
            }
            let mut v = d[i];
            if x + 1 < w {
                v = v.min(d[i + 1] + 3);
            }
            if y + 1 < h {
                v = v.min(d[i + w] + 3);
                if x + 1 < w {
                    v = v.min(d[i + w + 1] + 4);
                }
                if x > 0 {
                    v = v.min(d[i + w - 1] + 4);
                }
            }
            d[i] = v;
        }
    }
    d.iter().map(|&v| (v as f32 / 3.0 - 0.5).max(0.5)).collect()
}

// ------------------------------------------------------------------------ skeleton

fn offset(i: usize, w: usize, (dx, dy): (isize, isize)) -> usize {
    (i as isize + dy * w as isize + dx) as usize
}

fn ring(skel: &[bool], w: usize, i: usize) -> [bool; 8] {
    let mut r = [false; 8];
    for (k, d) in RING.iter().enumerate() {
        r[k] = skel[offset(i, w, *d)];
    }
    r
}

/// Guo-Hall thinning: repeatedly peel boundary pixels until a one-pixel skeleton remains.
fn thin(skel: &mut [bool], w: usize, h: usize) {
    let b = |v: bool| i32::from(v);
    loop {
        let mut changed = false;
        for pass in 0..2 {
            let mut delete = Vec::new();
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    if !skel[i] {
                        continue;
                    }
                    let r = ring(skel, w, i);
                    let (p2, p3, p4, p5, p6, p7, p8, p9) =
                        (r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]);
                    let c = b(!p2 && (p3 || p4))
                        + b(!p4 && (p5 || p6))
                        + b(!p6 && (p7 || p8))
                        + b(!p8 && (p9 || p2));
                    let n1 = b(p9 || p2) + b(p3 || p4) + b(p5 || p6) + b(p7 || p8);
                    let n2 = b(p2 || p3) + b(p4 || p5) + b(p6 || p7) + b(p8 || p9);
                    let n = n1.min(n2);
                    let m = if pass == 0 {
                        (p6 || p7 || !p9) && p8
                    } else {
                        (p2 || p3 || !p5) && p4
                    };
                    if c == 1 && (2..=3).contains(&n) && !m {
                        delete.push(i);
                    }
                }
            }
            changed |= !delete.is_empty();
            for i in delete {
                skel[i] = false;
            }
        }
        if !changed {
            break;
        }
    }
}

/// Thinning can leave an L-shaped corner pixel next to its diagonal: `N, NE, E` all set. The
/// corner pixel is redundant (the diagonal already connects its neighbours), so drop it.
fn remove_staircase_corners(skel: &mut [bool], w: usize, h: usize) {
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if !skel[i] {
                continue;
            }
            let r = ring(skel, w, i);
            if r.iter().filter(|&&v| v).count() != 3 {
                continue;
            }
            if (0..4).any(|k| r[2 * k] && r[2 * k + 1] && r[(2 * k + 2) % 8]) {
                skel[i] = false;
            }
        }
    }
}

fn centre(i: usize, w: usize) -> P {
    ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5)
}

/// Length of the glyph along a direction through `from`, marching both ways. Returns the two
/// end points.
fn chord(grid: &Grid, from: P, dir: P) -> (P, P) {
    let march = |sign: f64| {
        let mut last = from;
        for step in 1..8192 {
            let t = sign * step as f64 * 0.25;
            let p = (from.0 + dir.0 * t, from.1 + dir.1 * t);
            if !grid.inside(p) {
                break;
            }
            last = p;
        }
        last
    };
    (march(-1.0), march(1.0))
}

fn distance(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Remove skeleton components that are shorter than the stroke is wide (dots and blobs: a
/// period, the dot of an `i`) and return a chord through each, along its longer axis.
fn take_blobs(skel: &mut [bool], grid: &Grid, radius: &[f32]) -> Vec<[f64; 4]> {
    let w = grid.w;
    let mut seen = vec![false; skel.len()];
    let mut chords = Vec::new();
    for start in 0..skel.len() {
        if !skel[start] || seen[start] {
            continue;
        }
        let mut pixels = vec![start];
        seen[start] = true;
        let mut k = 0;
        while k < pixels.len() {
            let i = pixels[k];
            k += 1;
            for d in RING {
                let n = offset(i, w, d);
                if skel[n] && !seen[n] {
                    seen[n] = true;
                    pixels.push(n);
                }
            }
        }

        let max_radius = pixels.iter().map(|&i| radius[i]).fold(0.0f32, f32::max);
        if pixels.len() as f32 > (2.0 * max_radius).max(1.0) {
            continue; // a real stroke
        }

        let n = pixels.len() as f64;
        let c = pixels
            .iter()
            .map(|&i| centre(i, w))
            .fold((0.0, 0.0), |acc, p| (acc.0 + p.0 / n, acc.1 + p.1 / n));
        let horizontal = chord(grid, c, (1.0, 0.0));
        let vertical = chord(grid, c, (0.0, 1.0));
        let (a, b) = if distance(horizontal.0, horizontal.1) >= distance(vertical.0, vertical.1) {
            horizontal
        } else {
            vertical
        };
        if distance(a, b) >= 1.0 {
            chords.push([a.0, a.1, b.0, b.1]);
        }
        for i in pixels {
            skel[i] = false;
        }
    }
    chords
}

// --------------------------------------------------------------------------- graph

struct Node {
    pos: P,
    radius: f64,
}

/// A chain of skeleton pixels between two nodes (`None` at an end that touches no node; both
/// `None` is a closed loop). `pts` excludes the node positions.
struct Edge {
    a: Option<usize>,
    b: Option<usize>,
    pts: Vec<P>,
}

impl Edge {
    fn polyline(&self, nodes: &[Node]) -> Vec<P> {
        let mut poly = Vec::with_capacity(self.pts.len() + 2);
        if let Some(a) = self.a {
            poly.push(nodes[a].pos);
        }
        poly.extend_from_slice(&self.pts);
        if let Some(b) = self.b {
            poly.push(nodes[b].pos);
        }
        if self.a.is_none() && self.b.is_none() {
            if let Some(&first) = poly.first() {
                poly.push(first); // close the loop
            }
        }
        poly
    }

    fn length(&self, nodes: &[Node]) -> f64 {
        self.polyline(nodes)
            .windows(2)
            .map(|p| distance(p[0], p[1]))
            .sum()
    }

    fn reversed(mut self) -> Edge {
        std::mem::swap(&mut self.a, &mut self.b);
        self.pts.reverse();
        self
    }
}

fn transitions(r: &[bool; 8]) -> usize {
    (0..8).filter(|&k| !r[k] && r[(k + 1) % 8]).count()
}

fn build_graph(skel: &[bool], w: usize, h: usize, radius: &[f32]) -> (Vec<Node>, Vec<Edge>) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut node_pixels: Vec<Vec<usize>> = Vec::new();
    let mut node_of: Vec<i32> = vec![-1; skel.len()];

    // Classify pixels by how many separate groups of neighbours they have.
    let mut junction = vec![false; skel.len()];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if !skel[i] {
                continue;
            }
            let r = ring(skel, w, i);
            let count = r.iter().filter(|&&v| v).count();
            let t = transitions(&r);
            if count == 0 || t == 1 {
                node_of[i] = nodes.len() as i32;
                node_pixels.push(vec![i]);
                nodes.push(Node {
                    pos: centre(i, w),
                    radius: f64::from(radius[i]),
                });
            } else if t >= 3 || (t == 0 && count == 8) {
                junction[i] = true;
            }
        }
    }

    // Adjacent junction pixels form one node.
    for start in 0..skel.len() {
        if !junction[start] || node_of[start] >= 0 {
            continue;
        }
        let id = nodes.len() as i32;
        let mut pixels = vec![start];
        node_of[start] = id;
        let mut k = 0;
        while k < pixels.len() {
            let i = pixels[k];
            k += 1;
            for d in RING {
                let n = offset(i, w, d);
                if junction[n] && node_of[n] < 0 {
                    node_of[n] = id;
                    pixels.push(n);
                }
            }
        }
        let n = pixels.len() as f64;
        let pos = pixels
            .iter()
            .map(|&i| centre(i, w))
            .fold((0.0, 0.0), |acc, p| (acc.0 + p.0 / n, acc.1 + p.1 / n));
        let max_radius = pixels.iter().map(|&i| radius[i]).fold(0.0f32, f32::max);
        nodes.push(Node {
            pos,
            radius: f64::from(max_radius),
        });
        node_pixels.push(pixels);
    }

    // Walk the pixel chains between nodes.
    let mut visited = vec![false; skel.len()];
    let mut edges: Vec<Edge> = Vec::new();
    let node_count = nodes.len();
    for n in 0..node_count {
        for &q in &node_pixels[n].clone() {
            for d in RING {
                let s = offset(q, w, d);
                if !skel[s] {
                    continue;
                }
                if node_of[s] >= 0 {
                    let m = node_of[s] as usize;
                    if m != n && n < m {
                        edges.push(Edge {
                            a: Some(n),
                            b: Some(m),
                            pts: Vec::new(),
                        });
                    }
                    continue;
                }
                if visited[s] {
                    continue;
                }

                visited[s] = true;
                let mut pts = vec![centre(s, w)];
                let (mut prev, mut cur) = (q, s);
                let end = loop {
                    // Prefer finishing at a node, then edge-neighbours, then diagonals.
                    let mut best: Option<(usize, u8)> = None;
                    for (k, d) in RING.iter().enumerate() {
                        let nb = offset(cur, w, *d);
                        if nb == prev || !skel[nb] {
                            continue;
                        }
                        let rank = if node_of[nb] >= 0 {
                            if node_of[nb] as usize == n && pts.len() == 1 {
                                continue; // just our own cluster next door
                            }
                            0
                        } else if visited[nb] {
                            continue;
                        } else if k % 2 == 0 {
                            1
                        } else {
                            2
                        };
                        if best.map_or(true, |(_, r)| rank < r) {
                            best = Some((nb, rank));
                        }
                    }
                    match best {
                        None => break None,
                        Some((nb, 0)) => break Some(node_of[nb] as usize),
                        Some((nb, _)) => {
                            visited[nb] = true;
                            pts.push(centre(nb, w));
                            prev = cur;
                            cur = nb;
                        }
                    }
                };

                match end {
                    Some(m) => edges.push(Edge {
                        a: Some(n),
                        b: Some(m),
                        pts,
                    }),
                    None => {
                        // A chain that just stops: its last pixel becomes an end point.
                        let tip = pts.pop().expect("chain has at least one pixel");
                        let id = nodes.len();
                        nodes.push(Node {
                            pos: tip,
                            radius: f64::from(radius[cur]),
                        });
                        edges.push(Edge {
                            a: Some(n),
                            b: Some(id),
                            pts,
                        });
                    }
                }
            }
        }
    }

    // Whatever is left has no node on it: closed loops such as the ring of an `o`.
    for start in 0..skel.len() {
        if !skel[start] || visited[start] || node_of[start] >= 0 {
            continue;
        }
        visited[start] = true;
        let mut pts = vec![centre(start, w)];
        let mut cur = start;
        loop {
            let mut best: Option<(usize, u8)> = None;
            for (k, d) in RING.iter().enumerate() {
                let nb = offset(cur, w, *d);
                if !skel[nb] || visited[nb] || node_of[nb] >= 0 {
                    continue;
                }
                let rank = if k % 2 == 0 { 1 } else { 2 };
                if best.map_or(true, |(_, r)| rank < r) {
                    best = Some((nb, rank));
                }
            }
            let Some((nb, _)) = best else { break };
            visited[nb] = true;
            pts.push(centre(nb, w));
            cur = nb;
        }
        edges.push(Edge {
            a: None,
            b: None,
            pts,
        });
    }

    (nodes, edges)
}

fn degrees(node_count: usize, edges: &[Edge]) -> Vec<usize> {
    let mut degree = vec![0; node_count];
    for e in edges {
        for end in [e.a, e.b].into_iter().flatten() {
            degree[end] += 1;
        }
    }
    degree
}

/// Remove branches that run from an end point into a junction and are shorter than
/// `prune` times the junction's half stroke width. Shortest first, until none are left.
fn prune_spurs(nodes: &mut [Node], edges: &mut Vec<Edge>, prune: f64) {
    if prune <= 0.0 {
        return;
    }
    loop {
        let degree = degrees(nodes.len(), edges);
        let mut shortest: Option<(usize, f64)> = None;
        for (i, e) in edges.iter().enumerate() {
            let (Some(a), Some(b)) = (e.a, e.b) else {
                continue;
            };
            let junction = if degree[a] == 1 && degree[b] >= 3 {
                b
            } else if degree[b] == 1 && degree[a] >= 3 {
                a
            } else {
                continue;
            };
            let length = e.length(nodes);
            if length < prune * nodes[junction].radius && shortest.map_or(true, |(_, l)| length < l)
            {
                shortest = Some((i, length));
            }
        }
        match shortest {
            Some((i, _)) => {
                edges.remove(i);
            }
            None => break,
        }
    }
}

/// A node with exactly two edges is not a junction (any more): join its edges into one chain.
fn merge_degree_two(nodes: &mut [Node], edges: &mut Vec<Edge>) {
    loop {
        let degree = degrees(nodes.len(), edges);
        let Some(n) = (0..nodes.len()).find(|&n| degree[n] == 2) else {
            return;
        };
        let touching: Vec<usize> = (0..edges.len())
            .filter(|&i| edges[i].a == Some(n) || edges[i].b == Some(n))
            .collect();

        if touching.len() == 1 {
            // One edge leaves and re-enters this node: it is just a closed loop.
            let e = &mut edges[touching[0]];
            let mut pts = vec![nodes[n].pos];
            pts.append(&mut e.pts);
            e.pts = pts;
            e.a = None;
            e.b = None;
        } else {
            let second = edges.remove(touching[1]);
            let first = edges.remove(touching[0]);
            let first = if first.b == Some(n) {
                first
            } else {
                first.reversed()
            };
            let second = if second.a == Some(n) {
                second
            } else {
                second.reversed()
            };
            let mut pts = first.pts;
            pts.push(nodes[n].pos);
            pts.extend(second.pts);
            edges.push(Edge {
                a: first.a,
                b: second.b,
                pts,
            });
        }
    }
}

// ----------------------------------------------------------------------- geometry

/// Push the tip of `poly` (its last point) forward along its direction until it reaches the
/// glyph boundary. Thinning stops about half a stroke short of the true end.
fn extend_tip(poly: &mut Vec<P>, grid: &Grid, radius: f64) {
    let Some(&tip) = poly.last() else { return };
    let reach = (1.5 * radius).max(3.0);
    let back = poly
        .iter()
        .rev()
        .find(|&&p| distance(p, tip) >= reach)
        .copied()
        .unwrap_or(poly[0]);
    let length = distance(tip, back);
    if length < 1e-6 {
        return;
    }
    let dir = ((tip.0 - back.0) / length, (tip.1 - back.1) / length);

    let limit = 4.0 * radius + 4.0;
    let mut last = tip;
    let mut t = 0.0;
    while t < limit {
        t += 0.25;
        let p = (tip.0 + dir.0 * t, tip.1 + dir.1 * t);
        if !grid.inside(p) {
            break;
        }
        last = p;
    }
    if last != tip {
        poly.push(last);
    }
}

/// Ramer-Douglas-Peucker: drop points that lie within `epsilon` of the line through their
/// neighbours. The first and last points are always kept.
fn simplify(points: &[P], epsilon: f64) -> Vec<P> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0, points.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        let (a, b) = (points[lo], points[hi]);
        let mut worst = (0.0, lo);
        for (i, &p) in points.iter().enumerate().take(hi).skip(lo + 1) {
            let d = distance_to_segment(p, a, b);
            if d > worst.0 {
                worst = (d, i);
            }
        }
        if worst.0 > epsilon {
            keep[worst.1] = true;
            stack.push((lo, worst.1));
            stack.push((worst.1, hi));
        }
    }
    points
        .iter()
        .zip(&keep)
        .filter(|&(_, &k)| k)
        .map(|(&p, _)| p)
        .collect()
}

fn distance_to_segment(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len_sq = dx * dx + dy * dy;
    if len_sq == 0.0 {
        return distance(p, a);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    distance(p, (a.0 + t * dx, a.1 + t * dy))
}
