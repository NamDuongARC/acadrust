//! AWE (T575): DWG reads of the E8 drawings (records of unused type codes)
//! and linetype records that share a name. Synthetic drawings only.

use std::io::Cursor;

use crate::document::CadDocument;
use crate::entities::{EntityType, Line};
use crate::io::dwg::dwg_stream_writers::DwgMergedWriter;
use crate::io::dwg::{DwgReadOptions, DwgReader, DwgVersion, DwgWriter};
use crate::objects::ObjectType;
use crate::tables::LineType;
use crate::types::{DxfVersion, Handle};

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

/// A record of type code `type_code` that holds only its handle and an
/// empty EED list, the shape the E8 drawings (AC1024-AC1032) carry under
/// type 0x37.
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

fn drawing_with_handle_only_records(
    version: DxfVersion,
) -> (CadDocument, Handle, Vec<(Handle, i16, Vec<u8>)>) {
    let mut document = CadDocument::with_version(version);
    document.dwg_source_version = Some(version);
    let line = document
        .add_entity(EntityType::Line(Line::from_coords(
            0.0, 0.0, 0.0, 10.0, 5.0, 0.0,
        )))
        .unwrap();
    let mut records = Vec::new();
    for type_code in [0x37i16, 0x37, 0x36] {
        let handle = document.allocate_handle();
        let (raw, handle_bits) = handle_only_record(version, type_code, handle);
        document.objects.insert(
            handle,
            ObjectType::Unknown {
                type_name: format!("TYPE{type_code}"),
                handle,
                owner: Handle::NULL,
                raw_dxf_codes: None,
                raw_dwg_data: Some(raw.clone()),
                raw_dwg_handle_bits: handle_bits,
                raw_dwg_version: Some(version),
            },
        );
        records.push((handle, type_code, raw));
    }
    (document, line, records)
}

fn recover(bytes: Vec<u8>) -> crate::io::recover::RecoverOutcome {
    DwgReader::from_stream_with_options(
        Cursor::new(bytes),
        DwgReadOptions {
            failsafe: true,
            ..Default::default()
        },
    )
    .recover()
    .expect("recover")
}

/// E8: 22 of the 23 drawings only a recover read opened fail on runs of
/// type-0x37 records holding nothing but their handle. The reference
/// application names them AcDbFontTableRecord; its RECOVER keeps every one
/// and its save leaves them all out. Strict and recover reads keep their
/// source bytes as unlisted records (no RECOVER needed for this damage
/// alone), the acadrust writer writes them back on a same-version save, and
/// `drop_font_table_records` leaves them out as the application does.
/// Type 0x36 names nothing and still fails a strict read.
#[test]
fn font_table_records_are_kept_on_read_and_can_be_dropped() {
    for version in VERSIONS {
        let (mut document, line, mut records) = drawing_with_handle_only_records(version);
        // Only 0x37: a strict read succeeds.
        let unused = records.pop().expect("0x36 record");
        document.objects.remove(&unused.0);
        let bytes = DwgWriter::write_to_vec(&document).expect("write");
        let check = |document: &CadDocument, round: &str| {
            assert!(document.get_entity(line).is_some(), "{version:?} {round}");
            let handles: Vec<Handle> = records.iter().map(|(h, ..)| *h).collect();
            assert_eq!(
                document.font_table_records(),
                handles,
                "{version:?} {round}"
            );
            for (handle, _, raw) in &records {
                assert!(
                    document.objects.get(handle).is_none(),
                    "{version:?} {round}"
                );
                let (kept_type, kept) = document.raw_records.get(&handle.value()).unwrap();
                assert_eq!(*kept_type, 0x37, "{version:?} {round}");
                assert_eq!(&kept.data, raw, "{version:?} {round}");
                assert!(document.is_unlisted_record(*handle), "{version:?} {round}");
            }
        };
        let read = strict(bytes.clone());
        assert_eq!(read.stats.skipped_source_records, 0, "{version:?}");
        assert!(read.stats.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "font-table-record-kept"
                && diagnostic.record_handle == Some(records[0].0.value())
        }));
        check(&read.document, "strict");
        check(&recover(bytes).document, "recover");
        // The handles stay taken.
        let mut again = read.document.clone();
        let fresh = again.allocate_handle();
        assert!(records.iter().all(|(handle, ..)| *handle != fresh));

        // The writer writes them back verbatim on a same-version save.
        let saved = DwgWriter::write_to_vec(&read.document).expect("save");
        check(&strict(saved).document, "second save");

        // Dropped as the reference application does.
        let mut dropped = read.document.clone();
        assert_eq!(dropped.drop_font_table_records(), records.len());
        assert!(dropped.font_table_records().is_empty());
        let reread = strict(DwgWriter::write_to_vec(&dropped).expect("save"));
        assert!(reread.document.get_entity(line).is_some(), "{version:?}");
        assert!(
            reread.document.font_table_records().is_empty(),
            "{version:?}"
        );
        assert!(
            !reread
                .stats
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "font-table-record-kept"),
            "{version:?}"
        );

        // A 0x36 record still fails a strict read; recover drops it.
        document.objects.insert(
            unused.0,
            ObjectType::Unknown {
                type_name: "TYPE54".into(),
                handle: unused.0,
                owner: Handle::NULL,
                raw_dxf_codes: None,
                raw_dwg_data: Some(unused.2.clone()),
                raw_dwg_handle_bits: handle_only_record(version, 0x36, unused.0).1,
                raw_dwg_version: Some(version),
            },
        );
        let bytes = DwgWriter::write_to_vec(&document).expect("write");
        assert!(
            DwgReader::from_stream(Cursor::new(bytes.clone()))
                .read()
                .is_err(),
            "{version:?}"
        );
        let recovered = recover(bytes);
        assert!(!recovered
            .document
            .raw_records
            .contains_key(&unused.0.value()));
        check(&recovered.document, "recover with 0x36");
    }
}

/// w0079 (AC1015): two LTYPE records share a name; the reference
/// application's AUDIT reports the duplicate and keeps both. The reader used
/// to let the later record replace the earlier one, so one was lost on open
/// and on every save.
#[test]
fn two_linetype_records_of_one_name_are_both_kept() {
    for version in VERSIONS {
        let mut document = CadDocument::with_version(version);
        let mut first = LineType::new("AWE_DASH");
        first.description = "first".into();
        first.handle = document.allocate_handle();
        let first_handle = first.handle;
        document.line_types.add(first).unwrap();
        let mut twin = LineType::new("AWE_DASH");
        twin.description = "twin".into();
        twin.handle = document.allocate_handle();
        let twin_handle = twin.handle;
        document.line_types.add_allow_duplicate(twin);

        let bytes = DwgWriter::write_to_vec(&document).expect("write");
        let read = strict(bytes);
        let found: Vec<(Handle, String)> = read
            .document
            .line_types
            .iter()
            .filter(|lt| lt.name.eq_ignore_ascii_case("AWE_DASH"))
            .map(|lt| (lt.handle, lt.description.clone()))
            .collect();
        assert!(
            found.contains(&(first_handle, "first".into())),
            "{version:?}: {found:?}"
        );
        assert!(
            found.contains(&(twin_handle, "twin".into())),
            "{version:?}: {found:?}"
        );
        // Lookups by name keep finding the first record.
        assert_eq!(
            read.document.line_types.get("AWE_DASH").unwrap().handle,
            first_handle,
            "{version:?}"
        );
        // Defaults are still replaced, not doubled.
        for name in ["ByLayer", "ByBlock", "Continuous"] {
            let n = read
                .document
                .line_types
                .iter()
                .filter(|lt| lt.name.eq_ignore_ascii_case(name))
                .count();
            assert_eq!(n, 1, "{version:?}: {name}");
        }

        // A second save keeps both.
        let again = strict(DwgWriter::write_to_vec(&read.document).expect("second write"));
        let handles: Vec<Handle> = again
            .document
            .line_types
            .iter()
            .map(|lt| lt.handle)
            .collect();
        assert!(handles.contains(&first_handle), "{version:?}");
        assert!(handles.contains(&twin_handle), "{version:?}");
    }
}
