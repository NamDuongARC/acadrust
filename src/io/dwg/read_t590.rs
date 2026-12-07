//! AWE (T590): a DWG read rebuilds an `ACAD_PLOTSTYLENAME` dictionary whose
//! default names a missing object, as the reference application's RECOVER
//! does (E8 w0063). Synthetic drawings only.

use std::io::Cursor;

use crate::document::CadDocument;
use crate::io::dwg::{DwgReadOptions, DwgReader, DwgWriter};
use crate::objects::{DictionaryWithDefault, ObjectType};
use crate::types::{DxfVersion, Handle};

const VERSIONS: [DxfVersion; 6] = [
    DxfVersion::AC1015,
    DxfVersion::AC1018,
    DxfVersion::AC1021,
    DxfVersion::AC1024,
    DxfVersion::AC1027,
    DxfVersion::AC1032,
];

const CODE: &str = "plot-style-dictionary-rebuilt";

fn plot_styles(document: &CadDocument) -> (Handle, DictionaryWithDefault) {
    let root = document.header.named_objects_dict_handle;
    let handle = match document.objects.get(&root) {
        Some(ObjectType::Dictionary(root)) => root.get("ACAD_PLOTSTYLENAME").expect("member"),
        other => panic!("root dictionary: {other:?}"),
    };
    match document.objects.get(&handle) {
        Some(ObjectType::DictionaryWithDefault(dictionary)) => (handle, dictionary.clone()),
        other => panic!("ACAD_PLOTSTYLENAME: {other:?}"),
    }
}

/// The shape of E8 w0063: the dictionary has no item and its default (340)
/// names a handle the file does not hold. Layer 0 names that handle as its
/// plot style, as layers of a new drawing name the `Normal` placeholder.
fn drawing_with_dangling_default(version: DxfVersion) -> (CadDocument, Handle, Handle) {
    let mut document = CadDocument::with_version(version);
    let (dictionary_handle, dictionary) = plot_styles(&document);
    let placeholder = dictionary.default_handle;
    assert!(matches!(
        document.objects.get(&placeholder),
        Some(ObjectType::PlaceHolder(_))
    ));
    document.objects.remove(&placeholder);
    if let Some(ObjectType::DictionaryWithDefault(dictionary)) =
        document.objects.get_mut(&dictionary_handle)
    {
        dictionary.entries.clear();
    }
    for layer in document.layers.iter_mut() {
        layer.plotstyle_handle = placeholder;
    }
    (document, dictionary_handle, placeholder)
}

fn strict(bytes: Vec<u8>) -> crate::io::read::ReadOutcome {
    DwgReader::from_stream(Cursor::new(bytes))
        .read_with_stats()
        .expect("strict read")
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

fn assert_rebuilt(document: &CadDocument, dictionary_handle: Handle, missing: Handle, what: &str) {
    let (handle, dictionary) = plot_styles(document);
    assert_eq!(
        handle, dictionary_handle,
        "{what}: dictionary keeps its handle"
    );
    // The placeholder takes the handle no record of the file used, so the
    // layers that named it resolve again.
    assert_eq!(dictionary.default_handle, missing, "{what}");
    assert_eq!(
        dictionary.entries,
        vec![("Normal".to_string(), missing)],
        "{what}"
    );
    match document.objects.get(&missing) {
        Some(ObjectType::PlaceHolder(placeholder)) => {
            assert_eq!(placeholder.owner, dictionary_handle, "{what}")
        }
        other => panic!("{what}: Normal placeholder: {other:?}"),
    }
    for layer in document.layers.iter() {
        assert_eq!(
            layer.plotstyle_handle, missing,
            "{what}: layer {}",
            layer.name
        );
    }
    assert!(document.header.handle_seed > missing.value(), "{what}");
}

/// E8 w0063 (AC1032): the reference application only opens the drawing, and
/// every AWE save of it, through RECOVER, which drops this dictionary
/// (`eUnknownHandle`) and creates a new one. Strict and recover reads now
/// give it a `Normal` placeholder at the missing handle with a warning, and
/// a save of that read reads back clean.
#[test]
fn a_plot_style_dictionary_with_a_dangling_default_is_rebuilt() {
    for version in VERSIONS {
        let (document, dictionary_handle, missing) = drawing_with_dangling_default(version);
        let bytes = DwgWriter::write_to_vec(&document).expect("write");

        let read = strict(bytes.clone());
        assert_eq!(read.stats.skipped_source_records, 0, "{version:?}");
        let diagnostic = read
            .stats
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == CODE)
            .unwrap_or_else(|| panic!("{version:?}: no {CODE}"));
        assert_eq!(
            diagnostic.record_handle,
            Some(dictionary_handle.value()),
            "{version:?}"
        );
        assert_rebuilt(&read.document, dictionary_handle, missing, "strict");
        assert_rebuilt(
            &recover(bytes).document,
            dictionary_handle,
            missing,
            "recover",
        );

        for target in [version, DxfVersion::AC1018, DxfVersion::AC1032] {
            let mut saved = read.document.clone();
            saved.version = target;
            let again = strict(DwgWriter::write_to_vec(&saved).expect("save"));
            assert!(
                !again.stats.diagnostics.iter().any(|d| d.code == CODE),
                "{version:?} -> {target:?}: the save is clean"
            );
            assert_rebuilt(&again.document, dictionary_handle, missing, "saved");
        }
    }
}

/// A valid `Normal` item is kept as the default; an item whose target is
/// gone is dropped. A sound dictionary is left exactly as read, with no
/// diagnostic.
#[test]
fn a_dangling_default_falls_back_to_a_live_normal_item() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut document = CadDocument::with_version(version);
        let (dictionary_handle, sound) = plot_styles(&document);
        let normal = sound.default_handle;

        let clean = strict(DwgWriter::write_to_vec(&document).expect("write"));
        assert!(!clean.stats.diagnostics.iter().any(|d| d.code == CODE));
        assert_eq!(plot_styles(&clean.document).1.entries, sound.entries);

        let missing = document.allocate_handle();
        let gone = document.allocate_handle();
        if let Some(ObjectType::DictionaryWithDefault(dictionary)) =
            document.objects.get_mut(&dictionary_handle)
        {
            dictionary.default_handle = missing;
            dictionary.entries.push(("Gone".to_string(), gone));
        }
        let read = strict(DwgWriter::write_to_vec(&document).expect("write"));
        assert!(
            read.stats.diagnostics.iter().any(|d| d.code == CODE),
            "{version:?}"
        );
        let (_, dictionary) = plot_styles(&read.document);
        assert_eq!(dictionary.default_handle, normal, "{version:?}");
        assert_eq!(
            dictionary.entries,
            vec![("Normal".to_string(), normal)],
            "{version:?}"
        );
        assert!(!read.document.objects.contains_key(&missing), "{version:?}");
    }
}
