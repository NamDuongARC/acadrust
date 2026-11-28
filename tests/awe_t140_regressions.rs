//! AWE CAD (T140) regression tests for the fixes listed in `AWE-CHANGES.md`
//! ("T140 changes").
//!
//! Every drawing here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::{
    AttributeDefinition, AttributeEntity, BoundaryEdge, BoundaryPath, CircularArcEdge, EntityType,
    Hatch, Insert, LineEdge,
};
use acadrust::tables::BlockRecord;
use acadrust::types::{DxfVersion, Handle, Vector2, Vector3};
use acadrust::xdata::XDataValue;
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfReader, DxfWriter};

// ── V1: lock position before R2007 ─────────────────────────────────────────

/// `AcDbAttr` EED of a locked attribute as AutoCAD 2023 writes it to DWG 2004
/// (measured on a drawing AWE made in AutoCAD): `1070 0`, `1070 1`.
const LOCKED_EED: [u8; 6] = [0x46, 0x00, 0x00, 0x46, 0x01, 0x00];

/// Block `AWE-LOCK` with ATTDEF `LK` (locked) and `UN` (not locked), and two
/// INSERTs of it. The first INSERT's ATTRIBs follow their definitions; the
/// second one's are the other way round, as after a per-attribute edit.
fn lock_drawing(version: DxfVersion) -> CadDocument {
    let mut doc = CadDocument::with_version(version);
    let mut record = BlockRecord::new("AWE-LOCK");
    record.handle = doc.allocate_handle();
    record.block_entity_handle = doc.allocate_handle();
    record.block_end_handle = doc.allocate_handle();
    let owner = record.handle;
    doc.block_records.add(record).unwrap();
    let mut defs = Vec::new();
    for (tag, lock, y) in [("LK", true, 0.0), ("UN", false, 5.0)] {
        let mut d = AttributeDefinition::new(tag.into(), "Prompt".into(), "Value".into());
        d.insertion_point = Vector3::new(0.0, y, 0.0);
        d.lock_position = lock;
        d.common.owner_handle = owner;
        defs.push(d.clone());
        let h = doc.add_entity(EntityType::AttributeDefinition(d)).unwrap();
        let record = doc.block_records.get_mut("AWE-LOCK").unwrap();
        if !record.entity_handles.contains(&h) {
            record.entity_handles.push(h);
        }
    }
    for (x, flip) in [(0.0, false), (50.0, true)] {
        let mut insert = Insert::new("AWE-LOCK", Vector3::new(x, 0.0, 0.0));
        for d in &defs {
            let mut a = AttributeEntity::from_definition(d, None);
            a.insertion_point = Vector3::new(x, d.insertion_point.y, 0.0);
            a.lock_position = d.lock_position != flip;
            insert.attributes.push(a);
        }
        doc.add_entity(EntityType::Insert(insert)).unwrap();
    }
    doc
}

/// Lock of every attribute, keyed by `ATTDEF <tag>` or `ATTRIB <x> <tag>`.
fn locks(doc: &CadDocument) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for e in doc.entities() {
        match e {
            EntityType::AttributeDefinition(d) => {
                found.push((format!("ATTDEF {}", d.tag), d.lock_position))
            }
            EntityType::Insert(i) => {
                for a in &i.attributes {
                    let key = format!("ATTRIB {} {}", i.insert_point.x, a.tag);
                    found.push((key, a.lock_position));
                }
            }
            _ => {}
        }
    }
    found.sort();
    found
}

fn expected_locks() -> Vec<(String, bool)> {
    let mut expected = vec![
        ("ATTDEF LK".to_string(), true),
        ("ATTDEF UN".to_string(), false),
        ("ATTRIB 0 LK".to_string(), true),
        ("ATTRIB 0 UN".to_string(), false),
        ("ATTRIB 50 LK".to_string(), false),
        ("ATTRIB 50 UN".to_string(), true),
    ];
    expected.sort();
    expected
}

/// `AcDbAttr` EED of every attribute, keyed as in [`locks`]: the verbatim DWG
/// bytes, or the decoded values re-expressed as those bytes.
fn lock_eed(doc: &CadDocument) -> Vec<(String, Option<Vec<u8>>)> {
    let app = doc
        .app_ids
        .get("AcDbAttr")
        .map(|a| a.handle)
        .unwrap_or(Handle::NULL);
    let eed = |common: &acadrust::entities::EntityCommon| -> Option<Vec<u8>> {
        let xdata = &common.extended_data;
        if let Some((_, bytes)) = xdata.raw_dwg_eed.iter().find(|(a, _)| *a == app.value()) {
            return Some(bytes.clone());
        }
        let record = xdata.get_record("AcDbAttr")?;
        let mut bytes = Vec::new();
        for v in &record.values {
            match v {
                XDataValue::Integer16(n) => {
                    bytes.push(0x46);
                    bytes.extend_from_slice(&n.to_le_bytes());
                }
                other => panic!("unexpected AcDbAttr value {other:?}"),
            }
        }
        Some(bytes)
    };
    let mut found = Vec::new();
    for e in doc.entities() {
        match e {
            EntityType::AttributeDefinition(d) => {
                found.push((format!("ATTDEF {}", d.tag), eed(&d.common)))
            }
            EntityType::Insert(i) => {
                for a in &i.attributes {
                    let key = format!("ATTRIB {} {}", i.insert_point.x, a.tag);
                    found.push((key, eed(&a.common)));
                }
            }
            _ => {}
        }
    }
    found.sort();
    found
}

fn dwg(doc: &CadDocument) -> CadDocument {
    let bytes = DwgWriter::write_to_vec(doc).unwrap();
    DwgReader::from_stream(Cursor::new(bytes)).read().unwrap()
}

fn dxf(doc: &CadDocument, version: DxfVersion) -> (String, CadDocument) {
    let bytes = DxfWriter::new(doc)
        .with_version(version)
        .write_to_vec()
        .unwrap();
    let back = DxfReader::from_reader(Cursor::new(bytes.clone()))
        .unwrap()
        .read()
        .unwrap();
    (String::from_utf8_lossy(&bytes).into_owned(), back)
}

#[test]
fn v1_dwg_2004_stores_lock_as_acdbattr_eed_and_reads_it_back() {
    let back = dwg(&lock_drawing(DxfVersion::AC1018));
    assert_eq!(locks(&back), expected_locks());
    // Locked attributes carry AutoCAD's EED, unlocked ones none.
    for (key, eed) in lock_eed(&back) {
        let locked = expected_locks().iter().any(|(k, l)| *k == key && *l);
        let want = locked.then(|| LOCKED_EED.to_vec());
        assert_eq!(eed, want, "{key}");
    }
}

#[test]
fn v1_dwg_2004_lock_survives_save_to_r2007_plus() {
    let read = dwg(&lock_drawing(DxfVersion::AC1018));
    for target in [DxfVersion::AC1021, DxfVersion::AC1027, DxfVersion::AC1032] {
        let mut doc = read.clone();
        doc.version = target;
        let back = dwg(&doc);
        assert_eq!(locks(&back), expected_locks(), "{target:?}");
        // The record now carries the flag; AutoCAD's own R2007+ save has no
        // AcDbAttr EED left.
        assert!(
            lock_eed(&back).iter().all(|(_, eed)| eed.is_none()),
            "{target:?}: {:?}",
            lock_eed(&back)
        );
    }
}

#[test]
fn v1_r2007_plus_lock_survives_save_to_2004() {
    let read = dwg(&lock_drawing(DxfVersion::AC1032));
    assert_eq!(locks(&read), expected_locks());
    let mut doc = read;
    doc.version = DxfVersion::AC1018;
    let back = dwg(&doc);
    assert_eq!(locks(&back), expected_locks());
    // Saved back up again, the flags still hold.
    let mut doc = back;
    doc.version = DxfVersion::AC1032;
    assert_eq!(locks(&dwg(&doc)), expected_locks());
}

#[test]
fn v1_unlocking_a_2004_attribute_drops_its_eed() {
    let mut doc = dwg(&lock_drawing(DxfVersion::AC1018));
    for e in doc.entities_mut() {
        if let EntityType::AttributeDefinition(d) = e {
            d.lock_position = false;
        }
    }
    let back = dwg(&doc);
    let defs: Vec<_> = lock_eed(&back)
        .into_iter()
        .filter(|(k, _)| k.starts_with("ATTDEF"))
        .collect();
    assert!(defs.iter().all(|(_, eed)| eed.is_none()), "{defs:?}");
    assert!(locks(&back)
        .iter()
        .filter(|(k, _)| k.starts_with("ATTDEF"))
        .all(|(_, lock)| !lock));
}

#[test]
fn v1_dxf_keeps_lock_before_and_after_r2007() {
    let read = dwg(&lock_drawing(DxfVersion::AC1018));
    let locked_eed = |doc: &CadDocument| -> Vec<String> {
        lock_eed(doc)
            .into_iter()
            .filter_map(|(k, eed)| eed.map(|eed| (k, eed)))
            .map(|(k, eed)| {
                assert_eq!(eed, LOCKED_EED, "{k}");
                k
            })
            .collect()
    };
    let locked_keys: Vec<String> = expected_locks()
        .into_iter()
        .filter_map(|(k, l)| l.then_some(k))
        .collect();
    // DXF 2004: the lock is AcDbAttr XDATA, as in DWG 2004.
    let (_, back) = dxf(&read, DxfVersion::AC1018);
    assert_eq!(locks(&back), expected_locks());
    assert_eq!(locked_eed(&back), locked_keys);
    // DXF 2018: group 280 carries it and the XDATA is gone.
    let (text, back) = dxf(&read, DxfVersion::AC1032);
    assert_eq!(locks(&back), expected_locks());
    assert!(locked_eed(&back).is_empty());
    assert!(!text.contains("AcDbAttr\n1070") && !text.contains("AcDbAttr\r\n1070"));
}

// ── V3: clockwise HATCH arc edges in DXF ───────────────────────────────────

/// A HATCH whose boundary holds a clockwise arc edge with the angles AutoCAD
/// stores for it, in DWG and DXF alike: 50 = 250.398°, 51 = 258.009°, 73 = 0,
/// the 7.6° arc from 109.602° down to 101.991° (geometric angles).
fn clockwise_arc_hatch(version: DxfVersion) -> CadDocument {
    let mut doc = CadDocument::with_version(version);
    let (r, a0, a1) = (10.0f64, 109.602f64.to_radians(), 101.991f64.to_radians());
    let mut path = BoundaryPath::external();
    path.add_edge(BoundaryEdge::CircularArc(CircularArcEdge {
        center: Vector2::new(0.0, 0.0),
        radius: r,
        start_angle: 250.398f64.to_radians(),
        end_angle: 258.009f64.to_radians(),
        counter_clockwise: false,
    }));
    path.add_edge(BoundaryEdge::Line(LineEdge {
        start: Vector2::new(r * a1.cos(), r * a1.sin()),
        end: Vector2::new(r * a0.cos(), r * a0.sin()),
    }));
    let mut hatch = Hatch::new();
    hatch.paths.push(path);
    doc.add_entity(EntityType::Hatch(Box::new(hatch))).unwrap();
    doc
}

fn arc_edge(doc: &CadDocument) -> CircularArcEdge {
    doc.entities()
        .find_map(|e| match e {
            EntityType::Hatch(h) => h.paths[0].edges.iter().find_map(|e| match e {
                BoundaryEdge::CircularArc(a) => Some(a.clone()),
                _ => None,
            }),
            _ => None,
        })
        .expect("hatch arc edge")
}

/// Groups 50/51 of the first HATCH arc edge (after `72 2`) in DXF text.
fn dxf_arc_angles(text: &str) -> (f64, f64) {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(&str, &str)> = lines.chunks(2).map(|c| (c[0], c[1])).collect();
    let at = pairs
        .iter()
        .position(|p| *p == ("72", "2"))
        .expect("arc edge");
    let value = |code: &str| -> f64 {
        pairs[at..]
            .iter()
            .find(|p| p.0 == code)
            .map(|p| p.1.parse().unwrap())
            .unwrap()
    };
    (value("50"), value("51"))
}

#[test]
fn v3_dxf_writes_clockwise_hatch_arc_angles_as_dwg_stores_them() {
    let expected = arc_edge(&clockwise_arc_hatch(DxfVersion::AC1018));
    let read = dwg(&clockwise_arc_hatch(DxfVersion::AC1018));
    assert_eq!(arc_edge(&read), expected, "DWG round trip");
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let (text, back) = dxf(&read, version);
        let (start, end) = dxf_arc_angles(&text);
        assert!((start - 250.398).abs() < 1e-9, "{version:?}: 50 = {start}");
        assert!((end - 258.009).abs() < 1e-9, "{version:?}: 51 = {end}");
        let edge = arc_edge(&back);
        assert!(!edge.counter_clockwise);
        assert!(
            (edge.start_angle - expected.start_angle).abs() < 1e-12,
            "{version:?}"
        );
        assert!(
            (edge.end_angle - expected.end_angle).abs() < 1e-12,
            "{version:?}"
        );
        // And back to DWG: the same stored angles as the source.
        let mut again = back;
        again.version = DxfVersion::AC1018;
        let edge = arc_edge(&dwg(&again));
        assert!(
            (edge.start_angle - expected.start_angle).abs() < 1e-12,
            "{version:?}"
        );
    }
}
