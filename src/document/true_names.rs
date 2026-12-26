//! AWE (T739): public names of dynamic definitions saved to an older version.
//!
//! In a 2004 file the reference application names such a definition `*U1` and
//! keeps its public name as XDATA of the block record. Both readers restore it.

use std::collections::HashMap;

use super::CadDocument;
use crate::entities::EntityType;
use crate::tables::normalize_name;
use crate::xdata::XDataValue;

/// Whether XDATA of application `app` holds the public name. Definitions with
/// constraint parameters use the second one (T734).
pub(crate) fn is_true_name_app(app: &str) -> bool {
    app.eq_ignore_ascii_case("AcDbDynamicBlockTrueName")
        || app.eq_ignore_ascii_case("AcDbDynamicBlockTrueName2")
}

/// Whether a block of this name may be a definition that lost its public name.
pub(crate) fn may_hide_true_name(name: &str) -> bool {
    name.starts_with("*U")
}

/// The public name among the values of an [`is_true_name_app`] record.
pub(crate) fn true_name(values: impl IntoIterator<Item = XDataValue>) -> Option<String> {
    values.into_iter().find_map(|value| match value {
        XDataValue::String(s) if !s.is_empty() && !s.starts_with('*') => Some(s),
        _ => None,
    })
}

/// Give the anonymous definitions of a DXF their public names, and re-point
/// every reference by name. Must run before names are resolved to handles.
pub(crate) fn restore_true_block_names(document: &mut CadDocument) {
    let found: Vec<(String, String)> = document
        .block_records
        .iter()
        .filter(|record| may_hide_true_name(&record.name))
        .filter_map(|record| {
            let name = document
                .object_xdata(record.handle)?
                .records()
                .iter()
                .find(|r| is_true_name_app(&r.application_name))
                .and_then(|r| true_name(r.values.iter().cloned()))?;
            Some((record.name.clone(), name))
        })
        .collect();

    let mut renames: HashMap<String, String> = HashMap::new();
    for (old, new) in found {
        // An anonymous copy may retain the same XDATA; the definition that
        // already has the name keeps it.
        if document.block_records.rename(&old, new.clone()).is_err() {
            continue;
        }
        if let Some(record) = document.block_records.get_mut(&new) {
            record.flags.anonymous = false;
        }
        renames.insert(normalize_name(&old), new);
    }
    if renames.is_empty() {
        return;
    }

    let apply = |name: &mut String| {
        if name.starts_with('*') {
            if let Some(new) = renames.get(&normalize_name(name)) {
                name.clone_from(new);
            }
        }
    };
    for entity in document.entities_mut_keep_raw() {
        match entity {
            EntityType::Block(block) => apply(&mut block.name),
            EntityType::Insert(insert) => apply(&mut insert.block_name),
            EntityType::Dimension(dimension) => apply(&mut dimension.base_mut().block_name),
            EntityType::Table(table) => apply(&mut table.block_name),
            _ => {}
        }
    }
    for style in document.dim_styles.iter_mut() {
        apply(&mut style.dimblk_name);
        apply(&mut style.dimblk1_name);
        apply(&mut style.dimblk2_name);
    }
    let header = &mut document.header;
    apply(&mut header.dim_arrow_block);
    apply(&mut header.dim_arrow_block1);
    apply(&mut header.dim_arrow_block2);
    apply(&mut header.dim_leader_arrow_block);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::{Dimension, DimensionLinear, Insert};
    use crate::tables::{BlockRecord, DimStyle};
    use crate::types::{Handle, Vector3};
    use crate::xdata::ExtendedDataRecord;

    fn block(doc: &mut CadDocument, name: &str, public: Option<(&str, &str)>) -> Handle {
        let mut record = BlockRecord::new(name);
        record.handle = doc.allocate_handle();
        record.flags.anonymous = name.starts_with('*');
        let handle = record.handle;
        doc.block_records.add(record).unwrap();
        if let Some((app, value)) = public {
            let mut xdata = ExtendedDataRecord::new(app);
            xdata.add_value(XDataValue::String(value.into()));
            doc.set_object_xdata_record(handle, xdata);
        }
        handle
    }

    fn insert(doc: &mut CadDocument, name: &str) -> Handle {
        let insert = Insert::new(name, Vector3::ZERO);
        doc.add_entity(EntityType::Insert(insert)).unwrap()
    }

    fn target(doc: &CadDocument, insert: Handle) -> Handle {
        let Some(EntityType::Insert(insert)) = doc.get_entity(insert) else {
            panic!("no INSERT");
        };
        doc.block_records.get(&insert.block_name).unwrap().handle
    }

    #[test]
    fn definitions_get_their_public_names_and_references_follow() {
        let mut doc = CadDocument::new();
        let door = block(&mut doc, "*U1", Some(("AcDbDynamicBlockTrueName", "DOOR")));
        let wall = block(&mut doc, "*U2", Some(("AcDbDynamicBlockTrueName2", "WALL")));
        let copy = block(&mut doc, "*U3", Some(("AcDbDynamicBlockTrueName", "Door")));
        let plain = block(&mut doc, "*U4", None);
        let taken = block(&mut doc, "*U5", Some(("AcDbDynamicBlockTrueName", "Named")));
        let named = block(&mut doc, "NAMED", None);
        let blocks = [
            ("*U1", door),
            ("*u2", wall),
            ("*U3", copy),
            ("*U4", plain),
            ("*U5", taken),
            ("NAMED", named),
        ];
        let inserts: Vec<(Handle, Handle)> = blocks
            .iter()
            .map(|(name, block)| (insert(&mut doc, name), *block))
            .collect();

        let mut dimension = DimensionLinear::new(Vector3::ZERO, Vector3::new(1.0, 0.0, 0.0));
        dimension.base.block_name = "*U2".into();
        let dimension = Dimension::Linear(dimension);
        let dimension = doc
            .add_entity(EntityType::Dimension(Box::new(dimension)))
            .unwrap();
        let mut style = DimStyle::new("ARROWS");
        style.dimblk_name = "*U1".into();
        style.dimblk1_name = "*U4".into();
        style.dimblk2_name = "DOT".into();
        doc.dim_styles.add(style).unwrap();
        doc.header.dim_arrow_block = "*U2".into();

        restore_true_block_names(&mut doc);

        for (insert, block) in inserts {
            assert_eq!(target(&doc, insert), block);
        }
        let name = |handle: Handle| {
            let record = doc.block_records.iter().find(|b| b.handle == handle);
            let record = record.unwrap();
            (record.name.as_str(), record.flags.anonymous)
        };
        assert_eq!(name(door), ("DOOR", false));
        assert_eq!(name(wall), ("WALL", false));
        assert_eq!(name(copy), ("*U3", true));
        assert_eq!(name(plain), ("*U4", true));
        assert_eq!(name(taken), ("*U5", true));
        let Some(EntityType::Dimension(dimension)) = doc.get_entity(dimension) else {
            panic!("no DIMENSION");
        };
        assert_eq!(dimension.base().block_name, "WALL");
        let style = doc.dim_styles.get("ARROWS").unwrap();
        assert_eq!(
            [&style.dimblk_name, &style.dimblk1_name, &style.dimblk2_name],
            ["DOOR", "*U4", "DOT"]
        );
        assert_eq!(doc.header.dim_arrow_block, "WALL");
    }
}
