//! AWE CAD (T72) regression tests for the fixes listed in `AWE-CHANGES.md`
//! ("T72 changes").
//!
//! Every drawing here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::{EntityType, Insert, Line};
use acadrust::tables::BlockRecord;
use acadrust::types::{DxfVersion, Handle, Vector3};
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfReader, DxfWriter};

fn dwg_roundtrip(doc: &CadDocument) -> CadDocument {
    DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(doc).unwrap()))
        .read()
        .unwrap()
}

fn dxf_roundtrip(doc: &CadDocument) -> (Vec<u8>, CadDocument) {
    let bytes = DxfWriter::new(doc).write_to_vec().unwrap();
    let back = DxfReader::from_reader(Cursor::new(bytes.clone()))
        .unwrap()
        .read()
        .unwrap();
    (bytes, back)
}

/// A block definition `name` holding one LINE; returns the record handle.
fn add_block(doc: &mut CadDocument, name: &str) -> Handle {
    let mut record = BlockRecord::new(name);
    record.handle = doc.allocate_handle();
    record.block_entity_handle = doc.allocate_handle();
    record.block_end_handle = doc.allocate_handle();
    let record_handle = record.handle;
    doc.block_records.add(record).unwrap();
    let mut line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0));
    line.common.owner_handle = record_handle;
    let line = doc.add_entity(EntityType::Line(line)).unwrap();
    let record = doc.block_records.get_mut(name).unwrap();
    if !record.entity_handles.contains(&line) {
        record.entity_handles.push(line);
    }
    record_handle
}

fn insert(doc: &CadDocument, handle: Handle) -> &Insert {
    match doc.get_entity(handle) {
        Some(EntityType::Insert(i)) => i,
        other => panic!("expected INSERT, got {other:?}"),
    }
}

// ── S1: INSERT with a SEQEND and no ATTRIB ─────────────────────────────────

/// A drawing where block `OUTER` contains an INSERT of `INNER` that owns a
/// SEQEND but no ATTRIB (what AutoCAD leaves after every attribute of an
/// INSERT was erased), plus one such INSERT in model space.
/// Returns (doc, [insert in block, insert in model space], [their SEQENDs]).
fn seqend_only_drawing(version: DxfVersion) -> (CadDocument, [Handle; 2], [Handle; 2]) {
    let mut doc = CadDocument::with_version(version);
    add_block(&mut doc, "INNER");
    let outer = add_block(&mut doc, "OUTER");

    let mut inner = Insert::new("INNER", Vector3::new(2.0, 3.0, 0.0));
    inner.common.owner_handle = outer;
    let s0 = doc.allocate_handle();
    inner.seqend_handle = Some(s0);
    let i0 = doc.add_entity(EntityType::Insert(inner)).unwrap();
    let record = doc.block_records.get_mut("OUTER").unwrap();
    if !record.entity_handles.contains(&i0) {
        record.entity_handles.push(i0);
    }

    let mut top = Insert::new("OUTER", Vector3::new(10.0, 0.0, 0.0));
    let s1 = doc.allocate_handle();
    top.seqend_handle = Some(s1);
    let i1 = doc.add_entity(EntityType::Insert(top)).unwrap();
    (doc, [i0, i1], [s0, s1])
}

#[test]
fn s1_dwg_keeps_seqend_of_insert_without_attributes() {
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1032] {
        let (doc, inserts, seqends) = seqend_only_drawing(version);
        let back = dwg_roundtrip(&doc);
        for (i, s) in inserts.iter().zip(seqends) {
            let ins = insert(&back, *i);
            assert!(ins.attributes.is_empty(), "{version:?}");
            assert_eq!(ins.seqend_handle, Some(s), "{version:?}: SEQEND of {i:?} kept");
        }
        // Saving the re-read drawing again keeps it too (same-version save).
        let again = dwg_roundtrip(&back);
        for (i, s) in inserts.iter().zip(seqends) {
            assert_eq!(insert(&again, *i).seqend_handle, Some(s), "{version:?} second save");
        }
    }
}

#[test]
fn s1_dxf_keeps_seqend_of_insert_without_attributes() {
    for version in [DxfVersion::AC1009, DxfVersion::AC1018, DxfVersion::AC1032] {
        let (doc, inserts, seqends) = seqend_only_drawing(version);
        let (bytes, back) = dxf_roundtrip(&doc);
        let text = String::from_utf8_lossy(&bytes);
        let seqend_count = text
            .lines()
            .collect::<Vec<_>>()
            .windows(2)
            .filter(|w| w[0].trim() == "0" && w[1].trim() == "SEQEND")
            .count();
        assert_eq!(seqend_count, 2, "{version:?}: one SEQEND per INSERT");
        if version == DxfVersion::AC1009 {
            continue; // R12 DXF has no handles to compare
        }
        for (i, s) in inserts.iter().zip(seqends) {
            let ins = insert(&back, *i);
            assert!(ins.attributes.is_empty(), "{version:?}");
            assert_eq!(ins.seqend_handle, Some(s), "{version:?}: SEQEND of {i:?} kept");
        }
    }
}

#[test]
fn s1_insert_without_seqend_writes_no_sequence() {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    add_block(&mut doc, "INNER");
    let h = doc
        .add_entity(EntityType::Insert(Insert::new("INNER", Vector3::zero())))
        .unwrap();
    let back = dwg_roundtrip(&doc);
    assert_eq!(insert(&back, h).seqend_handle, None);
    let (bytes, _) = dxf_roundtrip(&doc);
    assert!(!String::from_utf8_lossy(&bytes).contains("SEQEND"));
}

// ── S2: DXF keeps heavy POLYLINE ───────────────────────────────────────────

/// Number of `0 / <name>` records in an ASCII DXF.
fn record_count(dxf: &[u8], name: &str) -> usize {
    let text = String::from_utf8_lossy(dxf);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines
        .windows(2)
        .filter(|w| w[0] == "0" && w[1] == name)
        .count()
}

/// A plain (unfitted) 2D polyline with a bulge and widths, and a 3D polyline,
/// both inside block `PL`, plus a plain 2D polyline in model space.
fn heavy_polyline_drawing(version: DxfVersion) -> CadDocument {
    use acadrust::entities::{Polyline2D, Polyline3D, Vertex2D};
    let mut doc = CadDocument::with_version(version);
    let block = add_block(&mut doc, "PL");
    let mut p2 = Polyline2D::new();
    p2.start_width = 0.5;
    p2.end_width = 0.5;
    let mut v = Vertex2D::new(Vector3::new(0.0, 0.0, 0.0));
    v.bulge = 0.25;
    p2.add_vertex(v);
    p2.add_vertex(Vertex2D::new(Vector3::new(4.0, 0.0, 0.0)).with_width(1.0, 0.0));
    p2.add_vertex(Vertex2D::new(Vector3::new(4.0, 4.0, 0.0)));
    p2.close();
    let mut in_block = p2.clone();
    in_block.common.owner_handle = block;
    let h = doc.add_entity(EntityType::Polyline2D(in_block)).unwrap();
    let mut p3 = Polyline3D::new();
    p3.add_vertex(Vector3::new(0.0, 0.0, 0.0));
    p3.add_vertex(Vector3::new(1.0, 2.0, 3.0));
    p3.common.owner_handle = block;
    let h3 = doc.add_entity(EntityType::Polyline3D(p3)).unwrap();
    let record = doc.block_records.get_mut("PL").unwrap();
    for h in [h, h3] {
        if !record.entity_handles.contains(&h) {
            record.entity_handles.push(h);
        }
    }
    doc.add_entity(EntityType::Polyline2D(p2)).unwrap();
    doc
}

fn polylines2d(doc: &CadDocument) -> Vec<acadrust::entities::Polyline2D> {
    let mut v: Vec<_> = doc
        .entities()
        .filter_map(|e| match e {
            EntityType::Polyline2D(p) => Some(p.clone()),
            _ => None,
        })
        .collect();
    v.sort_by_key(|p| p.common.handle);
    v
}

#[test]
fn s2_dxf_writes_heavy_2d_polyline_as_polyline_vertex_seqend() {
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1032] {
        let doc = heavy_polyline_drawing(version);
        let (bytes, back) = dxf_roundtrip(&doc);
        assert_eq!(record_count(&bytes, "POLYLINE"), 3, "{version:?}");
        assert_eq!(record_count(&bytes, "VERTEX"), 3 + 2 + 3, "{version:?}");
        assert_eq!(record_count(&bytes, "SEQEND"), 3, "{version:?}");
        assert_eq!(record_count(&bytes, "LWPOLYLINE"), 0, "{version:?}");

        let (a, b) = (polylines2d(&doc), polylines2d(&back));
        assert_eq!(b.len(), 2, "{version:?}: both 2D polylines read back as Polyline2D");
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.common.owner_handle, b.common.owner_handle, "{version:?}");
            assert_eq!(a.flags, b.flags, "{version:?}");
            // The polyline default width is not compared: the DXF reader moves
            // it into the vertices when any vertex carries its own width.
            assert_eq!(a.vertices.len(), b.vertices.len(), "{version:?}");
            for (va, vb) in a.vertices.iter().zip(&b.vertices) {
                assert_eq!(va.location, vb.location, "{version:?}");
                assert_eq!(va.bulge, vb.bulge, "{version:?}");
                assert_eq!(va.start_width, vb.start_width, "{version:?}: own width kept");
                assert_eq!(va.end_width, vb.end_width, "{version:?}: own width kept");
            }
        }
    }
}

#[test]
fn s2_dwg_read_polyline_saved_as_dxf_stays_polyline() {
    // The customer path: a DWG with heavy polylines exported as DXF.
    let doc = dwg_roundtrip(&heavy_polyline_drawing(DxfVersion::AC1018));
    assert_eq!(polylines2d(&doc).len(), 2);
    let (bytes, back) = dxf_roundtrip(&doc);
    assert_eq!(record_count(&bytes, "LWPOLYLINE"), 0);
    assert_eq!(record_count(&bytes, "SEQEND"), 3);
    assert_eq!(polylines2d(&back).len(), 2);
}

// ── S3: associative networks saved from pre-R2013 to R2013+ ────────────────

mod s3 {
    use super::*;
    use acadrust::objects::{
        AssocAction, AssocActionDependency, AssocArrayActionBody, AssocEvalValue,
        AssocEvalVariant, AssocNetwork, AssocValueParam, AssocValueParamVariable,
        AssocVertexActionParam, AssociativeData, AssociativeObject, ObjectType,
    };

    pub struct Net {
        pub network: Handle,
        pub action: Handle,
        pub body: Handle,
        pub params: Vec<Handle>,
    }

    fn put(doc: &mut CadDocument, h: Handle, owner: Handle, dxf: &str, cpp: &str, data: AssociativeData) {
        let mut o = AssociativeObject::new(dxf, cpp);
        o.handle = h;
        o.owner = owner;
        o.data = data;
        doc.objects.insert(h, ObjectType::Associative(o));
    }

    /// An associative array network in the pre-R2013 layout, as read from an
    /// AC1018 file: the array body owns two vertex parameters and one value.
    pub fn pre_r2013_array(version: DxfVersion) -> (CadDocument, Net) {
        let mut doc = CadDocument::with_version(version);
        let nod = doc.header.named_objects_dict_handle;
        let [network, action, body, p0, p1] = [(); 5].map(|_| doc.allocate_handle());
        if let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&nod) {
            d.add_entry("ACAD_ASSOCNETWORK", network);
        }
        put(&mut doc, network, nod, "ACDBASSOCNETWORK", "AcDbAssocNetwork",
            AssociativeData::Network(AssocNetwork {
                action: AssocAction { class_version: 1, ..Default::default() },
                actions: vec![AssocActionDependency { is_owned: true, dependency: action }],
                owned_actions: vec![action],
                ..Default::default()
            }));
        put(&mut doc, action, network, "ACDBASSOCACTION", "AcDbAssocAction",
            AssociativeData::Action(AssocAction {
                class_version: 1,
                owning_network: network,
                action_body: body,
                ..Default::default()
            }));
        let mut array = AssocArrayActionBody::default();
        array.action_body.version = 1;
        array.parameter_body.version = 1;
        array.parameter_body.dependencies = vec![p0, p1];
        array.parameter_body.values = vec![AssocValueParam {
            name: "Items".into(),
            variables: vec![AssocValueParamVariable {
                value: AssocEvalVariant { code: 90, value: AssocEvalValue::Long(9) },
                handle: Handle::NULL,
            }],
            ..Default::default()
        }];
        put(&mut doc, body, action, "ACDBASSOCARRAYACTIONBODY", "AcDbAssocArrayActionBody",
            AssociativeData::ArrayActionBody(array));
        for (p, name) in [(p0, "BasePoint"), (p1, "BaseNormal")] {
            let mut v = AssocVertexActionParam::default();
            v.single_dependency.action_param.name = name.into();
            put(&mut doc, p, body, "ACDBASSOCVERTEXACTIONPARAM", "AcDbAssocVertexActionParam",
                AssociativeData::VertexActionParam(v));
        }
        (doc, Net { network, action, body, params: vec![p0, p1] })
    }

    pub fn assoc(doc: &CadDocument, h: Handle) -> &AssociativeObject {
        match doc.objects.get(&h) {
            Some(ObjectType::Associative(a)) => a,
            other => panic!("expected associative object at {h:?}, got {other:?}"),
        }
    }
}

#[test]
fn s3_pre_r2013_array_network_saved_as_r2018_moves_parameters_to_action() {
    use acadrust::objects::AssociativeData;
    // As in the customer path: written and read back as AC1018 first.
    let (doc, net) = s3::pre_r2013_array(DxfVersion::AC1018);
    let mut doc = dwg_roundtrip(&doc);
    {
        // Sanity: the AC1018 file keeps the old layout.
        let AssociativeData::ArrayActionBody(b) = &s3::assoc(&doc, net.body).data else { panic!() };
        assert_eq!(b.parameter_body.dependencies, net.params);
        assert_eq!(s3::assoc(&doc, net.params[0]).owner, net.body);
    }
    doc.version = DxfVersion::AC1032;
    let back = dwg_roundtrip(&doc);

    let AssociativeData::Action(action) = &s3::assoc(&back, net.action).data else { panic!() };
    assert_eq!(action.class_version, 2);
    assert_eq!(action.owned_parameters, net.params, "parameters owned by the action");
    assert_eq!(action.values.len(), 1);
    assert_eq!(action.values[0].name, "Items");
    for p in &net.params {
        let param = s3::assoc(&back, *p);
        assert_eq!(param.owner, net.action, "parameter owner is the action");
        let AssociativeData::VertexActionParam(v) = &param.data else { panic!() };
        assert_eq!(v.single_dependency.action_param.is_r2013, 1);
    }
    let AssociativeData::ArrayActionBody(b) = &s3::assoc(&back, net.body).data else { panic!() };
    assert_eq!(b.action_body.version, 2);
    let AssociativeData::Network(n) = &s3::assoc(&back, net.network).data else { panic!() };
    assert_eq!(n.action.class_version, 2);
    assert!(n.owned_actions.is_empty());
    assert_eq!(n.actions.len(), 1);

    // Saving the upgraded drawing again changes nothing.
    let again = dwg_roundtrip(&back);
    let AssociativeData::Action(a2) = &s3::assoc(&again, net.action).data else { panic!() };
    assert_eq!(a2, action);
    assert_eq!(s3::assoc(&again, net.params[0]).owner, net.action);
}

#[test]
fn s3_pre_r2013_save_keeps_old_layout() {
    use acadrust::objects::AssociativeData;
    let (doc, net) = s3::pre_r2013_array(DxfVersion::AC1018);
    let back = dwg_roundtrip(&dwg_roundtrip(&doc));
    let AssociativeData::Action(action) = &s3::assoc(&back, net.action).data else { panic!() };
    assert_eq!(action.class_version, 1);
    assert!(action.owned_parameters.is_empty());
    assert_eq!(s3::assoc(&back, net.params[1]).owner, net.body);
    let AssociativeData::Network(n) = &s3::assoc(&back, net.network).data else { panic!() };
    assert_eq!(n.owned_actions, vec![net.action]);
}

// ── S4: MENTALRAYRENDERSETTINGS class version across R2013 ─────────────────

mod s4 {
    use super::*;
    use acadrust::objects::{ClassObject, ClassObjectData, MentalRayRenderSettings, ObjectType};

    pub fn drawing(version: DxfVersion, class_version: i32) -> (CadDocument, Handle) {
        let mut doc = CadDocument::with_version(version);
        let nod = doc.header.named_objects_dict_handle;
        let h = doc.allocate_handle();
        let mut data = MentalRayRenderSettings::default();
        data.base.class_version = class_version;
        data.base.name = "Medium".into();
        data.version = 2;
        let mut object = ClassObject::new(ClassObjectData::MentalRayRenderSettings(data));
        object.handle = h;
        object.owner = nod;
        doc.objects.insert(h, ObjectType::ClassObject(object));
        if let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&nod) {
            d.add_entry("MEDIUM_RENDER", h);
        }
        (doc, h)
    }

    pub fn class_version(doc: &CadDocument, h: Handle) -> i32 {
        match doc.objects.get(&h) {
            Some(ObjectType::ClassObject(ClassObject {
                data: ClassObjectData::MentalRayRenderSettings(m),
                ..
            })) => m.base.class_version,
            other => panic!("expected MENTALRAYRENDERSETTINGS, got {other:?}"),
        }
    }
}

/// The stored class version is the same in a pre-R2013 and an R2013+ file
/// (AutoCAD keeps it on the upgrade); the reader models it one lower for
/// R2013+. Reading the R2018 save must therefore give stored - 1.
#[test]
fn s4_mental_ray_settings_from_ac1018_keep_stored_class_version_in_r2018() {
    let (doc, h) = s4::drawing(DxfVersion::AC1018, 2);
    let mut doc = dwg_roundtrip(&doc);
    assert_eq!(s4::class_version(&doc, h), 2, "AC1018 holds the stored value");
    doc.version = DxfVersion::AC1032;
    let back = dwg_roundtrip(&doc);
    assert_eq!(s4::class_version(&back, h), 1, "stored 2 in the R2018 file");
    // Native R2018 round trip unchanged.
    assert_eq!(s4::class_version(&dwg_roundtrip(&back), h), 1);
}

#[test]
fn s4_native_r2018_mental_ray_settings_unchanged() {
    let (doc, h) = s4::drawing(DxfVersion::AC1032, 1);
    let back = dwg_roundtrip(&dwg_roundtrip(&doc));
    assert_eq!(s4::class_version(&back, h), 1);
}

// ── S5: DXF leaves out orphan anonymous dimension blocks ───────────────────

#[test]
fn s5_dxf_leaves_out_unreferenced_dimension_blocks() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut doc = CadDocument::with_version(version);
        add_block(&mut doc, "*D2"); // used by an INSERT below
        let orphan = add_block(&mut doc, "*D3"); // used by nothing
        add_block(&mut doc, "KEEP"); // named blocks stay even when unused
        add_block(&mut doc, "*U4"); // other anonymous blocks stay too
        doc.add_entity(EntityType::Insert(Insert::new("*D2", Vector3::zero())))
            .unwrap();
        let orphan_line = doc
            .entities()
            .find(|e| e.common().owner_handle == orphan)
            .map(|e| e.common().handle)
            .unwrap();

        let (bytes, back) = dxf_roundtrip(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("*D3"), "{version:?}: orphan block not written");
        assert!(back.block_records.get("*D3").is_none(), "{version:?}");
        assert!(back.get_entity(orphan_line).is_none(), "{version:?}");
        for kept in ["*D2", "KEEP", "*U4"] {
            assert!(back.block_records.get(kept).is_some(), "{version:?}: {kept} kept");
        }
        // The BLOCK_RECORD table count matches the records written.
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let at = lines
            .windows(2)
            .position(|w| w[0] == "2" && w[1] == "BLOCK_RECORD")
            .unwrap();
        let count_at = lines[at..].windows(2).position(|w| w[0] == "70").unwrap() + at;
        let count: usize = lines[count_at + 1].parse().unwrap();
        assert_eq!(count, record_count(&bytes, "BLOCK_RECORD"), "{version:?}");
        // DWG saves are not affected.
        assert!(dwg_roundtrip(&doc).block_records.get("*D3").is_some(), "{version:?}");
    }
}
