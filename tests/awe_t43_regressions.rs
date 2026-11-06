//! AWE CAD (T43) regression tests for the MTEXT background-fill fixes listed
//! in `AWE-CHANGES.md`.
//!
//! Every drawing here is synthetic and built in code; none comes from a
//! customer file.

use std::io::Cursor;

use acadrust::entities::{EntityType, MText};
use acadrust::objects::{Material, ObjectType, VisualStyle};
use acadrust::types::{Color, DxfVersion, Handle, Vector3};
use acadrust::{CadDocument, DxfReader, DxfWriter};

/// A drawing with one MTEXT whose background mask uses `color`.
fn masked_mtext_drawing(version: DxfVersion, flags: i32, color: Color) -> (CadDocument, Handle) {
    let mut doc = CadDocument::with_version(version);
    let mut text = MText::with_value("MASK", Vector3::new(10.0, 20.0, 0.0)).with_height(2.5);
    text.background_fill_flags = flags;
    text.background_scale = 1.1;
    text.background_color = color;
    text.background_transparency = 0;
    let handle = doc.add_entity(EntityType::MText(Box::new(text))).unwrap();
    (doc, handle)
}

/// The (code, value) pairs of the ASCII DXF entity whose handle (group 5) is
/// `handle`, from its `0` line up to the next `0` line.
fn dxf_entity_pairs(dxf: &[u8], handle: Handle) -> Vec<(i32, String)> {
    let text = String::from_utf8_lossy(dxf);
    let lines: Vec<&str> = text.lines().collect();
    let pairs: Vec<(i32, String)> = lines
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| (c[0].trim().parse::<i32>().unwrap(), c[1].trim().to_string()))
        .collect();
    let wanted = format!("{:X}", handle.value());
    let mut start = None;
    for (i, (code, value)) in pairs.iter().enumerate() {
        if *code == 5 && value.eq_ignore_ascii_case(&wanted) && i > 0 && pairs[i - 1].0 == 0 {
            start = Some(i - 1);
            break;
        }
    }
    let start = start.expect("entity is in the DXF");
    let end = pairs[start + 1..]
        .iter()
        .position(|(code, _)| *code == 0)
        .map(|p| start + 1 + p)
        .unwrap_or(pairs.len());
    pairs[start..end].to_vec()
}

/// The background-fill group of an MTEXT: the pairs from 90 up to (not
/// including) the first code outside 90/63/421/431/45/441.
fn background_group(pairs: &[(i32, String)]) -> Vec<(i32, String)> {
    let Some(start) = pairs.iter().position(|(code, _)| *code == 90) else {
        return Vec::new();
    };
    pairs[start..]
        .iter()
        .take_while(|(code, _)| matches!(code, 90 | 63 | 421 | 431 | 45 | 441))
        .cloned()
        .collect()
}

fn mtext(doc: &CadDocument, handle: Handle) -> &MText {
    match doc.get_entity(handle) {
        Some(EntityType::MText(text)) => text,
        other => panic!("expected MTEXT, got {other:?}"),
    }
}

// ── M1: DXF background fill group ──────────────────────────────────────────

#[test]
fn m1_dxf_true_color_background_writes_acad_group_in_order() {
    let (doc, handle) =
        masked_mtext_drawing(DxfVersion::AC1018, 3, Color::Rgb { r: 200, g: 200, b: 200 });
    let dxf = DxfWriter::new(&doc).write_to_vec().unwrap();
    let group = background_group(&dxf_entity_pairs(&dxf, handle));
    let codes: Vec<i32> = group.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, vec![90, 63, 421, 45, 441], "AutoCAD's order, 63 and 441 present");
    assert_eq!(group[0].1, "3");
    assert_eq!(group[1].1, "9", "nearest ACI of RGB(200,200,200), as AutoCAD writes it");
    assert_eq!(group[2].1, "13158600");
    assert_eq!(group[3].1.parse::<f64>().unwrap(), 1.1);
    assert_eq!(group[4].1, "0", "441 is written even when the transparency is 0");

    let read = DxfReader::from_reader(Cursor::new(dxf)).unwrap().read().unwrap();
    let text = mtext(&read, handle);
    assert_eq!(text.background_fill_flags, 3);
    assert_eq!(text.background_scale, 1.1);
    assert_eq!(text.background_color, Color::Rgb { r: 200, g: 200, b: 200 });
    assert_eq!(text.background_transparency, 0);
}

#[test]
fn m1_dxf_index_color_background_has_no_true_color() {
    let (doc, handle) = masked_mtext_drawing(DxfVersion::AC1032, 1, Color::Index(5));
    let dxf = DxfWriter::new(&doc).write_to_vec().unwrap();
    let group = background_group(&dxf_entity_pairs(&dxf, handle));
    let codes: Vec<i32> = group.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, vec![90, 63, 45, 441]);
    assert_eq!(group[1].1, "5");

    let read = DxfReader::from_reader(Cursor::new(dxf)).unwrap().read().unwrap();
    assert_eq!(mtext(&read, handle).background_color, Color::Index(5));
}

#[test]
fn m1_dxf_without_background_writes_no_group() {
    let (doc, handle) = masked_mtext_drawing(DxfVersion::AC1018, 0, Color::ByLayer);
    let dxf = DxfWriter::new(&doc).write_to_vec().unwrap();
    assert!(background_group(&dxf_entity_pairs(&dxf, handle)).is_empty());
}

#[test]
fn m1_dxf_before_ac1018_has_no_background_group() {
    let (doc, handle) = masked_mtext_drawing(DxfVersion::AC1015, 1, Color::Index(5));
    let dxf = DxfWriter::new(&doc).write_to_vec().unwrap();
    assert!(background_group(&dxf_entity_pairs(&dxf, handle)).is_empty());
}

// ── M2: R2018 MTEXT repeats the laid-out extents ───────────────────────────

fn bit_string(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:08b}")).collect()
}

/// A non-default bit double (BD code 00, then the raw little-endian double).
fn bd_bits(value: f64) -> String {
    format!("00{}", bit_string(&value.to_le_bytes()))
}

#[test]
fn m2_r2018_mtext_repeats_extents_in_redundant_block() {
    let (mut doc, handle) =
        masked_mtext_drawing(DxfVersion::AC1032, 3, Color::Rgb { r: 200, g: 200, b: 200 });
    if let Some(EntityType::MText(text)) = doc.get_entity_mut(handle) {
        text.extents_width = 12.5;
        text.extents_height = 3.75;
    }
    let read = acadrust::DwgReader::from_stream(Cursor::new(
        acadrust::DwgWriter::write_to_vec(&doc).unwrap(),
    ))
    .read()
    .unwrap();
    let raw = read
        .get_entity(handle)
        .unwrap()
        .common()
        .raw_record
        .clone()
        .expect("reader keeps the record bytes");
    let bits = bit_string(&raw.data);
    // The main fields store height then width; only the R2018 redundant block
    // stores width then height, as AutoCAD writes it (a zero BD is "10").
    let redundant = format!("{}{}", bd_bits(12.5), bd_bits(3.75));
    assert!(bits.contains(&redundant), "redundant extents are written");
    let text = mtext(&read, handle);
    assert_eq!((text.extents_width, text.extents_height), (12.5, 3.75));
    assert_eq!(text.background_fill_flags, 3);
    assert_eq!(text.background_color, Color::Rgb { r: 200, g: 200, b: 200 });
}

// ── M3–M5: references R2007 added, absent from a pre-R2007 drawing ─────────

/// Add `name` to the named-object dictionary `dictionary`, as AutoCAD files
/// hold them (ACAD_MATERIAL: ByLayer/ByBlock/Global, ACAD_VISUALSTYLE: …).
fn add_named(doc: &mut CadDocument, dictionary: Handle, name: &str, make: impl FnOnce(Handle) -> ObjectType) -> Handle {
    let handle = doc.allocate_handle();
    doc.objects.insert(handle, make(handle));
    match doc.objects.get_mut(&dictionary) {
        Some(ObjectType::Dictionary(d)) => d.add_entry(name, handle),
        other => panic!("expected a dictionary, got {other:?}"),
    }
    handle
}

/// A drawing whose model has none of the R2007 references, as one read from
/// an AC1018 file: no current material, no layer material, no visual style
/// on the viewport configurations. The material and visual style records
/// themselves exist (AutoCAD keeps them in an AC1018 file).
fn pre_r2007_model() -> (CadDocument, Handle, Handle, Handle) {
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    let materials = doc.header.acad_material_dict_handle;
    let styles = doc.header.acad_visualstyle_dict_handle;
    let mut ids = Vec::new();
    for name in ["ByLayer", "ByBlock", "Global"] {
        ids.push(add_named(&mut doc, materials, name, |handle| {
            let mut m = Material::new();
            m.handle = handle;
            m.owner = materials;
            m.name = name.to_string();
            ObjectType::Material(m)
        }));
    }
    let wireframe = add_named(&mut doc, styles, "2dWireframe", |handle| {
        let mut v = VisualStyle::new();
        v.handle = handle;
        v.owner = styles;
        v.description = "2dWireframe".to_string();
        ObjectType::VisualStyle(v)
    });
    doc.layers.add(acadrust::tables::Layer::new("WALL")).ok();
    doc.header.current_material_handle = Handle::NULL;
    for layer in doc.layers.iter_mut() {
        layer.material = Handle::NULL;
    }
    for vport in doc.vports.iter_mut() {
        vport.visual_style_handle = Handle::NULL;
    }
    (doc, ids[0], ids[2], wireframe)
}

fn dwg_roundtrip(doc: &CadDocument) -> CadDocument {
    acadrust::DwgReader::from_stream(Cursor::new(acadrust::DwgWriter::write_to_vec(doc).unwrap()))
        .read()
        .unwrap()
}

#[test]
fn m3_r2007_plus_current_material_defaults_to_bylayer() {
    let (doc, by_layer, _, _) = pre_r2007_model();
    let read = dwg_roundtrip(&doc);
    assert_eq!(read.header.current_material_handle, by_layer);
}

#[test]
fn m4_r2007_plus_layer_material_defaults_to_global() {
    let (doc, _, global, _) = pre_r2007_model();
    let read = dwg_roundtrip(&doc);
    assert!(read.layers.iter().count() >= 2);
    for layer in read.layers.iter() {
        assert_eq!(layer.material, global, "layer {}", layer.name);
    }
}

#[test]
fn m5_r2007_plus_vport_visual_style_defaults_to_2d_wireframe() {
    let (doc, _, _, wireframe) = pre_r2007_model();
    let read = dwg_roundtrip(&doc);
    assert!(read.vports.iter().count() >= 1);
    for vport in read.vports.iter() {
        assert_eq!(vport.visual_style_handle, wireframe, "vport {}", vport.name);
    }
}

#[test]
fn m3_m5_existing_references_are_kept() {
    let (mut doc, _, global, wireframe) = pre_r2007_model();
    let by_block = match doc.objects.get(&doc.header.acad_material_dict_handle) {
        Some(ObjectType::Dictionary(d)) => d.get("ByBlock").unwrap(),
        _ => unreachable!(),
    };
    doc.header.current_material_handle = by_block;
    for layer in doc.layers.iter_mut() {
        layer.material = by_block;
    }
    let read = dwg_roundtrip(&doc);
    assert_eq!(read.header.current_material_handle, by_block);
    for layer in read.layers.iter() {
        assert_eq!(layer.material, by_block);
        assert_ne!(layer.material, global);
    }
    let _ = wireframe;
}

// ── M6: R2010+ VISUALSTYLE without the down-level marker ──────────────────

const SAVED_BY_VERSION: &str = "AcDbSavedByObjectVersion";

fn marker_count(doc: &CadDocument, handle: Handle) -> usize {
    doc.object_xdata
        .get(&handle)
        .map(|x| {
            x.records()
                .iter()
                .flat_map(|r| r.values.iter())
                .filter(|v| matches!(v, acadrust::xdata::XDataValue::String(s) if s == SAVED_BY_VERSION))
                .count()
        })
        .unwrap_or(0)
}

/// A visual style as read from an AC1018 file: AutoCAD files it in the
/// pre-R2010 layout with the ACAD `AcDbSavedByObjectVersion` marker.
fn down_level_visual_style(version: DxfVersion) -> (CadDocument, Handle) {
    let mut doc = CadDocument::with_version(version);
    let styles = doc.header.acad_visualstyle_dict_handle;
    let handle = add_named(&mut doc, styles, "2dWireframe", |handle| {
        let mut v = VisualStyle::new();
        v.handle = handle;
        v.owner = styles;
        v.description = "2dWireframe".to_string();
        ObjectType::VisualStyle(v)
    });
    let mut marker = acadrust::xdata::ExtendedDataRecord::new("ACAD");
    marker.add_value(acadrust::xdata::XDataValue::String(SAVED_BY_VERSION.to_string()));
    marker.add_value(acadrust::xdata::XDataValue::Integer16(0));
    let mut xdata = acadrust::xdata::ExtendedData::default();
    xdata.add_record(marker);
    doc.object_xdata.insert(handle, xdata);
    (doc, handle)
}

#[test]
fn m6_r2018_visual_style_drops_down_level_marker() {
    let (doc, handle) = down_level_visual_style(DxfVersion::AC1032);
    let read = dwg_roundtrip(&doc);
    assert!(matches!(read.objects.get(&handle), Some(ObjectType::VisualStyle(_))));
    assert_eq!(marker_count(&read, handle), 0, "an R2010+ record carries no marker");
}

#[test]
fn m6_r2004_visual_style_keeps_one_marker() {
    let (doc, handle) = down_level_visual_style(DxfVersion::AC1018);
    let read = dwg_roundtrip(&doc);
    assert!(matches!(read.objects.get(&handle), Some(ObjectType::VisualStyle(_))));
    assert_eq!(marker_count(&read, handle), 1, "the pre-R2010 layout keeps exactly one marker");
}

#[test]
fn m6_visual_style_read_from_ac1018_and_saved_as_ac1032_drops_marker() {
    // As for c001: the AC1018 reader keeps the marker (verbatim EED block and
    // decoded record); saving the drawing as AC1032 must not carry it over.
    let (doc, handle) = down_level_visual_style(DxfVersion::AC1018);
    let mut read = dwg_roundtrip(&doc);
    assert_eq!(marker_count(&read, handle), 1);
    read.version = DxfVersion::AC1032;
    let upgraded = dwg_roundtrip(&read);
    assert!(matches!(upgraded.objects.get(&handle), Some(ObjectType::VisualStyle(_))));
    assert_eq!(marker_count(&upgraded, handle), 0);
}
