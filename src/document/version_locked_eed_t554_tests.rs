//! AWE (T554): `CadDocument::version_locked_eed`.

use super::*;
use crate::objects::Dictionary;
use crate::xdata::{ExtendedData, ExtendedDataRecord};

/// A document read from `source` with one dictionary carrying two EED
/// blocks: `ACAD` decoded into a record, `AWE_RAW` not decodable.
fn document(source: DxfVersion) -> (CadDocument, Handle) {
    let mut doc = CadDocument::new();
    doc.dwg_source_version = Some(source);
    let mut app = AppId::new("AWE_RAW");
    app.handle = doc.allocate_handle();
    doc.app_ids.add(app).unwrap();
    let acad = doc.app_ids.get("ACAD").unwrap().handle.value();
    let raw = doc.app_ids.get("AWE_RAW").unwrap().handle.value();
    let mut dictionary = Dictionary::new();
    dictionary.handle = doc.allocate_handle();
    let handle = dictionary.handle;
    doc.objects
        .insert(handle, ObjectType::Dictionary(dictionary));
    doc.eed_by_handle
        .insert(handle, vec![(acad, vec![70, 7, 0]), (raw, vec![0xFF, 1])]);
    let mut record = ExtendedDataRecord::new("ACAD");
    record.add_value(XDataValue::Integer16(7));
    let mut xdata = ExtendedData::default();
    xdata.add_record(record);
    doc.object_xdata.insert(handle, xdata);
    (doc, handle)
}

#[test]
fn undecoded_blocks_are_lost_only_across_string_encodings() {
    let (doc, handle) = document(DxfVersion::AC1032);
    assert_eq!(
        doc.version_locked_eed(DxfVersion::AC1018),
        vec![(handle, "AWE_RAW".to_owned())]
    );
    assert!(doc.version_locked_eed(DxfVersion::AC1015).len() == 1);
    // Same string encoding: the verbatim blocks are written as they are.
    assert!(doc.version_locked_eed(DxfVersion::AC1024).is_empty());
    assert!(doc.version_locked_eed(DxfVersion::AC1021).is_empty());

    let (doc, _) = document(DxfVersion::AC1018);
    assert_eq!(doc.version_locked_eed(DxfVersion::AC1032).len(), 1);
    assert!(doc.version_locked_eed(DxfVersion::AC1015).is_empty());
}

#[test]
fn unregistered_applications_and_documents_not_read_from_dwg_are_not_listed() {
    let (mut doc, handle) = document(DxfVersion::AC1032);
    // An APPID handle the drawing does not have: dropped by every save.
    doc.eed_by_handle.insert(handle, vec![(0xDEAD, vec![0xFF])]);
    assert!(doc.version_locked_eed(DxfVersion::AC1018).is_empty());

    let (mut doc, _) = document(DxfVersion::AC1032);
    doc.dwg_source_version = None;
    assert!(doc.version_locked_eed(DxfVersion::AC1018).is_empty());
}
