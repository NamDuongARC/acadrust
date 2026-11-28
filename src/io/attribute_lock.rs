//! AWE (T140/V1): the "lock position" of ATTDEF/ATTRIB in drawings before R2007.
//!
//! R2007+ keeps the flag in the entity record (DWG bit after the flags byte,
//! DXF `280`). Earlier formats have no field for it: AutoCAD stores it as EED
//! of the application `AcDbAttr` on each locked ATTDEF and ATTRIB,
//! `1070 0, 1070 1`, and writes nothing for an unlocked one. AutoCAD 2023 reads
//! that EED back into the flag, and its own save to R2007+ drops the EED.
//!
//! Without this, a pre-R2007 drawing read here had every attribute unlocked,
//! and saved to R2007+ AutoCAD re-aligned the formerly locked attributes on
//! load (a centred value with leading spaces moved sideways).

use std::borrow::Cow;

use crate::entities::{EntityCommon, EntityType};
use crate::types::{DxfVersion, Handle};
use crate::xdata::{ExtendedData, ExtendedDataRecord, XDataValue};
use crate::CadDocument;

/// Registered application of the pre-R2007 lock EED.
pub(crate) const APP: &str = "AcDbAttr";

fn is_app(name: &str) -> bool {
    name.eq_ignore_ascii_case(APP)
}

/// Lock flag carried by `AcDbAttr` EED: `None` when there is none. The second
/// 1070 is the flag; the first (0 in every drawing seen) is kept as written.
fn lock_in_values(values: &[XDataValue]) -> Option<bool> {
    match values.get(1) {
        Some(XDataValue::Integer16(flag)) => Some(*flag != 0),
        _ => None,
    }
}

/// The lock that `AcDbAttr` EED says, decoded record first, then a verbatim
/// DWG block (`app` is the APPID handle).
fn lock_in_eed(eed: &ExtendedData, app: Option<u64>) -> Option<bool> {
    if let Some(record) = eed.records().iter().find(|r| is_app(&r.application_name)) {
        return lock_in_values(&record.values);
    }
    let app = app?;
    let (_, bytes) = eed.raw_dwg_eed.iter().find(|(a, _)| *a == app)?;
    // Only 1070 values are expected, so the string encoding does not matter.
    let values = crate::io::dwg::eed_codec::decode_values(bytes, false, |_| None)?;
    lock_in_values(&values)
}

fn has_eed(eed: &ExtendedData, app: Option<u64>) -> bool {
    eed.records().iter().any(|r| is_app(&r.application_name))
        || app.is_some_and(|app| eed.raw_dwg_eed.iter().any(|(a, _)| *a == app))
}

fn remove_eed(eed: &mut ExtendedData, app: Option<u64>) {
    while let Some(name) = eed
        .records()
        .iter()
        .find(|r| is_app(&r.application_name))
        .map(|r| r.application_name.clone())
    {
        eed.remove_record(&name);
    }
    if let Some(app) = app {
        eed.raw_dwg_eed.retain(|(a, _)| *a != app);
    }
}

fn app_handle(document: &CadDocument) -> Option<u64> {
    document
        .app_ids
        .get(APP)
        .map(|a| a.handle.value())
        .filter(|h| *h != 0)
}

/// Every ATTDEF and ATTRIB, as (entity handle, attribute index in its INSERT,
/// common data, lock flag).
fn attributes(document: &CadDocument) -> Vec<(Handle, Option<usize>, &EntityCommon, bool)> {
    let mut found = Vec::new();
    for entity in document.entities() {
        match entity {
            EntityType::AttributeDefinition(d) => {
                found.push((d.common.handle, None, &d.common, d.lock_position))
            }
            EntityType::Insert(insert) => {
                for (i, a) in insert.attributes.iter().enumerate() {
                    found.push((insert.common.handle, Some(i), &a.common, a.lock_position));
                }
            }
            _ => {}
        }
    }
    found
}

fn with_attribute(
    document: &mut CadDocument,
    handle: Handle,
    index: Option<usize>,
) -> Option<(&mut EntityCommon, &mut bool)> {
    match (document.get_entity_mut(handle)?, index) {
        (EntityType::AttributeDefinition(d), None) => Some((&mut d.common, &mut d.lock_position)),
        (EntityType::Insert(insert), Some(i)) => {
            let a = insert.attributes.get_mut(i)?;
            Some((&mut a.common, &mut a.lock_position))
        }
        _ => None,
    }
}

/// Reader side: set `lock_position` from the `AcDbAttr` EED of a drawing read
/// from a pre-R2007 file. The EED stays, so a save at the source version is
/// unchanged; [`prepare_for_save`] reconciles it with the flag.
pub(crate) fn recover(document: &mut CadDocument) {
    let app = app_handle(document);
    let locked: Vec<(Handle, Option<usize>)> = attributes(document)
        .into_iter()
        .filter(|(_, _, common, lock)| {
            !*lock && lock_in_eed(&common.extended_data, app) == Some(true)
        })
        .map(|(handle, index, _, _)| (handle, index))
        .collect();
    for (handle, index) in locked {
        if let Some((_, lock)) = with_attribute(document, handle, index) {
            *lock = true;
        }
    }
}

/// Writer side, for a save at `version`:
///
/// * R2007+: drop the `AcDbAttr` EED; the record carries the flag, as in
///   AutoCAD's own R2007+ save.
/// * Earlier: make the EED say what `lock_position` says. A locked attribute
///   without it gets `1070 0, 1070 1` (registering the application if the
///   drawing has none); an unlocked one loses EED that says locked.
///   Attributes that already agree are not touched, so an unedited drawing
///   saved at its own version keeps its bytes.
///
/// `dxf`: the DXF writer writes decoded records only, never verbatim DWG
/// blocks, so for it a verbatim block counts as no EED.
pub(crate) fn prepare_for_save(
    document: &mut Cow<'_, CadDocument>,
    version: DxfVersion,
    dxf: bool,
) {
    let r2007_plus = version >= DxfVersion::AC1021;
    let app = app_handle(document);
    let read_app = if dxf { None } else { app };
    let changes: Vec<(Handle, Option<usize>, bool)> = attributes(document)
        .into_iter()
        .filter_map(|(handle, index, common, lock)| {
            let eed = &common.extended_data;
            let change = if r2007_plus {
                has_eed(eed, app)
            } else {
                match lock_in_eed(eed, read_app) {
                    Some(said) => said != lock,
                    None => lock || has_eed(eed, read_app),
                }
            };
            change.then_some((handle, index, lock))
        })
        .collect();
    if changes.is_empty() {
        return;
    }
    let document = document.to_mut();
    let needs_app = !r2007_plus && changes.iter().any(|(_, _, lock)| *lock);
    if needs_app && document.app_ids.get(APP).is_none() {
        // A NULL handle is assigned by the writers' table-handle pass.
        let _ = document.app_ids.add(crate::tables::AppId::new(APP));
    }
    let name = document
        .app_ids
        .get(APP)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| APP.to_string());
    for (handle, index, lock) in changes {
        let Some((common, _)) = with_attribute(document, handle, index) else {
            continue;
        };
        let eed = &mut common.extended_data;
        let first = eed
            .records()
            .iter()
            .find(|r| is_app(&r.application_name))
            .and_then(|r| r.values.first().cloned());
        remove_eed(eed, app);
        if !r2007_plus && lock {
            let mut record = ExtendedDataRecord::new(name.clone());
            record.values = vec![
                first.unwrap_or(XDataValue::Integer16(0)),
                XDataValue::Integer16(1),
            ];
            eed.add_record(record);
        }
    }
}
