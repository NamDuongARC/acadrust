//! Style dictionaries follow the version that introduced their objects.
//!
//! TABLESTYLE and MLEADERSTYLE are kept from R2000 (AC1015), as the reference
//! CAD application does (AWE T738). R14 saves drop the dictionaries and the
//! styles they hold.

use acadrust::objects::ObjectType;
use acadrust::types::DxfVersion;
use acadrust::{CadDocument, DwgReader, DwgWriter};
use std::collections::BTreeMap;

const FIXTURE: &str = "tests/fixtures/dynamic-blocks/point.dwg";
const STYLES: [&str; 2] = ["ACAD_TABLESTYLE", "ACAD_MLEADERSTYLE"];

/// Style counts plus the named-objects entries that reach them.
fn styles(doc: &CadDocument) -> (usize, usize, BTreeMap<String, u64>) {
    let tables = doc
        .objects
        .values()
        .filter(|o| matches!(o, ObjectType::TableStyle(_)))
        .count();
    let leaders = doc
        .objects
        .values()
        .filter(|o| matches!(o, ObjectType::MultiLeaderStyle(_)))
        .count();

    let mut entries = BTreeMap::new();
    let root = doc.header.named_objects_dict_handle;
    if let Some(ObjectType::Dictionary(dictionary)) = doc.objects.get(&root) {
        for (name, handle) in &dictionary.entries {
            if STYLES.contains(&name.as_str()) {
                entries.insert(name.clone(), handle.value());
            }
        }
    }
    (tables, leaders, entries)
}

fn read(path: &str) -> CadDocument {
    DwgReader::from_file(path)
        .and_then(|mut reader| reader.read())
        .expect("read fixture")
}

fn write_at(doc: &CadDocument, version: DxfVersion) -> CadDocument {
    let mut document = doc.clone();
    document.version = version;
    let bytes = DwgWriter::write_to_vec(&document).expect("write");

    let path = std::env::temp_dir().join(format!("iss18_legacy_styles_{version}.dwg"));
    std::fs::write(&path, &bytes).expect("spill written bytes");
    let mut reader = DwgReader::from_file(&path).expect("reopen written bytes");
    let back = reader.read().expect("read back");
    let _ = std::fs::remove_file(&path);
    back
}

fn keeps(version: DxfVersion) -> bool {
    version >= DxfVersion::AC1015
}

#[test]
fn legacy_writes_keep_styles_only_from_their_introduction_version() {
    let input = read(FIXTURE);
    let (want_tables, want_leaders, want_entries) = styles(&input);
    assert!(
        want_tables > 0 && want_leaders > 0 && want_entries.len() == STYLES.len(),
        "fixture must carry both styles: tables={want_tables} leaders={want_leaders} entries={want_entries:?}"
    );

    for version in [
        DxfVersion::AC1014,
        DxfVersion::AC1015,
        DxfVersion::AC1018,
        DxfVersion::AC1021,
        DxfVersion::AC1024,
        DxfVersion::AC1027,
        DxfVersion::AC1032,
    ] {
        let back = write_at(&input, version);
        let (tables, leaders, entries) = styles(&back);
        let kept = keeps(version);

        assert_eq!(
            tables,
            if kept { want_tables } else { 0 },
            "{version:?}: TABLESTYLE"
        );
        assert_eq!(
            leaders,
            if kept { want_leaders } else { 0 },
            "{version:?}: MLEADERSTYLE"
        );
        for name in STYLES {
            assert_eq!(
                entries.get(name).copied(),
                kept.then(|| want_entries[name]),
                "{version:?}: {name}"
            );
            if let Some(value) = entries.get(name) {
                assert!(
                    back.objects.keys().any(|handle| handle.value() == *value),
                    "{version:?}: {name} entry points at {value:X}, which is not an object"
                );
            }
        }
    }
}
