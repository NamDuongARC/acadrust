// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// AWE (T572): new file, added by AWE to the vendored acadrust 0.6.8.

//! SAT 4.0 bodies (R2000 and older drawings) in ACIS 7.0 form, for SAB.
//!
//! The parser lays a SAT 4.0 record out like a 7.0 one
//! (`normalize_v400_tokens`): a sentinel pointer first and, for an edge, two
//! `0.0` placeholders where 7.0 stores the start and end parameters. SAB
//! written from such a document still named version 400, whose records have
//! neither, so the reference CAD application could not restore the body in an
//! R2007+ drawing ("ASM body missing", modeling error 75005). The 7.0+ bodies
//! that application writes for the same geometry carry, for each edge, the
//! parameters of its vertices on its curve; they are computed here the same
//! way for lines and ellipses (checked against that application's own 2004
//! save of a real R2000 drawing: 6 438 edges, within 1e-9).

use std::f64::consts::{PI, TAU};

use super::types::{SatDocument, SatPointer, SatRecord, SatToken, SatVersion};

impl SatDocument {
    /// This SAT 4.0 document as ACIS 7.0 records, ready for
    /// [`SabWriter`](super::SabWriter): every edge gets the parameters of its
    /// vertices on its curve, and the header names 7.0.
    ///
    /// Returns `None` for a 7.0+ document, and for one with an edge whose
    /// parameters cannot be computed here (a curve other than a line or an
    /// ellipse, or a broken pointer); such a body is written as before.
    pub fn upgraded_from_v400(&self) -> Option<SatDocument> {
        if self.header.version.major >= 7 {
            return None;
        }
        let record = |pointer: SatPointer| -> Option<&SatRecord> {
            let at = pointer.index()?;
            match self.records.get(at) {
                Some(record) if record.index == at as i32 => Some(record),
                _ => self.records.iter().find(|record| record.index == pointer.0),
            }
        };
        let point = |vertex: SatPointer| -> Option<[f64; 3]> {
            // Vertex: `$sentinel $edge $point`; point: `$sentinel x y z`.
            let vertex = record(vertex)?;
            let point = record(vertex.tokens.get(2)?.as_pointer()?)?;
            match numbers(&point.tokens)[..] {
                [x, y, z, ..] => Some([x, y, z]),
                _ => None,
            }
        };
        let mut ranges = Vec::new();
        for (position, edge) in self.records.iter().enumerate() {
            if edge.entity_type != "edge" {
                continue;
            }
            // `$sentinel $start 0.0 $end 0.0 $coedge $curve sense`.
            let tokens = &edge.tokens;
            let pointer = |at: usize| tokens.get(at).and_then(SatToken::as_pointer);
            let placeholders = matches!(tokens.get(2), Some(SatToken::Float(_)))
                && matches!(tokens.get(4), Some(SatToken::Float(_)));
            if !placeholders {
                return None;
            }
            let (start, end) = (pointer(1)?, pointer(3)?);
            let curve = record(pointer(6)?)?;
            let reversed = tokens.get(7).and_then(SatToken::as_ident) == Some("reversed");
            let range = edge_range(curve, point(start)?, point(end)?, reversed, start == end)?;
            ranges.push((position, range));
        }
        let mut document = self.clone();
        for (position, (start, end)) in ranges {
            let tokens = &mut document.records[position].tokens;
            tokens[2] = SatToken::Float(start);
            tokens[4] = SatToken::Float(end);
        }
        for record in &mut document.records {
            // The source text is the 4.0 layout; the tokens are the record now.
            record.raw_text = None;
        }
        document.header.version = SatVersion::V7_0;
        Some(document)
    }
}

/// The numbers of a record's tokens in order, coordinates expanded.
fn numbers(tokens: &[SatToken]) -> Vec<f64> {
    let mut values = Vec::new();
    for token in tokens {
        if let Some((components, count)) = token.coordinate_components() {
            values.extend_from_slice(&components[..count]);
        } else if let Some(value) = token.as_float() {
            values.push(value);
        }
    }
    values
}

/// Lower end of a curve's own parameter range (`F <value>` first, `I` when
/// unbounded).
fn range_start(tokens: &[SatToken]) -> Option<f64> {
    let at = tokens
        .iter()
        .position(|token| matches!(token, SatToken::False) || token.as_ident() == Some("I"))?;
    match tokens[at] {
        SatToken::False => tokens.get(at + 1)?.as_float(),
        _ => None,
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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

/// Start and end parameters of an edge from `start` to `end` on `curve`.
///
/// A line is parameterised by `root + t * direction`, an ellipse by
/// `center + cos(t) * major + sin(t) * minor`, `minor` being
/// `normal x major` scaled by the radius ratio. The end follows the start
/// (a closed edge spans one turn). A reversed edge runs against its curve
/// and takes the negated curve parameters.
fn edge_range(
    curve: &SatRecord,
    start: [f64; 3],
    end: [f64; 3],
    reversed: bool,
    closed: bool,
) -> Option<(f64, f64)> {
    let values = numbers(&curve.tokens);
    match curve.entity_type.as_str() {
        "straight-curve" => {
            let [rx, ry, rz, dx, dy, dz, ..] = values[..] else {
                return None;
            };
            let (root, direction) = ([rx, ry, rz], [dx, dy, dz]);
            let length = dot(direction, direction);
            if length <= 0.0 {
                return None;
            }
            let at = |point: [f64; 3]| dot(sub(point, root), direction) / length;
            Some(if reversed {
                (-at(start), -at(end))
            } else {
                (at(start), at(end))
            })
        }
        "ellipse-curve" => {
            let [cx, cy, cz, nx, ny, nz, mx, my, mz, ratio, ..] = values[..] else {
                return None;
            };
            let (center, major) = ([cx, cy, cz], [mx, my, mz]);
            let normal_length = dot([nx, ny, nz], [nx, ny, nz]).sqrt();
            if normal_length <= 0.0 {
                return None;
            }
            let normal = [nx / normal_length, ny / normal_length, nz / normal_length];
            let minor = cross(normal, major).map(|value| value * ratio);
            let (major_length, minor_length) = (dot(major, major), dot(minor, minor));
            if major_length <= 0.0 || minor_length <= 0.0 {
                return None;
            }
            let angle = |point: [f64; 3]| {
                let offset = sub(point, center);
                (dot(offset, minor) / minor_length).atan2(dot(offset, major) / major_length)
            };
            // The span on the curve, lower end first.
            let (mut low, mut high) = if reversed {
                (angle(end), angle(start))
            } else {
                (angle(start), angle(end))
            };
            match range_start(&curve.tokens) {
                Some(bound) => {
                    while low < bound - 1e-9 {
                        low += TAU;
                    }
                    while low >= bound + TAU - 1e-9 {
                        low -= TAU;
                    }
                }
                None if low >= PI - 1e-12 => low -= TAU,
                None => {}
            }
            if closed {
                high = low + TAU;
            } else {
                while high <= low + 1e-12 {
                    high += TAU;
                }
            }
            Some(if reversed { (-high, -low) } else { (low, high) })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A SAT 4.0 region: a quarter circle closed by two lines (R2000 layout).
    const QUARTER: &str = "400 21 1 0\n\
        16 Autodesk AutoCAD 19 ASM 215.0.0.4214 NT 24 Mon Apr 12 14:54:29 2021\n\
        1 9.9999999999999995e-007 1e-010\n\
        body $-1 $1 $-1 $-1 #\n\
        lump $-1 $-1 $2 $0 #\n\
        shell $-1 $-1 $-1 $3 $-1 $1 #\n\
        face $-1 $-1 $4 $2 $-1 $5 forward double out #\n\
        loop $-1 $-1 $6 $3 #\n\
        plane-surface $-1 0 0 0 0 0 1 1 0 0 forward_v I I I I #\n\
        coedge $-1 $7 $8 $-1 $9 forward $4 $-1 #\n\
        coedge $-1 $8 $6 $-1 $10 forward $4 $-1 #\n\
        coedge $-1 $6 $7 $-1 $11 forward $4 $-1 #\n\
        edge $-1 $12 $13 $6 $14 forward #\n\
        edge $-1 $13 $15 $7 $16 forward #\n\
        edge $-1 $15 $12 $8 $17 reversed #\n\
        vertex $-1 $9 $18 #\n\
        vertex $-1 $9 $19 #\n\
        ellipse-curve $-1 0 0 0 0 0 1 2 0 0 1 I I #\n\
        vertex $-1 $10 $20 #\n\
        straight-curve $-1 0 2 0 0 -1 0 I I #\n\
        straight-curve $-1 0 0 0 -1 0 0 I I #\n\
        point $-1 2 0 0 #\n\
        point $-1 0 2 0 #\n\
        point $-1 0 0 0 #\n";

    fn edges(document: &SatDocument) -> Vec<(f64, f64)> {
        document
            .records
            .iter()
            .filter(|record| record.entity_type == "edge")
            .map(|record| {
                (
                    record.tokens[2].as_float().unwrap(),
                    record.tokens[4].as_float().unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn v400_edges_get_their_vertex_parameters() {
        let source = SatDocument::parse(QUARTER).unwrap();
        assert_eq!(source.header.version, SatVersion::V4_0);
        // The parser leaves zeros where 7.0 stores the parameters.
        assert_eq!(edges(&source), vec![(0.0, 0.0); 3]);

        let upgraded = source.upgraded_from_v400().expect("lines and arcs");
        assert_eq!(upgraded.header.version, SatVersion::V7_0);
        let found = edges(&upgraded);
        // Arc from (2,0) to (0,2): 0 to pi/2. Line from (0,2) down to the
        // origin: 0 to 2. Reversed line along -x from the origin to (2,0):
        // curve parameters 0 and -2, negated.
        let expected = [(0.0, PI / 2.0), (0.0, 2.0), (0.0, 2.0)];
        for ((a, b), (x, y)) in found.iter().zip(expected) {
            assert!((a - x).abs() < 1e-12 && (b - y).abs() < 1e-12, "{found:?}");
        }
        assert!(upgraded
            .records
            .iter()
            .all(|record| record.raw_text.is_none()));

        // The SAB form names 7.0 and reads back with the same parameters.
        let sab = super::super::SabWriter::write(&upgraded);
        let read = super::super::SabReader::read(&sab).unwrap();
        assert_eq!(read.header.version, SatVersion::V7_0);
        let again = edges(&read);
        for ((a, b), (x, y)) in again.iter().zip(expected) {
            assert!((a - x).abs() < 1e-12 && (b - y).abs() < 1e-12, "{again:?}");
        }
    }

    #[test]
    fn closed_ellipse_edge_spans_one_turn_and_unbounded_start_stays_below_pi() {
        let text = "400 7 1 0\n\
            16 Autodesk AutoCAD 19 ASM 215.0.0.4214 NT 24 Mon Apr 12 14:54:29 2021\n\
            1 9.9999999999999995e-007 1e-010\n\
            body $-1 $-1 $-1 $1 #\n\
            wire $-1 $-1 $2 $0 out #\n\
            coedge $-1 $2 $2 $-1 $3 forward $1 $-1 #\n\
            edge $-1 $4 $4 $2 $5 forward #\n\
            vertex $-1 $3 $6 #\n\
            ellipse-curve $-1 0 0 0 0 0 1 1 0 0 0.5 I I #\n\
            point $-1 -1 0 0 #\n";
        let upgraded = SatDocument::parse(text)
            .unwrap()
            .upgraded_from_v400()
            .unwrap();
        let (start, end) = edges(&upgraded)[0];
        assert!((start + PI).abs() < 1e-12, "{start}");
        assert!((end - start - TAU).abs() < 1e-12);
    }

    #[test]
    fn v700_and_unsupported_curves_are_left_alone() {
        let mut v700 = SatDocument::parse(QUARTER).unwrap();
        v700.header.version = SatVersion::V7_0;
        assert!(v700.upgraded_from_v400().is_none());

        let spline = QUARTER.replace(
            "straight-curve $-1 0 2 0 0 -1 0 I I #",
            "spiral-curve $-1 0 2 0 0 -1 0 I I #",
        );
        let source = SatDocument::parse(&spline).unwrap();
        assert!(source.upgraded_from_v400().is_none());
    }
}
