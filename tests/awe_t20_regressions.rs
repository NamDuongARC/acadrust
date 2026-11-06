//! AWE CAD (T20) regression tests for the fixes listed in `AWE-CHANGES.md`.
//!
//! Every drawing here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::hatch::{BoundaryEdge, BoundaryPath, BoundaryPathFlags, LineEdge};
use acadrust::entities::{EntityType, Hatch};
use acadrust::tables::Layer;
use acadrust::types::{DxfVersion, Handle, Vector2};
use acadrust::{CadDocument, DwgReader, DwgWriter};

fn dwg_roundtrip(document: &CadDocument) -> CadDocument {
    DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(document).unwrap()))
        .read()
        .unwrap()
}

fn save_as(document: &CadDocument, version: DxfVersion) -> CadDocument {
    let mut copy = document.clone();
    copy.version = version;
    dwg_roundtrip(&copy)
}

fn add_layer(doc: &mut CadDocument, name: &str) -> Handle {
    let mut layer = Layer::new(name);
    layer.handle = doc.allocate_handle();
    let handle = layer.handle;
    doc.layers.add(layer).unwrap();
    handle
}

fn square_hatch(layer: &str) -> Hatch {
    let mut hatch = Hatch::solid();
    let mut flags = BoundaryPathFlags::new();
    flags.set_external(true);
    let mut path = BoundaryPath::with_flags(flags);
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    for i in 0..4 {
        let (sx, sy) = corners[i];
        let (ex, ey) = corners[(i + 1) % 4];
        path.edges.push(BoundaryEdge::Line(LineEdge {
            start: Vector2::new(sx, sy),
            end: Vector2::new(ex, ey),
        }));
    }
    hatch.add_path(path);
    hatch.common.layer = layer.to_string();
    hatch
}

// ── F1: entity on a per-viewport override layer record ─────────────────────

/// A drawing whose HATCH references the override record `WALL @ 7` directly,
/// as AutoCAD files do. The reader resolves such an entity to the base name
/// `WALL` and keeps the override record's handle in `layer_handle`.
fn override_layer_drawing(version: DxfVersion) -> (CadDocument, Handle, Handle, Handle) {
    let mut doc = CadDocument::with_version(version);
    let base = add_layer(&mut doc, "WALL");
    let over = add_layer(&mut doc, "WALL @ 7");
    let hatch = doc
        .add_entity(EntityType::Hatch(Box::new(square_hatch("WALL @ 7"))))
        .unwrap();
    let read = dwg_roundtrip(&doc);
    let common = read.get_entity(hatch).unwrap().common();
    assert_eq!(common.layer, "WALL", "reader resolves overrides to the base name");
    assert_eq!(common.layer_handle, Some(over), "reader keeps the record handle");
    (read, hatch, base, over)
}

fn reencoded(mut doc: CadDocument, entity: Handle) -> CadDocument {
    // `get_entity_mut` drops the entity's raw bytes, so the writer encodes it.
    doc.get_entity_mut(entity).unwrap();
    assert!(doc.get_entity(entity).unwrap().common().raw_record.is_none());
    doc
}

#[test]
fn f1_reencoded_entity_keeps_override_layer_record() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let (read, hatch, _base, over) = override_layer_drawing(version);
        let saved = dwg_roundtrip(&reencoded(read, hatch));
        let common = saved.get_entity(hatch).unwrap().common();
        assert_eq!(common.layer_handle, Some(over), "{version:?}: hatch moved layer");
        assert_eq!(common.layer, "WALL");
    }
}

#[test]
fn f1_version_change_keeps_override_layer_record() {
    let (read, hatch, _base, over) = override_layer_drawing(DxfVersion::AC1018);
    let saved = save_as(&read, DxfVersion::AC1032);
    let common = saved.get_entity(hatch).unwrap().common();
    assert_eq!(common.layer_handle, Some(over));
}

#[test]
fn f1_layer_name_edit_still_moves_the_entity() {
    let (mut read, hatch, base, _over) = override_layer_drawing(DxfVersion::AC1018);
    let other = add_layer(&mut read, "DOORS");
    // Editing the name leaves a stale `layer_handle`: the name must win.
    read.get_entity_mut(hatch).unwrap().common_mut().layer = "DOORS".to_string();
    let saved = dwg_roundtrip(&read);
    let common = saved.get_entity(hatch).unwrap().common();
    assert_eq!(common.layer, "DOORS");
    assert_eq!(common.layer_handle, Some(other));

    // Moving it back to the base name resolves to the base record, not the
    // override (the handle no longer names a matching record once the caller
    // replaces it with the base layer's own handle).
    let mut again = saved;
    {
        let c = again.get_entity_mut(hatch).unwrap().common_mut();
        c.layer = "WALL".to_string();
        c.layer_handle = Some(base);
    }
    let saved = dwg_roundtrip(&again);
    assert_eq!(saved.get_entity(hatch).unwrap().common().layer_handle, Some(base));
}

// ── F4: BLOCK_RECORD insert list ───────────────────────────────────────────

/// T06 saw a block record lose 22 of 786 `insert_handles` on save. Those 22
/// handles were absent from the source file's handle map: references to
/// erased INSERTs. The writer drops references to entities that do not exist
/// and keeps every live one, in order, with one count byte each. This pins
/// that behaviour (no code change was needed).
#[test]
fn f4_insert_list_keeps_live_inserts_in_order_and_drops_dangling_ones() {
    use acadrust::entities::{Insert, Line};
    use acadrust::tables::BlockRecord;
    use acadrust::types::Vector3;

    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut doc = CadDocument::with_version(version);
        let mut record = BlockRecord::new("DOOR");
        record.handle = doc.allocate_handle();
        record.block_entity_handle = doc.allocate_handle();
        record.block_end_handle = doc.allocate_handle();
        let record_handle = record.handle;
        doc.block_records.add(record).unwrap();
        let mut line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0));
        line.common.owner_handle = record_handle;
        let line = doc.add_entity(EntityType::Line(line)).unwrap();

        let mut inserts = Vec::new();
        for x in [0.0, 5.0, 10.0] {
            let insert = Insert::new("DOOR", Vector3::new(x, 0.0, 0.0));
            inserts.push(doc.add_entity(EntityType::Insert(insert)).unwrap());
        }
        let dangling = doc.allocate_handle();
        {
            let record = doc.block_records.get_mut("DOOR").unwrap();
            if !record.entity_handles.contains(&line) {
                record.entity_handles.push(line);
            }
            // Source order, with a dangling reference in the middle.
            record.insert_handles = vec![inserts[2], dangling, inserts[0], inserts[1]];
            record.insert_count_bytes = vec![1, 1, 1, 1];
        }

        let saved = dwg_roundtrip(&doc);
        let record = saved.block_records.get("DOOR").unwrap();
        assert_eq!(
            record.insert_handles,
            vec![inserts[2], inserts[0], inserts[1]],
            "{version:?}"
        );
        assert_eq!(record.insert_count_bytes, vec![1, 1, 1], "{version:?}");
        // A second save is stable.
        let again = dwg_roundtrip(&saved);
        assert_eq!(
            again.block_records.get("DOOR").unwrap().insert_handles,
            record.insert_handles
        );
    }
}

// ── F5: values that a save replaced with defaults ──────────────────────────

/// A DWG whose header DIMLTYPE / DIMLTEX1 / DIMLTEX2 handles are null (not
/// set). Saving it again filled them with the BYBLOCK linetype.
#[test]
fn f5_null_dimension_linetypes_stay_null() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut doc = CadDocument::with_version(version);
        doc.header.dim_linetype_name.clear();
        doc.header.dim_linetype1_name.clear();
        doc.header.dim_linetype2_name.clear();
        doc.header.dim_linetype_handle = Handle::NULL;
        doc.header.dim_linetype1_handle = Handle::NULL;
        doc.header.dim_linetype2_handle = Handle::NULL;
        let source = dwg_roundtrip(&doc);
        assert!(source.header.dim_linetype_handle.is_null(), "{version:?}: setup");

        for saved in [dwg_roundtrip(&source), save_as(&source, DxfVersion::AC1032)] {
            let h = &saved.header;
            assert!(h.dim_linetype_handle.is_null(), "{version:?}: DIMLTYPE");
            assert!(h.dim_linetype1_handle.is_null(), "{version:?}: DIMLTEX1");
            assert!(h.dim_linetype2_handle.is_null(), "{version:?}: DIMLTEX2");
        }
    }
}

/// A set DIMLTYPE keeps resolving to its linetype (no regression).
#[test]
fn f5_set_dimension_linetype_survives() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let byblock = doc.line_types.get("ByBlock").unwrap().handle;
    doc.header.dim_linetype_name = "ByBlock".to_string();
    doc.header.dim_linetype_handle = byblock;
    let saved = dwg_roundtrip(&dwg_roundtrip(&doc));
    assert_eq!(saved.header.dim_linetype_handle, byblock);
    assert_eq!(saved.header.dim_linetype_name, "ByBlock");
}

/// R2010+ TABLESTYLE: AutoCAD writes 8 in the flags long. The writer cleared
/// that bit, so every table style of a 2018 drawing changed on save.
#[test]
fn f5_r2010_table_style_keeps_flag_8() {
    use acadrust::objects::{ObjectType, TableStyleFlags};

    fn standard(doc: &mut CadDocument) -> &mut acadrust::objects::TableStyle {
        doc.objects
            .values_mut()
            .find_map(|o| match o {
                ObjectType::TableStyle(s) if s.name == "Standard" => Some(s),
                _ => None,
            })
            .unwrap()
    }

    for (long1, header_suppressed) in [(8, false), (8 | 2, true), (0, false)] {
        let mut doc = CadDocument::with_version(DxfVersion::AC1032);
        {
            let style = standard(&mut doc);
            style.modern_unknown_long1 = long1;
            style.flags = TableStyleFlags::from_bits_retain((long1 & !8) as i16);
            style.header_suppressed = header_suppressed;
        }
        let mut saved = dwg_roundtrip(&dwg_roundtrip(&doc));
        let style = standard(&mut saved);
        assert_eq!(style.modern_unknown_long1, long1);
        assert_eq!(style.flags.bits() & 8, 0, "bit 8 is not a table style flag");
        assert_eq!(style.header_suppressed, header_suppressed);
    }
}
