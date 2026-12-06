//! AWE (T566): faster DWG reading must not change what is read or saved.
//!
//! The reader now decodes object EED in parallel and keeps a smaller as-read
//! image of objects; these drawings check that object and entity EED come back
//! the same, save after save, and that nothing moves between the two stores.

use acadrust::entities::{EntityType, Line};
use acadrust::objects::{ObjectType, XRecord};
use acadrust::types::{DxfVersion, Handle, Vector3};
use acadrust::xdata::{ExtendedData, ExtendedDataRecord, XDataValue};
use acadrust::{CadDocument, DwgReader, DwgWriter};
use std::io::Cursor;

fn dwg_roundtrip(doc: &CadDocument) -> CadDocument {
    DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(doc).unwrap()))
        .read()
        .unwrap()
}

fn xdata(values: Vec<XDataValue>) -> ExtendedData {
    let mut record = ExtendedDataRecord::new("ACAD");
    for value in values {
        record.add_value(value);
    }
    let mut xdata = ExtendedData::default();
    xdata.add_record(record);
    xdata
}

fn object_values(i: usize) -> Vec<XDataValue> {
    vec![
        XDataValue::String(format!("record {i}")),
        XDataValue::Integer16(i as i16),
        XDataValue::Real(i as f64 * 0.5),
    ]
}

/// `count` XRECORDs under the named object dictionary, each with its own
/// ACAD extended data, and one LINE with extended data of its own.
fn drawing(version: DxfVersion, count: usize) -> (CadDocument, Vec<Handle>, Handle) {
    let mut doc = CadDocument::with_version(version);
    let dictionary = doc.header.named_objects_dict_handle;
    let mut handles = Vec::new();
    for i in 0..count {
        let handle = doc.allocate_handle();
        let mut record = XRecord::named(format!("T566_{i}"));
        record.handle = handle;
        record.owner = dictionary;
        doc.objects.insert(handle, ObjectType::XRecord(record));
        match doc.objects.get_mut(&dictionary) {
            Some(ObjectType::Dictionary(d)) => d.add_entry(&format!("T566_{i}"), handle),
            other => panic!("expected a dictionary, got {other:?}"),
        }
        doc.object_xdata.insert(handle, xdata(object_values(i)));
        handles.push(handle);
    }
    let mut line = Line::from_points(Vector3::ZERO, Vector3::new(10.0, 0.0, 0.0));
    line.common.extended_data = xdata(vec![XDataValue::String("line".to_string())]);
    let line = doc.add_entity(EntityType::Line(line)).unwrap();
    (doc, handles, line)
}

fn assert_same_eed(read: &CadDocument, handles: &[Handle], line: Handle) {
    for (i, handle) in handles.iter().enumerate() {
        let record = read
            .object_xdata
            .get(handle)
            .and_then(|x| x.get_record("ACAD"))
            .unwrap_or_else(|| panic!("object {i} lost its EED"));
        assert_eq!(record.values, object_values(i), "object {i}");
    }
    assert!(
        !read.object_xdata.contains_key(&line),
        "entity EED stays on the entity"
    );
    let entity = read.get_entity(line).expect("line read back");
    assert_eq!(
        entity.common().extended_data.get_record("ACAD").unwrap().values,
        vec![XDataValue::String("line".to_string())]
    );
}

#[test]
fn object_and_entity_eed_survive_repeated_saves() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        // Enough owners for the parallel decode to split the work.
        let (doc, handles, line) = drawing(version, 600);
        let first = dwg_roundtrip(&doc);
        assert_same_eed(&first, &handles, line);
        let second = dwg_roundtrip(&first);
        assert_same_eed(&second, &handles, line);
        assert_eq!(
            first.object_xdata, second.object_xdata,
            "{version:?}: a second save changes no object EED"
        );
        assert_eq!(
            DwgWriter::write_to_vec(&first).unwrap(),
            DwgWriter::write_to_vec(&second).unwrap(),
            "{version:?}: saving the re-read drawing gives the same bytes"
        );
    }
}
