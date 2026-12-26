// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! AWE CAD (T275) regression tests for saving to another DWG version (see
//! `AWE-CHANGES.md`, "T275 changes").
//!
//! - E2 / R10: a custom object kept as source bytes no longer blocks a save
//!   to another version; it is written as a proxy object that carries the
//!   class data in the source format, and left out (reported) only when it
//!   cannot be kept.
//! - E1a: an R13/R14 drawing saved as R2000+ gets the paper-space layout,
//!   `ACAD_PLOTSTYLENAME` and `ACAD_PLOTSETTINGS` every R2000+ drawing has.
//!
//! Drawings are built in code, or come from the public DATATABLE fixture in
//! `tests/datatable/` (no customer content).

use std::io::Cursor;

use acadrust::classes::DxfClass;
use acadrust::io::dwg::dwg_stream_readers::{
    handle_reader::read_handles, merged_reader::DwgMergedReader, object_reader::DwgObjectReader,
};
use acadrust::io::dwg::dwg_stream_writers::bit_writer::DwgBitWriter;
use acadrust::io::dwg::dwg_version::DwgVersion;
use acadrust::objects::{
    ClassObject, ClassObjectData, Dictionary, ObjectType, ProxyObjectReference, ProxyPayload,
    ProxyReferenceKind, RegisteredClassObject,
};
use acadrust::{
    CadDocument, CustomObjectDropReason, CustomObjectReport, CustomObjectSave, DwgReader,
    DwgWriter, DxfVersion, Handle,
};

const CLASS: &str = "AWE_T275_OBJECT";
const KEY: &str = "AWE_T275";
const PAYLOAD: [u8; 3] = [0xA5, 0x5A, 0xF0];
const PAYLOAD_BITS: u32 = 20;
/// Data-format number of DWG 2004 (AC1018) class data in a proxy.
const AC1018_FORMAT: i32 = 25;
const TABLE_KEY: &str = "Review93DATATABLE";

fn read(bytes: Vec<u8>) -> CadDocument {
    DwgReader::from_stream(Cursor::new(bytes))
        .read()
        .expect("read dwg")
}

fn write(document: &CadDocument, version: DxfVersion) -> Vec<u8> {
    let mut copy = document.clone();
    copy.version = version;
    DwgWriter::write_to_vec(&copy).expect("write dwg")
}

fn root(document: &CadDocument) -> &Dictionary {
    match document
        .objects
        .get(&document.header.named_objects_dict_handle)
    {
        Some(ObjectType::Dictionary(root)) => root,
        other => panic!("root dictionary missing: {other:?}"),
    }
}

fn report(document: &CadDocument, handle: Handle, target: DxfVersion) -> CustomObjectReport {
    document
        .custom_object_saves(target)
        .into_iter()
        .find(|report| report.handle == handle)
        .expect("custom object reported")
}

fn leading_bits(payload: &ProxyPayload, count: u32) -> Vec<bool> {
    let data = payload.data();
    (0..count as usize)
        .map(|bit| {
            data.get(bit / 8)
                .is_some_and(|byte| byte & (0x80 >> (bit % 8)) != 0)
        })
        .collect()
}

/// A drawing saved as `version` and read back, holding one object of a
/// class the reader does not know (so it keeps the record bytes).
fn custom_object_drawing(version: DxfVersion) -> (CadDocument, Handle, Handle) {
    let mut document = CadDocument::new();
    document
        .classes
        .add_or_update(DxfClass::new(CLASS, "AweT275Object"));
    let root = document.header.named_objects_dict_handle;
    let layer = document.layers.get("0").expect("layer 0").handle;
    let handle = document.allocate_handle();
    document.objects.insert(
        handle,
        ObjectType::RegisteredClass(RegisteredClassObject {
            handle,
            owner: root,
            reactors: vec![root],
            xdictionary_handle: None,
            dxf_name: CLASS.into(),
            cpp_class_name: "AweT275Object".into(),
            properties: Vec::new(),
            payload: ProxyPayload::from_bits(&PAYLOAD, PAYLOAD_BITS),
            object_ids: vec![ProxyObjectReference {
                handle: layer,
                kind: ProxyReferenceKind::SoftPointer,
            }],
            raw_dwg_data: None,
            raw_dwg_handle_bits: 0,
            raw_dwg_version: None,
        }),
    );
    if let Some(ObjectType::Dictionary(root)) = document.objects.get_mut(&root) {
        root.add_entry(KEY, handle);
    }
    (read(write(&document, version)), handle, layer)
}

fn assert_proxy_of_2004_object(document: &CadDocument, handle: Handle, layer: Handle) {
    let Some(ObjectType::ProxyObject(proxy)) = document.objects.get(&handle) else {
        panic!(
            "custom object must be kept as a proxy, got {:?}",
            document.objects.get(&handle)
        );
    };
    let class = document.classes.get_by_name(CLASS).expect("class kept");
    assert_eq!(proxy.class_id, i32::from(class.class_number));
    assert_eq!(proxy.dwg_version, AC1018_FORMAT);
    assert!(!proxy.from_dxf);
    assert_eq!(
        leading_bits(&proxy.payload, PAYLOAD_BITS),
        leading_bits(
            &ProxyPayload::from_bits(&PAYLOAD, PAYLOAD_BITS),
            PAYLOAD_BITS
        ),
        "class data must be carried unchanged"
    );
    assert!(proxy.payload.bit_count >= PAYLOAD_BITS && proxy.payload.bit_count - PAYLOAD_BITS < 8);
    assert_eq!(proxy.text_payload.bit_count, 0);
    assert_eq!(
        proxy.object_ids,
        vec![ProxyObjectReference {
            handle: layer,
            kind: ProxyReferenceKind::SoftPointer,
        }]
    );
    assert_eq!(proxy.owner, document.header.named_objects_dict_handle);
    assert_eq!(root(document).get(KEY), Some(handle));
}

// ── E2: custom objects ───────────────────────────────────────────────

#[test]
fn custom_object_from_2004_is_kept_as_a_proxy_in_2018() {
    let (document, handle, layer) = custom_object_drawing(DxfVersion::AC1018);
    let Some(ObjectType::Unknown {
        type_name,
        raw_dwg_version,
        ..
    }) = document.objects.get(&handle)
    else {
        panic!("the reader must keep the unknown class as source bytes");
    };
    assert_eq!(type_name, CLASS);
    assert_eq!(*raw_dwg_version, Some(DxfVersion::AC1018));

    let report = report(&document, handle, DxfVersion::AC1032);
    assert_eq!(report.class_name, CLASS);
    assert_eq!(report.save, CustomObjectSave::Proxy);

    // Used to fail: "Cannot encode custom object ... compatible raw DWG data
    // is required".
    let saved = read(write(&document, DxfVersion::AC1032));
    assert_proxy_of_2004_object(&saved, handle, layer);

    // The proxy keeps naming the 2004 format through later saves to other
    // versions.
    for version in [DxfVersion::AC1015, DxfVersion::AC1032] {
        let again = read(write(&saved, version));
        assert_proxy_of_2004_object(&again, handle, layer);
    }
    // AWE (T572): saved to that very format (2004) the proxy is the class's
    // own record again (`native_type_for_proxy`, T318: the reference CAD
    // application writes such proxies so), the record the 2004 file held.
    let native = read(write(&saved, DxfVersion::AC1018));
    let raw = |document: &CadDocument| match document.objects.get(&handle) {
        Some(ObjectType::Unknown {
            type_name,
            raw_dwg_data: Some(raw),
            raw_dwg_version: Some(DxfVersion::AC1018),
            ..
        }) if type_name == CLASS => raw.clone(),
        other => panic!("expected the 2004 record of {CLASS}, got {other:?}"),
    };
    assert_eq!(raw(&native), raw(&document));
    assert_eq!(root(&native).get(KEY), Some(handle));
    let again = read(write(&native, DxfVersion::AC1032));
    assert_proxy_of_2004_object(&again, handle, layer);
}

#[test]
fn custom_object_saved_to_its_own_version_keeps_its_bytes() {
    let (document, handle, _) = custom_object_drawing(DxfVersion::AC1018);
    let raw = |document: &CadDocument| match document.objects.get(&handle) {
        Some(ObjectType::Unknown {
            raw_dwg_data: Some(raw),
            ..
        }) => raw.clone(),
        other => panic!("expected source bytes, got {other:?}"),
    };
    assert_eq!(
        report(&document, handle, DxfVersion::AC1018).save,
        CustomObjectSave::Verbatim
    );
    let saved = read(write(&document, DxfVersion::AC1018));
    assert_eq!(raw(&saved), raw(&document));
    assert_eq!(root(&saved).get(KEY), Some(handle));
}

#[test]
fn custom_object_without_a_class_entry_is_reported_and_left_out() {
    let (mut document, handle, _) = custom_object_drawing(DxfVersion::AC1018);
    // A class table that lost the entry (damaged file): a proxy could not
    // name the class.
    let mut classes = acadrust::classes::DxfClassCollection::new();
    for class in document.classes.iter() {
        if !class.dxf_name.eq_ignore_ascii_case(CLASS) {
            classes.add_or_update(class.clone());
        }
    }
    document.classes = classes;
    assert_eq!(
        report(&document, handle, DxfVersion::AC1032).save,
        CustomObjectSave::Dropped(CustomObjectDropReason::NoClass)
    );
    assert!(document.has_version_locked_data(DxfVersion::AC1032));
    let saved = read(write(&document, DxfVersion::AC1032));
    assert!(!saved.objects.contains_key(&handle));
    assert_eq!(root(&saved).get(KEY), None);
}

// ── R10: DATATABLE with a cell type that has no codec ───────────────

fn datatable_handle(document: &CadDocument) -> Handle {
    *document
        .objects
        .iter()
        .find(|(_, object)| {
            matches!(
                object,
                ObjectType::ClassObject(ClassObject {
                    data: ClassObjectData::DataTable(_),
                    ..
                })
            )
        })
        .expect("native DATATABLE")
        .0
}

fn datatable_record(bytes: &[u8], version: DxfVersion, handle: Handle) -> DwgMergedReader {
    let mut reader = DwgReader::from_stream(Cursor::new(bytes));
    let header = reader.read_file_header().unwrap();
    let handles =
        read_handles(&reader.get_section_buffer("AcDb:Handles", &header).unwrap()).unwrap();
    let offset = handles[&handle.value()];
    let objects = DwgObjectReader::new(
        reader
            .get_section_buffer("AcDb:AcDbObjects", &header)
            .unwrap(),
        version,
        handles,
    )
    .unwrap();
    let (code, mut record) = objects.read_record_at(offset as usize).unwrap();
    objects.read_common_non_entity_data(&mut record, code);
    record
}

/// The fixture's DATATABLE, saved as `version`, with its first column
/// retyped to SoftOwnerId (7): the reader has no codec for it and keeps the
/// record bytes, as it did for the type 6 of `leaders-ac1018.dwg` (R10) before
/// T738.
fn datatable_without_codec(version: DxfVersion, dwg_version: DwgVersion) -> (CadDocument, Handle) {
    let native = DwgReader::from_stream(Cursor::new(
        include_bytes!("datatable/point_object_id.dwg").as_slice(),
    ))
    .read()
    .unwrap();
    let handle = datatable_handle(&native);
    let bytes = if version == DxfVersion::AC1032 {
        include_bytes!("datatable/point_object_id.dwg").to_vec()
    } else {
        write(&native, version)
    };
    let mut document = read(bytes.clone());
    assert_eq!(document.dwg_source_version, Some(version));
    let mut record = datatable_record(&bytes, version, handle);
    assert_eq!(record.read_bit_short(), 2);
    assert_eq!(record.read_bit_long(), 2);
    assert_eq!(record.read_bit_long(), 1);
    assert_eq!(record.read_variable_text(), "");
    let type_position = record.position_in_bits();
    assert_eq!(record.read_bit_long(), 4);
    let end = record.position_in_bits();
    let raw = record.raw_merged_data();
    let mut patch = DwgBitWriter::new(dwg_version, version);
    patch.write_bytes(&raw);
    patch.set_position_in_bits(type_position);
    patch.write_bit_long(7);
    assert_eq!(patch.position_in_bits(), end, "the patch keeps the framing");
    patch.set_position_in_bits(raw.len() as i64 * 8);
    let raw = patch.into_bytes();
    let owner = document.header.named_objects_dict_handle;
    document.objects.insert(
        handle,
        ObjectType::Unknown {
            type_name: "DATATABLE".into(),
            handle,
            owner,
            raw_dxf_codes: None,
            raw_dwg_data: Some(raw),
            raw_dwg_handle_bits: record.get_handle_bits(),
            raw_dwg_version: Some(version),
        },
    );
    (document, handle)
}

#[test]
fn datatable_without_codec_saves_from_2004_to_2018_as_a_proxy() {
    let (document, handle) = datatable_without_codec(DxfVersion::AC1018, DwgVersion::AC18);
    let report = report(&document, handle, DxfVersion::AC1032);
    assert_eq!(report.class_name, "DATATABLE");
    assert_eq!(report.save, CustomObjectSave::Proxy);

    let saved = read(write(&document, DxfVersion::AC1032));
    let Some(ObjectType::ProxyObject(proxy)) = saved.objects.get(&handle) else {
        panic!(
            "DATATABLE must be kept as a proxy, got {:?}",
            saved.objects.get(&handle)
        );
    };
    let class = saved.classes.get_by_name("DATATABLE").expect("class kept");
    assert_eq!(proxy.class_id, i32::from(class.class_number));
    assert_eq!(proxy.dwg_version, AC1018_FORMAT);
    assert!(proxy.payload.bit_count > 0);
    assert_eq!(root(&saved).get(TABLE_KEY), Some(handle));
}

#[test]
fn datatable_with_string_stream_is_kept_as_a_proxy_in_a_2004_save() {
    let (document, handle) = datatable_without_codec(DxfVersion::AC1032, DwgVersion::AC24);
    // AWE (T545): the 2018 record keeps its column names in the string
    // stream; a 2004 proxy carries them inline after the class data, framed
    // as T293 writes them, so the object is kept.
    let kept = report(&document, handle, DxfVersion::AC1018);
    assert_eq!(kept.save, CustomObjectSave::Proxy);
    let saved = read(write(&document, DxfVersion::AC1018));
    let Some(ObjectType::ProxyObject(proxy)) = saved.objects.get(&handle) else {
        panic!(
            "DATATABLE must be kept as a proxy, got {:?}",
            saved.objects.get(&handle)
        );
    };
    let class = saved.classes.get_by_name("DATATABLE").expect("class kept");
    assert_eq!(proxy.class_id, i32::from(class.class_number));
    assert!(proxy.payload.bit_count > 0);
    assert_eq!(root(&saved).get(TABLE_KEY), Some(handle));
    // R13/R14 proxies have no place for the strings: still left out.
    assert_eq!(
        report(&document, handle, DxfVersion::AC1014).save,
        CustomObjectSave::Dropped(CustomObjectDropReason::TextStream)
    );
}

// ── E1a: R13/R14 drawings saved as R2000+ ───────────────────────────

/// A drawing read from R14 with only what an R14 file has: no paper-space
/// layout, no plot style dictionary, no plot settings dictionary and no
/// plot style on its layers.
fn r14_drawing() -> CadDocument {
    let mut document = read(write(&CadDocument::new(), DxfVersion::AC1014));
    assert_eq!(document.dwg_source_version, Some(DxfVersion::AC1014));
    let paper = document
        .block_records
        .get("*Paper_Space")
        .expect("paper space")
        .handle;
    let root_handle = document.header.named_objects_dict_handle;
    let mut removed: Vec<Handle> = document
        .objects
        .iter()
        .filter(|(_, object)| match object {
            ObjectType::DictionaryWithDefault(_) | ObjectType::PlaceHolder(_) => true,
            ObjectType::Layout(layout) => layout.block_record == paper,
            _ => false,
        })
        .map(|(handle, _)| *handle)
        .collect();
    if let Some(settings) = root(&document).get("ACAD_PLOTSETTINGS") {
        removed.push(settings);
    }
    for handle in &removed {
        document.objects.remove(handle);
    }
    for object in document.objects.values_mut() {
        if let ObjectType::Dictionary(dictionary) = object {
            dictionary
                .entries
                .retain(|(_, handle)| !removed.contains(handle));
            if dictionary.handle == root_handle {
                dictionary.entries.retain(|(name, _)| {
                    name != "ACAD_PLOTSTYLENAME" && name != "ACAD_PLOTSETTINGS"
                });
            }
        }
    }
    document
        .block_records
        .get_mut("*Paper_Space")
        .expect("paper space")
        .layout = Handle::NULL;
    for layer in document.layers.iter_mut() {
        layer.plotstyle_handle = Handle::NULL;
    }
    document
}

#[test]
fn r14_drawing_saved_as_r2000_or_later_gets_the_r2000_objects() {
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1032] {
        let saved = read(write(&r14_drawing(), version));
        let root = root(&saved);

        let styles = root
            .get("ACAD_PLOTSTYLENAME")
            .unwrap_or_else(|| panic!("{version:?}: ACAD_PLOTSTYLENAME missing"));
        let Some(ObjectType::DictionaryWithDefault(styles)) = saved.objects.get(&styles) else {
            panic!("{version:?}: ACAD_PLOTSTYLENAME is not a dictionary with default");
        };
        let normal = styles.default_handle;
        assert_eq!(styles.entries, vec![("Normal".to_string(), normal)]);
        assert!(matches!(
            saved.objects.get(&normal),
            Some(ObjectType::PlaceHolder(_))
        ));
        for layer in saved.layers.iter() {
            assert_eq!(
                layer.plotstyle_handle, normal,
                "{version:?}: layer {}",
                layer.name
            );
        }

        let settings = root
            .get("ACAD_PLOTSETTINGS")
            .unwrap_or_else(|| panic!("{version:?}: ACAD_PLOTSETTINGS missing"));
        assert!(matches!(
            saved.objects.get(&settings),
            Some(ObjectType::Dictionary(_))
        ));

        let paper = saved
            .block_records
            .get("*Paper_Space")
            .expect("paper space");
        let Some(ObjectType::Layout(layout)) = saved.objects.get(&paper.layout) else {
            panic!("{version:?}: *Paper_Space has no layout");
        };
        assert_eq!(layout.block_record, paper.handle);
        assert_eq!(layout.name, "Layout1");
        assert_eq!(layout.tab_order, 1);
        let layouts = root.get("ACAD_LAYOUT").expect("ACAD_LAYOUT");
        let Some(ObjectType::Dictionary(layouts)) = saved.objects.get(&layouts) else {
            panic!("ACAD_LAYOUT is not a dictionary");
        };
        assert_eq!(layouts.get("Layout1"), Some(paper.layout));
        assert!(layouts.get("Model").is_some());

        for class in ["ACDBDICTIONARYWDFLT", "ACDBPLACEHOLDER", "LAYOUT"] {
            assert!(saved.classes.contains(class), "{version:?}: class {class}");
        }
    }
}

#[test]
fn r14_drawing_saved_as_r14_is_not_given_r2000_objects() {
    let saved = read(write(&r14_drawing(), DxfVersion::AC1014));
    assert_eq!(root(&saved).get("ACAD_PLOTSTYLENAME"), None);
    assert!(saved
        .layers
        .iter()
        .all(|layer| layer.plotstyle_handle.is_null()));
}
