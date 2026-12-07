//! AWE (T584): the error of a strict read names the record that failed, not
//! a warning the read also gave; the default linetypes of a file keep their
//! names whatever handles the file gives them. Synthetic drawings only.

use std::io::Cursor;

use crate::document::CadDocument;
use crate::entities::{BlockEnd, EntityType, Line};
use crate::io::dwg::dwg_stream_writers::DwgMergedWriter;
use crate::io::dwg::{DwgReader, DwgVersion, DwgWriter};
use crate::objects::ObjectType;
use crate::tables::Layer;
use crate::types::{DxfVersion, Handle};

/// A record of type code `type_code` holding only its handle and an empty
/// EED list (as in `read_e8_t575`): 0x37 is kept as a font table record
/// with a warning, 0x36 fails to decode, and so does an entity type such as
/// OLE2FRAME (74), whose failure the entity pass reports after the owned
/// lists were read.
fn add_handle_only_record(document: &mut CadDocument, type_code: i16) -> Handle {
    let version = document.version;
    let handle = document.allocate_handle();
    let mut writer = DwgMergedWriter::new(DwgVersion::from_dxf_version(version).unwrap(), version);
    writer.write_object_type(type_code);
    if version < DxfVersion::AC1024 {
        writer.save_position_for_size();
    }
    writer.main_mut().write_handle_undefined(handle.value());
    writer.write_bit_short(0); // end of EED
    let raw = writer.merge();
    let handle_bits = raw.len() as i64 * 8 - writer.handle_start_bits();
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
    handle
}

const OLE2FRAME: i16 = 74;

fn strict_error(document: &CadDocument) -> String {
    let bytes = DwgWriter::write_to_vec(document).expect("write");
    match DwgReader::from_stream(Cursor::new(bytes)).read() {
        Ok(_) => panic!("{:?}: strict read must fail", document.version),
        Err(error) => error.to_string(),
    }
}

/// E8 w0444 (AC1018) has a damaged OLE2FRAME and a model space list that a
/// strict read ends at a dangling handle. The strict read failed with the
/// `owned-list-truncated` warning as its message (the T276 filter of kept
/// records did not know the T575 warnings), so the host reported the list
/// instead of the damaged record.
#[test]
fn a_strict_read_error_names_the_damaged_record_not_a_truncated_list() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1024, DxfVersion::AC1032] {
        let mut document = CadDocument::with_version(version);
        document.dwg_source_version = Some(version);
        let first = document
            .add_entity(EntityType::Line(Line::from_coords(
                0.0, 0.0, 0.0, 10.0, 0.0, 0.0,
            )))
            .unwrap();
        let second = document
            .add_entity(EntityType::Line(Line::from_coords(
                0.0, 5.0, 0.0, 10.0, 5.0, 0.0,
            )))
            .unwrap();
        // A lone ENDBLK the writer keeps in the list but does not write: a
        // dangling handle (as `awe_dwg::sample::truncated_list_drawing_bytes`).
        let gap = document
            .add_entity(EntityType::BlockEnd(BlockEnd::new()))
            .unwrap();
        let model = document.header.model_space_block_handle;
        if let Some(record) = document
            .block_records
            .iter_mut()
            .find(|record| record.handle == model)
        {
            record.entity_handles = vec![first, gap, second];
        }
        let damaged = add_handle_only_record(&mut document, OLE2FRAME);
        let message = strict_error(&document);
        assert!(
            !message.contains("dangling handle"),
            "{version:?}: {message}"
        );
        assert!(
            message.contains(&format!("{:#X}", damaged.value())),
            "{version:?}: {message}"
        );
    }
}

/// Same for the warning a kept font table record (0x37) gives.
#[test]
fn a_strict_read_error_names_the_damaged_record_not_a_font_table_record() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1024, DxfVersion::AC1032] {
        let mut document = CadDocument::with_version(version);
        document.dwg_source_version = Some(version);
        document
            .add_entity(EntityType::Line(Line::from_coords(
                0.0, 0.0, 0.0, 10.0, 5.0, 0.0,
            )))
            .unwrap();
        let font = add_handle_only_record(&mut document, 0x37);
        let damaged = add_handle_only_record(&mut document, 0x36);
        let message = strict_error(&document);
        assert!(
            !message.contains(&format!("{:#X}", font.value())),
            "{version:?}: {message}"
        );
        assert!(
            message.contains(&format!("{:#X}", damaged.value())),
            "{version:?}: {message}"
        );
    }
}

fn linetype_names(document: &CadDocument) -> Vec<(u64, String)> {
    let mut names: Vec<(u64, String)> = document
        .line_types
        .iter()
        .map(|line_type| (line_type.handle.value(), line_type.name.clone()))
        .collect();
    names.sort();
    names
}

/// T545 w0321 and 94 other WORK drawings: the file gives the Continuous,
/// ByLayer and ByBlock records other handles than a new document gives its
/// defaults. The T575 check for a second record of one name compared the
/// handle of the record the name found with the handles already imported, so
/// a default looked imported, the file's record was added beside it, two
/// records shared one handle, and a same-version save turned the layers'
/// Continuous into ByBlock.
#[test]
fn default_linetypes_at_each_others_handles_keep_their_names() {
    for version in [
        DxfVersion::AC1015,
        DxfVersion::AC1018,
        DxfVersion::AC1024,
        DxfVersion::AC1032,
    ] {
        let mut document = CadDocument::with_version(version);
        let continuous = document.header.continuous_linetype_handle;
        let by_block = document.header.byblock_linetype_handle;
        document.line_types.get_mut("Continuous").unwrap().handle = by_block;
        document.line_types.get_mut("ByBlock").unwrap().handle = continuous;
        document.header.continuous_linetype_handle = by_block;
        document.header.byblock_linetype_handle = continuous;
        let mut layer = Layer::new("T584");
        layer.line_type = "Continuous".into();
        layer.handle = document.allocate_handle();
        document.layers.add(layer).unwrap();
        let expected = linetype_names(&document);
        for round in 0..2 {
            let bytes = DwgWriter::write_to_vec(&document).expect("write");
            document = DwgReader::from_stream(Cursor::new(bytes))
                .read()
                .expect("strict read");
            assert_eq!(
                linetype_names(&document),
                expected,
                "{version:?} round {round}"
            );
            assert_eq!(
                document.layers.get("T584").unwrap().line_type,
                "Continuous",
                "{version:?} round {round}"
            );
        }
    }
}
