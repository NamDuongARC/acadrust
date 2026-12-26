//! AWE (T742): reads back every ACAD_TABLE written in the flat layout (R2000
//! to R2007) before the drawing leaves the writer.
//!
//! The cells of that layout have no lengths: one value without its bit shifts
//! everything after it, and AutoCAD then rejects the whole drawing
//! (`ErrorStatus=53`), not only the table. A record that does not end where
//! its data ends, or that gives other overrides than the table has, stops the
//! save, so the file on disk stays as it was.
//!
//! A record copied from the source file as it was is not checked: it holds
//! what its application wrote.

use std::collections::HashMap;

use super::dwg_stream_readers::object_reader::entities::{read_table, TableEntityData};
use super::dwg_stream_readers::object_reader::{read_modular_short, DwgObjectReader};
use crate::document::CadDocument;
use crate::entities::table::{self, Table, TableCell};
use crate::entities::EntityType;
use crate::error::{DxfError, Result};
use crate::io::dxf::code_page::{dwg_code_page_index, encoding_from_dwg_code_page};
use crate::types::{DxfVersion, LineWeight};

/// Checks the tables of `document` in `objects`, the records just written, at
/// the offsets of `handle_map`.
pub(crate) fn check(
    document: &CadDocument,
    objects: &[u8],
    handle_map: &[(u64, u32)],
) -> Result<()> {
    if document.version < DxfVersion::AC1015 || document.version >= DxfVersion::AC1024 {
        return Ok(());
    }
    let tables: Vec<&Table> = document
        .entities()
        .filter_map(|entity| match entity {
            EntityType::Table(table) => Some(&**table),
            _ => None,
        })
        .collect();
    if tables.is_empty() {
        return Ok(());
    }
    let offsets: HashMap<u64, u32> = handle_map.iter().copied().collect();
    for table in tables {
        let handle = table.common.handle.value();
        // A table outside every block is not written.
        let Some(&offset) = offsets.get(&handle) else {
            continue;
        };
        let record = objects.get(offset as usize..).unwrap_or(&[]);
        if !reads_back(document, table, record).unwrap_or(false) {
            return Err(DxfError::TableNotReadBack(handle));
        }
    }
    Ok(())
}

/// `true` when `record`, from its length on, holds `table`.
fn reads_back(document: &CadDocument, table: &Table, record: &[u8]) -> Result<bool> {
    let (size, start) = read_modular_short(record)?;
    let Some(record) = record.get(..start + size) else {
        return Ok(false);
    };
    let copied = table.common.raw_record.as_ref().is_some_and(|raw| {
        raw.version == document.version && raw.data.as_slice() == &record[start..]
    });
    if copied {
        return Ok(true);
    }
    let (read, ends) = read_record(document, record)?;
    Ok(ends && !read.borders_of_old_awe && same_cells(table, &read))
}

/// The table in `record`, its length first, and `true` when it ends where its
/// data ends.
fn read_record(document: &CadDocument, record: &[u8]) -> Result<(TableEntityData, bool)> {
    let encoding = encoding_from_dwg_code_page(dwg_code_page_index(&document.header.code_page));
    let objects = DwgObjectReader::with_encoding(
        record.to_vec(),
        document.version,
        HashMap::new(),
        encoding,
    )?;
    let (type_code, mut reader) = objects.read_record_at(0)?;
    objects.read_common_entity_data(&mut reader, type_code);
    let read = read_table(&mut reader, objects.version(), objects.dxf_version());
    reader.check_error()?;
    let ends = reader.main_ends_here();
    Ok((read, ends))
}

fn same_cells(table: &Table, read: &TableEntityData) -> bool {
    // As `write_table` lays the borders of the rows out.
    let table = table.with_row_borders();
    table.columns.len() == read.columns.len()
        && table.rows.len() == read.rows.len()
        && table.rows.iter().zip(&read.rows).all(|(row, read)| {
            // As `write_table` lays the row out.
            let mut cells: Vec<_> = row
                .cells
                .iter()
                .enumerate()
                .map(|(c, cell)| {
                    let column = table.columns.get(c).and_then(|col| col.style.as_ref());
                    cell.legacy_layout(row.style.as_ref(), column)
                })
                .collect();
            table::share_right_borders(&mut cells);
            cells.len() == read.cells.len()
                && cells.iter().zip(&read.cells).all(|(a, b)| same_cell(a, b))
        })
}

fn same_cell(cell: &TableCell, read: &TableCell) -> bool {
    let word = |cell: &TableCell| cell.style.as_ref().map_or(0, |s| s.override_flags);
    let flags = word(cell) & 0x3FFF;
    let read_word = word(read);
    if cell.cell_type != read.cell_type
        || cell.merge_width != read.merge_width
        || cell.merge_height != read.merge_height
        || flags != read_word & 0x3FFF
        // Every edge names its visibility and is listed in the edge byte.
        || read_word & 0x3C000 != table::flat_visibility_bits(flags)
        || read.edge_flags != read.flat_edge_flags()
    {
        return false;
    }
    let (Some(style), Some(read)) = (&cell.style, &read.style) else {
        return flags == 0;
    };
    (flags & 0x01 == 0 || style.alignment as i16 as i32 == read.alignment)
        && (flags & 0x02 == 0 || style.fill_enabled == read.fill_enabled)
        && (flags & 0x20 == 0 || style.text_height.to_bits() == read.text_height.to_bits())
        && [
            (0x400, &style.top_border, &read.top_border),
            (0x800, &style.right_border, &read.right_border),
            (0x1000, &style.bottom_border, &read.bottom_border),
            (0x2000, &style.left_border, &read.left_border),
        ]
        .into_iter()
        .all(|(bit, border, read)| {
            flags & bit == 0
                || (LineWeight::from_value(border.line_weight.as_i16()) == read.line_weight
                    && border.invisible == read.invisible)
        })
}

#[cfg(test)]
mod tests {
    use super::super::dwg_stream_writers::DwgObjectWriter;
    use super::*;
    use crate::entities::table::{BorderPropertyFlags, CellEdgeFlags, CellStyle};
    use crate::types::{Color, Vector3};

    /// A 1 x 2 table whose first cell has a top border of `weight`.
    fn drawing(version: DxfVersion, weight: i16) -> CadDocument {
        let mut document = CadDocument::with_version(version);
        let mut table = Table::new(Vector3::ZERO, 1, 2);
        table.set_cell_text(0, 0, "a");
        table.set_cell_text(0, 1, "b");
        let mut style = CellStyle::new();
        style.top_border.line_weight = LineWeight::from_value(weight);
        style.top_border.override_flags = BorderPropertyFlags::LINE_WEIGHT;
        style.applied_border_edges = CellEdgeFlags::TOP;
        table.rows[0].cells[0].style = Some(style);
        document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();
        document
    }

    fn records(document: &CadDocument) -> (Vec<u8>, Vec<(u64, u32)>) {
        let writer = DwgObjectWriter::new(document).unwrap();
        let (objects, handle_map, ..) = writer.write_with_class_metadata();
        (objects, handle_map)
    }

    #[test]
    fn a_record_with_other_overrides_stops_the_save() {
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            let document = drawing(version, 50);
            let (objects, handle_map) = records(&document);
            check(&document, &objects, &handle_map).unwrap();

            let other = drawing(version, 35);
            let error = check(&other, &objects, &handle_map).unwrap_err();
            assert!(
                matches!(error, DxfError::TableNotReadBack(_)),
                "{version:?}: {error}"
            );

            // One more cell than the columns: the layout cannot hold it.
            let mut wide = drawing(version, 50);
            let handle = wide
                .entities()
                .find(|e| matches!(e, EntityType::Table(_)))
                .unwrap()
                .common()
                .handle;
            let Some(EntityType::Table(table)) = wide.get_entity_mut(handle) else {
                panic!("expected table");
            };
            table.rows[0].cells.push(TableCell::text("c"));
            let (objects, handle_map) = records(&wide);
            assert!(check(&wide, &objects, &handle_map).is_err(), "{version:?}");
        }
    }

    /// The one table of `document`.
    fn table(document: &CadDocument) -> &Table {
        let found = document.entities().find_map(|e| match e {
            EntityType::Table(table) => Some(&**table),
            _ => None,
        });
        found.expect("no table")
    }

    fn set_raw(document: &mut CadDocument, data: Vec<u8>) {
        let version = document.version;
        let handle = table(document).common.handle;
        let Some(EntityType::Table(table)) = document.get_entity_mut(handle) else {
            panic!("expected table");
        };
        table.common.raw_record = Some(std::sync::Arc::new(crate::entities::RawRecord {
            data,
            handle_bits: 0,
            version,
        }));
    }

    fn round_trip(document: &CadDocument) -> CadDocument {
        let bytes = crate::DwgWriter::write_to_vec(document).unwrap();
        crate::DwgReader::from_stream(std::io::Cursor::new(bytes))
            .read()
            .unwrap()
    }

    /// `data` with the only run of bits `from` replaced by `to`, as long.
    fn patch(data: &[u8], from: &str, to: &str) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        let bits: String = data.iter().map(|b| format!("{b:08b}")).collect();
        assert_eq!(bits.matches(from).count(), 1, "{from}");
        let bits = bits.replacen(from, to, 1);
        (0..data.len())
            .map(|i| u8::from_str_radix(&bits[i * 8..i * 8 + 8], 2).unwrap())
            .collect()
    }

    /// An override word as the record holds it: four raw bytes.
    fn word(flags: i32) -> String {
        let bytes = flags.to_le_bytes();
        let bytes: String = bytes.iter().map(|b| format!("{b:08b}")).collect();
        format!("00{bytes}")
    }

    /// The records of earlier AWE builds, which AutoCAD rejects, are read and
    /// written anew by a save to the same version; a good record is copied.
    #[test]
    fn a_table_with_borders_of_an_old_build_is_not_copied() {
        for version in [DxfVersion::AC1018, DxfVersion::AC1021] {
            // Four edges of one cell, 0.50 and hidden: each value is 1.
            let mut document = CadDocument::with_version(version);
            let mut own = Table::new(Vector3::ZERO, 1, 1);
            own.set_cell_text(0, 0, "a");
            let mut style = CellStyle::new();
            for border in [
                &mut style.top_border,
                &mut style.right_border,
                &mut style.bottom_border,
                &mut style.left_border,
            ] {
                border.line_weight = LineWeight::from_value(50);
                border.invisible = true;
                border.override_flags =
                    BorderPropertyFlags::LINE_WEIGHT | BorderPropertyFlags::INVISIBILITY;
            }
            own.rows[0].cells[0].style = Some(style);
            document
                .add_entity(EntityType::Table(Box::new(own)))
                .unwrap();

            let good = round_trip(&document);
            let raw = table(&good).common.raw_record.clone().expect("no record");
            let copy = round_trip(&good);
            assert_eq!(table(&copy).common.raw_record, Some(raw.clone()));

            // The builds left out the visibility bits, and the edge flags of a
            // cell from the R2010+ layout. There 1 was a visible edge.
            let bare = patch(&raw.data, &word(0x3FC00), &word(0x3C00));
            let edges = |byte: u8| format!("0100000001{byte:08b}00");
            let modern = patch(&bare, &edges(0x0F), &edges(0));
            for (old, invisible) in [(bare, true), (modern, false)] {
                let what = format!("{version:?} {invisible}");
                let mut document = good.clone();
                set_raw(&mut document, old.clone());
                // As it is on disk: the writer copies the record.
                let read = round_trip(&document);
                assert_eq!(table(&read).common.raw_record, None, "{what}");
                let saved = round_trip(&read);
                for (document, edges) in [(&read, None), (&saved, Some(0x0F))] {
                    let cell = &table(document).rows[0].cells[0];
                    assert_eq!(cell.text_value(), "a", "{what}");
                    let style = cell.style.as_ref().expect(&what);
                    assert_eq!(style.override_flags, 0x3FC00, "{what}");
                    for border in [
                        &style.top_border,
                        &style.right_border,
                        &style.bottom_border,
                        &style.left_border,
                    ] {
                        assert_eq!(border.line_weight, LineWeight::from_value(50), "{what}");
                        assert_eq!(border.invisible, invisible, "{what}");
                    }
                    if let Some(edges) = edges {
                        assert_eq!(cell.edge_flags, edges, "{what}");
                    }
                }
                let new = table(&saved).common.raw_record.clone().expect("no record");
                assert_ne!(new.data, old, "{what}");
            }
        }
    }
    const COLOR: u8 = 1;
    const WEIGHT: u8 = 2;
    const HIDDEN: u8 = 4;

    /// A table of one cell whose `edges` (1 top, 2 right, 4 bottom, 8 left)
    /// override what `kinds` names; `invisible` is the visibility value of an
    /// edge with a weight or a visibility.
    fn one_cell(version: DxfVersion, edges: u8, kinds: u8, invisible: bool) -> CadDocument {
        let mut style = CellStyle::new();
        for (edge, border) in [
            (1, &mut style.top_border),
            (2, &mut style.right_border),
            (4, &mut style.bottom_border),
            (8, &mut style.left_border),
        ] {
            if edges & edge == 0 {
                continue;
            }
            if kinds & COLOR != 0 {
                border.color = Color::Index(5);
                border.override_flags |= BorderPropertyFlags::COLOR;
            }
            if kinds & WEIGHT != 0 {
                border.line_weight = LineWeight::from_value(50);
                border.override_flags |= BorderPropertyFlags::LINE_WEIGHT;
            }
            if kinds & (WEIGHT | HIDDEN) != 0 {
                border.invisible = invisible;
                border.override_flags |= BorderPropertyFlags::INVISIBILITY;
            }
        }
        let mut document = CadDocument::with_version(version);
        let mut table = Table::new(Vector3::ZERO, 1, 1);
        table.set_cell_text(0, 0, "a");
        table.rows[0].cells[0].style = Some(style);
        document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();
        document
    }

    /// The override word of [`one_cell`], and the one earlier AWE builds wrote,
    /// without the visibility bits.
    fn words(edges: u8, kinds: u8) -> (i32, i32) {
        let edges = i32::from(edges);
        let color = if kinds & COLOR != 0 { edges << 6 } else { 0 };
        let weight = if kinds & (WEIGHT | HIDDEN) != 0 {
            edges << 10
        } else {
            0
        };
        (color | weight | weight << 4, color | weight)
    }

    /// `good`, a record of [`one_cell`], as earlier AWE builds wrote it: no
    /// edge flags, no visibility bits. Their 1 was a visible edge.
    fn as_old_build(good: &[u8], edges: u8, kinds: u8) -> Vec<u8> {
        let (new, old) = words(edges, kinds);
        let bits: String = good.iter().map(|b| format!("{b:08b}")).collect();
        // Text cell, edge flags, not merged, no fit, 1 x 1, not rotated.
        let head = |edges: u8| format!("0100000001{edges:08b}000100000001010000000110");
        assert_eq!(bits.matches(&head(edges)).count(), 1, "{edges} {kinds}");
        let at = bits.find(&head(edges)).unwrap();
        let (before, cell) = bits.split_at(at);
        let mut cell = cell.replacen(&head(edges), &head(0), 1);
        if new != old {
            // The virtual edge byte, 0, follows the word.
            let word = |flags: i32| format!("{}00000000", word(flags));
            assert!(cell.contains(&word(new)), "{edges} {kinds}");
            cell = cell.replacen(&word(new), &word(old), 1);
        }
        let bits = format!("{before}{cell}");
        (0..good.len())
            .map(|i| u8::from_str_radix(&bits[i * 8..i * 8 + 8], 2).unwrap())
            .collect()
    }

    fn check_cell(cell: &TableCell, edges: u8, kinds: u8, what: &str) {
        assert_eq!(cell.text_value(), "a", "{what}");
        let style = cell.style.as_ref().expect(what);
        assert_eq!(style.override_flags, words(edges, kinds).0, "{what}");
        for (edge, border) in [
            (1, &style.top_border),
            (2, &style.right_border),
            (4, &style.bottom_border),
            (8, &style.left_border),
        ] {
            if edges & edge == 0 {
                continue;
            }
            if kinds & COLOR != 0 {
                assert_eq!(border.color, Color::Index(5), "{what}");
            }
            if kinds & WEIGHT != 0 {
                assert_eq!(border.line_weight, LineWeight::from_value(50), "{what}");
            }
            assert_eq!(border.invisible, kinds & HIDDEN != 0, "{what}");
        }
    }

    /// Every mix of colour, weight and visibility on every set of edges: the
    /// record of an earlier AWE build is known, the one written now is not
    /// taken for it. T743: a cell with colours only was missed.
    #[test]
    fn every_border_of_an_old_build_is_known() {
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            for (edges, kinds) in (1..16).flat_map(|e| (1..8).map(move |k| (e, k))) {
                let what = format!("{version:?}: edges {edges}, kinds {kinds}");
                let record = |document: &CadDocument| {
                    let (objects, handle_map) = records(document);
                    let handle = table(document).common.handle.value();
                    let found = handle_map.iter().find(|entry| entry.0 == handle);
                    let start = found.expect(&what).1 as usize;
                    let (size, length) = read_modular_short(&objects[start..]).unwrap();
                    objects[start..start + length + size].to_vec()
                };
                let hidden = kinds & HIDDEN != 0;

                let document = one_cell(version, edges, kinds, hidden);
                let (read, ends) = read_record(&document, &record(&document)).unwrap();
                assert!(ends && !read.borders_of_old_awe, "{what}");
                assert_eq!(read.rows[0].cells[0].edge_flags, edges, "{what}");
                check_cell(&read.rows[0].cells[0], edges, kinds, &what);

                let document = one_cell(version, edges, kinds, !hidden);
                let old = as_old_build(&record(&document), edges, kinds);
                let (read, ends) = read_record(&document, &old).unwrap();
                assert!(ends && read.borders_of_old_awe, "{what}");
                check_cell(&read.rows[0].cells[0], edges, kinds, &what);
            }
        }
    }

    /// The same through a file saved again to its version: the old record is
    /// written anew, the good one keeps every byte. (An R2000 save encodes
    /// every record.)
    #[test]
    fn every_border_of_an_old_build_is_written_anew() {
        for version in [DxfVersion::AC1018, DxfVersion::AC1021] {
            for (edges, kinds) in [1, 2, 4, 8, 15]
                .into_iter()
                .flat_map(|e| (1..8).map(move |k| (e, k)))
            {
                let what = format!("{version:?}: edges {edges}, kinds {kinds}");
                let hidden = kinds & HIDDEN != 0;
                let good = round_trip(&one_cell(version, edges, kinds, hidden));
                let raw = table(&good).common.raw_record.clone().expect(&what);
                let copy = round_trip(&good);
                assert_eq!(table(&copy).common.raw_record, Some(raw), "{what}");

                let mut document = round_trip(&one_cell(version, edges, kinds, !hidden));
                let raw = table(&document).common.raw_record.clone().expect(&what);
                let old = as_old_build(&raw.data, edges, kinds);
                set_raw(&mut document, old.clone());
                let read = round_trip(&document);
                assert_eq!(table(&read).common.raw_record, None, "{what}");
                let saved = round_trip(&read);
                let new = table(&saved);
                let raw = new.common.raw_record.clone().expect(&what);
                assert_ne!(raw.data, old, "{what}");
                assert_eq!(new.rows[0].cells[0].edge_flags, edges, "{what}");
                check_cell(&new.rows[0].cells[0], edges, kinds, &what);
            }
        }
    }

    /// Override words and edge flags AutoCAD 2023 wrote (T743), and one of an
    /// earlier AWE build.
    #[test]
    fn the_edge_flags_of_the_reference_cover_its_overrides() {
        for (word, edges) in [(0x66640, 9), (0x22200, 8), (0x4440, 1), (0x21, 0)] {
            assert_eq!(table::flat_edges(word), edges, "{word:X}");
        }
        assert_eq!(table::flat_edges(0x340), 0x0D);
    }
}
