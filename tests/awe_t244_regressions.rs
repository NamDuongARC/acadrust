// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! AWE CAD (T244) regression tests for the planar sheet builder
//! (`entities::acis::sheet`, see `AWE-CHANGES.md`, "T244 changes").
//!
//! Every region here is synthetic and built in code; none comes from a
//! customer file.

use std::f64::consts::{PI, TAU};
use std::io::Cursor;

use acadrust::entities::acis::sheet::{build_planar_sheet, planar_sheet_area, SheetEdge};
use acadrust::entities::acis::{SatDocument, SatLoop};
use acadrust::entities::solid3d::Region;
use acadrust::entities::EntityType;
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfVersion};

const Z: [f64; 3] = [0.0, 0.0, 1.0];

fn p(x: f64, y: f64) -> [f64; 3] {
    [x, y, 0.0]
}

fn polygon(pts: &[[f64; 3]]) -> Vec<SheetEdge> {
    (0..pts.len())
        .map(|i| SheetEdge::Line {
            start: pts[i],
            end: pts[(i + 1) % pts.len()],
        })
        .collect()
}

fn circle(c: [f64; 3], r: f64) -> Vec<SheetEdge> {
    vec![SheetEdge::Arc {
        center: c,
        normal: Z,
        major_axis: [r, 0.0, 0.0],
        ratio: 1.0,
        start_param: 0.0,
        end_param: TAU,
    }]
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<SheetEdge> {
    polygon(&[p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)])
}

fn loop_count(sat: &SatDocument) -> usize {
    sat.records.iter().filter_map(SatLoop::from_record).count()
}

fn coedge_count(sat: &SatDocument) -> usize {
    sat.records.iter().filter(|r| r.is_a("coedge")).count()
}

/// (faces, loops, coedges, edges, vertices)
fn topology(sat: &SatDocument) -> (usize, usize, usize, usize, usize) {
    (
        sat.faces().len(),
        loop_count(sat),
        coedge_count(sat),
        sat.edges().len(),
        sat.vertices().len(),
    )
}

fn assert_area(sat: &SatDocument, want: f64) {
    let got = planar_sheet_area(sat).expect("planar sheet has an area");
    assert!(
        (got - want).abs() <= 1e-9 * want.max(1.0),
        "area {got} != {want}"
    );
}

/// Save one REGION built from `sat` to DWG in `version`, read it back and
/// return the restored body.
fn dwg_roundtrip(sat: &SatDocument, version: DxfVersion) -> SatDocument {
    let mut doc = CadDocument::with_version(version);
    let mut region = Region::new();
    region.set_sat_document(sat);
    let h = doc.add_entity(EntityType::Region(region)).unwrap();
    let bytes = DwgWriter::write_to_vec(&doc).unwrap();
    let back = DwgReader::from_stream(Cursor::new(bytes)).read().unwrap();
    let EntityType::Region(r) = back.get_entity(h).expect("region survives") else {
        panic!("entity is not a REGION after the round trip");
    };
    r.acis_data
        .parse()
        .expect("ACIS data parses after the round trip")
}

fn check_all(sat: &SatDocument, topo: (usize, usize, usize, usize, usize), area: f64) {
    assert_eq!(topology(sat), topo);
    assert_area(sat, area);
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let back = dwg_roundtrip(sat, version);
        assert_eq!(topology(&back), topo, "{version:?}");
        assert_area(&back, area);
        assert_eq!(back.bodies().len(), 1, "{version:?}");
    }
}

#[test]
fn rectangle_region() {
    let sat = build_planar_sheet(Z, &[rect(0.0, 0.0, 40.0, 25.0)]).unwrap();
    check_all(&sat, (1, 1, 4, 4, 4), 1000.0);
}

#[test]
fn rectangle_given_clockwise_is_turned_counter_clockwise() {
    let cw: Vec<SheetEdge> = rect(0.0, 0.0, 40.0, 25.0)
        .iter()
        .rev()
        .map(SheetEdge::reversed)
        .collect();
    let sat = build_planar_sheet(Z, &[cw]).unwrap();
    assert_area(&sat, 1000.0);
}

#[test]
fn circle_region() {
    let sat = build_planar_sheet(Z, &[circle(p(10.0, 5.0), 3.0)]).unwrap();
    check_all(&sat, (1, 1, 1, 1, 1), PI * 9.0);
}

#[test]
fn rectangle_with_round_hole() {
    // The hole is given counter-clockwise too; the builder turns it clockwise.
    let sat = build_planar_sheet(
        Z,
        &[rect(0.0, 0.0, 100.0, 60.0), circle(p(50.0, 30.0), 10.0)],
    )
    .unwrap();
    check_all(&sat, (1, 2, 5, 5, 5), 6000.0 - PI * 100.0);
    // Outer loop first.
    let face = &sat.faces()[0];
    let first = sat
        .resolve(face.first_loop())
        .and_then(SatLoop::from_record)
        .unwrap();
    let second = sat
        .resolve(first.next_loop())
        .and_then(SatLoop::from_record);
    assert!(second.is_some());
    let first_coedges = {
        let mut n = 0;
        let start = first.first_coedge();
        let mut c = start;
        loop {
            n += 1;
            c = acadrust::entities::acis::SatCoedge::from_record(sat.resolve(c).unwrap())
                .unwrap()
                .next();
            if c == start {
                break;
            }
        }
        n
    };
    assert_eq!(first_coedges, 4, "the rectangle is the outer loop");
}

#[test]
fn hole_listed_first_still_makes_the_largest_loop_outer() {
    let sat = build_planar_sheet(
        Z,
        &[circle(p(50.0, 30.0), 10.0), rect(0.0, 0.0, 100.0, 60.0)],
    )
    .unwrap();
    assert_area(&sat, 6000.0 - PI * 100.0);
}

#[test]
fn boundary_with_arc() {
    // A 20×10 rectangle whose top side is replaced by a half-circle bulging
    // outwards (centre (10,10), radius 10, from (20,10) to (0,10) CCW).
    let edges = vec![
        SheetEdge::Line {
            start: p(0.0, 0.0),
            end: p(20.0, 0.0),
        },
        SheetEdge::Line {
            start: p(20.0, 0.0),
            end: p(20.0, 10.0),
        },
        SheetEdge::Arc {
            center: p(10.0, 10.0),
            normal: Z,
            major_axis: [10.0, 0.0, 0.0],
            ratio: 1.0,
            start_param: 0.0,
            end_param: PI,
        },
        SheetEdge::Line {
            start: p(0.0, 10.0),
            end: p(0.0, 0.0),
        },
    ];
    let sat = build_planar_sheet(Z, &[edges]).unwrap();
    check_all(&sat, (1, 1, 4, 4, 4), 200.0 + PI * 50.0);
}

#[test]
fn clockwise_arc_notch() {
    // 20×10 rectangle with a half-circle notch cut into the top side: the arc
    // runs clockwise (normal −Z) from (15,10) to (5,10) through (10,5).
    let edges = vec![
        SheetEdge::Line {
            start: p(0.0, 0.0),
            end: p(20.0, 0.0),
        },
        SheetEdge::Line {
            start: p(20.0, 0.0),
            end: p(20.0, 10.0),
        },
        SheetEdge::Line {
            start: p(20.0, 10.0),
            end: p(15.0, 10.0),
        },
        SheetEdge::Arc {
            center: p(10.0, 10.0),
            normal: [0.0, 0.0, -1.0],
            major_axis: [5.0, 0.0, 0.0],
            ratio: 1.0,
            start_param: 0.0,
            end_param: PI,
        },
        SheetEdge::Line {
            start: p(5.0, 10.0),
            end: p(0.0, 10.0),
        },
        SheetEdge::Line {
            start: p(0.0, 10.0),
            end: p(0.0, 0.0),
        },
    ];
    let sat = build_planar_sheet(Z, &[edges]).unwrap();
    check_all(&sat, (1, 1, 6, 6, 6), 200.0 - PI * 12.5);
}

#[test]
fn elliptic_hole() {
    let sat = build_planar_sheet(
        Z,
        &[
            rect(-10.0, -10.0, 10.0, 10.0),
            vec![SheetEdge::Arc {
                center: p(0.0, 0.0),
                normal: Z,
                major_axis: [4.0, 4.0, 0.0],
                ratio: 0.5,
                start_param: 0.0,
                end_param: TAU,
            }],
        ],
    )
    .unwrap();
    let a = 32.0f64.sqrt();
    check_all(&sat, (1, 2, 5, 5, 5), 400.0 - PI * a * a * 0.5);
}

#[test]
fn large_coordinates_and_elevation() {
    let (x, y, z) = (512_345.678, 2_345_678.9, 12.5);
    let q = |dx: f64, dy: f64| [x + dx, y + dy, z];
    let sat = build_planar_sheet(
        Z,
        &[polygon(&[
            q(0.0, 0.0),
            q(30.0, 0.0),
            q(30.0, 20.0),
            q(0.0, 20.0),
        ])],
    )
    .unwrap();
    check_all(&sat, (1, 1, 4, 4, 4), 600.0);
}

#[test]
fn sat_text_uses_the_sheet_face_form() {
    let sat = build_planar_sheet(Z, &[rect(0.0, 0.0, 2.0, 1.0)]).unwrap();
    let text = sat.to_sat_string();
    let face = text.lines().find(|l| l.starts_with("face ")).unwrap();
    assert!(face.ends_with("forward double out #"), "{face}");
    let line = text
        .lines()
        .find(|l| l.starts_with("straight-curve "))
        .unwrap();
    assert!(line.ends_with("F 0 F 2 #"), "{line}");
    for co in text.lines().filter(|l| l.starts_with("coedge ")) {
        // coedge $attr id $-1 $next $prev $partner …: no partner on a sheet.
        assert_eq!(co.split_whitespace().nth(6), Some("$-1"), "{co}");
    }
}

#[test]
fn rejects_bad_input() {
    // No loop / empty loop.
    assert!(build_planar_sheet(Z, &[]).is_none());
    assert!(build_planar_sheet(Z, &[vec![]]).is_none());
    // Open chain.
    let open = vec![
        SheetEdge::Line {
            start: p(0.0, 0.0),
            end: p(1.0, 0.0),
        },
        SheetEdge::Line {
            start: p(1.0, 0.0),
            end: p(1.0, 1.0),
        },
    ];
    assert!(build_planar_sheet(Z, &[open]).is_none());
    // Zero area (there and back).
    let flat = vec![
        SheetEdge::Line {
            start: p(0.0, 0.0),
            end: p(1.0, 0.0),
        },
        SheetEdge::Line {
            start: p(1.0, 0.0),
            end: p(0.0, 0.0),
        },
    ];
    assert!(build_planar_sheet(Z, &[flat]).is_none());
    // Off-plane point.
    let skew = polygon(&[p(0.0, 0.0), p(1.0, 0.0), [1.0, 1.0, 0.5]]);
    assert!(build_planar_sheet(Z, &[skew]).is_none());
    // Arc tilted out of the plane.
    let tilted = vec![SheetEdge::Arc {
        center: p(0.0, 0.0),
        normal: [0.0, 1.0, 0.0],
        major_axis: [1.0, 0.0, 0.0],
        ratio: 1.0,
        start_param: 0.0,
        end_param: TAU,
    }];
    assert!(build_planar_sheet(Z, &[tilted]).is_none());
    // NaN.
    let nan = polygon(&[p(0.0, 0.0), p(f64::NAN, 0.0), p(0.0, 1.0)]);
    assert!(build_planar_sheet(Z, &[nan]).is_none());
}
