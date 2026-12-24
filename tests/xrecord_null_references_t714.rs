//! AWE (T714): an XRECORD with null 330 values keeps every value and its whole
//! reference list through DWG 2004 and 2018, also when nobody edits it.

use acadrust::objects::{ObjectType, XRecord, XRecordEntry};
use acadrust::{CadDocument, DwgReader, DwgWriter, DxfVersion, Handle};

fn entries() -> Vec<XRecordEntry> {
    let mut v = vec![XRecordEntry::string(8, "BY-NAME")];
    for h in [0, 0x10, 0, 0, 0x11, 0] {
        v.push(XRecordEntry::handle(330, Handle::new(h)));
        v.push(XRecordEntry::int32(90, 8));
    }
    v.push(XRecordEntry::handle(390, Handle::new(0x0F)));
    v
}

fn record(doc: &CadDocument, handle: Handle) -> &XRecord {
    match doc.objects.get(&handle) {
        Some(ObjectType::XRecord(x)) => x,
        other => panic!("{other:?}"),
    }
}

#[test]
fn null_references_survive_untouched_saves() {
    for version in [DxfVersion::AC1018, DxfVersion::AC1032] {
        let mut doc = CadDocument::new();
        doc.version = version;
        let root = doc.header.named_objects_dict_handle;
        let mut x = XRecord::named("T714");
        x.handle = doc.allocate_handle();
        x.owner = root;
        x.entries = entries();
        x.synchronize_object_references();
        let handle = x.handle;
        doc.objects.insert(handle, ObjectType::XRecord(x));
        let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&root) else {
            panic!("named object dictionary")
        };
        d.add_entry("T714", handle);

        let mut payload: Option<Vec<u8>> = None;
        for round in 0..3 {
            let bytes = DwgWriter::write_to_vec(&doc).unwrap();
            doc = DwgReader::from_stream(std::io::Cursor::new(bytes))
                .read()
                .unwrap();
            let x = record(&doc, handle);
            assert_eq!(x.entries, entries(), "{version:?} round {round}");
            let refs: Vec<u64> = x
                .object_references
                .iter()
                .map(|r| r.handle.value())
                .collect();
            assert_eq!(refs, [0, 0x10, 0, 0, 0x11, 0], "{version:?} round {round}");
            let first = payload.get_or_insert_with(|| x.raw_data.clone());
            assert_eq!(first, &x.raw_data, "{version:?} round {round}");
        }
    }
}
