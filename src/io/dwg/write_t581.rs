//! AWE (T581): DWG saves of what the E8 drawings keep as source bytes
//! (unlisted raw records across versions) and of tables linked to a data
//! link (cell linked-data flags, DATALINK). Synthetic drawings only.

use std::io::Cursor;

use crate::document::CadDocument;
use crate::entities::{EntityType, Line, Table, TableCell};
use crate::io::dwg::dwg_stream_writers::DwgMergedWriter;
use crate::io::dwg::{DwgReader, DwgVersion, DwgWriter};
use crate::objects::{ClassObject, ClassObjectData, DataLink, DataLinkCustomData, ObjectType};
use crate::types::{DxfVersion, Handle, Vector3};

const VERSIONS: [DxfVersion; 6] = [
    DxfVersion::AC1015,
    DxfVersion::AC1018,
    DxfVersion::AC1021,
    DxfVersion::AC1024,
    DxfVersion::AC1027,
    DxfVersion::AC1032,
];

fn strict(bytes: Vec<u8>) -> crate::io::read::ReadOutcome {
    DwgReader::from_stream(Cursor::new(bytes))
        .read_with_stats()
        .expect("strict read")
}

fn write_as(document: &CadDocument, version: DxfVersion) -> Vec<u8> {
    let mut document = document.clone();
    document.version = version;
    DwgWriter::write_to_vec(&document).expect("write")
}

/// A record of fixed type `type_code` holding only its handle and an empty
/// EED list. As a LAYER record (0x33) it does not decode, and the layer
/// control does not list it: the reader keeps it as an unlisted raw record
/// (`unlisted-record-unreadable`), as E8 drawings carry such records.
fn handle_only_record(version: DxfVersion, type_code: i16, handle: Handle) -> (Vec<u8>, i64) {
    let mut writer = DwgMergedWriter::new(DwgVersion::from_dxf_version(version).unwrap(), version);
    writer.write_object_type(type_code);
    if version < DxfVersion::AC1024 {
        writer.save_position_for_size();
    }
    writer.main_mut().write_handle_undefined(handle.value());
    writer.write_bit_short(0); // end of EED
    let raw = writer.merge();
    let handle_bits = raw.len() as i64 * 8 - writer.handle_start_bits();
    (raw, handle_bits)
}

/// A drawing read from a `version` DWG with a LINE, two unlisted raw LAYER
/// records and one AcDbFontTableRecord.
fn drawing_with_unlisted_raw_records(version: DxfVersion) -> (CadDocument, Line, Vec<Handle>) {
    let mut document = CadDocument::with_version(version);
    document.dwg_source_version = Some(version);
    let line = Line::from_coords(0.0, 0.0, 0.0, 10.0, 5.0, 0.0);
    document.add_entity(EntityType::Line(line.clone())).unwrap();
    let mut layers = Vec::new();
    for type_code in [0x33i16, 0x33, 0x37] {
        let handle = document.allocate_handle();
        let (raw, handle_bits) = handle_only_record(version, type_code, handle);
        document.objects.insert(
            handle,
            ObjectType::Unknown {
                type_name: format!("TYPE{type_code}"),
                handle,
                owner: Handle::NULL,
                raw_dxf_codes: None,
                raw_dwg_data: Some(raw),
                raw_dwg_handle_bits: handle_bits,
                raw_dwg_version: Some(version),
            },
        );
        if type_code == 0x33 {
            layers.push(handle);
        }
    }
    let read = strict(DwgWriter::write_to_vec(&document).expect("write"));
    (read.document, line, layers)
}

/// The unlisted raw records were written back on a same-version save only
/// and silently left out on every version change, while the host's save
/// plan reported nothing. They are now kept between R2013 and R2018 (same
/// record format) and `unlisted_raw_records_dropped` names every one a save
/// leaves out, by record class.
#[test]
fn unlisted_raw_records_move_between_r2013_and_r2018_and_are_reported_elsewhere() {
    for source in VERSIONS {
        let (document, line, layers) = drawing_with_unlisted_raw_records(source);
        let fonts = document.font_table_records();
        assert_eq!(fonts.len(), 1, "{source:?}");
        for handle in &layers {
            assert!(document.is_unlisted_record(*handle), "{source:?}");
            let (type_code, _) = &document.raw_records[&handle.value()];
            assert_eq!(*type_code, 0x33, "{source:?}");
        }
        for target in VERSIONS {
            let label = format!("{source:?} -> {target:?}");
            let portable = source == target
                || (matches!(source, DxfVersion::AC1027 | DxfVersion::AC1032)
                    && matches!(target, DxfVersion::AC1027 | DxfVersion::AC1032));
            let dropped = document.unlisted_raw_records_dropped(target);
            if portable {
                assert!(dropped.is_empty(), "{label}: {dropped:?}");
            } else {
                let mut expected: Vec<(Handle, String)> = layers
                    .iter()
                    .map(|h| (*h, "AcDbLayerTableRecord".to_string()))
                    .chain(
                        fonts
                            .iter()
                            .map(|h| (*h, "AcDbFontTableRecord".to_string())),
                    )
                    .collect();
                expected.sort_by_key(|(h, _)| h.value());
                assert_eq!(dropped, expected, "{label}");
            }

            let saved = strict(write_as(&document, target));
            let back = &saved.document;
            assert!(
                back.entities().any(|e| matches!(e, EntityType::Line(l)
                    if l.start == line.start && l.end == line.end)),
                "{label}"
            );
            for handle in layers.iter().chain(fonts.iter()) {
                assert_eq!(
                    back.raw_records.contains_key(&handle.value()),
                    portable,
                    "{label} {handle:?}"
                );
                assert_eq!(back.is_unlisted_record(*handle), portable, "{label}");
            }
            if portable {
                // Byte for byte, and still reported nowhere.
                for handle in &layers {
                    assert_eq!(
                        back.raw_records[&handle.value()].1.data,
                        document.raw_records[&handle.value()].1.data,
                        "{label}"
                    );
                }
                assert!(
                    back.unlisted_raw_records_dropped(target).is_empty(),
                    "{label}"
                );
            }
        }
    }
}

fn data_link(owner: Handle) -> DataLink {
    DataLink {
        data_adapter: "AcExcel".into(),
        description: "T581".into(),
        tooltip: "tip".into(),
        connection_string: "C:\\data\\t581.xlsx!Sheet1".into(),
        option: 2,
        update_option: 1179649,
        flags: 1,
        year: 2026,
        month: 12,
        day: 6,
        hour: 9,
        minute: 30,
        second: 15,
        millisecond: 250,
        path_option: 1,
        status_flags: 0,
        update_status: String::new(),
        custom_data: vec![DataLinkCustomData {
            target: Handle::NULL,
            value: "custom".into(),
        }],
        hard_owner: owner,
    }
}

/// A table of 2 x 3 cells whose first row is linked to a DATALINK. Cell
/// (0, 0) carries flags 3 as E8 w0010 stores them, (0, 1) a cell linked in
/// memory (no source flags), (1, 0) an unlinked cell with another bit set.
fn drawing_with_linked_table(version: DxfVersion) -> (CadDocument, Handle, Handle) {
    let mut document = CadDocument::with_version(version);
    let link_handle = document.allocate_handle();
    document.objects.insert(
        link_handle,
        ObjectType::ClassObject(ClassObject {
            handle: link_handle,
            owner: document.header.named_objects_dict_handle,
            reactors: Vec::new(),
            xdictionary_handle: None,
            data: ClassObjectData::DataLink(data_link(Handle::NULL)),
        }),
    );
    let mut table = Table::new(Vector3::new(1.0, 2.0, 0.0), 2, 3);
    for (row, texts) in [["A", "B", "C"], ["1", "2", "3"]].iter().enumerate() {
        for (column, text) in texts.iter().enumerate() {
            table.rows[row].cells[column] = TableCell::text(text);
        }
    }
    for column in 0..2 {
        let cell = &mut table.rows[0].cells[column];
        cell.has_linked_data = true;
        cell.data_link_handle = Some(link_handle);
        cell.data_link_rows = 32;
        cell.data_link_columns = 3;
    }
    table.rows[0].cells[0].linked_data_field = 3;
    table.rows[1].cells[0].linked_data_field = 2;
    let table_handle = document
        .add_entity(EntityType::Table(Box::new(table)))
        .unwrap();
    (document, table_handle, link_handle)
}

fn table_of(document: &CadDocument, handle: Handle) -> &Table {
    match document.get_entity(handle) {
        Some(EntityType::Table(table)) => table,
        other => panic!("table {handle:?}: {other:?}"),
    }
}

fn link_of(document: &CadDocument, handle: Handle) -> &DataLink {
    match document.objects.get(&handle) {
        Some(ObjectType::ClassObject(ClassObject {
            data: ClassObjectData::DataLink(link),
            ..
        })) => link,
        other => panic!("DATALINK {handle:?}: {other:?}"),
    }
}

/// E8 w0010 (AC1024) stores 3 in the linked-data field of the cells of a
/// table linked to a data link (T575 reads it as flags). The writer wrote
/// the field as 0/1, so a save turned 3 into 1. The field is now written as
/// read, with bit 0 following `has_linked_data`, and the data-link block
/// after it as before; the DATALINK the cells point at is kept.
#[test]
fn table_cell_linked_data_flags_and_data_link_survive_r2010_plus_saves() {
    for version in [DxfVersion::AC1024, DxfVersion::AC1027, DxfVersion::AC1032] {
        let (document, table_handle, link_handle) = drawing_with_linked_table(version);
        let first = strict(DwgWriter::write_to_vec(&document).expect("write"));
        let check = |document: &CadDocument, round: &str| {
            let table = table_of(document, table_handle);
            let flags: Vec<(bool, i32)> = table
                .rows
                .iter()
                .flat_map(|row| row.cells.iter())
                .map(|cell| (cell.has_linked_data, cell.linked_data_field))
                .collect();
            assert_eq!(
                flags,
                [
                    (true, 3),
                    (true, 1),
                    (false, 0),
                    (false, 2),
                    (false, 0),
                    (false, 0)
                ],
                "{version:?} {round}"
            );
            for cell in &table.rows[0].cells[..2] {
                assert_eq!(
                    cell.data_link_handle,
                    Some(link_handle),
                    "{version:?} {round}"
                );
                assert_eq!(
                    (cell.data_link_rows, cell.data_link_columns),
                    (32, 3),
                    "{version:?} {round}"
                );
            }
            // The rest of the table still reads (the field used to shift it).
            let texts: Vec<String> = table
                .rows
                .iter()
                .flat_map(|row| row.cells.iter())
                .map(|cell| cell.text_value().to_string())
                .collect();
            assert_eq!(texts, ["A", "B", "C", "1", "2", "3"], "{version:?} {round}");
            let link = link_of(document, link_handle);
            assert_eq!(link.connection_string, "C:\\data\\t581.xlsx!Sheet1");
            assert_eq!((link.year, link.millisecond), (2026, 250));
            assert_eq!(
                link.custom_data,
                data_link(Handle::NULL).custom_data,
                "{version:?} {round}"
            );
        };
        check(&first.document, "first save");
        // Read back and saved again (same version, then up to 2018).
        let mut again = first.document.clone();
        again.dwg_source_version = Some(version);
        check(
            &strict(DwgWriter::write_to_vec(&again).expect("save")).document,
            "second save",
        );
        check(
            &strict(write_as(&again, DxfVersion::AC1032)).document,
            "saved as 2018",
        );
    }
}

/// `TableCell::linked_data_flags`: bit 0 follows `has_linked_data`, the other
/// bits are the source's.
#[test]
fn linked_data_flags_keep_the_source_bits() {
    let mut cell = TableCell::new();
    assert_eq!(cell.linked_data_flags(), 0);
    cell.has_linked_data = true;
    assert_eq!(cell.linked_data_flags(), 1);
    cell.linked_data_field = 3;
    assert_eq!(cell.linked_data_flags(), 3);
    cell.has_linked_data = false;
    assert_eq!(cell.linked_data_flags(), 2);
}

/// The source record of `handle` in DWG `bytes`, past its common object data.
fn record(
    bytes: &[u8],
    version: DxfVersion,
    handle: Handle,
) -> crate::io::dwg::dwg_stream_readers::merged_reader::DwgMergedReader {
    use crate::io::dwg::dwg_stream_readers::handle_reader::read_handles;
    use crate::io::dwg::dwg_stream_readers::object_reader::DwgObjectReader;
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

/// E8 w0010 (AC1024) and the reference application's 2004 save of it file
/// each DATALINK custom data item as a soft pointer (code 4) and nothing else: the main stream
/// ends with the item count, the string stream with the update status, and
/// the hard owner follows the pointers. acadrust filed a hard-owner
/// reference and a string per item, so the application's DATALINK did not
/// decode (T575 kept it as raw bytes) and this writer's DATALINK owned the
/// table it names. Items without a value are now filed the same way.
#[test]
fn data_link_items_are_filed_as_soft_pointers_without_strings() {
    use crate::io::dwg::dwg_reference_type::DwgReferenceType;
    // The reference application's own 2004 save of w0010 files them alike.
    for version in [DxfVersion::AC1018, DxfVersion::AC1024, DxfVersion::AC1032] {
        let (mut document, table_handle, link_handle) = drawing_with_linked_table(version);
        let Some(ObjectType::ClassObject(ClassObject {
            data: ClassObjectData::DataLink(link),
            ..
        })) = document.objects.get_mut(&link_handle)
        else {
            panic!("DATALINK");
        };
        link.custom_data = vec![DataLinkCustomData {
            target: table_handle,
            value: String::new(),
        }];
        let bytes = DwgWriter::write_to_vec(&document).expect("write");
        let mut r = record(&bytes, version, link_handle);
        for _ in 0..4 {
            r.read_variable_text();
        }
        for _ in 0..3 {
            r.read_bit_long();
        }
        for _ in 0..8 {
            r.read_bit_short();
        }
        r.read_bit_long();
        assert_eq!(r.read_variable_text(), "", "{version:?} update status");
        assert_eq!(r.read_bit_long(), 1, "{version:?} item count");
        assert!(
            r.main_remaining_bits() < 8,
            "{version:?}: {}",
            r.main_remaining_bits()
        );
        assert_eq!(
            r.read_typed_handle(),
            (table_handle.value(), DwgReferenceType::SoftPointer),
            "{version:?}"
        );
        assert_eq!(
            r.read_typed_handle(),
            (0, DwgReferenceType::HardOwnership),
            "{version:?}"
        );
        assert!(
            r.text_remaining_bits() < 16,
            "{version:?}: {}",
            r.text_remaining_bits()
        );
        r.check_error().expect("record");

        // And it reads back with the table still pointing at it.
        let back = strict(bytes).document;
        assert_eq!(
            link_of(&back, link_handle).custom_data,
            [DataLinkCustomData {
                target: table_handle,
                value: String::new()
            }]
        );
        if version >= DxfVersion::AC1024 {
            assert_eq!(
                table_of(&back, table_handle).rows[0].cells[0].data_link_handle,
                Some(link_handle)
            );
        }
    }
}

/// DATALINK values (DXF 304), when there are any, go after the count before
/// R2007 and at the end of the string stream from R2007, and read back.
#[test]
fn data_link_values_survive_every_version() {
    for version in [
        DxfVersion::AC1018,
        DxfVersion::AC1021,
        DxfVersion::AC1024,
        DxfVersion::AC1032,
    ] {
        let (document, _, link_handle) = drawing_with_linked_table(version);
        let back = strict(DwgWriter::write_to_vec(&document).expect("write")).document;
        assert_eq!(
            link_of(&back, link_handle),
            link_of(&document, link_handle),
            "{version:?}"
        );
    }
}
