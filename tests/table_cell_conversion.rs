use std::borrow::Cow;
use std::io::Cursor;

use acadrust::entities::table::{
    BorderPropertyFlags, CellBorder, CellEdgeFlags, CellStyle, CellStylePropertyFlags, TableCell,
};
use acadrust::entities::{EntityType, Table};
use acadrust::objects::{NamedTableCellStyle, ObjectType, TableCellStyleData, TableStyle};
use acadrust::types::{Color, DxfVersion, Handle, LineWeight, Vector3};
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfReader, DxfWriter};

fn dxf_document_with_style(version: DxfVersion, style: CellStyle) -> (CadDocument, Handle) {
    let mut document = CadDocument::with_version(version);
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_cell_text(0, 0, "styled cell");
    table.rows[0].cells[0].style = Some(style);
    let handle = document
        .add_entity(EntityType::Table(Box::new(table)))
        .unwrap();
    let bytes = DxfWriter::new(&document).write_to_vec().unwrap();
    let loaded = DxfReader::from_reader(Cursor::new(bytes))
        .unwrap()
        .read()
        .unwrap();
    (loaded, handle)
}

fn cell_style(document: &CadDocument, handle: Handle) -> &CellStyle {
    let Some(EntityType::Table(table)) = document.get_entity(handle) else {
        panic!("expected table");
    };
    table.rows[0].cells[0].style.as_ref().unwrap()
}

fn dwg_roundtrip(document: &CadDocument) -> CadDocument {
    let bytes = DwgWriter::write_to_vec(document).unwrap();
    DwgReader::from_stream(Cursor::new(bytes)).read().unwrap()
}

#[test]
fn legacy_cell_background_fill_survives_modern_dwg_conversion() {
    for version in [DxfVersion::AC1024, DxfVersion::AC1027, DxfVersion::AC1032] {
        for enabled in [false, true] {
            let mut style = CellStyle::new();
            style.override_flags = 0x02 | 0x04;
            style.background_color = Color::from_index(1);
            style.fill_enabled = enabled;
            let (source, handle) = dxf_document_with_style(version, style);
            let original = cell_style(&source, handle).clone();
            assert!(original.legacy_override_bits);
            assert_eq!(original.fill_enabled, enabled);
            assert_eq!(original.background_color, Color::from_index(1));

            let loaded = dwg_roundtrip(&source);
            let converted = cell_style(&loaded, handle);
            assert_eq!(converted.fill_enabled, enabled, "{version:?}");
            assert!(converted.sets(CellStylePropertyFlags::BACKGROUND_COLOR));
            assert_eq!(
                converted.background_color,
                if enabled {
                    Color::from_index(1)
                } else {
                    Color::ByBlock
                },
                "{version:?}"
            );
            assert_eq!(cell_style(&source, handle), &original);
        }
    }
}

#[test]
fn legacy_cell_borders_survive_modern_dwg_conversion() {
    for version in [DxfVersion::AC1024, DxfVersion::AC1027, DxfVersion::AC1032] {
        let mut style = CellStyle::new();
        style.override_flags = 0x40 | 0x800 | 0x100 | 0x1000;
        style.top_border.color = Color::from_index(3);
        style.right_border.line_weight = LineWeight::from_value(25);
        style.right_border.invisible = true;
        style.bottom_border.color = Color::from_index(5);
        style.bottom_border.line_weight = LineWeight::from_value(35);
        let (source, handle) = dxf_document_with_style(version, style);
        let original = cell_style(&source, handle).clone();
        assert!(original.legacy_override_bits);
        assert_eq!(original.top_border.color, Color::from_index(3));
        assert_eq!(
            original.right_border.line_weight,
            LineWeight::from_value(25)
        );
        assert!(original.right_border.invisible);
        assert_eq!(original.bottom_border.color, Color::from_index(5));
        assert_eq!(
            original.bottom_border.line_weight,
            LineWeight::from_value(35)
        );
        assert!(!original.bottom_border.invisible);

        let loaded = dwg_roundtrip(&source);
        let converted = cell_style(&loaded, handle);
        assert_eq!(
            converted.applied_border_edges,
            CellEdgeFlags::TOP | CellEdgeFlags::RIGHT | CellEdgeFlags::BOTTOM,
            "{version:?}"
        );
        assert_eq!(
            converted.top_border.override_flags,
            BorderPropertyFlags::COLOR
        );
        assert_eq!(converted.top_border.color, original.top_border.color);
        let weight_flags = BorderPropertyFlags::LINE_WEIGHT | BorderPropertyFlags::INVISIBILITY;
        assert_eq!(converted.right_border.override_flags, weight_flags);
        assert_eq!(
            converted.right_border.line_weight,
            original.right_border.line_weight
        );
        assert!(converted.right_border.invisible);
        assert_eq!(
            converted.bottom_border.override_flags,
            weight_flags | BorderPropertyFlags::COLOR
        );
        assert_eq!(converted.bottom_border.color, original.bottom_border.color);
        assert_eq!(
            converted.bottom_border.line_weight,
            original.bottom_border.line_weight
        );
        assert!(!converted.bottom_border.invisible);
        assert_eq!(
            converted.left_border.override_flags,
            BorderPropertyFlags::NONE
        );
        assert_eq!(cell_style(&source, handle), &original);
    }
}

#[test]
fn legacy_invisible_cell_borders_survive_modern_dwg_conversion() {
    for version in [DxfVersion::AC1024, DxfVersion::AC1027, DxfVersion::AC1032] {
        let mut document = CadDocument::with_version(version);
        let mut table = Table::new(Vector3::ZERO, 1, 1);
        table.set_cell_text(0, 0, "hidden border");
        let mut style = CellStyle::new();
        style.legacy_override_bits = true;
        style.override_flags = 0x800;
        style.right_border.line_weight = LineWeight::from_value(25);
        style.right_border.invisible = true;
        table.rows[0].cells[0].style = Some(style);
        let handle = document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();

        let loaded = dwg_roundtrip(&document);
        let converted = cell_style(&loaded, handle);
        assert_eq!(converted.applied_border_edges, CellEdgeFlags::RIGHT);
        assert_eq!(
            converted.right_border.override_flags,
            BorderPropertyFlags::LINE_WEIGHT | BorderPropertyFlags::INVISIBILITY
        );
        assert_eq!(
            converted.right_border.line_weight,
            LineWeight::from_value(25)
        );
        assert!(converted.right_border.invisible, "{version:?}");
    }
}

/// AWE (T742): every border of cell (0, 0) red, 0.50 and hidden, the right one
/// of cell (0, 1) red. AutoCAD rejected such a drawing saved below R2010.
#[test]
fn cell_borders_survive_the_flat_dwg_layout() {
    // The right edge is 32, as in an AutoCAD 2018 drawing.
    assert_eq!(CellEdgeFlags::RIGHT.bits(), 32);
    let red = Color::from_index(1);
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
        let mut document = CadDocument::with_version(version);
        let mut table = Table::new(Vector3::ZERO, 2, 2);
        for (row, column, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
            table.set_cell_text(row, column, text);
        }
        let mut style = CellStyle::new();
        for border in [
            &mut style.top_border,
            &mut style.right_border,
            &mut style.bottom_border,
            &mut style.left_border,
        ] {
            border.override_flags = BorderPropertyFlags::COLOR
                | BorderPropertyFlags::LINE_WEIGHT
                | BorderPropertyFlags::INVISIBILITY;
            border.color = red;
            border.line_weight = LineWeight::from_value(50);
            border.invisible = true;
        }
        style.applied_border_edges =
            CellEdgeFlags::TOP | CellEdgeFlags::RIGHT | CellEdgeFlags::BOTTOM | CellEdgeFlags::LEFT;
        table.rows[0].cells[0].style = Some(style);
        let mut style = CellStyle::new();
        style.right_border.override_flags = BorderPropertyFlags::COLOR;
        style.right_border.color = red;
        style.applied_border_edges = CellEdgeFlags::RIGHT;
        table.rows[0].cells[1].style = Some(style);
        // A style with nothing to override, as AutoCAD keeps next to an edited cell.
        table.rows[1].cells[0].style = Some(CellStyle::new());
        let handle = document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();

        let loaded = dwg_roundtrip(&document);
        let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
            panic!("expected table");
        };
        let texts: Vec<&str> = table
            .rows
            .iter()
            .flat_map(|row| row.cells.iter().map(|cell| cell.text_value()))
            .collect();
        assert_eq!(texts, ["a", "b", "c", "d"], "{version:?}");

        let cells = &table.rows[0].cells;
        let first = cells[0].style.as_ref().unwrap();
        // Top, bottom, left; the right border is the left one of the next cell.
        assert_eq!(first.override_flags, 0x37740, "{version:?}");
        assert_eq!(cells[0].edge_flags, 0x0D, "{version:?}");
        let second = cells[1].style.as_ref().unwrap();
        assert_eq!(second.override_flags, 0x22280, "{version:?}");
        assert_eq!(cells[1].edge_flags, 0x0A, "{version:?}");
        assert_eq!(second.right_border.color, red);
        for border in [
            &first.top_border,
            &first.bottom_border,
            &first.left_border,
            &second.left_border,
        ] {
            assert_eq!(border.color, red, "{version:?}");
            assert_eq!(border.line_weight, LineWeight::from_value(50));
            assert!(border.invisible, "{version:?}");
        }
        assert!(table.rows[1].cells[0].style.is_none(), "{version:?}");
    }
}

/// The overrides of one cell, a bit each: alignment, no fill, fill colour, text
/// colour, text style, text height, then colour, weight and hidden for the top,
/// right, bottom and left border.
const OVERRIDES: u32 = 18;

fn cell_with(overrides: u32, text_style: Handle) -> CellStyle {
    type P = CellStylePropertyFlags;
    let has = |bit: u32| overrides & (1 << bit) != 0;
    let mut style = CellStyle::new();
    let mut set = P::NONE;
    if has(0) {
        set |= P::ALIGNMENT;
        style.alignment = 9;
    }
    if has(1) || has(2) {
        set |= P::BACKGROUND_COLOR;
        style.fill_enabled = has(2);
        style.background_color = Color::from_index(3);
    }
    if has(3) {
        set |= P::CONTENT_COLOR;
        style.content_color = Color::from_index(4);
    }
    if has(4) {
        set |= P::TEXT_STYLE;
        style.text_style_handle = Some(text_style);
    }
    if has(5) {
        set |= P::TEXT_HEIGHT;
        style.text_height = 7.25;
    }
    style.override_flags = set.bits() as i32;
    for (edge, border, flag) in [
        (0, &mut style.top_border, CellEdgeFlags::TOP),
        (1, &mut style.right_border, CellEdgeFlags::RIGHT),
        (2, &mut style.bottom_border, CellEdgeFlags::BOTTOM),
        (3, &mut style.left_border, CellEdgeFlags::LEFT),
    ] {
        let mut own = BorderPropertyFlags::empty();
        if has(6 + 3 * edge) {
            own |= BorderPropertyFlags::COLOR;
            border.color = Color::from_index(1 + edge as i16);
        }
        if has(7 + 3 * edge) {
            own |= BorderPropertyFlags::LINE_WEIGHT;
            border.line_weight = LineWeight::from_value(50);
        }
        if has(8 + 3 * edge) {
            own |= BorderPropertyFlags::INVISIBILITY;
            border.invisible = true;
        }
        if !own.is_empty() {
            border.override_flags = own;
            style.applied_border_edges |= flag;
        }
    }
    style
}

/// AWE (T742): every override of a cell alone, all of them, and mixed ones, in
/// each version with flat cells. The writer reads the records back and refuses
/// one that does not end where its data ends.
#[test]
fn every_cell_override_survives_the_flat_dwg_layout() {
    let mut cases: Vec<u32> = (0..OVERRIDES).map(|bit| 1 << bit).collect();
    cases.push((1 << OVERRIDES) - 1);
    cases.extend((1..=60u32).map(|n| n.wrapping_mul(0x9E37_79B1) >> (32 - OVERRIDES)));
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
        let mut document = CadDocument::with_version(version);
        let text_style = document.text_styles.iter().next().unwrap().handle;
        let mut table = Table::new(Vector3::ZERO, cases.len(), 3);
        for (r, overrides) in cases.iter().enumerate() {
            for c in 0..3 {
                table.set_cell_text(r, c, &format!("R{r}C{c}"));
            }
            table.rows[r].cells[1].style = Some(cell_with(*overrides, text_style));
        }
        let handle = document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();
        let loaded = dwg_roundtrip(&document);
        let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
            panic!("expected table");
        };
        assert_eq!(table.rows.len(), cases.len(), "{version:?}");
        for (r, overrides) in cases.iter().enumerate() {
            let what = format!("{version:?} {overrides:#x}");
            let has = |bit: u32| overrides & (1 << bit) != 0;
            let cells = &table.rows[r].cells;
            for (c, cell) in cells.iter().enumerate() {
                assert_eq!(cell.text_value(), format!("R{r}C{c}"), "{what}");
            }
            let mut flags = [0, 0, 0];
            for (bit, flag) in [
                (0, 0x01),
                (1, 0x02),
                (2, 0x06),
                (3, 0x08),
                (4, 0x10),
                (5, 0x20),
            ] {
                if has(bit) {
                    flags[1] |= flag;
                }
            }
            for edge in 0..4 {
                // The right border is the left one of the next cell.
                let (cell, at) = if edge == 1 { (2, 3) } else { (1, edge) };
                let (color, weight, hidden) =
                    (has(6 + 3 * edge), has(7 + 3 * edge), has(8 + 3 * edge));
                if color {
                    flags[cell] |= 0x40 << at;
                }
                if weight || hidden {
                    flags[cell] |= 0x4400 << at;
                }
                if !(color || weight || hidden) {
                    continue;
                }
                let style = cells[cell].style.as_ref().expect(&what);
                let border = [
                    &style.top_border,
                    &style.right_border,
                    &style.bottom_border,
                    &style.left_border,
                ][at as usize];
                if color {
                    let want = Color::from_index(1 + edge as i16);
                    assert_eq!(border.color, want, "{what}: edge {edge}");
                }
                if weight {
                    let want = LineWeight::from_value(50);
                    assert_eq!(border.line_weight, want, "{what}: edge {edge}");
                }
                if weight || hidden {
                    assert_eq!(border.invisible, hidden, "{what}: edge {edge}");
                }
            }
            for (cell, flags) in cells.iter().zip(flags) {
                let word = cell.style.as_ref().map_or(0, |s| s.override_flags);
                assert_eq!(word, flags, "{what}");
            }
            let Some(style) = cells[1].style.as_ref() else {
                continue;
            };
            if has(0) {
                assert_eq!(style.alignment, 9, "{what}");
            }
            if has(1) || has(2) {
                assert_eq!(style.fill_enabled, has(2), "{what}");
            }
            if has(2) {
                assert_eq!(style.background_color, Color::from_index(3), "{what}");
            }
            if has(3) {
                assert_eq!(style.content_color, Color::from_index(4), "{what}");
            }
            if has(4) {
                assert_eq!(style.text_style_handle, Some(text_style), "{what}");
            }
            if has(5) {
                assert_eq!(style.text_height, 7.25, "{what}");
            }
        }
    }
}

/// AWE (T742): the 0/1 values of a table in DXF, groups 280, 281 and 283 of the
/// entity and 93 of a border in the TABLECONTENT. They are integer groups.
#[test]
fn table_flags_survive_dxf() {
    use acadrust::entities::table::LegacyTableStyleOverride;
    use acadrust::objects::ObjectType;
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        for binary in [false, true] {
            let mut document = CadDocument::with_version(version);
            let mut table = Table::new(Vector3::ZERO, 1, 1);
            table.set_cell_text(0, 0, "a");
            let mut content = table.clone();
            table.legacy_style_override = Some(LegacyTableStyleOverride {
                flags: 0x0001 | 0x0002 | 0x0100,
                title_suppressed: Some(true),
                header_suppressed: Some(true),
                row_fill_none: vec![true],
                ..Default::default()
            });
            let handle = document
                .add_entity(EntityType::Table(Box::new(table)))
                .unwrap();
            let mut style = CellStyle::new();
            style.top_border.override_flags = BorderPropertyFlags::INVISIBILITY;
            style.top_border.invisible = true;
            style.applied_border_edges = CellEdgeFlags::TOP;
            content.rows[0].cells[0].style = Some(style);
            let content_handle = document.allocate_handle();
            content.common.handle = content_handle;
            content.common.owner_handle = document.header.named_objects_dict_handle;
            document
                .objects
                .insert(content_handle, ObjectType::TableContent(content));

            let bytes = if binary {
                DxfWriter::new_binary(&document).write_to_vec()
            } else {
                DxfWriter::new(&document).write_to_vec()
            }
            .unwrap();
            let loaded = DxfReader::from_reader(Cursor::new(bytes))
                .unwrap()
                .read()
                .unwrap();
            let what = format!("{version:?} binary {binary}");
            let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
                panic!("expected table");
            };
            let own = table.legacy_style_override.as_ref().expect(&what);
            assert_eq!(own.title_suppressed, Some(true), "{what}");
            assert_eq!(own.header_suppressed, Some(true), "{what}");
            assert_eq!(own.row_fill_none, [true], "{what}");
            let Some(ObjectType::TableContent(content)) = loaded.objects.get(&content_handle)
            else {
                panic!("{what}: no TABLECONTENT");
            };
            let style = content.rows[0].cells[0].style.as_ref().expect(&what);
            assert!(style.top_border.invisible, "{what}");
        }
    }
}

/// The groups of the cells of the only table in a text DXF.
fn cell_groups(document: &CadDocument) -> Vec<(i32, String)> {
    let mut groups = table_groups(document);
    let first = groups.iter().position(|p| p.0 == 171).unwrap();
    groups.split_off(first)
}

/// The groups of the only table in a text DXF.
fn table_groups(document: &CadDocument) -> Vec<(i32, String)> {
    let bytes = DxfWriter::new(document).write_to_vec().unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let pairs: Vec<(i32, String)> = lines
        .chunks_exact(2)
        .map(|pair| (pair[0].parse().unwrap(), pair[1].to_string()))
        .collect();
    let start = pairs
        .iter()
        .position(|p| p.0 == 0 && p.1 == "ACAD_TABLE")
        .unwrap();
    pairs[start + 1..]
        .iter()
        .take_while(|p| p.0 != 0)
        .cloned()
        .collect()
}

/// AWE (T742): as in a DXF of AutoCAD 2023, 1 in the groups 285 to 289 of a
/// cell is a hidden border, and a weight alone has no such group.
#[test]
fn hidden_borders_are_one_in_dxf() {
    let weight = BorderPropertyFlags::LINE_WEIGHT;
    let both = weight | BorderPropertyFlags::INVISIBILITY;
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        for (own, hidden, group) in [
            (weight, false, None),
            (both, false, Some("0")),
            (both, true, Some("1")),
        ] {
            let what = format!("{version:?} {own:?} {hidden}");
            let mut style = CellStyle::new();
            style.top_border.line_weight = LineWeight::from_value(50);
            style.top_border.invisible = hidden;
            style.top_border.override_flags = own;
            style.applied_border_edges = CellEdgeFlags::TOP;
            let mut document = CadDocument::with_version(version);
            let mut table = Table::new(Vector3::ZERO, 1, 1);
            table.set_cell_text(0, 0, "a");
            table.rows[0].cells[0].style = Some(style);
            let handle = document
                .add_entity(EntityType::Table(Box::new(table)))
                .unwrap();
            let groups = cell_groups(&document);
            let value = |code: i32| {
                let found = groups.iter().find(|p| p.0 == code);
                found.map(|p| p.1.as_str())
            };
            assert_eq!(value(172), Some("1"), "{what}");
            assert_eq!(value(279), Some("50"), "{what}");
            assert_eq!(value(289), group, "{what}");
            let code = if version == DxfVersion::AC1018 {
                177
            } else {
                91
            };
            let word: i32 = value(code).unwrap().parse().unwrap();
            assert_eq!(word & 0x4000 != 0, group.is_some(), "{what}");

            // Reading it back, also as an earlier AWE build wrote it.
            let text = DxfWriter::new(&document).write_to_vec().unwrap();
            let text = String::from_utf8(text).unwrap();
            let at = text.find("  0\r\nACAD_TABLE\r\n").unwrap();
            let (head, body) = text.split_at(at);
            let body = body.replacen("172\r\n     1\r\n", "172\r\n     0\r\n", 1);
            let old = format!("{head}{body}");
            assert_ne!(old, text, "{what}");
            for (text, inverted) in [(text, false), (old, true)] {
                let loaded = DxfReader::from_reader(Cursor::new(text.into_bytes()))
                    .unwrap()
                    .read()
                    .unwrap();
                let style = cell_style(&loaded, handle);
                let invisible = group.is_some() && hidden != inverted;
                assert_eq!(style.top_border.invisible, invisible, "{what}");
                let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
                    panic!("expected table");
                };
                let cell = table.rows[0].cells[0].binary_layout();
                let border = &cell.style.as_ref().unwrap().top_border;
                assert_eq!(border.override_flags, own, "{what}");
            }
        }
    }
}

/// AWE (T742): a hidden border comes with a colour, 0 when it has none of its
/// own, and the bit of it. AutoCAD 2023 shows the border otherwise.
#[test]
fn hidden_borders_have_a_colour_in_dxf() {
    let hidden = BorderPropertyFlags::INVISIBILITY;
    let red = hidden | BorderPropertyFlags::COLOR;
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        for binary in [false, true] {
            for (own, color, written) in [
                (hidden, Color::ByBlock, "0"),
                // A colour left there without being an override.
                (hidden, Color::from_index(3), "0"),
                (red, Color::from_index(1), "1"),
            ] {
                let what = format!("{version:?} binary {binary} {own:?} {color}");
                let mut style = CellStyle::new();
                for border in [
                    &mut style.top_border,
                    &mut style.right_border,
                    &mut style.bottom_border,
                    &mut style.left_border,
                ] {
                    border.override_flags = own;
                    border.color = color;
                    border.line_weight = LineWeight::from_value(-2);
                    border.invisible = true;
                }
                style.applied_border_edges = CellEdgeFlags::TOP
                    | CellEdgeFlags::RIGHT
                    | CellEdgeFlags::BOTTOM
                    | CellEdgeFlags::LEFT;
                let mut document = CadDocument::with_version(version);
                let mut table = Table::new(Vector3::ZERO, 1, 1);
                table.set_cell_text(0, 0, "a");
                table.rows[0].cells[0].style = Some(style);
                let handle = document
                    .add_entity(EntityType::Table(Box::new(table)))
                    .unwrap();

                let groups = cell_groups(&document);
                let value = |code: i32| {
                    let found = groups.iter().find(|p| p.0 == code);
                    found.map(|p| p.1.as_str())
                };
                assert_eq!(value(172), Some("15"), "{what}");
                for (color, weight, visibility) in [
                    (69, 279, 289),
                    (65, 275, 285),
                    (66, 276, 286),
                    (68, 278, 288),
                ] {
                    assert_eq!(value(weight), Some("-2"), "{what}");
                    assert_eq!(value(visibility), Some("1"), "{what}");
                    assert_eq!(value(color), Some(written), "{what}");
                }
                // The word of AutoCAD for such a cell; 16 bits before 2007.
                let word = if version == DxfVersion::AC1018 {
                    value(177).unwrap().parse::<i32>().unwrap() & 0xFFFF
                } else {
                    value(91).unwrap().parse::<i32>().unwrap()
                };
                let want = if version == DxfVersion::AC1018 {
                    0xFFC0
                } else {
                    0x7FFC0
                };
                assert_eq!(word, want, "{what}");

                // Read back, the colour is an override only when it was one.
                let loaded = dxf_roundtrip(&document, binary);
                let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
                    panic!("expected table");
                };
                let cell = table.rows[0].cells[0].binary_layout();
                let style = cell.style.as_ref().unwrap();
                for border in [
                    &style.top_border,
                    &style.right_border,
                    &style.bottom_border,
                    &style.left_border,
                ] {
                    assert!(border.invisible, "{what}");
                    let set = own | BorderPropertyFlags::LINE_WEIGHT;
                    assert_eq!(border.override_flags, set, "{what}");
                    if own == red {
                        assert_eq!(border.color, color, "{what}");
                    }
                }
            }
        }
    }
}

fn dxf_roundtrip(document: &CadDocument, binary: bool) -> CadDocument {
    let writer = if binary {
        DxfWriter::new_binary(document)
    } else {
        DxfWriter::new(document)
    };
    DxfReader::from_reader(Cursor::new(writer.write_to_vec().unwrap()))
        .unwrap()
        .read()
        .unwrap()
}

/// AWE (T742): the true colours of a cell, in the entity and in a TABLECONTENT.
/// They were written and read as the nearest colour index.
#[test]
fn true_colours_of_a_cell_survive_dxf() {
    use acadrust::objects::ObjectType;
    type P = CellStylePropertyFlags;
    let rgb = |n: u8| Color::Rgb {
        r: 200 + n,
        g: 30 + n,
        b: 40 + n,
    };
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut style = CellStyle::new();
        style.override_flags = (P::BACKGROUND_COLOR | P::CONTENT_COLOR).bits() as i32;
        style.fill_enabled = true;
        style.background_color = rgb(1);
        style.content_color = rgb(2);
        for (n, border) in [
            (3, &mut style.right_border),
            (4, &mut style.bottom_border),
            (6, &mut style.left_border),
            (7, &mut style.top_border),
        ] {
            border.color = rgb(n);
            border.override_flags = BorderPropertyFlags::COLOR;
        }
        style.applied_border_edges =
            CellEdgeFlags::TOP | CellEdgeFlags::RIGHT | CellEdgeFlags::BOTTOM | CellEdgeFlags::LEFT;
        let mut document = CadDocument::with_version(version);
        let mut table = Table::new(Vector3::ZERO, 1, 1);
        table.set_cell_text(0, 0, "a");
        table.rows[0].cells[0].style = Some(style);
        let mut content = table.clone();
        content.rows[0].cells[0].contents[0].color = rgb(8);
        content.rows[0].cells[0].contents[0].format_override_flags = P::CONTENT_COLOR.bits() as i32;
        let handle = document
            .add_entity(EntityType::Table(Box::new(table)))
            .unwrap();
        let content_handle = document.allocate_handle();
        content.common.handle = content_handle;
        content.common.owner_handle = document.header.named_objects_dict_handle;
        document
            .objects
            .insert(content_handle, ObjectType::TableContent(content));

        // The index comes first, then the true colour.
        let groups = cell_groups(&document);
        for (index, true_color, n) in [
            (63, 421, 1),
            (64, 422, 2),
            (65, 423, 3),
            (66, 424, 4),
            (68, 426, 6),
            (69, 427, 7),
        ] {
            let at = groups.iter().position(|p| p.0 == index).unwrap();
            let nearest = rgb(n).approximate_index().to_string();
            assert_eq!(groups[at].1, nearest, "{version:?} {index}");
            let value = rgb(n).to_true_color_value().unwrap().to_string();
            assert_eq!(groups[at + 1], (true_color, value), "{version:?}");
        }

        for binary in [false, true] {
            let what = format!("{version:?} binary {binary}");
            let loaded = dxf_roundtrip(&document, binary);
            let Some(ObjectType::TableContent(content)) = loaded.objects.get(&content_handle)
            else {
                panic!("{what}: no TABLECONTENT");
            };
            let cell = &content.rows[0].cells[0];
            assert_eq!(cell.contents[0].color, rgb(8), "{what}");
            for style in [cell_style(&loaded, handle), cell.style.as_ref().unwrap()] {
                assert!(style.fill_enabled, "{what}");
                assert_eq!(style.background_color, rgb(1), "{what}");
                assert_eq!(style.content_color, rgb(2), "{what}");
                assert_eq!(style.right_border.color, rgb(3), "{what}");
                assert_eq!(style.bottom_border.color, rgb(4), "{what}");
                assert_eq!(style.left_border.color, rgb(6), "{what}");
                assert_eq!(style.top_border.color, rgb(7), "{what}");
            }
        }
    }
}

/// AWE (T742): true colours among the overrides of the table itself are read.
#[test]
fn true_colours_of_the_table_overrides_are_read() {
    use acadrust::entities::table::{LegacyBorderOverrides, LegacyTableStyleOverride};
    let mut document = CadDocument::with_version(DxfVersion::AC1032);
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_cell_text(0, 0, "a");
    table.legacy_style_override = Some(LegacyTableStyleOverride {
        flags: 0x0020 | 0x0800,
        row_colors: vec![Color::from_index(11)],
        row_fill_colors: vec![Color::from_index(12)],
        ..Default::default()
    });
    table.legacy_border_colors = Some(LegacyBorderOverrides {
        flags: 0x01 | 0x02,
        values: vec![Color::from_index(13), Color::from_index(14)],
    });
    let handle = document
        .add_entity(EntityType::Table(Box::new(table)))
        .unwrap();
    let bytes = DxfWriter::new(&document).write_to_vec().unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let at = text.find("  0\r\nACAD_TABLE\r\n").unwrap();
    let (head, body) = text.split_at(at);
    let mut body = body.to_string();
    for (group, index, true_color, value) in [(64, 11, 422, 1), (63, 12, 421, 2), (64, 13, 422, 3)]
    {
        let from = format!(" {group}\r\n    {index}\r\n");
        assert!(body.contains(&from), "{group} {index}");
        let to = format!("{from}{true_color}\r\n     {value}\r\n");
        body = body.replacen(&from, &to, 1);
    }
    let loaded = DxfReader::from_reader(Cursor::new(format!("{head}{body}").into_bytes()))
        .unwrap()
        .read()
        .unwrap();
    let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
        panic!("expected table");
    };
    let rgb = Color::from_true_color_value;
    let own = table.legacy_style_override.as_ref().unwrap();
    assert_eq!(own.row_colors, [rgb(1)]);
    assert_eq!(own.row_fill_colors, [rgb(2)]);
    let borders = table.legacy_border_colors.as_ref().unwrap();
    assert_eq!(borders.values, [rgb(3), Color::from_index(14)]);
}

/// AWE (T742): the true colours of a table style. The index next to them was 7.
#[test]
fn true_colours_of_a_table_style_survive_dxf() {
    use acadrust::objects::{ObjectType, TableStyle};
    fn standard(document: &CadDocument) -> &TableStyle {
        document
            .objects
            .values()
            .find_map(|object| match object {
                ObjectType::TableStyle(style) if style.name == "Standard" => Some(style),
                _ => None,
            })
            .unwrap()
    }
    let text_color = Color::from_rgb(200, 30, 40);
    let fill_color = Color::from_rgb(10, 120, 230);
    let border_color = Color::from_rgb(90, 60, 154);
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut document = CadDocument::with_version(version);
        for object in document.objects.values_mut() {
            if let ObjectType::TableStyle(style) = object {
                style.data_row_style.text_color = text_color;
                style.data_row_style.fill_color = fill_color;
                style.data_row_style.left_border.color = border_color;
            }
        }
        for binary in [false, true] {
            let loaded = dxf_roundtrip(&document, binary);
            let row = &standard(&loaded).data_row_style;
            let what = format!("{version:?} binary {binary}");
            assert_eq!(row.text_color, text_color, "{what}");
            assert_eq!(row.fill_color, fill_color, "{what}");
            assert_eq!(row.left_border.color, border_color, "{what}");
        }
        let text = String::from_utf8(DxfWriter::new(&document).write_to_vec().unwrap()).unwrap();
        let index = text_color.approximate_index();
        let want = format!(" 62\r\n{index:>6}\r\n420\r\n");
        assert!(text.contains(&want), "{version:?}");
    }
}

/// AWE (T742): the flat bits are taken as such only when the style says nothing
/// of the R2010+ layout, where 0x06 is a rotation and a data format.
#[test]
fn a_rotated_cell_gets_no_fill() {
    let mut cell = TableCell::text("a");
    let mut style = CellStyle::new();
    style.override_flags = 0x02 | 0x04;
    style.background_color = Color::from_index(1);
    style.fill_enabled = true;
    cell.style = Some(style);
    let flat = cell.legacy_layout(None, None);
    assert_eq!(flat.style.as_ref().unwrap().override_flags, 0x06);
    // As the readers of TABLECONTENT leave it.
    cell.style.as_mut().unwrap().margin_override_flags = 1;
    let flat = cell.legacy_layout(None, None);
    assert_eq!(flat.style.as_ref().unwrap().override_flags, 0);
}

#[test]
fn binary_cells_keep_their_existing_layout() {
    let mut cell = TableCell::text("binary value");
    let mut style = CellStyle::new();
    style.override_flags = CellStylePropertyFlags::BACKGROUND_COLOR.bits() as i32;
    style.background_color = Color::from_index(1);
    style.applied_border_edges = CellEdgeFlags::TOP;
    style.top_border.color = Color::from_index(3);
    style.top_border.override_flags = BorderPropertyFlags::COLOR;
    cell.style = Some(style);

    let converted = cell.binary_layout();
    assert!(matches!(converted, Cow::Borrowed(_)));
    assert_eq!(converted.as_ref(), &cell);
}

/// AWE (T742): a TABLESTYLE record without margins (`KB` of AutoCAD 2023) has the
/// default 0.06, as in its DXF; the save to 2004 writes that. Margins of 0 stay 0.
#[test]
fn a_table_style_without_margins_has_the_default_ones() {
    fn standard(document: &mut CadDocument) -> &mut TableStyle {
        let mut objects = document.objects.values_mut();
        let found = objects.find_map(|object| match object {
            ObjectType::TableStyle(style) if style.name == "Standard" => Some(style),
            _ => None,
        });
        found.unwrap()
    }
    for (margin_override_flags, want) in [(0, 0.06), (1, 0.0)] {
        let mut document = CadDocument::with_version(DxfVersion::AC1032);
        let base = TableCellStyleData {
            style_type: 5,
            data_flags: 1,
            margin_override_flags,
            ..TableCellStyleData::default()
        };
        standard(&mut document).modern_style = Some(NamedTableCellStyle {
            cell_style: base,
            id: 4,
            style_type: 2,
            name: "Table".to_string(),
        });
        let mut loaded = dwg_roundtrip(&document);
        let style = standard(&mut loaded);
        assert_eq!(
            (style.horizontal_margin, style.vertical_margin),
            (want, want)
        );
        let kept = &style.modern_style.as_ref().unwrap().cell_style;
        assert_eq!(kept.margin_override_flags, margin_override_flags);

        loaded.version = DxfVersion::AC1018;
        let mut old = dwg_roundtrip(&loaded);
        let style = standard(&mut old);
        assert_eq!(
            (style.horizontal_margin, style.vertical_margin),
            (want, want)
        );
    }
}

/// AWE (T742): a 3 x 3 table whose middle cell has four borders of its own, as
/// AutoCAD 2023 writes it: the right one in the left edge of the next cell, the
/// bottom one in the top edge of the cell below.
fn split_edges(version: DxfVersion, border: &CellBorder) -> (CadDocument, Handle) {
    let mut table = Table::new(Vector3::ZERO, 3, 3);
    for row in 0..3 {
        for column in 0..3 {
            table.set_cell_text(row, column, "a");
        }
    }
    for (row, column, top, left) in [(1, 1, true, true), (1, 2, false, true), (2, 1, true, false)] {
        let mut style = CellStyle::new();
        if top {
            style.top_border = border.clone();
            style.applied_border_edges |= CellEdgeFlags::TOP;
        }
        if left {
            style.left_border = border.clone();
            style.applied_border_edges |= CellEdgeFlags::LEFT;
        }
        table.rows[row].cells[column].style = Some(style);
    }
    let mut document = CadDocument::with_version(version);
    let handle = document
        .add_entity(EntityType::Table(Box::new(table)))
        .unwrap();
    (document, handle)
}

fn table_of(document: &CadDocument, handle: Handle) -> &Table {
    let Some(EntityType::Table(table)) = document.get_entity(handle) else {
        panic!("expected table");
    };
    table
}

/// The top, right, bottom and left borders of a cell that override anything.
fn own_borders(table: &Table, row: usize, column: usize) -> [Option<CellBorder>; 4] {
    let cell = table.rows[row].cells[column].binary_layout();
    let Some(style) = cell.style.as_ref() else {
        return [None, None, None, None];
    };
    [
        &style.top_border,
        &style.right_border,
        &style.bottom_border,
        &style.left_border,
    ]
    .map(|border| (!border.override_flags.is_empty()).then(|| border.clone()))
}

/// AWE (T742): both cells of an edge get the border AutoCAD keeps in one of
/// them, and a 2018 drawing saved from the DXF has it. The hidden case is
/// `an-2018.dxf` of T743, where AutoCAD reports these edges for the original.
#[test]
fn borders_kept_in_the_next_cell_are_joined() {
    let mut hidden = CellBorder::new();
    hidden.line_weight = LineWeight::from_value(-2);
    hidden.invisible = true;
    hidden.override_flags = BorderPropertyFlags::INVISIBILITY;
    let mut red = CellBorder::new();
    red.color = Color::from_index(1);
    red.line_weight = LineWeight::from_value(50);
    red.override_flags = BorderPropertyFlags::COLOR | BorderPropertyFlags::LINE_WEIGHT;
    let mut colored = CellBorder::new();
    colored.color = Color::from_index(3);
    colored.override_flags = BorderPropertyFlags::COLOR;
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        for border in [&hidden, &red, &colored] {
            let (document, handle) = split_edges(version, border);
            let edges: Vec<String> = cell_groups(&document)
                .into_iter()
                .filter(|p| p.0 == 172)
                .map(|p| p.1)
                .collect();
            assert_eq!(edges, ["0", "0", "0", "0", "9", "8", "0", "1", "0"]);
            for binary in [false, true] {
                let what = format!("{version:?} binary {binary} {border:?}");
                let mut read = dxf_roundtrip(&document, binary);
                let flags = &table_of(&read, handle).rows[1].cells[1].edge_flags;
                assert_eq!(*flags, 15, "{what}");
                read.version = DxfVersion::AC1032;
                let saved = dwg_roundtrip(&read);
                for (from, document) in [("dxf", &read), ("dwg", &saved)] {
                    let table = table_of(document, handle);
                    for row in 0..3 {
                        for column in 0..3 {
                            // Top, right, bottom, left.
                            let expected = match (row, column) {
                                (1, 1) => [true; 4],
                                (0, 1) => [false, false, true, false],
                                (1, 0) => [false, true, false, false],
                                (1, 2) => [false, false, false, true],
                                (2, 1) => [true, false, false, false],
                                _ => [false; 4],
                            };
                            let own = own_borders(table, row, column);
                            for (own, expected) in own.iter().zip(expected) {
                                let what = format!("{what} {from} ({row}, {column})");
                                assert_eq!(own.is_some(), expected, "{what}");
                                let Some(own) = own else { continue };
                                assert_eq!(own.invisible, border.invisible, "{what}");
                                let set = border.override_flags;
                                assert!(own.override_flags.contains(set), "{what}");
                                let color = BorderPropertyFlags::COLOR;
                                assert_eq!(
                                    own.override_flags.contains(color),
                                    set.contains(color),
                                    "{what}"
                                );
                                if set.contains(color) {
                                    assert_eq!(own.color, border.color, "{what}");
                                }
                                if set.contains(BorderPropertyFlags::LINE_WEIGHT) {
                                    assert_eq!(own.line_weight, border.line_weight, "{what}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// AWE (T742): a border a cell has itself is not replaced by the one of the
/// next cell.
#[test]
fn joined_borders_do_not_replace_the_ones_of_the_cell() {
    let mut red = CellBorder::new();
    red.color = Color::from_index(1);
    red.override_flags = BorderPropertyFlags::COLOR;
    let (mut document, handle) = split_edges(DxfVersion::AC1032, &red);
    let Some(EntityType::Table(table)) = document.get_entity_mut(handle) else {
        panic!("expected table");
    };
    let style = table.rows[1].cells[1].style.as_mut().unwrap();
    style.right_border.color = Color::from_index(5);
    style.right_border.override_flags = BorderPropertyFlags::COLOR;
    style.applied_border_edges |= CellEdgeFlags::RIGHT;

    let read = dxf_roundtrip(&document, false);
    let table = table_of(&read, handle);
    let color = |row, column, edge: usize| {
        own_borders(table, row, column)[edge]
            .as_ref()
            .map(|border| border.color)
    };
    assert_eq!(color(1, 1, 1), Some(Color::from_index(5)));
    assert_eq!(color(1, 1, 2), Some(Color::from_index(1)));
    assert_eq!(color(1, 2, 3), Some(Color::from_index(1)));
}

/// AWE (T742): `bang.dwg` of T743: text, fill and all borders of the data rows
/// set for the whole table. A 2018 drawing keeps them in the styles of the rows.
fn colored_data_rows() -> Table {
    type P = CellStylePropertyFlags;
    let border = CellBorder::with_color(Color::Rgb {
        r: 90,
        g: 60,
        b: 170,
    });
    let mut table = Table::new(Vector3::ZERO, 4, 2);
    for row in 0..4 {
        table.rows[row].style_id = [1, 2, 3, 3][row];
        for column in 0..2 {
            table.set_cell_text(row, column, "a");
        }
    }
    for row in [2, 3] {
        let mut style = CellStyle::new();
        style.override_flags = (P::BACKGROUND_COLOR | P::CONTENT_COLOR).bits() as i32;
        style.fill_enabled = true;
        style.background_color = Color::Rgb {
            r: 10,
            g: 120,
            b: 230,
        };
        style.content_color = Color::Rgb {
            r: 200,
            g: 30,
            b: 40,
        };
        style.right_border = border.clone();
        style.bottom_border = border.clone();
        style.left_border = border.clone();
        style.applied_border_edges =
            CellEdgeFlags::RIGHT | CellEdgeFlags::BOTTOM | CellEdgeFlags::LEFT;
        // Only the first data row has its top border.
        if row == 2 {
            style.top_border = border.clone();
            style.applied_border_edges |= CellEdgeFlags::TOP;
        }
        for edge in [
            CellEdgeFlags::INSIDE_HORIZONTAL,
            CellEdgeFlags::INSIDE_VERTICAL,
        ] {
            style.additional_borders.push((edge.bits(), border.clone()));
        }
        table.rows[row].style = Some(style);
    }
    table
}

fn table_document(version: DxfVersion, table: Table) -> (CadDocument, Handle) {
    let mut document = CadDocument::with_version(version);
    let handle = document
        .add_entity(EntityType::Table(Box::new(table)))
        .unwrap();
    (document, handle)
}

/// The values of a group in the cells of the only table, `None` where a cell
/// does not have it.
fn values_by_cell(document: &CadDocument, code: i32) -> Vec<Option<String>> {
    let mut cells: Vec<Option<String>> = Vec::new();
    for (group, value) in cell_groups(document) {
        if group == 171 {
            cells.push(None);
        } else if group == code {
            *cells.last_mut().unwrap() = Some(value);
        }
    }
    cells
}

/// AWE (T742): the DXF has the colours of the whole table in the groups of
/// AutoCAD 2023 (measured by T743), and again in the cells.
#[test]
fn borders_of_the_whole_table_are_written_to_dxf() {
    let line = 5913770;
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let (document, handle) = table_document(version, colored_data_rows());
        let groups = table_groups(&document);
        let first = groups.iter().position(|p| p.0 == 93).unwrap();
        let head: Vec<(i32, i32)> = groups[first..]
            .iter()
            .take_while(|p| p.0 != 141)
            .map(|p| (p.0, p.1.parse().unwrap()))
            .collect();
        let nearest = |rgb: i32| Color::from_true_color_value(rgb).approximate_index() as i32;
        let (fill, text) = (686310, 13114920);
        let mut expected = vec![(93, 9344), (94, 258048), (95, 0), (96, 0)];
        expected.extend([(63, nearest(fill)), (421, fill)]);
        expected.extend([(64, nearest(text)), (422, text), (283, 0)]);
        for code in [64, 65, 66, 63, 68, 69] {
            expected.extend([(code, nearest(line)), (code + 358, line)]);
        }
        assert_eq!(head, expected, "{version:?}");

        // The edges each cell has, as in the DXF of AutoCAD.
        let edges: Vec<i32> = values_by_cell(&document, 172)
            .into_iter()
            .map(|value| value.unwrap().parse().unwrap())
            .collect();
        assert_eq!(edges, [0, 0, 0, 0, 9, 11, 13, 15], "{version:?}");
        for (code, from) in [(426, 4), (427, 4)] {
            let values = values_by_cell(&document, code);
            for (cell, value) in values.into_iter().enumerate() {
                let expected = (cell >= from).then(|| line.to_string());
                assert_eq!(value, expected, "{version:?} {code} cell {cell}");
            }
        }

        for binary in [false, true] {
            let read = dxf_roundtrip(&document, binary);
            let table = table_of(&read, handle);
            for (row, column) in [(2, 0), (2, 1), (3, 0), (3, 1)] {
                for border in own_borders(table, row, column) {
                    let border = border.unwrap();
                    assert_eq!(border.color, Color::from_true_color_value(line));
                }
            }
            let own = table.legacy_style_override.as_ref().unwrap();
            assert_eq!(own.flags, 9344);
            assert_eq!(own.row_colors, [Color::from_true_color_value(text)]);
            assert_eq!(own.row_fill_colors, [Color::from_true_color_value(fill)]);
            let borders = table.legacy_border_colors.as_ref().unwrap();
            assert_eq!(borders.values, [Color::from_true_color_value(line); 6]);
        }
    }
}

/// AWE (T742): the flat DWG layout has the borders of the row styles too.
#[test]
fn borders_of_the_whole_table_survive_the_flat_dwg_layout() {
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
        let (document, handle) = table_document(version, colored_data_rows());
        let read = dwg_roundtrip(&document);
        let edges: Vec<u8> = table_of(&read, handle)
            .rows
            .iter()
            .flat_map(|row| row.cells.iter().map(|cell| cell.edge_flags))
            .collect();
        assert_eq!(edges, [0, 0, 0, 0, 9, 11, 13, 15], "{version:?}");
    }
}

/// AWE (T742): a border of a cell wins over the one of its row, also on the
/// edge it shares with the next cell.
#[test]
fn a_border_of_a_cell_wins_over_the_row() {
    let mut table = colored_data_rows();
    let blue = Color::from_index(5);
    let mut style = CellStyle::new();
    style.right_border = CellBorder::with_color(blue);
    style.bottom_border = CellBorder::with_color(blue);
    style.applied_border_edges = CellEdgeFlags::RIGHT | CellEdgeFlags::BOTTOM;
    table.rows[2].cells[0].style = Some(style);
    let (document, _) = table_document(DxfVersion::AC1032, table);
    let value = |code: i32, cell: usize| values_by_cell(&document, code)[cell].clone();
    // The cell has its two edges and the left and top ones of the row.
    assert_eq!(value(172, 4).as_deref(), Some("15"));
    assert_eq!(value(65, 4).as_deref(), Some("5"));
    assert_eq!(value(66, 4).as_deref(), Some("5"));
    // The cells on the other side leave the shared edge to it.
    assert_eq!(value(68, 5), None);
    assert_eq!(value(69, 6), None);
    assert!(value(69, 5).is_some());
    assert!(value(68, 6).is_some());
}
