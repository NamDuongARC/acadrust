// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! AWE CAD (T277) regression tests: modeler bodies (REGION, 3DSOLID, BODY)
//! read from a DWG keep their ACIS payload and COMMON_3DSOLID cache when the
//! drawing is saved again (see `AWE-CHANGES.md`, "T277 changes").
//!
//! - An untouched record on the same version is copied byte for byte, also on
//!   R2013+ where the SAB body lives in the AcDs section.
//! - A re-encoded record keeps the wireframe anchor (even at the origin),
//!   wires and silhouettes read from the file.
//! - SAB bytes are not re-encoded when the drawing changes version.
//! - SAT text of a foreign modeler stays SAT in R2004; bodies built by this
//!   library keep the SAB path (T244).
//!
//! Every body here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::acis::primitives::build_box;
use acadrust::entities::acis::SatDocument;
use acadrust::entities::solid3d::{AcisData, Body, Region, Silhouette, Solid3D, Wire};
use acadrust::entities::EntityType;
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfVersion, Handle, SabWriter, Vector3};

/// Product id that is not this library's: stands for a body written by
/// another modeler.
const FOREIGN: &str = "Foreign Modeler 1.0";

fn foreign_box() -> SatDocument {
    let mut doc = build_box([1.0, 2.0, 0.0], 2.0, 3.0, 4.0);
    doc.header.product_id = FOREIGN.to_owned();
    doc
}

fn foreign_sab() -> Vec<u8> {
    SabWriter::write(&foreign_box())
}

fn wire(points: &[[f64; 3]]) -> Wire {
    Wire::from_points(
        points
            .iter()
            .map(|p| Vector3::new(p[0], p[1], p[2]))
            .collect(),
    )
}

fn silhouette() -> Silhouette {
    Silhouette {
        viewport_id: 0x2A,
        target: Vector3::new(1.0, 2.0, 0.0),
        view_direction: Vector3::UNIT_Z,
        up_vector: Vector3::UNIT_Y,
        is_perspective: false,
        has_wires: true,
        wires: vec![wire(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]])],
    }
}

/// ACIS data with a cache as the DWG reader leaves it.
fn cached(acis: AcisData) -> AcisData {
    let mut acis = acis;
    acis.wireframe_data_present = true;
    acis.wireframe_point_present = true;
    acis.wireframe_isoline_present = true;
    acis.wireframe_isolines = 4;
    acis
}

/// (REGION, 3DSOLID, BODY) carrying `acis`, a cache anchored at `anchor`,
/// one wire and one silhouette.
fn bodies(acis: &AcisData, anchor: Vector3) -> [EntityType; 3] {
    let wires = vec![wire(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 3.0, 0.0]])];
    let mut region = Region::new();
    region.acis_data = acis.clone();
    region.point_of_reference = anchor;
    region.wires = wires.clone();
    region.silhouettes = vec![silhouette()];
    let mut solid = Solid3D::new();
    solid.acis_data = acis.clone();
    solid.point_of_reference = anchor;
    solid.wires = wires.clone();
    solid.silhouettes = vec![silhouette()];
    let mut body = Body::new();
    body.acis_data = acis.clone();
    body.point_of_reference = anchor;
    body.wires = wires;
    body.silhouettes = vec![silhouette()];
    [
        EntityType::Region(region),
        EntityType::Solid3D(solid),
        EntityType::Body(body),
    ]
}

fn document(
    version: DxfVersion,
    entities: impl IntoIterator<Item = EntityType>,
) -> (CadDocument, Vec<Handle>) {
    let mut doc = CadDocument::with_version(version);
    let handles = entities
        .into_iter()
        .map(|e| doc.add_entity(e).unwrap())
        .collect();
    (doc, handles)
}

fn roundtrip(doc: &CadDocument) -> CadDocument {
    let bytes = DwgWriter::write_to_vec(doc).unwrap();
    DwgReader::from_stream(Cursor::new(bytes)).read().unwrap()
}

/// (acis, point_of_reference, wires, silhouettes) of a modeler entity.
fn modeler(doc: &CadDocument, handle: Handle) -> (&AcisData, Vector3, &[Wire], &[Silhouette]) {
    match doc.get_entity(handle) {
        Some(EntityType::Region(e)) => (
            &e.acis_data,
            e.point_of_reference,
            e.wires.as_slice(),
            e.silhouettes.as_slice(),
        ),
        Some(EntityType::Solid3D(e)) => (
            &e.acis_data,
            e.point_of_reference,
            e.wires.as_slice(),
            e.silhouettes.as_slice(),
        ),
        Some(EntityType::Body(e)) => (
            &e.acis_data,
            e.point_of_reference,
            e.wires.as_slice(),
            e.silhouettes.as_slice(),
        ),
        other => panic!("modeler entity {handle:?} lost: {other:?}"),
    }
}

fn points(wires: &[Wire]) -> Vec<Vec<Vector3>> {
    wires.iter().map(|w| w.points.clone()).collect()
}

const DWG_VERSIONS: [DxfVersion; 5] = [
    DxfVersion::AC1018,
    DxfVersion::AC1021,
    DxfVersion::AC1024,
    DxfVersion::AC1027,
    DxfVersion::AC1032,
];

// A re-encoded record (no verbatim bytes) keeps the cache it was read with.
// Before T277 the R2013+ writer dropped the anchor point, the wires and the
// silhouettes, and the reader replaced an anchor at the origin by the body
// centre.
#[test]
fn reencoded_records_keep_the_wireframe_cache() {
    for version in DWG_VERSIONS {
        for anchor in [Vector3::new(11.875, 2.5, 0.0), Vector3::ZERO] {
            let acis = cached(AcisData::from_sab(foreign_sab()));
            let (doc, handles) = document(version, bodies(&acis, anchor));
            let back = roundtrip(&doc);
            for &h in &handles {
                let (a, p, wires, sils) = modeler(&back, h);
                let (_, _, src_wires, src_sils) = modeler(&doc, h);
                assert_eq!(a.sab_data, acis.sab_data, "{version:?} {h:?}: SAB bytes");
                assert!(a.is_binary, "{version:?} {h:?}");
                assert!(a.wireframe_data_present, "{version:?} {h:?}");
                assert!(a.wireframe_point_present, "{version:?} {h:?}: anchor flag");
                assert_eq!(p, anchor, "{version:?} {h:?}: anchor point");
                assert!(a.wireframe_isoline_present, "{version:?} {h:?}");
                assert_eq!(a.wireframe_isolines, 4, "{version:?} {h:?}");
                assert_eq!(points(wires), points(src_wires), "{version:?} {h:?}: wires");
                assert_eq!(sils.len(), src_sils.len(), "{version:?} {h:?}: silhouettes");
                assert_eq!(sils[0].viewport_id, 0x2A, "{version:?} {h:?}");
                assert_eq!(sils[0].target, src_sils[0].target, "{version:?} {h:?}");
                assert_eq!(
                    points(&sils[0].wires),
                    points(&src_sils[0].wires),
                    "{version:?} {h:?}"
                );
            }
        }
    }
}

// Bodies built in code (no cache from a file) still get no cache on R2013+:
// an application-built anchor there is what the reference application
// rejects.
#[test]
fn application_bodies_get_no_acds_cache() {
    for version in [DxfVersion::AC1027, DxfVersion::AC1032] {
        let mut region = Region::new();
        region.acis_data = AcisData::from_sab(foreign_sab());
        region.point_of_reference = Vector3::new(5.0, 5.0, 0.0);
        region.wires = vec![wire(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]])];
        let (doc, handles) = document(version, [EntityType::Region(region)]);
        let back = roundtrip(&doc);
        let (a, _, wires, sils) = modeler(&back, handles[0]);
        assert!(!a.wireframe_data_present, "{version:?}");
        assert!(!a.wireframe_point_present, "{version:?}");
        assert!(wires.is_empty(), "{version:?}");
        assert!(sils.is_empty(), "{version:?}");
        assert_eq!(a.sab_data, region_sab(&doc, handles[0]), "{version:?}");
    }
}

fn region_sab(doc: &CadDocument, h: Handle) -> Vec<u8> {
    modeler(doc, h).0.sab_data.clone()
}

// Saved again without changes on the same version, the records are copied
// verbatim. On R2013+ the AcDs blob attach used to drop the record bytes and
// the writer always re-encoded modeler entities.
#[test]
fn untouched_records_are_copied_byte_for_byte() {
    for version in DWG_VERSIONS {
        let acis = cached(AcisData::from_sab(foreign_sab()));
        let (doc, handles) = document(version, bodies(&acis, Vector3::new(3.0, 4.0, 0.0)));
        let first = roundtrip(&doc);
        let second = roundtrip(&first);
        for &h in &handles {
            let raw = |d: &CadDocument| {
                d.get_entity(h)
                    .and_then(|e| e.common().raw_record.clone())
                    .unwrap_or_else(|| panic!("{version:?} {h:?}: no verbatim record kept"))
                    .data
                    .clone()
            };
            assert_eq!(raw(&second), raw(&first), "{version:?} {h:?}: record bytes");
            let (a, ..) = modeler(&second, h);
            let (b, ..) = modeler(&first, h);
            assert_eq!(a, b, "{version:?} {h:?}: acis_data");
            assert_eq!(a.sab_data, acis.sab_data, "{version:?} {h:?}: SAB bytes");
        }
    }
}

// Changing version moves the SAB body between the inline record and the AcDs
// section without re-encoding it.
#[test]
fn sab_bytes_survive_version_changes() {
    for from in DWG_VERSIONS {
        for to in DWG_VERSIONS {
            if from == to {
                continue;
            }
            let acis = cached(AcisData::from_sab(foreign_sab()));
            let anchor = Vector3::new(1.0, 2.0, 0.0);
            let (doc, handles) = document(from, bodies(&acis, anchor));
            let mut read = roundtrip(&doc);
            read.version = to;
            let back = roundtrip(&read);
            for &h in &handles {
                let (a, p, ..) = modeler(&back, h);
                assert!(a.is_binary, "{from:?} -> {to:?} {h:?}");
                assert_eq!(
                    a.sab_data, acis.sab_data,
                    "{from:?} -> {to:?} {h:?}: SAB bytes"
                );
                assert!(a.wireframe_point_present, "{from:?} -> {to:?} {h:?}");
                assert_eq!(p, anchor, "{from:?} -> {to:?} {h:?}");
            }
        }
    }
}

fn sat_region(version: DxfVersion, sat: &SatDocument) -> (CadDocument, Handle, AcisData) {
    let mut region = Region::new();
    region.set_sat_document(sat);
    let acis = region.acis_data.clone();
    let (doc, handles) = document(version, [EntityType::Region(region)]);
    (doc, handles[0], acis)
}

// R2004 stores file bodies as encrypted SAT (modeler version 1): a foreign
// SAT body stays SAT text, unchanged, instead of being re-encoded as SAB.
#[test]
fn foreign_sat_stays_sat_in_r2004() {
    let (doc, h, acis) = sat_region(DxfVersion::AC1018, &foreign_box());
    let back = roundtrip(&doc);
    let (a, ..) = modeler(&back, h);
    assert!(!a.is_binary, "SAT re-encoded as SAB");
    assert_eq!(a.sat_data, acis.sat_data);
    // And it is kept as SAT on a second save of the read drawing.
    let again = roundtrip(&back);
    assert_eq!(modeler(&again, h).0.sat_data, acis.sat_data);
}

// From R2007 on a SAT body is written as SAB (inline, or in AcDs on R2013+),
// and a body built by this library takes the SAB path in R2004 as well (T244,
// accepted by the reference application in AC1018 and AC1032).
#[test]
fn sat_bodies_take_the_sab_path_where_expected() {
    for version in [DxfVersion::AC1021, DxfVersion::AC1024, DxfVersion::AC1032] {
        let (doc, h, _) = sat_region(version, &foreign_box());
        let back = roundtrip(&doc);
        let (a, ..) = modeler(&back, h);
        assert!(a.is_binary, "{version:?}");
        let body = a.parse().expect("SAB parses");
        assert_eq!(body.header.product_id, FOREIGN, "{version:?}");
        assert_eq!(body.faces().len(), 6, "{version:?}");
    }
    let ours = build_box([0.0; 3], 1.0, 1.0, 1.0);
    let (doc, h, _) = sat_region(DxfVersion::AC1018, &ours);
    let back = roundtrip(&doc);
    let (a, ..) = modeler(&back, h);
    assert!(
        a.is_binary,
        "library-built body leaves the SAB path in R2004"
    );
    assert_eq!(a.parse().expect("SAB parses").faces().len(), 6);
}
