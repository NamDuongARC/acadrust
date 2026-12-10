//! AWE (T610c): page layouts of an AC1021 save, for having the reference
//! application open variants of WORK w0533 (its 2007 save crashes the
//! reference application depending on where the object pages are cut, T601).
//! Synthetic drawings only.

use std::io::Cursor;

use crate::document::CadDocument;
use crate::entities::{EntityType, Line};
use crate::io::dwg::dwg_writer::{ac21_page_ends, Ac21Layout};
use crate::io::dwg::{DwgReader, DwgWriter};
use crate::types::{DxfVersion, Vector3};

fn drawing(lines: usize) -> CadDocument {
    let mut document = CadDocument::new();
    document.version = DxfVersion::AC1021;
    for i in 0..lines {
        let x = i as f64;
        document
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::new(x, 0.0, 0.0),
                Vector3::new(x, 10.0 + x * 0.5, 0.0),
            )))
            .expect("line");
    }
    document
}

fn lines(document: &CadDocument) -> Vec<(i64, i64)> {
    let mut out: Vec<_> = document
        .entities()
        .filter_map(|e| match e {
            EntityType::Line(l) => Some((l.start.x as i64, (l.end.y * 2.0) as i64)),
            _ => None,
        })
        .collect();
    out.sort_unstable();
    out
}

/// (data offset, decompressed size) of each page of section `name`.
fn pages(bytes: &[u8], name: &str) -> Vec<(u64, u64)> {
    let info = DwgReader::from_stream(Cursor::new(bytes.to_vec()))
        .read_file_header()
        .expect("file header");
    let section = info
        .section_descriptors
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("section {name}"));
    let mut out: Vec<_> = section
        .pages
        .iter()
        .map(|p| (p.offset, p.decompressed_size))
        .collect();
    out.sort_unstable();
    out
}

fn save(document: &CadDocument, layout: Ac21Layout) -> Vec<u8> {
    Ac21Layout::with(layout, || DwgWriter::write_to_vec(document).expect("write"))
}

#[test]
fn fixed_and_object_page_ends() {
    assert_eq!(ac21_page_ends("fixed", 10, 25, &[]), vec![10, 20, 25]);
    assert_eq!(ac21_page_ends("fixed", 10, 10, &[]), vec![10]);
    // Objects start at 0, 4, 9, 13, 21: each page ends at the last start
    // within its 10 bytes.
    let map = [(1, 0), (2, 4), (3, 9), (4, 13), (5, 21)];
    assert_eq!(ac21_page_ends("objects", 10, 25, &map), vec![9, 13, 21, 25]);
    // An object longer than a page is cut where the page is full.
    assert_eq!(
        ac21_page_ends("objects", 10, 30, &[(1, 0)]),
        vec![10, 20, 30]
    );
}

/// Every layout reads back as the same drawing; the object pages follow the
/// layout (fixed size, or cut at object starts with sizes that vary, the
/// default since WORK w0533's 2007 save crashed the reference application with
/// fixed 0xF800 pages), and the handle map can be one page.
#[test]
fn layouts_read_back_the_same_drawing() {
    let document = drawing(4000);
    let want = lines(&document);
    // Default: object pages end at object starts (at most 0xF800 bytes, the
    // sizes vary), unlike the old layout of fixed 0xF800 pages.
    let default = save(&document, Ac21Layout::default());
    let objects = pages(&default, "AcDb:AcDbObjects");
    assert!(objects.len() > 2, "several object pages: {objects:?}");
    assert!(objects.iter().all(|(_, size)| *size <= 0xF800));
    assert!(objects[..objects.len() - 1]
        .iter()
        .any(|(_, size)| *size < 0xF800));
    let old = save(
        &document,
        Ac21Layout {
            objects: Some(("fixed".into(), 0xF800)),
            ..Ac21Layout::default()
        },
    );
    let objects = pages(&old, "AcDb:AcDbObjects");
    assert!(objects[..objects.len() - 1]
        .iter()
        .all(|(_, size)| *size == 0xF800));

    let layouts = [
        Ac21Layout {
            objects: Some(("fixed".into(), 0x7C00)),
            ..Ac21Layout::default()
        },
        Ac21Layout {
            objects: Some(("objects".into(), 0xF800)),
            ..Ac21Layout::default()
        },
        Ac21Layout {
            handles_one_page: true,
            ..Ac21Layout::default()
        },
        Ac21Layout {
            no_lz77: true,
            ..Ac21Layout::default()
        },
    ];
    for layout in layouts {
        let bytes = save(&document, layout.clone());
        let back = DwgReader::from_stream(Cursor::new(bytes.clone()))
            .read()
            .unwrap_or_else(|e| panic!("{layout:?}: {e:?}"));
        assert_eq!(lines(&back), want, "{layout:?}");
        let objects = pages(&bytes, "AcDb:AcDbObjects");
        let total: u64 = objects.iter().map(|(_, size)| size).sum();
        let mut next = 0;
        for (offset, size) in &objects {
            assert_eq!(*offset, next, "{layout:?}: pages are contiguous");
            next += size;
        }
        assert_eq!(next, total);
        match &layout.objects {
            Some((mode, 0x7C00)) if mode == "fixed" => {
                assert!(objects[..objects.len() - 1]
                    .iter()
                    .all(|(_, size)| *size == 0x7C00));
            }
            Some((mode, size)) if mode == "objects" => {
                assert!(objects.iter().all(|(_, s)| *s <= *size as u64));
                assert!(
                    objects[..objects.len() - 1]
                        .iter()
                        .any(|(_, s)| *s < *size as u64),
                    "cut at object starts, not every {size} bytes"
                );
            }
            _ => {}
        }
        if layout.handles_one_page {
            assert_eq!(pages(&bytes, "AcDb:Handles").len(), 1, "{layout:?}");
        }
    }
}
