// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// AWE (T244/R1): new file, added by AWE to the vendored acadrust 0.6.8.

//! Planar sheet bodies: the ACIS B-rep of a 2-D `REGION`.
//!
//! A region is a *sheet* body, not a solid: one lump, one shell and a single
//! double-sided face lying on a `plane-surface`. The face has one outer loop
//! and any number of hole loops; every edge is used by exactly one coedge, so
//! coedges carry no partner. Edges are straight lines or elliptic/circular
//! arcs, all in the face's plane.
//!
//! Topology follows the public SAT format: `body → lump → shell → face →
//! loop → coedge → edge → vertex → point`, with the face written as
//! `forward double out` (the form a modeler writes for a 2-D region). Loops
//! are oriented so the face lies on their left as seen from the plane normal:
//! the outer loop runs counter-clockwise, holes clockwise.
//!
//! ```rust
//! use acadrust::entities::acis::sheet::{build_planar_sheet, planar_sheet_area, SheetEdge};
//!
//! let p = |x: f64, y: f64| [x, y, 0.0];
//! let square = vec![
//!     SheetEdge::Line { start: p(0.0, 0.0), end: p(4.0, 0.0) },
//!     SheetEdge::Line { start: p(4.0, 0.0), end: p(4.0, 3.0) },
//!     SheetEdge::Line { start: p(4.0, 3.0), end: p(0.0, 3.0) },
//!     SheetEdge::Line { start: p(0.0, 3.0), end: p(0.0, 0.0) },
//! ];
//! let sat = build_planar_sheet([0.0, 0.0, 1.0], &[square]).unwrap();
//! assert_eq!(sat.faces().len(), 1);
//! assert_eq!(sat.edges().len(), 4);
//! assert!((planar_sheet_area(&sat).unwrap() - 12.0).abs() < 1e-9);
//! ```

use std::f64::consts::TAU;

use super::{
    SatCoedge, SatDocument, SatEdge, SatEllipseCurve, SatLoop, SatPlaneSurface, SatPoint,
    SatPointer, SatToken, SatVertex, Sense, Sidedness,
};

/// One boundary edge of a planar sheet loop, in the direction the loop runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetEdge {
    /// Straight segment from `start` to `end`.
    Line {
        /// Start point.
        start: [f64; 3],
        /// End point.
        end: [f64; 3],
    },
    /// Elliptic (or circular, `ratio = 1`) arc
    /// `p(t) = center + major·cos t + ratio·(normal × major)·sin t`,
    /// run from `start_param` to `end_param` (`start_param < end_param ≤
    /// start_param + 2π`; the full turn is a closed edge). The arc turns
    /// counter-clockwise about `normal`, so `normal` is the sheet normal for a
    /// counter-clockwise arc and its opposite for a clockwise one.
    Arc {
        /// Centre.
        center: [f64; 3],
        /// Axis the arc turns about (unit or not; only its direction counts).
        normal: [f64; 3],
        /// Major semi-axis vector (perpendicular to `normal`).
        major_axis: [f64; 3],
        /// Minor-to-major axis ratio, in `(0, 1]`.
        ratio: f64,
        /// Parameter where the arc starts.
        start_param: f64,
        /// Parameter where the arc ends.
        end_param: f64,
    },
}

impl SheetEdge {
    /// Point where the edge starts.
    pub fn start_point(&self) -> [f64; 3] {
        match *self {
            SheetEdge::Line { start, .. } => start,
            SheetEdge::Arc { start_param, .. } => self.arc_point(start_param),
        }
    }

    /// Point where the edge ends.
    pub fn end_point(&self) -> [f64; 3] {
        match *self {
            SheetEdge::Line { end, .. } => end,
            SheetEdge::Arc { end_param, .. } => self.arc_point(end_param),
        }
    }

    /// The same edge run the other way.
    pub fn reversed(&self) -> SheetEdge {
        match *self {
            SheetEdge::Line { start, end } => SheetEdge::Line {
                start: end,
                end: start,
            },
            // With the normal flipped, `normal × major` flips too, so
            // p'(s) = p(-s): the reversed run is s ∈ [-end, -start].
            SheetEdge::Arc {
                center,
                normal,
                major_axis,
                ratio,
                start_param,
                end_param,
            } => SheetEdge::Arc {
                center,
                normal: scale(normal, -1.0),
                major_axis,
                ratio,
                start_param: -end_param,
                end_param: -start_param,
            },
        }
    }

    fn arc_point(&self, t: f64) -> [f64; 3] {
        match *self {
            SheetEdge::Arc {
                center,
                normal,
                major_axis,
                ratio,
                ..
            } => {
                let minor = scale(
                    cross(unit(normal).unwrap_or([0.0, 0.0, 1.0]), major_axis),
                    ratio,
                );
                add(
                    center,
                    add(scale(major_axis, t.cos()), scale(minor, t.sin())),
                )
            }
            SheetEdge::Line { start, .. } => start,
        }
    }

    fn is_closed(&self) -> bool {
        match *self {
            SheetEdge::Line { .. } => false,
            SheetEdge::Arc {
                start_param,
                end_param,
                ..
            } => (end_param - start_param - TAU).abs() <= 1e-9,
        }
    }
}

// ── small vector helpers ─────────────────────────────────────────────────────

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = norm(a);
    (l.is_finite() && l > 1e-12).then(|| scale(a, 1.0 / l))
}
fn finite(a: [f64; 3]) -> bool {
    a.iter().all(|c| c.is_finite())
}

/// In-plane axes `(u, v)` for a unit normal `n`: `u` is world X projected onto
/// the plane when that is well defined (so a +Z sheet gets `u = +X`), else
/// world Y; `v = n × u`.
fn plane_axes(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let pick = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(sub(pick, scale(n, dot(pick, n)))).unwrap_or([1.0, 0.0, 0.0]);
    (u, cross(n, u))
}

/// Twice the signed area swept by a curve piece, measured in the `(u, v)`
/// plane coordinates: `∫ (x dy − y dx)`.
fn edge_area2(e: &SheetEdge, u: [f64; 3], v: [f64; 3]) -> f64 {
    let p2 = |p: [f64; 3]| [dot(p, u), dot(p, v)];
    let cr = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    match *e {
        SheetEdge::Line { start, end } => cr(p2(start), p2(end)),
        SheetEdge::Arc {
            center,
            normal,
            major_axis,
            ratio,
            start_param,
            end_param,
        } => ellipse_area2(
            center,
            normal,
            major_axis,
            ratio,
            start_param,
            end_param,
            u,
            v,
        ),
    }
}

/// `∫ (x dy − y dx)` over `p(t) = c + a cos t + b sin t`, `t ∈ [t0, t1]`:
/// `cross(c, p(t1) − p(t0)) + cross(a, b)·(t1 − t0)`.
#[allow(clippy::too_many_arguments)]
fn ellipse_area2(
    center: [f64; 3],
    normal: [f64; 3],
    major: [f64; 3],
    ratio: f64,
    t0: f64,
    t1: f64,
    u: [f64; 3],
    v: [f64; 3],
) -> f64 {
    let p2 = |p: [f64; 3]| [dot(p, u), dot(p, v)];
    let cr = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let n = unit(normal).unwrap_or([0.0, 0.0, 1.0]);
    let a = p2(major);
    let b = p2(scale(cross(n, major), ratio));
    let c = p2(center);
    let at = |t: f64| {
        [
            c[0] + a[0] * t.cos() + b[0] * t.sin(),
            c[1] + a[1] * t.cos() + b[1] * t.sin(),
        ]
    };
    let (q0, q1) = (at(t0), at(t1));
    cr(c, [q1[0] - q0[0], q1[1] - q0[1]]) + cr(a, b) * (t1 - t0)
}

fn loop_area2(edges: &[SheetEdge], u: [f64; 3], v: [f64; 3]) -> f64 {
    edges.iter().map(|e| edge_area2(e, u, v)).sum()
}

/// Build the ACIS sheet body of a planar region.
///
/// * `normal` — the region's plane normal (the face normal; need not be unit).
/// * `loops` — closed boundary loops, each an ordered chain of edges where
///   every edge ends where the next one starts (the last ends at the first's
///   start). A loop may be a single closed arc (a full circle or ellipse).
///   The loop enclosing the largest area is the outer boundary; all others
///   are holes and must lie inside it without crossing it or each other
///   (the caller's responsibility — this function does not test
///   containment). Loops may be given in either direction: the outer loop
///   is turned counter-clockwise and holes clockwise about `normal`.
///
/// Returns `None`, leaving nothing half-built, when the input is not a valid
/// planar region: no loop, an empty loop, a non-finite or off-plane point, an
/// arc whose axis is not the plane normal, a degenerate edge (zero length,
/// zero radius, `ratio` outside `(0, 1]`, empty or over-full parameter
/// range), a gap between consecutive edges, a zero-area loop, or a body that
/// fails [`SatDocument::validate`].
///
/// Coordinates are written as given (no placement transform), so the body
/// sits at its world position.
pub fn build_planar_sheet(normal: [f64; 3], loops: &[Vec<SheetEdge>]) -> Option<SatDocument> {
    let n = unit(normal)?;
    if loops.is_empty() || loops.iter().any(|l| l.is_empty()) || !finite(n) {
        return None;
    }
    let (u, v) = plane_axes(n);

    // Size of the region, for tolerances.
    let mut extent = 0.0f64;
    for e in loops.iter().flatten() {
        for p in [e.start_point(), e.end_point()] {
            if !finite(p) {
                return None;
            }
            extent = extent.max(p.iter().fold(0.0f64, |m, c| m.max(c.abs())));
        }
    }
    // ACIS's default resabs is 1e-6; very large coordinates get a relative slack.
    let tol = 1e-6f64.max(extent * 1e-10);
    let origin = loops[0][0].start_point();
    let off_plane = |p: [f64; 3]| dot(sub(p, origin), n).abs() > tol;

    // Per-edge checks.
    for e in loops.iter().flatten() {
        match *e {
            SheetEdge::Line { start, end } => {
                if norm(sub(end, start)) <= tol || off_plane(start) || off_plane(end) {
                    return None;
                }
            }
            SheetEdge::Arc {
                center,
                normal: an,
                major_axis,
                ratio,
                start_param,
                end_param,
            } => {
                let an = unit(an)?;
                let r = norm(major_axis);
                let span = end_param - start_param;
                if !finite(center)
                    || !finite(major_axis)
                    || !(start_param.is_finite() && end_param.is_finite())
                    || (dot(an, n).abs() - 1.0).abs() > 1e-9
                    || r <= tol
                    || dot(major_axis, an).abs() > 1e-9 * r
                    || !(ratio > 0.0 && ratio <= 1.0 + 1e-12)
                    || r * ratio <= tol
                    || !(span > 0.0 && span <= TAU + 1e-9)
                    || off_plane(center)
                {
                    return None;
                }
                // A closed arc must stand alone in its loop.
                if e.is_closed() && loops.iter().any(|l| l.len() > 1 && l.contains(e)) {
                    return None;
                }
            }
        }
    }

    // Connectivity, then orientation: outer loop CCW, holes CW about `n`.
    for l in loops {
        for i in 0..l.len() {
            let gap = norm(sub(l[i].end_point(), l[(i + 1) % l.len()].start_point()));
            if gap > tol {
                return None;
            }
        }
    }
    let areas: Vec<f64> = loops.iter().map(|l| loop_area2(l, u, v)).collect();
    if areas.iter().any(|a| !a.is_finite() || a.abs() <= tol * tol) {
        return None;
    }
    let outer = (0..loops.len()).max_by(|&a, &b| areas[a].abs().total_cmp(&areas[b].abs()))?;
    let mut order = vec![outer];
    order.extend((0..loops.len()).filter(|&i| i != outer));
    let oriented: Vec<Vec<SheetEdge>> = order
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let want_ccw = k == 0;
            if (areas[i] > 0.0) == want_ccw {
                loops[i].iter().map(normalized).collect()
            } else {
                loops[i]
                    .iter()
                    .rev()
                    .map(|e| normalized(&e.reversed()))
                    .collect()
            }
        })
        .collect();

    let mut sat = SatDocument::new_body();
    let body_idx = SatPointer::new(0);
    let p = SatPointer::new;

    // Vertices: one per loop corner (the start of each edge); a lone closed
    // arc has a single vertex used at both ends.
    let mut loop_vertices: Vec<Vec<i32>> = Vec::with_capacity(oriented.len());
    for l in &oriented {
        let mut vs = Vec::with_capacity(l.len());
        for e in l {
            let [x, y, z] = e.start_point();
            let pt = sat.add_point(x, y, z);
            vs.push(sat.add_vertex(SatPointer::NULL, p(pt)));
        }
        loop_vertices.push(vs);
    }

    // Curves + edges, each edge running the loop's way (sense forward).
    let mut loop_edges: Vec<Vec<i32>> = Vec::with_capacity(oriented.len());
    for (li, l) in oriented.iter().enumerate() {
        let vs = &loop_vertices[li];
        let mut es = Vec::with_capacity(l.len());
        for (i, e) in l.iter().enumerate() {
            let (v0, v1) = (vs[i], vs[(i + 1) % vs.len()]);
            let idx = match *e {
                SheetEdge::Line { .. } => {
                    // Root at the start vertex, unit direction, so the curve
                    // passes exactly through both vertex points.
                    let sp = sat_point(&sat, v0);
                    let ep = sat_point(&sat, v1);
                    let d = sub(ep, sp);
                    let len = norm(d);
                    let crv = sat.add_straight_curve(sp, scale(d, 1.0 / len));
                    bound_curve(&mut sat, crv, 0.0, len);
                    sat.add_edge(
                        p(v0),
                        0.0,
                        p(v1),
                        len,
                        SatPointer::NULL,
                        p(crv),
                        Sense::Forward,
                    )
                }
                SheetEdge::Arc {
                    center,
                    normal: an,
                    major_axis,
                    ratio,
                    start_param,
                    end_param,
                } => {
                    let an = unit(an)?;
                    let crv = sat.add_ellipse_curve(center, an, major_axis, ratio);
                    sat.add_edge(
                        p(v0),
                        start_param,
                        p(v1),
                        end_param,
                        SatPointer::NULL,
                        p(crv),
                        Sense::Forward,
                    )
                }
            };
            es.push(idx);
        }
        loop_edges.push(es);
    }

    // The supporting plane: root at the outer loop's first corner.
    let surf = sat.add_plane_surface(origin_on_plane(&oriented[0], n), n, u);

    // Contiguous layout: coedges, loops, face, shell, lump.
    let co_base = sat.records.len() as i32;
    let total: usize = oriented.iter().map(Vec::len).sum();
    let loop_base = co_base + total as i32;
    let face_idx = loop_base + oriented.len() as i32;
    let shell_idx = face_idx + 1;
    let lump_idx = shell_idx + 1;

    let mut first_co = Vec::with_capacity(oriented.len());
    let mut cursor = co_base;
    for (li, es) in loop_edges.iter().enumerate() {
        let k = es.len() as i32;
        let start = cursor;
        first_co.push(start);
        for (i, &edge) in es.iter().enumerate() {
            let i = i as i32;
            sat.add_coedge(
                p(start + (i + 1) % k),
                p(start + (i + k - 1) % k),
                SatPointer::NULL, // sheet edge: no partner coedge
                p(edge),
                Sense::Forward,
                p(loop_base + li as i32),
            );
            cursor += 1;
        }
    }
    for (li, &co) in first_co.iter().enumerate() {
        let next = if li + 1 < first_co.len() {
            p(loop_base + li as i32 + 1)
        } else {
            SatPointer::NULL
        };
        sat.add_loop(next, p(co), p(face_idx));
    }
    let face = sat.add_face(
        SatPointer::NULL,
        p(loop_base),
        p(shell_idx),
        p(surf),
        Sense::Forward,
        Sidedness::Double,
    );
    // A double-sided face also records its containment: `out` = a free
    // sheet (not embedded in a solid).
    if let Some(rec) = sat.record_mut(face as usize) {
        rec.tokens.push(SatToken::Enum("out".to_string()));
    }
    sat.add_shell(p(face_idx), p(lump_idx));
    sat.add_lump(p(shell_idx), body_idx);
    if let Some(body) = sat.record_mut(0) {
        body.tokens[1] = SatToken::Pointer(p(lump_idx));
    }
    sat.complete_brep_links();

    sat.validate().is_empty().then_some(sat)
}

/// An arc with its unit normal free of negative zeros and its parameter range
/// shifted by whole turns so it starts in `[0, 2π)` (the same points: the
/// ellipse is 2π-periodic). A full turn thus becomes `0..2π` and starts
/// exactly at `center + major_axis`.
fn normalized(e: &SheetEdge) -> SheetEdge {
    match *e {
        SheetEdge::Line { .. } => *e,
        SheetEdge::Arc {
            center,
            normal,
            major_axis,
            ratio,
            start_param,
            end_param,
        } => {
            let k = (start_param / TAU).floor() * TAU;
            let (mut t0, mut t1) = (start_param - k, end_param - k);
            if t0 >= TAU || t0.abs() < 1e-15 {
                t0 = 0.0;
                t1 = end_param - start_param;
            }
            let n = unit(normal).unwrap_or(normal);
            SheetEdge::Arc {
                center,
                normal: [n[0] + 0.0, n[1] + 0.0, n[2] + 0.0],
                major_axis,
                ratio: ratio.min(1.0),
                start_param: t0,
                end_param: t1,
            }
        }
    }
}

fn sat_point(sat: &SatDocument, vertex: i32) -> [f64; 3] {
    let pt = sat
        .record(vertex as usize)
        .and_then(SatVertex::from_record)
        .map(|v| v.point())
        .and_then(|ptr| sat.resolve(ptr))
        .and_then(SatPoint::from_record)
        .map(|p| p.position())
        .unwrap_or((0.0, 0.0, 0.0));
    [pt.0, pt.1, pt.2]
}

/// Replace a curve's unbounded `I I` range with the bounded `F lo F hi`.
fn bound_curve(sat: &mut SatDocument, curve: i32, lo: f64, hi: f64) {
    if let Some(rec) = sat.record_mut(curve as usize) {
        let n = rec.tokens.len();
        if n >= 2
            && rec.tokens[n - 2..]
                .iter()
                .all(|t| t.as_ident() == Some("I"))
        {
            rec.tokens.truncate(n - 2);
            rec.tokens.extend([
                SatToken::False,
                SatToken::Float(lo),
                SatToken::False,
                SatToken::Float(hi),
            ]);
        }
    }
}

fn origin_on_plane(outer: &[SheetEdge], n: [f64; 3]) -> [f64; 3] {
    // Centre of the outer loop's corner box, projected back onto the plane.
    let first = outer[0].start_point();
    let mut lo = first;
    let mut hi = first;
    for e in outer {
        let q = e.start_point();
        for k in 0..3 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let c = scale(add(lo, hi), 0.5);
    sub(c, scale(n, dot(sub(c, first), n)))
}

/// Area of a planar sheet body: the sum over its `plane-surface` faces of the
/// outer loop's area minus its holes', from the exact edge geometry (straight
/// and elliptic edges). `None` when a face is not planar, an edge uses a curve
/// other than `straight-curve`/`ellipse-curve`, or the topology is broken.
///
/// Works on bodies read back from SAT or SAB (ACIS's convention that a face
/// lies to the left of its coedges, seen from the face normal, gives holes a
/// negative share).
pub fn planar_sheet_area(doc: &SatDocument) -> Option<f64> {
    let mut total = 0.0;
    let mut any = false;
    for face in doc.faces() {
        let surf = doc
            .resolve(face.surface())
            .and_then(SatPlaneSurface::from_record)?;
        let (nx, ny, nz) = surf.normal();
        let mut n = unit([nx, ny, nz])?;
        if face.sense() == Sense::Reversed {
            n = scale(n, -1.0);
        }
        let (u, v) = plane_axes(n);
        let mut lp = face.first_loop();
        let mut guard = 0usize;
        while !lp.is_null() {
            let l = doc.resolve(lp).and_then(SatLoop::from_record)?;
            total += loop_area2_sat(doc, &l, u, v)? / 2.0;
            any = true;
            lp = l.next_loop();
            guard += 1;
            if guard > doc.records.len() {
                return None;
            }
        }
    }
    any.then_some(total)
}

fn loop_area2_sat(doc: &SatDocument, l: &SatLoop<'_>, u: [f64; 3], v: [f64; 3]) -> Option<f64> {
    let first = l.first_coedge();
    let mut co = first;
    let mut sum = 0.0;
    let mut guard = 0usize;
    loop {
        let c = doc.resolve(co).and_then(SatCoedge::from_record)?;
        let e = doc.resolve(c.edge()).and_then(SatEdge::from_record)?;
        let crv = doc.resolve(e.curve())?;
        // Contribution along the edge's own direction; a reversed edge runs
        // its curve backwards, i.e. the flipped-normal ellipse over the same
        // parameter range (p'(s) = p(-s)).
        let part = if crv.entity_type == "straight-curve" {
            let sp = vertex_point(doc, e.start_vertex())?;
            let ep = vertex_point(doc, e.end_vertex())?;
            edge_area2(&SheetEdge::Line { start: sp, end: ep }, u, v)
        } else {
            let el = SatEllipseCurve::from_record(crv)?;
            let t = |x: (f64, f64, f64)| [x.0, x.1, x.2];
            let mut nrm = t(el.normal());
            if e.sense() == Sense::Reversed {
                nrm = scale(nrm, -1.0);
            }
            ellipse_area2(
                t(el.center()),
                nrm,
                t(el.major_axis()),
                el.ratio(),
                e.start_param(),
                e.end_param(),
                u,
                v,
            )
        };
        let flip = c.sense() == Sense::Reversed;
        sum += if flip { -part } else { part };
        co = c.next();
        guard += 1;
        if co == first {
            break;
        }
        if co.is_null() || guard > doc.records.len() {
            return None;
        }
    }
    Some(sum)
}

fn vertex_point(doc: &SatDocument, vertex: SatPointer) -> Option<[f64; 3]> {
    let v = doc.resolve(vertex).and_then(SatVertex::from_record)?;
    let (x, y, z) = doc
        .resolve(v.point())
        .and_then(SatPoint::from_record)?
        .position();
    Some([x, y, z])
}
