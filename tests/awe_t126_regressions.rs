//! AWE CAD (T126) regression tests for the fixes listed in `AWE-CHANGES.md`
//! ("T126 changes").
//!
//! Every drawing here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::{EntityType, Line, Wipeout};
use acadrust::objects::{
    BlockRepresentationData, ClassObject, ClassObjectData, Dictionary, DynamicBlockData,
    DynamicBlockObject, MentalRayRenderSettings, ObjectType, SortEntitiesTable,
};
use acadrust::types::{DxfVersion, Handle, Vector3};
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfReader, DxfWriter};

fn dxf_roundtrip(doc: &CadDocument) -> (String, CadDocument) {
    let bytes = DxfWriter::new(doc).write_to_vec().unwrap();
    let back = DxfReader::from_reader(Cursor::new(bytes.clone()))
        .unwrap()
        .read()
        .unwrap();
    (String::from_utf8_lossy(&bytes).into_owned(), back)
}

fn sort_table(doc: &CadDocument, block: Handle) -> &SortEntitiesTable {
    doc.objects
        .values()
        .find_map(|o| match o {
            ObjectType::SortEntitiesTable(t) if t.block_owner_handle == block => Some(t),
            _ => None,
        })
        .expect("SORTENTSTABLE of the block")
}

fn line(x: f64) -> EntityType {
    EntityType::Line(Line::from_points(
        Vector3::new(x, 0.0, 0.0),
        Vector3::new(x + 1.0, 1.0, 0.0),
    ))
}

// ── G1: SORTENTSTABLE sort handles ─────────────────────────────────────────

/// Model space with LINE a, WIPEOUT w, LINE b and a draw-order table as
/// AutoCAD stores it: every entry's sort handle is another entity's handle.
/// Here `w` is sent to the back (sorts as `a`), `a` as `w`.
fn draw_order_drawing(version: DxfVersion) -> (CadDocument, Handle, [(Handle, Handle); 2]) {
    let mut doc = CadDocument::with_version(version);
    let a = doc.add_entity(line(0.0)).unwrap();
    let w = doc
        .add_entity(EntityType::Wipeout(Wipeout::rectangular(
            Vector3::new(0.0, 0.0, 0.0),
            2.0,
            2.0,
        )))
        .unwrap();
    let _b = doc.add_entity(line(5.0)).unwrap();
    let model = doc.block_records.get("*Model_Space").unwrap().handle;
    let mut table = SortEntitiesTable::new();
    table.handle = doc.allocate_handle();
    table.block_owner_handle = model;
    table.add_entry(w, a);
    table.add_entry(a, w);
    doc.objects
        .insert(table.handle, ObjectType::SortEntitiesTable(table));
    (doc, model, [(w, a), (a, w)])
}

#[test]
fn g1_dxf_keeps_sortents_sort_handles() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let (doc, model, expected) = draw_order_drawing(version);
        let (text, back) = dxf_roundtrip(&doc);
        let got: Vec<(Handle, Handle)> = sort_table(&back, model)
            .entries()
            .map(|e| (e.entity_handle, e.sort_handle))
            .collect();
        assert_eq!(got, expected, "{version:?}");
        // The pairs are written as AutoCAD writes them: 331 entity, 5 sort key.
        let (w, a) = expected[0];
        let pair = format!("331\r\n{:X}\r\n  5\r\n{:X}\r\n", w.value(), a.value());
        assert!(text.contains(&pair), "{version:?}: no `{pair:?}`");
    }
}

#[test]
fn g1_dxf_sort_handles_allocate_no_handles() {
    // Upstream allocated one handle per entry; the header seed must not move
    // because of the table any more.
    let (doc, _, _) = draw_order_drawing(DxfVersion::AC1032);
    let (_, back) = dxf_roundtrip(&doc);
    let (mut plain, _, _) = draw_order_drawing(DxfVersion::AC1032);
    plain
        .objects
        .retain(|_, o| !matches!(o, ObjectType::SortEntitiesTable(_)));
    let (_, plain_back) = dxf_roundtrip(&plain);
    assert_eq!(back.header.handle_seed, plain_back.header.handle_seed);
}

// ── G3: dynamic-block purge preventer in DXF ───────────────────────────────

const PURGE_PREVENTER: &str = "ACDB_DYNAMICBLOCKPURGEPREVENTER_VERSION";
const PURGE_KEY: &str = "AcDbDynamicBlockRoundTripPurgePreventer";

/// A block dictionary holding a purge preventer, as AutoCAD stores one in the
/// extension dictionary of every dynamic block definition.
fn purge_preventer_drawing() -> (CadDocument, Handle, Handle) {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let model = doc.block_records.get("*Model_Space").unwrap().handle;
    let mut dict = Dictionary::new();
    dict.handle = doc.allocate_handle();
    dict.owner = model;
    dict.hard_owner = true;
    let mut preventer = DynamicBlockObject::new(PURGE_PREVENTER, "AcDbDynamicBlockPurgePreventer");
    preventer.handle = doc.allocate_handle();
    preventer.owner = dict.handle;
    preventer.reactors = vec![dict.handle];
    // The DWG record can name a block; AutoCAD never writes it to DXF.
    preventer.data = DynamicBlockData::Representation(BlockRepresentationData {
        flags: 1,
        block: model,
    });
    dict.add_entry(PURGE_KEY, preventer.handle);
    let (d, p) = (dict.handle, preventer.handle);
    doc.objects.insert(d, ObjectType::Dictionary(dict));
    doc.objects.insert(p, ObjectType::DynamicBlock(preventer));
    (doc, d, p)
}

#[test]
fn g3_dxf_keeps_dynamic_block_purge_preventer() {
    let (doc, dict, preventer) = purge_preventer_drawing();
    let (text, back) = dxf_roundtrip(&doc);
    // Written as AutoCAD's DXFOUT writes it: subclass, 70, never 340.
    let marker = format!("  0\r\n{PURGE_PREVENTER}\r\n  5\r\n");
    let start = text.find(&marker).expect("object written");
    let record = &text[start..];
    let end = record[1..]
        .find("\r\n  0\r\n")
        .map_or(record.len(), |i| i + 1);
    let record = &record[..end];
    assert!(
        record.contains("AcDbDynamicBlockPurgePreventer"),
        "{record}"
    );
    assert!(record.ends_with(" 70\r\n     1"), "{record}");
    assert!(!record.contains("340\r\n"), "{record}");

    match back.objects.get(&preventer) {
        Some(ObjectType::DynamicBlock(o)) => {
            assert_eq!(o.dxf_name, PURGE_PREVENTER);
            assert_eq!(o.owner, dict);
            assert!(
                matches!(&o.data, DynamicBlockData::Representation(r) if r.flags == 1),
                "{:?}",
                o.data
            );
        }
        other => panic!("purge preventer lost: {other:?}"),
    }
    match back.objects.get(&dict) {
        Some(ObjectType::Dictionary(d)) => {
            assert!(
                d.entries.contains(&(PURGE_KEY.to_owned(), preventer)),
                "{:?}",
                d.entries
            );
        }
        other => panic!("dictionary lost: {other:?}"),
    }
}

// ── G4: MENTALRAYRENDERSETTINGS class version in DXF across R2013 ──────────

fn dwg_roundtrip(doc: &CadDocument) -> CadDocument {
    DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(doc).unwrap()))
        .read()
        .unwrap()
}

/// A drawing with one MENTALRAYRENDERSETTINGS, read back from a DWG of
/// `version` (so the document carries its source version).
fn mental_ray_drawing(version: DxfVersion, class_version: i32) -> CadDocument {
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
    dwg_roundtrip(&doc)
}

/// The class version written right after `AcDbRenderSettings`.
fn dxf_render_settings_class_version(text: &str) -> i32 {
    let key = "100\r\nAcDbRenderSettings\r\n 90\r\n";
    let at = text.find(key).expect("AcDbRenderSettings written") + key.len();
    text[at..].lines().next().unwrap().trim().parse().unwrap()
}

#[test]
fn g4_mental_ray_settings_from_ac1018_keep_stored_class_version_in_dxf_2018() {
    // c001 (AC1018) stores 2; AutoCAD's DXFOUT 2018 of it writes 2.
    let mut doc = mental_ray_drawing(DxfVersion::AC1018, 2);
    doc.version = DxfVersion::AC1032;
    let (text, _) = dxf_roundtrip(&doc);
    assert_eq!(dxf_render_settings_class_version(&text), 2);
    // Same-version DXF keeps the stored value too.
    let doc = mental_ray_drawing(DxfVersion::AC1018, 2);
    let (text, _) = dxf_roundtrip(&doc);
    assert_eq!(dxf_render_settings_class_version(&text), 2);
}

#[test]
fn g4_native_r2018_mental_ray_settings_unchanged_in_dxf() {
    // The reader models an R2013+ value one lower; the writer adds it back.
    let doc = mental_ray_drawing(DxfVersion::AC1032, 1);
    let (text, _) = dxf_roundtrip(&doc);
    assert_eq!(dxf_render_settings_class_version(&text), 2);
}

// ── G5: pre-R2013 associative array network in DXF AC1027+ ─────────────────

mod g5 {
    use super::*;
    use acadrust::objects::{
        AssocAction, AssocActionDependency, AssocArrayActionBody, AssocEvalValue, AssocEvalVariant,
        AssocNetwork, AssocValueParam, AssocValueParamVariable, AssocVertexActionParam,
        AssociativeData, AssociativeObject,
    };

    pub struct Net {
        pub network: Handle,
        pub action: Handle,
        pub body: Handle,
        pub params: Vec<Handle>,
    }

    fn put(
        doc: &mut CadDocument,
        h: Handle,
        owner: Handle,
        dxf: &str,
        cpp: &str,
        data: AssociativeData,
    ) {
        let mut o = AssociativeObject::new(dxf, cpp);
        o.handle = h;
        o.owner = owner;
        o.data = data;
        doc.objects.insert(h, ObjectType::Associative(o));
    }

    /// An associative array network in the pre-R2013 layout (the array body
    /// owns two vertex parameters and one value), written to and read back
    /// from an AC1018 DWG like c001's two rectangular arrays.
    pub fn pre_r2013_array() -> (CadDocument, Net) {
        let mut doc = CadDocument::with_version(DxfVersion::AC1018);
        let nod = doc.header.named_objects_dict_handle;
        let [network, action, body, p0, p1] = [(); 5].map(|_| doc.allocate_handle());
        if let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&nod) {
            d.add_entry("ACAD_ASSOCNETWORK", network);
        }
        put(
            &mut doc,
            network,
            nod,
            "ACDBASSOCNETWORK",
            "AcDbAssocNetwork",
            AssociativeData::Network(AssocNetwork {
                action: AssocAction {
                    class_version: 1,
                    ..Default::default()
                },
                actions: vec![AssocActionDependency {
                    is_owned: true,
                    dependency: action,
                }],
                owned_actions: vec![action],
                ..Default::default()
            }),
        );
        put(
            &mut doc,
            action,
            network,
            "ACDBASSOCACTION",
            "AcDbAssocAction",
            AssociativeData::Action(AssocAction {
                class_version: 1,
                owning_network: network,
                action_body: body,
                ..Default::default()
            }),
        );
        let mut array = AssocArrayActionBody::default();
        array.action_body.version = 1;
        array.parameter_body.version = 1;
        array.parameter_body.dependencies = vec![p0, p1];
        array.parameter_body.values = vec![AssocValueParam {
            name: "Items".into(),
            variables: vec![AssocValueParamVariable {
                value: AssocEvalVariant {
                    code: 90,
                    value: AssocEvalValue::Long(9),
                },
                handle: Handle::NULL,
            }],
            ..Default::default()
        }];
        put(
            &mut doc,
            body,
            action,
            "ACDBASSOCARRAYACTIONBODY",
            "AcDbAssocArrayActionBody",
            AssociativeData::ArrayActionBody(array),
        );
        for (p, name) in [(p0, "BasePoint"), (p1, "BaseNormal")] {
            let mut v = AssocVertexActionParam::default();
            v.single_dependency.action_param.name = name.into();
            put(
                &mut doc,
                p,
                body,
                "ACDBASSOCVERTEXACTIONPARAM",
                "AcDbAssocVertexActionParam",
                AssociativeData::VertexActionParam(v),
            );
        }
        let doc = dwg_roundtrip(&doc);
        (
            doc,
            Net {
                network,
                action,
                body,
                params: vec![p0, p1],
            },
        )
    }

    pub fn assoc(doc: &CadDocument, h: Handle) -> &AssociativeObject {
        match doc.objects.get(&h) {
            Some(ObjectType::Associative(a)) => a,
            other => panic!("expected associative object at {h:?}, got {other:?}"),
        }
    }

    /// The DXF record of object `h` (from `  0` to the next `  0`).
    pub fn record(text: &str, h: Handle) -> &str {
        let marker = format!("\r\n  5\r\n{:X}\r\n", h.value());
        let at = text.find(&marker).expect("record written");
        let start = text[..at].rfind("  0\r\n").unwrap();
        let end = text[at + 2..]
            .find("\r\n  0\r\n")
            .map_or(text.len(), |i| at + 2 + i);
        &text[start..end]
    }
}

#[test]
fn g5_pre_r2013_array_network_in_dxf_2018_moves_parameters_to_action() {
    use acadrust::objects::AssociativeData;
    let (mut doc, net) = g5::pre_r2013_array();
    doc.version = DxfVersion::AC1032;
    let (text, back) = dxf_roundtrip(&doc);

    // As AutoCAD's DXFOUT 2018 of c001 writes it.
    let action = g5::record(&text, net.action);
    assert!(
        action.contains("AcDbAssocAction\r\n 90\r\n     2\r\n"),
        "{action}"
    );
    let body = g5::record(&text, net.body);
    assert!(!body.contains("AcDbAssocParamBasedActionBody"), "{body}");
    assert!(
        body.contains("AcDbAssocActionBody\r\n 90\r\n     2\r\n"),
        "{body}"
    );
    for p in &net.params {
        let param = g5::record(&text, *p);
        let owner = format!(
            "330\r\n{:X}\r\n100\r\nAcDbAssocActionParam\r\n 90\r\n     1\r\n",
            net.action.value()
        );
        assert!(param.contains(&owner), "{param}");
    }

    let AssociativeData::Action(a) = &g5::assoc(&back, net.action).data else {
        panic!()
    };
    assert_eq!(a.class_version, 2);
    assert_eq!(
        a.owned_parameters, net.params,
        "parameters owned by the action"
    );
    assert_eq!(a.values.len(), 1);
    assert_eq!(a.values[0].name, "Items");
    let AssociativeData::Network(n) = &g5::assoc(&back, net.network).data else {
        panic!()
    };
    assert_eq!(n.action.class_version, 2);
    assert!(n.owned_actions.is_empty());
}

#[test]
fn g5_pre_r2013_array_network_in_dxf_2004_keeps_old_layout() {
    let (doc, net) = g5::pre_r2013_array();
    let (text, _) = dxf_roundtrip(&doc);
    assert!(g5::record(&text, net.body).contains("AcDbAssocParamBasedActionBody"));
    assert!(g5::record(&text, net.action).contains("AcDbAssocAction\r\n 90\r\n     1\r\n"));
}
