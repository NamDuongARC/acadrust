//! High-level failsafe recovery results.

use crate::error::{DxfError, Result};
use crate::io::read::{ReadOutcome, ReadStats};
use crate::{CadDocument, RepairReport};

/// A recovered document together with its reader statistics and repair report.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RecoverOutcome {
    /// The usable document reconstructed from the source.
    pub document: CadDocument,
    /// Source/decode diagnostics and record counts.
    pub stats: ReadStats,
    /// Audit and conservative repair results.
    pub repair: RepairReport,
}

impl RecoverOutcome {
    /// Finish a failsafe reader outcome by applying conservative repairs.
    pub fn from_read_outcome(read: ReadOutcome) -> Result<Self> {
        if !read.stats.has_usable_drawing_data() {
            let details = if read.stats.diagnostics.is_empty() {
                "the reader produced no usable drawing records".to_string()
            } else {
                format!(
                    "the reader produced no usable drawing records ({} diagnostics)",
                    read.stats.diagnostics.len()
                )
            };
            return Err(DxfError::RecoveryFailed(details));
        }

        let ReadOutcome {
            mut document,
            stats,
        } = read;
        let mut repair = document.repair();
        // AWE (T276, E1c): an INSERT whose block record was lost to the
        // damage would be saved with a null block pointer, which AutoCAD
        // refuses. Give it a block record again.
        let recreated = recreate_missing_block_records(&mut document);
        if recreated > 0 {
            document.synchronize_handle_allocator();
            repair
                .actions
                .push(crate::RepairAction::RecreateMissingBlocks { count: recreated });
            repair.after = document.audit();
            repair.unresolved = repair.after.issues.clone();
        }
        Ok(Self {
            document,
            stats,
            repair,
        })
    }
}

/// AWE (T276, E1c): recreate the block records INSERTs name but the
/// recovered document lacks (their BLOCK_HEADER was unreadable).
///
/// The DWG reader names the block of such an INSERT `*U<handle>` after the
/// lost record's handle. When that handle is free the record is recreated
/// under it, so the entities that still name it as owner (kept as unlisted
/// records) become its contents again, and its BLOCK/ENDBLK markers are
/// reused when they survived; the BLOCK marker also restores the real name.
/// Otherwise an empty record gets fresh handles. Returns the number of
/// records created.
pub(crate) fn recreate_missing_block_records(document: &mut CadDocument) -> usize {
    use crate::entities::EntityType;
    use crate::tables::TableEntry;
    use crate::types::Handle;
    use std::collections::{BTreeMap, HashSet};

    let mut missing: BTreeMap<String, String> = BTreeMap::new();
    for entity in document.entities() {
        if let EntityType::Insert(insert) = entity {
            if !insert.block_name.is_empty()
                && document.block_records.get(&insert.block_name).is_none()
            {
                missing
                    .entry(crate::tables::normalize_name(&insert.block_name))
                    .or_insert_with(|| insert.block_name.clone());
            }
        }
    }
    if missing.is_empty() {
        return 0;
    }

    let mut used: HashSet<Handle> = HashSet::new();
    macro_rules! table_handles {
        ($table:expr) => {{
            used.insert($table.handle());
            used.extend($table.iter().map(|entry| entry.handle()));
        }};
    }
    table_handles!(document.layers);
    table_handles!(document.line_types);
    table_handles!(document.text_styles);
    table_handles!(document.dim_styles);
    table_handles!(document.app_ids);
    table_handles!(document.views);
    table_handles!(document.vports);
    table_handles!(document.ucss);
    table_handles!(document.vx_table);
    table_handles!(document.block_records);
    used.extend(document.objects.keys().copied());
    used.extend(document.unlisted_records.iter().copied());
    used.extend(document.raw_records.keys().map(|&h| Handle::from(h)));

    let mut created = 0usize;
    for (_, insert_name) in missing {
        let lost = insert_name
            .get(2..)
            .filter(|_| insert_name.len() > 2 && insert_name[..2].eq_ignore_ascii_case("*U"))
            .and_then(|digits| digits.parse::<u64>().ok())
            .map(Handle::from)
            .filter(|handle| {
                !handle.is_null()
                    && !used.contains(handle)
                    && document.get_entity(*handle).is_none()
            });

        // Markers and contents of the lost record, by owner handle.
        let mut begin: Option<(Handle, String)> = None;
        let mut end: Option<Handle> = None;
        let mut contents: Vec<Handle> = Vec::new();
        if let Some(lost) = lost {
            // AWE (T575): `entities()` hides BLOCK/ENDBLK markers; walk the
            // stored records so the surviving markers are found.
            for entity in document.entities.iter().map(|entity| entity.as_ref()) {
                let common = entity.common();
                if common.owner_handle != lost {
                    continue;
                }
                match entity {
                    EntityType::Block(block) => {
                        begin.get_or_insert((common.handle, block.name.clone()));
                    }
                    EntityType::BlockEnd(_) => {
                        end.get_or_insert(common.handle);
                    }
                    EntityType::AttributeEntity(_) => {}
                    _ if document.unlisted_records.contains(&common.handle) => {
                        contents.push(common.handle);
                    }
                    _ => {}
                }
            }
        }
        contents.sort_unstable_by_key(|handle| handle.value());

        let marker_name = begin
            .as_ref()
            .map(|(_, name)| name.clone())
            .filter(|name| !name.is_empty() && document.block_records.get(name).is_none());
        let name = marker_name.clone().unwrap_or_else(|| insert_name.clone());
        let handle = lost.unwrap_or_else(|| document.allocate_handle());
        let mut record = crate::tables::BlockRecord::new(name.clone());
        record.handle = handle;
        record.flags.anonymous = name.starts_with('*');
        record.block_entity_handle = match &begin {
            Some((marker, _)) => *marker,
            None => document.allocate_handle(),
        };
        record.block_end_handle = match end {
            Some(marker) => marker,
            None => document.allocate_handle(),
        };
        record.entity_handles = contents.clone();
        if document.block_records.add(record).is_err() {
            continue;
        }
        used.insert(handle);
        for member in &contents {
            document.unlisted_records.remove(member);
        }
        if marker_name.is_some() {
            for entity in &mut document.entities {
                if matches!(entity.as_ref(), EntityType::Insert(insert)
                    if insert.block_name.eq_ignore_ascii_case(&insert_name))
                {
                    if let EntityType::Insert(insert) = std::sync::Arc::make_mut(entity) {
                        insert.block_name = name.clone();
                        insert.common.raw_record = None;
                    }
                }
            }
        }
        created += 1;
    }
    created
}
