//! AWE (T276): which DWG records are live, the way AutoCAD decides it.
//!
//! A symbol-table record is live when its table control lists it. An entity
//! is live when a block record lists it: the owned-object list of an R2004+
//! BLOCK_HEADER, or the first/last entity chain of an R13-R2000 one. A record
//! the source holds without such a listing (an orphan, or one a third-party
//! writer left behind) is *unlisted*: AutoCAD neither shows nor counts it.
//!
//! The reader keeps unlisted records in the document, so a save never drops
//! data, and records their handles in `CadDocument::unlisted_records`. The
//! DWG writer then re-emits them without adding them to any control or block
//! list, so a save does not make them live either.

use std::collections::{HashMap, HashSet};

use crate::document::CadDocument;
use crate::io::dwg::dwg_stream_readers::object_reader::common::*;
use crate::io::dwg::dwg_stream_readers::object_reader::{tables, DwgObjectReader};
use crate::tables::{Table, TableEntry};

/// The symbol tables whose records a table control lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SymbolTableKind {
    Block,
    Layer,
    Style,
    Ltype,
    View,
    Ucs,
    VPort,
    AppId,
    DimStyle,
}

impl SymbolTableKind {
    /// The table whose control object has DWG type `type_code`.
    pub(crate) fn of_control(type_code: i16) -> Option<Self> {
        Some(match type_code {
            OBJ_BLOCK_CONTROL => Self::Block,
            OBJ_LAYER_CONTROL => Self::Layer,
            OBJ_STYLE_CONTROL => Self::Style,
            OBJ_LTYPE_CONTROL => Self::Ltype,
            OBJ_VIEW_CONTROL => Self::View,
            OBJ_UCS_CONTROL => Self::Ucs,
            OBJ_VPORT_CONTROL => Self::VPort,
            OBJ_APPID_CONTROL => Self::AppId,
            OBJ_DIMSTYLE_CONTROL => Self::DimStyle,
            _ => return None,
        })
    }

    /// The table a record of DWG type `type_code` belongs to.
    pub(crate) fn of_record(type_code: i16) -> Option<Self> {
        Some(match type_code {
            OBJ_BLOCK_HEADER => Self::Block,
            OBJ_LAYER => Self::Layer,
            OBJ_STYLE => Self::Style,
            OBJ_LTYPE => Self::Ltype,
            OBJ_VIEW => Self::View,
            OBJ_UCS => Self::Ucs,
            OBJ_VPORT => Self::VPort,
            OBJ_APPID => Self::AppId,
            OBJ_DIMSTYLE => Self::DimStyle,
            _ => return None,
        })
    }

    /// Names a drawing cannot do without. A record with one of these names is
    /// only treated as unlisted when a listed record of the same name exists,
    /// so a damaged control can never hide layer 0 or the Standard style.
    fn is_required_name(self, name: &str) -> bool {
        let required: &[&str] = match self {
            Self::Block => &["*Model_Space", "*Paper_Space"],
            Self::Layer => &["0"],
            Self::Style => &["Standard"],
            Self::Ltype => &["ByBlock", "ByLayer", "Continuous"],
            Self::View | Self::Ucs => &[],
            Self::VPort => &["*Active"],
            Self::AppId => &["ACAD"],
            Self::DimStyle => &["Standard"],
        };
        required.iter().any(|r| r.eq_ignore_ascii_case(name))
    }
}

/// Entry lists read from the table controls of one DWG.
#[derive(Debug, Default, Clone)]
pub(crate) struct ControlLists {
    lists: HashMap<SymbolTableKind, HashSet<u64>>,
}

impl ControlLists {
    /// Record the handles control `kind` lists. Null handles are ignored.
    pub(crate) fn insert(&mut self, kind: SymbolTableKind, entries: impl IntoIterator<Item = u64>) {
        let list = self.lists.entry(kind).or_default();
        list.extend(entries.into_iter().filter(|&h| h != 0));
    }

    /// `Some(true)` when control `kind` lists `handle`, `Some(false)` when it
    /// does not, `None` when the control was not read or lists nothing (then
    /// no liveness is decided for that table).
    pub(crate) fn lists(&self, kind: SymbolTableKind, handle: u64) -> Option<bool> {
        self.lists
            .get(&kind)
            .filter(|list| !list.is_empty())
            .map(|list| list.contains(&handle))
    }
}

/// Read the entry handles of the table control at `offset`.
///
/// The record is decoded a second time on its own reader, so a malformed
/// control can never disturb the table pass: any decode error yields `None`
/// and the table is then treated as fully live, as before.
pub(crate) fn read_control_entries(
    obj_reader: &DwgObjectReader,
    offset: usize,
    type_code: i16,
) -> Option<(SymbolTableKind, Vec<u64>)> {
    let kind = SymbolTableKind::of_control(type_code)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (_, mut reader) = obj_reader.read_record_at(offset).ok()?;
        obj_reader.read_common_non_entity_data(&mut reader, type_code);
        if reader.check_error().is_err() {
            return None;
        }
        let entries = match kind {
            SymbolTableKind::Block => {
                let data = tables::read_block_control(&mut reader);
                let mut entries = data.entry_handles;
                entries.push(data.model_space_handle);
                entries.push(data.paper_space_handle);
                entries
            }
            SymbolTableKind::Ltype => {
                // ByBlock and ByLayer follow the regular entries as hard owners.
                let mut entries = tables::read_table_control(&mut reader).entry_handles;
                entries.push(reader.read_handle());
                entries.push(reader.read_handle());
                entries
            }
            _ => tables::read_table_control(&mut reader).entry_handles,
        };
        reader.check_error().is_ok().then_some(entries)
    }));
    result.ok().flatten().map(|entries| (kind, entries))
}

/// One parsed symbol-table record: its table, handle and name.
pub(crate) struct TableRecordRef<'a> {
    pub kind: SymbolTableKind,
    pub handle: u64,
    pub name: &'a str,
}

/// The parsed table records that their table control does not list.
///
/// Liveness is only decided for a table whose control was read, lists
/// something, and lists at least one of the parsed records: anything else
/// points at a damaged control rather than at orphan records. A record with
/// a required name (layer 0, Standard…) is only unlisted when a listed record
/// of the same name exists.
pub(crate) fn unlisted_table_records(
    records: &[TableRecordRef<'_>],
    controls: &ControlLists,
) -> HashSet<u64> {
    let mut trusted: HashSet<SymbolTableKind> = HashSet::new();
    let mut listed_names: HashSet<(SymbolTableKind, String)> = HashSet::new();
    for record in records {
        if controls.lists(record.kind, record.handle) == Some(true) {
            trusted.insert(record.kind);
            listed_names.insert((record.kind, crate::tables::normalize_name(record.name)));
        }
    }
    records
        .iter()
        .filter(|record| trusted.contains(&record.kind))
        .filter(|record| controls.lists(record.kind, record.handle) == Some(false))
        .filter(|record| {
            !record.kind.is_required_name(record.name)
                || listed_names.contains(&(record.kind, crate::tables::normalize_name(record.name)))
        })
        .map(|record| record.handle)
        .collect()
}

/// Suffix that parks a live record while an unlisted one of the same name is
/// added. It cannot occur in a DWG symbol name.
const PARKED_SUFFIX: &str = "\u{1}awe-t276-parked";

/// Park the live record named `name` under a private name, keeping its table
/// position, so the import of an unlisted record of the same name cannot
/// replace it. Returns the live record's own name for [`restore_parked`].
pub(crate) fn park_live<T: TableEntry>(table: &mut Table<T>, name: &str) -> Option<String> {
    let original = table.get(name)?.name().to_string();
    table
        .rename(name, format!("{original}{PARKED_SUFFIX}"))
        .ok()
        .map(|_| original)
}

/// Undo [`park_live`]: the record just imported under `original` moves to a
/// duplicate slot and the live record gets its name and lookups back.
pub(crate) fn restore_parked<T: TableEntry>(table: &mut Table<T>, original: &str) {
    let parked = format!("{original}{PARKED_SUFFIX}");
    if !table.contains(&parked) {
        return;
    }
    let unlisted = table.remove(original);
    if table.rename(&parked, original.to_string()).is_err() {
        return;
    }
    if let Some(unlisted) = unlisted {
        table.add_allow_duplicate(unlisted);
    }
}

/// [`park_live`] on the document table of `kind`.
pub(crate) fn park_live_in(
    document: &mut CadDocument,
    kind: SymbolTableKind,
    name: &str,
) -> Option<String> {
    match kind {
        SymbolTableKind::Block => park_live(&mut document.block_records, name),
        SymbolTableKind::Layer => park_live(&mut document.layers, name),
        SymbolTableKind::Style => park_live(&mut document.text_styles, name),
        SymbolTableKind::Ltype => park_live(&mut document.line_types, name),
        SymbolTableKind::View => park_live(&mut document.views, name),
        SymbolTableKind::Ucs => park_live(&mut document.ucss, name),
        SymbolTableKind::VPort => park_live(&mut document.vports, name),
        SymbolTableKind::AppId => park_live(&mut document.app_ids, name),
        SymbolTableKind::DimStyle => park_live(&mut document.dim_styles, name),
    }
}

/// [`restore_parked`] on the document table of `kind`.
pub(crate) fn restore_parked_in(document: &mut CadDocument, kind: SymbolTableKind, original: &str) {
    match kind {
        SymbolTableKind::Block => restore_parked(&mut document.block_records, original),
        SymbolTableKind::Layer => restore_parked(&mut document.layers, original),
        SymbolTableKind::Style => restore_parked(&mut document.text_styles, original),
        SymbolTableKind::Ltype => restore_parked(&mut document.line_types, original),
        SymbolTableKind::View => restore_parked(&mut document.views, original),
        SymbolTableKind::Ucs => restore_parked(&mut document.ucss, original),
        SymbolTableKind::VPort => restore_parked(&mut document.vports, original),
        SymbolTableKind::AppId => restore_parked(&mut document.app_ids, original),
        SymbolTableKind::DimStyle => restore_parked(&mut document.dim_styles, original),
    }
}

/// The source bytes of the record at `offset`, for a record AWE cannot
/// decode but must not lose. Only the record framing has to be intact. The
/// DWG writer re-emits such bytes on a same-version save; on a version change
/// they are left out (they only ever hold records AutoCAD does not list).
pub(crate) fn raw_source_record(
    obj_reader: &DwgObjectReader,
    offset: usize,
    type_code: i16,
) -> Option<crate::entities::RawRecord> {
    let (actual_type, reader) = obj_reader.read_record_at(offset).ok()?;
    if actual_type != type_code {
        return None;
    }
    let data = reader.raw_merged_data();
    if data.is_empty() {
        return None;
    }
    Some(crate::entities::RawRecord {
        data,
        handle_bits: reader.get_handle_bits(),
        version: obj_reader.dxf_version(),
    })
}

/// `true` when the R13-R2000 chain of a block record reached its recorded
/// last entity, so the chain is the record's complete entity list.
pub(crate) fn chain_is_complete(chain: &[crate::types::Handle], last: u64) -> bool {
    last != 0 && chain.last().is_some_and(|h| h.value() == last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{DimStyle, Layer, TextStyle};

    fn rec(kind: SymbolTableKind, handle: u64, name: &str) -> TableRecordRef<'_> {
        TableRecordRef { kind, handle, name }
    }

    #[test]
    fn a_record_missing_from_its_control_is_unlisted() {
        let mut controls = ControlLists::default();
        controls.insert(SymbolTableKind::DimStyle, [0x27, 0x0]);
        let records = [
            rec(SymbolTableKind::DimStyle, 0x27, "Standard"),
            rec(SymbolTableKind::DimStyle, 0x2D55, "Old"),
        ];
        let unlisted = unlisted_table_records(&records, &controls);
        assert_eq!(unlisted, HashSet::from([0x2D55]));
    }

    #[test]
    fn an_unread_or_empty_control_decides_nothing() {
        let mut controls = ControlLists::default();
        controls.insert(SymbolTableKind::Style, []);
        let records = [
            rec(SymbolTableKind::Style, 0x11, "Standard"),
            rec(SymbolTableKind::Style, 0x20A2, "Extra"),
            rec(SymbolTableKind::Layer, 0x10, "0"),
        ];
        assert!(unlisted_table_records(&records, &controls).is_empty());
    }

    #[test]
    fn a_control_listing_none_of_the_records_is_not_trusted() {
        let mut controls = ControlLists::default();
        controls.insert(SymbolTableKind::Layer, [0x999]);
        let records = [
            rec(SymbolTableKind::Layer, 0x10, "0"),
            rec(SymbolTableKind::Layer, 0x50, "A"),
        ];
        assert!(unlisted_table_records(&records, &controls).is_empty());
    }

    #[test]
    fn a_required_name_stays_live_unless_a_listed_twin_exists() {
        let mut controls = ControlLists::default();
        controls.insert(SymbolTableKind::Layer, [0x50]);
        let records = [
            rec(SymbolTableKind::Layer, 0x10, "0"),
            rec(SymbolTableKind::Layer, 0x50, "A"),
        ];
        assert!(unlisted_table_records(&records, &controls).is_empty());

        let mut controls = ControlLists::default();
        controls.insert(SymbolTableKind::Layer, [0x10]);
        let records = [
            rec(SymbolTableKind::Layer, 0x10, "0"),
            rec(SymbolTableKind::Layer, 0x70, "0"),
        ];
        assert_eq!(
            unlisted_table_records(&records, &controls),
            HashSet::from([0x70])
        );
    }

    #[test]
    fn parking_keeps_the_live_record_and_its_position() {
        let mut table: Table<TextStyle> = Table::new();
        let mut first = TextStyle::new("A");
        first.handle = crate::types::Handle::new(0x30);
        table.add(first).unwrap();
        let mut live = TextStyle::new("Notes");
        live.handle = crate::types::Handle::new(0x31);
        table.add(live).unwrap();

        let original = park_live(&mut table, "NOTES").unwrap();
        assert_eq!(original, "Notes");
        let mut dead = TextStyle::new("NOTES");
        dead.handle = crate::types::Handle::new(0x99);
        // The import replaces whatever holds the name, as the reader does.
        table.add_or_replace(dead);
        restore_parked(&mut table, &original);

        let names: Vec<(String, u64)> = table
            .iter()
            .map(|s| (s.name.clone(), s.handle.value()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("A".to_string(), 0x30),
                ("Notes".to_string(), 0x31),
                ("NOTES".to_string(), 0x99)
            ]
        );
        assert_eq!(table.get("notes").unwrap().handle.value(), 0x31);
    }

    #[test]
    fn parking_without_a_live_twin_is_a_no_op() {
        let mut table: Table<DimStyle> = Table::new();
        assert!(park_live(&mut table, "Old").is_none());
        let mut layers: Table<Layer> = Table::new();
        restore_parked(&mut layers, "Missing");
        assert_eq!(layers.iter().count(), 0);
    }

    #[test]
    fn only_a_chain_that_reaches_its_last_entity_is_complete() {
        use crate::types::Handle;
        let chain = [Handle::new(0x10), Handle::new(0x11)];
        assert!(chain_is_complete(&chain, 0x11));
        assert!(!chain_is_complete(&chain, 0x12));
        assert!(!chain_is_complete(&[], 0x11));
        assert!(!chain_is_complete(&chain, 0));
    }
}

/// Whole-file round trips: the DWG writer leaves unlisted records out of the
/// lists, and the reader then finds them unlisted again (T276).
#[cfg(test)]
mod roundtrip_tests {
    use std::io::Cursor;

    use crate::document::CadDocument;
    use crate::entities::{Block, BlockEnd, EntityType, Insert, Line};
    use crate::io::dwg::{DwgReader, DwgWriter};
    use crate::tables::DimStyle;
    use crate::types::{DxfVersion, Handle, Vector3};

    const VERSIONS: [DxfVersion; 3] = [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1032];

    fn round_trip(document: &CadDocument) -> CadDocument {
        let bytes = DwgWriter::write_to_vec(document).expect("write");
        DwgReader::from_stream(Cursor::new(bytes))
            .read()
            .expect("strict read")
    }

    fn model_members(document: &CadDocument) -> Vec<Handle> {
        let model = document.header.model_space_block_handle;
        document
            .block_records
            .iter()
            .find(|record| record.handle == model)
            .map(|record| record.entity_handles.clone())
            .unwrap_or_default()
    }

    /// E3: a DIMSTYLE outside the DIMSTYLE_CONTROL list stays outside it,
    /// including a twin of a live style's name, and is never lost.
    #[test]
    fn unlisted_dimstyles_stay_unlisted_and_never_shadow_the_live_one() {
        for version in VERSIONS {
            let mut document = CadDocument::with_version(version);
            let live_standard = document.dim_styles.get("Standard").unwrap().handle;
            let mut ghost = DimStyle::new("Ghost");
            ghost.handle = document.allocate_handle();
            let ghost = {
                let handle = ghost.handle;
                document.dim_styles.add(ghost).unwrap();
                handle
            };
            let mut twin = DimStyle::new("Standard");
            twin.handle = document.allocate_handle();
            let twin_handle = twin.handle;
            document.dim_styles.add_allow_duplicate(twin);
            document.unlisted_records.insert(ghost);
            document.unlisted_records.insert(twin_handle);

            let read = round_trip(&document);
            assert!(read.is_unlisted_record(ghost), "{version:?}");
            assert!(read.is_unlisted_record(twin_handle), "{version:?}");
            assert!(!read.is_unlisted_record(live_standard), "{version:?}");
            assert_eq!(
                read.dim_styles.get("Standard").unwrap().handle,
                live_standard,
                "{version:?}: the live record keeps the name"
            );
            let handles: Vec<Handle> = read.dim_styles.iter().map(|d| d.handle).collect();
            assert!(handles.contains(&ghost) && handles.contains(&twin_handle));

            // A second save keeps them, still unlisted.
            let again = round_trip(&read);
            assert!(again.is_unlisted_record(ghost), "{version:?}");
            assert!(again.is_unlisted_record(twin_handle), "{version:?}");
        }
    }

    /// E3: an entity that names model space as owner but is not in its
    /// entity list (R2004+) / chain (R13-R2000) is not drawn in model space,
    /// and a save does not add it there.
    #[test]
    fn an_entity_outside_the_model_space_list_stays_out_of_it() {
        for version in VERSIONS {
            let mut document = CadDocument::with_version(version);
            let model = document.header.model_space_block_handle;
            let listed = document
                .add_entity(EntityType::Line(Line::from_coords(
                    0.0, 0.0, 0.0, 1.0, 0.0, 0.0,
                )))
                .unwrap();
            let mut stray = Line::from_coords(0.0, 0.0, 0.0, 0.0, 1.0, 0.0);
            stray.common.owner_handle = model;
            let stray = document.add_loaded_entity(EntityType::Line(stray));
            document.unlisted_records.insert(stray);
            assert_eq!(model_members(&document), vec![listed]);

            let read = round_trip(&document);
            assert_eq!(model_members(&read), vec![listed], "{version:?}");
            assert!(read.is_unlisted_record(stray), "{version:?}");
            assert!(read.get_entity(stray).is_some(), "{version:?}");

            let again = round_trip(&read);
            assert_eq!(model_members(&again), vec![listed], "{version:?}");
            assert!(again.get_entity(stray).is_some(), "{version:?}");
        }
    }

    /// E4: an entity whose owner block record no longer exists is kept by a
    /// same-version save, with its owner handle, instead of being dropped.
    #[test]
    fn an_entity_with_a_missing_owner_survives_a_save() {
        for version in VERSIONS {
            let mut document = CadDocument::with_version(version);
            let listed = document
                .add_entity(EntityType::Line(Line::from_coords(
                    0.0, 0.0, 0.0, 1.0, 0.0, 0.0,
                )))
                .unwrap();
            let lost_owner = document.allocate_handle();
            let mut orphan = Line::from_coords(5.0, 5.0, 0.0, 6.0, 6.0, 0.0);
            orphan.common.owner_handle = lost_owner;
            let orphan = document.add_loaded_entity(EntityType::Line(orphan));
            document.unlisted_records.insert(orphan);

            let read = round_trip(&document);
            let kept = read.get_entity(orphan).expect("orphan kept");
            assert_eq!(kept.common().owner_handle, lost_owner, "{version:?}");
            assert!(read.is_unlisted_record(orphan), "{version:?}");
            assert_eq!(model_members(&read), vec![listed], "{version:?}");

            let again = round_trip(&read);
            assert!(again.get_entity(orphan).is_some(), "{version:?}");
        }
    }

    /// E1c: after a recover lost a block record, its INSERT names
    /// `*U<handle>`. The record comes back under that handle, with its
    /// surviving markers, name and unlisted contents, so the save carries a
    /// real block pointer.
    #[test]
    fn recover_recreates_the_block_record_an_insert_names() {
        for version in VERSIONS {
            let mut document = CadDocument::with_version(version);
            let lost = document.allocate_handle();
            let mut begin = Block::new("DOOR", Vector3::ZERO);
            begin.common.owner_handle = lost;
            let begin = document.add_loaded_entity(EntityType::Block(begin));
            let mut end = BlockEnd::new();
            end.common.owner_handle = lost;
            let end = document.add_loaded_entity(EntityType::BlockEnd(end));
            let mut leaf = Line::from_coords(0.0, 0.0, 0.0, 2.0, 0.0, 0.0);
            leaf.common.owner_handle = lost;
            let leaf = document.add_loaded_entity(EntityType::Line(leaf));
            document.unlisted_records.insert(leaf);
            let insert = document
                .add_entity(EntityType::Insert(Insert::new(
                    format!("*U{}", lost.value()),
                    Vector3::new(10.0, 0.0, 0.0),
                )))
                .unwrap();

            assert_eq!(
                crate::io::recover::recreate_missing_block_records(&mut document),
                1
            );
            let record = document
                .block_records
                .get("DOOR")
                .expect("record recreated");
            assert_eq!(record.handle, lost);
            assert_eq!(record.block_entity_handle, begin);
            assert_eq!(record.block_end_handle, end);
            assert_eq!(record.entity_handles, vec![leaf]);
            assert!(!document.is_unlisted_record(leaf));
            match document.get_entity(insert) {
                Some(EntityType::Insert(insert)) => assert_eq!(insert.block_name, "DOOR"),
                other => panic!("{other:?}"),
            }
            // Idempotent.
            assert_eq!(
                crate::io::recover::recreate_missing_block_records(&mut document),
                0
            );

            let read = round_trip(&document);
            let record = read
                .block_records
                .get("DOOR")
                .expect("{version:?}: block saved");
            assert_eq!(record.entity_handles, vec![leaf], "{version:?}");
            match read.get_entity(insert) {
                Some(EntityType::Insert(insert)) => assert_eq!(insert.block_name, "DOOR"),
                other => panic!("{version:?}: {other:?}"),
            }
        }
    }

    /// E1c: without a usable lost handle the record gets fresh handles.
    #[test]
    fn recover_gives_an_unnamed_lost_block_fresh_handles() {
        let mut document = CadDocument::with_version(DxfVersion::AC1032);
        let layer_handle = document.layers.get("0").unwrap().handle;
        let insert = document
            .add_entity(EntityType::Insert(Insert::new(
                format!("*U{}", layer_handle.value()),
                Vector3::ZERO,
            )))
            .unwrap();
        assert_eq!(
            crate::io::recover::recreate_missing_block_records(&mut document),
            1
        );
        let name = format!("*U{}", layer_handle.value());
        let record = document.block_records.get(&name).unwrap();
        assert_ne!(record.handle, layer_handle);
        assert!(!record.block_entity_handle.is_null());
        assert!(!record.block_end_handle.is_null());
        assert!(record.flags.anonymous);
        let read = round_trip(&document);
        assert!(read.get_entity(insert).is_some());
    }
}
