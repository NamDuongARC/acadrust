//! AWE (T274): R2007+ properties that a pre-R2007 DWG carries as roundtrip EED.
//!
//! A drawing saved in the R2004 (or older) format has no fields for the
//! properties introduced in R2007. The program that wrote it keeps them in
//! registered-application EED instead, and lifts them back into fields when the
//! file is opened. Without that step a pre-R2007 drawing saved as R2007+ gets
//! the defaults for those fields, and the EED stays in the new file where the
//! reference program no longer reads it (T257 R5, R6).
//!
//! The layout below is the one seen in files written by the reference program
//! (and in the R2018 apps it still writes, `ACAD_DSTYLE_DIMJAG` and friends):
//! each value is a pair `1070 <property id>` followed by the value itself.
//! The ids are not needed here: every app carries one property, so the value is
//! picked by its type. That keeps the lift independent of the id numbers, which
//! are not in the public DXF reference.
//!
//! - [`lift_pre_r2007`] runs after a pre-R2007 DWG is read: fields take the
//!   values from the EED, the EED itself is kept so a same-version save writes
//!   it back byte for byte.
//! - [`prepare_for_save`] runs before a write: a pre-R2007 source saved as
//!   R2007+ loses the roundtrip EED whose value now travels in the field.

use std::borrow::Cow;

use crate::document::CadDocument;
use crate::types::{DxfVersion, Handle};
use crate::xdata::{ExtendedData, XDataValue};

/// DIMSTYLE: linetype of the dimension line (DIMLTYPE, DXF 345).
pub(crate) const DSTYLE_DIM_LINETYPE: &str = "ACAD_DSTYLE_DIM_LINETYPE";
/// DIMSTYLE: linetype of extension line 1 (DIMLTEX1, DXF 346).
pub(crate) const DSTYLE_EXT1_LINETYPE: &str = "ACAD_DSTYLE_DIM_EXT1_LINETYPE";
/// DIMSTYLE: linetype of extension line 2 (DIMLTEX2, DXF 347).
pub(crate) const DSTYLE_EXT2_LINETYPE: &str = "ACAD_DSTYLE_DIM_EXT2_LINETYPE";
/// DIMSTYLE: fixed extension line length (DIMFXL, DXF 49).
pub(crate) const DSTYLE_DIMEXT_LENGTH: &str = "ACAD_DSTYLE_DIMEXT_LENGTH";
/// DIMSTYLE: fixed extension line length on (DIMFXLON, DXF 290).
pub(crate) const DSTYLE_DIMEXT_ENABLED: &str = "ACAD_DSTYLE_DIMEXT_ENABLED";

/// The DIMSTYLE apps whose value has a field from R2007 on.
pub(crate) const DIMSTYLE_ROUNDTRIP_APPS: &[&str] = &[
    DSTYLE_DIM_LINETYPE,
    DSTYLE_EXT1_LINETYPE,
    DSTYLE_EXT2_LINETYPE,
    DSTYLE_DIMEXT_LENGTH,
    DSTYLE_DIMEXT_ENABLED,
];

/// Values of one roundtrip app, without the `1070 <id>` markers.
///
/// A record `1070 id, value` gives `[value]`; a lone `1070 id` gives nothing.
/// A record that does not follow the pair layout gives every value, so a lone
/// handle or real is still found.
fn payload(values: &[XDataValue]) -> Vec<&XDataValue> {
    let paired = values.len() % 2 == 0
        && values
            .chunks(2)
            .all(|pair| matches!(pair[0], XDataValue::Integer16(_)));
    if paired {
        values.chunks(2).map(|pair| &pair[1]).collect()
    } else if matches!(values, [XDataValue::Integer16(_)]) {
        Vec::new()
    } else {
        values.iter().collect()
    }
}

fn first_handle(values: &[XDataValue]) -> Option<Handle> {
    payload(values).into_iter().find_map(|value| match value {
        XDataValue::Handle(handle) if !handle.is_null() => Some(*handle),
        _ => None,
    })
}

fn first_real(values: &[XDataValue]) -> Option<f64> {
    payload(values).into_iter().find_map(|value| match value {
        XDataValue::Real(v) | XDataValue::Distance(v) | XDataValue::ScaleFactor(v)
            if v.is_finite() =>
        {
            Some(*v)
        }
        _ => None,
    })
}

fn first_int(values: &[XDataValue]) -> Option<i32> {
    payload(values).into_iter().find_map(|value| match value {
        XDataValue::Integer16(v) => Some(i32::from(*v)),
        XDataValue::Integer32(v) => Some(*v),
        _ => None,
    })
}

/// R2007+ DIMSTYLE fields carried by roundtrip EED.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct DimStyleRoundtrip {
    pub dimltype: Option<Handle>,
    pub dimltex1: Option<Handle>,
    pub dimltex2: Option<Handle>,
    pub dimfxl: Option<f64>,
    pub dimfxlon: Option<bool>,
}

/// Decode the roundtrip apps of one DIMSTYLE record.
pub(crate) fn decode_dimstyle(xdata: &ExtendedData) -> DimStyleRoundtrip {
    let values = |app: &str| xdata.get_record(app).map(|record| record.values.as_slice());
    let length = values(DSTYLE_DIMEXT_LENGTH);
    DimStyleRoundtrip {
        dimltype: values(DSTYLE_DIM_LINETYPE).and_then(first_handle),
        dimltex1: values(DSTYLE_EXT1_LINETYPE).and_then(first_handle),
        dimltex2: values(DSTYLE_EXT2_LINETYPE).and_then(first_handle),
        dimfxl: length.and_then(first_real),
        dimfxlon: values(DSTYLE_DIMEXT_ENABLED)
            .and_then(first_int)
            .or_else(|| {
                // Some writers keep the switch next to the length.
                length.and_then(|values| {
                    payload(values).into_iter().find_map(|value| match value {
                        XDataValue::Integer16(v) => Some(i32::from(*v)),
                        _ => None,
                    })
                })
            })
            .map(|v| v != 0),
    }
}

/// Lift the R2007+ properties of a pre-R2007 drawing into their fields.
///
/// Call after the EED of table records is decoded into
/// [`CadDocument::object_xdata`]. A field takes a value only when the EED holds
/// one that fits it (a linetype handle must name a LTYPE of the drawing).
pub(crate) fn lift_pre_r2007(document: &mut CadDocument) {
    lift_dimstyles(document);
    lift_header_dim_vars(document);
    lift_block_units(document);
    lift_polysolid_defaults(document);
}

/// AWE (T274/R18): `$PSOLWIDTH`/`$PSOLHEIGHT` have no place in a pre-R2007
/// header. The reference program opens such a file with the defaults of its
/// measurement system: 5 x 80 in a metric drawing (`$MEASUREMENT` 1), the
/// library's 0.25 x 4 otherwise.
fn lift_polysolid_defaults(document: &mut CadDocument) {
    if document.header.measurement == 1 {
        document.header.polysolid_width = 5.0;
        document.header.polysolid_height = 80.0;
    }
}

fn lift_dimstyles(document: &mut CadDocument) {
    let linetypes: Vec<Handle> = document.line_types.iter().map(|lt| lt.handle).collect();
    let is_linetype = |handle: Handle| linetypes.contains(&handle);
    let mut lifted: Vec<(String, DimStyleRoundtrip)> = Vec::new();
    for style in document.dim_styles.iter() {
        let Some(xdata) = document.object_xdata.get(&style.handle) else {
            continue;
        };
        let decoded = decode_dimstyle(xdata);
        if decoded != DimStyleRoundtrip::default() {
            lifted.push((style.name.clone(), decoded));
        }
    }
    for (name, decoded) in lifted {
        let Some(style) = document.dim_styles.get_mut(&name) else {
            continue;
        };
        if let Some(handle) = decoded.dimltype.filter(|h| is_linetype(*h)) {
            style.dimltex_handle = handle;
        }
        if let Some(handle) = decoded.dimltex1.filter(|h| is_linetype(*h)) {
            style.dimltex1_handle = handle;
        }
        if let Some(handle) = decoded.dimltex2.filter(|h| is_linetype(*h)) {
            style.dimltex2_handle = handle;
        }
        if let Some(length) = decoded.dimfxl {
            style.dimfxl = length;
        }
        if let Some(on) = decoded.dimfxlon {
            style.dimfxlon = on;
        }
    }
}

/// The pre-R2007 header has no DIMFXL, DIMFXLON, DIMJOGANG, DIMLTYPE,
/// DIMLTEX1 or DIMLTEX2. They describe the current dimension settings, so they
/// start from the current DIMSTYLE (after its roundtrip EED is lifted) instead
/// of the library defaults.
fn lift_header_dim_vars(document: &mut CadDocument) {
    let current = document
        .dim_styles
        .iter()
        .find(|style| {
            !document.header.current_dimstyle_handle.is_null()
                && style.handle == document.header.current_dimstyle_handle
        })
        .or_else(|| {
            document.dim_styles.iter().find(|style| {
                style
                    .name
                    .eq_ignore_ascii_case(&document.header.current_dimstyle_name)
            })
        })
        .cloned();
    let Some(style) = current else {
        return;
    };
    let header = &mut document.header;
    header.dim_fixed_ext_line_length = style.dimfxl;
    header.dim_fixed_ext_line_on = style.dimfxlon;
    header.dim_jog_angle = style.dimjogang;
    if !style.dimltex_handle.is_null() {
        header.dim_linetype_handle = style.dimltex_handle;
    }
    if !style.dimltex1_handle.is_null() {
        header.dim_linetype1_handle = style.dimltex1_handle;
    }
    if !style.dimltex2_handle.is_null() {
        header.dim_linetype2_handle = style.dimltex2_handle;
    }
}

/// Before R2007 the block insertion units travel in the ACAD
/// `DesignCenter Data` EED. The R2007+ field reads 0 otherwise.
fn lift_block_units(document: &mut CadDocument) {
    let mut units: Vec<(String, i16)> = Vec::new();
    for record in document.block_records.iter() {
        if record.units != 0 {
            continue;
        }
        let Some(values) = document
            .object_xdata
            .get(&record.handle)
            .and_then(|xdata| xdata.get_record("ACAD"))
            .map(|record| record.values.as_slice())
        else {
            continue;
        };
        if let Some(value) = design_center_group(values)
            .and_then(|range| crate::tables::block_record::design_center_units(&values[range]))
        {
            units.push((record.name.clone(), value));
        }
    }
    for (name, value) in units {
        if let Some(record) = document.block_records.get_mut(&name) {
            record.units = value;
        }
    }
}

/// Position of the `DesignCenter Data { … }` group in an ACAD record.
fn design_center_group(values: &[XDataValue]) -> Option<std::ops::Range<usize>> {
    let start = values
        .iter()
        .position(|value| matches!(value, XDataValue::String(s) if s == "DesignCenter Data"))?;
    let mut depth = 0usize;
    for (index, value) in values.iter().enumerate().skip(start + 1) {
        match value {
            XDataValue::ControlString(s) if s == "{" => depth += 1,
            XDataValue::ControlString(s) if s == "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(start..index + 1);
                }
            }
            _ if depth == 0 => return Some(start..index),
            _ => {}
        }
    }
    None
}

/// AWE (T274/R14): layer applications a save needs but the drawing lacks.
///
/// A DWG read registers `AcCmTransparency`/`AcAecLayerStandard` only when the
/// file has them, so a plain open-and-save adds no APPID. A layer given a
/// transparency or a description afterwards (straight through acadrust; the
/// `awe-dwg` layer writer registers its own) needs the application: it is added
/// with a handle past the drawing's seed.
fn ensure_layer_app_ids(document: &mut Cow<'_, CadDocument>) {
    let doc: &CadDocument = document;
    let missing: Vec<&'static str> = [
        "AcCmTransparency",
        crate::tables::layer::LAYER_DESCRIPTION_APP,
    ]
    .into_iter()
    .filter(|name| doc.app_ids.get(name).is_none() && app_id_is_needed(doc, name))
    .collect();
    if missing.is_empty() {
        return;
    }
    let document = document.to_mut();
    for name in missing {
        let mut app = crate::tables::AppId::new(name);
        app.handle = document.allocate_handle();
        let _ = document.app_ids.add(app);
    }
}

fn app_id_is_needed(document: &CadDocument, name: &str) -> bool {
    let needed_by_layers = if name.eq_ignore_ascii_case("AcCmTransparency") {
        document
            .layers
            .iter()
            .any(|layer| !layer.transparency.is_opaque())
    } else {
        document
            .layers
            .iter()
            .any(|layer| !layer.description.is_empty())
    };
    let names_it = |xdata: &ExtendedData| {
        xdata
            .records()
            .iter()
            .any(|record| record.application_name.eq_ignore_ascii_case(name))
    };
    needed_by_layers
        || document.object_xdata.values().any(|xdata| names_it(xdata))
        || document
            .entities()
            .any(|entity| names_it(&entity.common().extended_data))
}

/// True when `document` comes from a pre-R2007 DWG and is written as R2007+.
pub(crate) fn upgrades_roundtrip(document: &CadDocument) -> bool {
    document
        .dwg_source_version
        .is_some_and(|source| source < DxfVersion::AC1021)
        && document.version >= DxfVersion::AC1021
}

/// Drop the roundtrip EED whose value a R2007+ file keeps in a field.
///
/// Only for a pre-R2007 source written as R2007+; any other save keeps the
/// EED as read. The lifted values are already in the fields
/// ([`lift_pre_r2007`]), so nothing is lost.
pub(crate) fn prepare_for_save(document: &mut Cow<'_, CadDocument>) {
    ensure_layer_app_ids(document);
    if !upgrades_roundtrip(document) {
        return;
    }
    let dimstyles: Vec<Handle> = document.dim_styles.iter().map(|s| s.handle).collect();
    let blocks: Vec<Handle> = document.block_records.iter().map(|b| b.handle).collect();
    let roundtrip_apps: Vec<u64> = document
        .app_ids
        .iter()
        .filter(|app| {
            DIMSTYLE_ROUNDTRIP_APPS
                .iter()
                .any(|name| app.name.eq_ignore_ascii_case(name))
        })
        .map(|app| app.handle.value())
        .collect();
    let acad_app = document.app_ids.get("ACAD").map(|app| app.handle.value());

    let needs_change = dimstyles.iter().any(|handle| {
        document.object_xdata.get(handle).is_some_and(|xdata| {
            DIMSTYLE_ROUNDTRIP_APPS
                .iter()
                .any(|app| xdata.get_record(app).is_some())
        }) || document
            .eed_by_handle
            .get(handle)
            .is_some_and(|blocks| blocks.iter().any(|(app, _)| roundtrip_apps.contains(app)))
    }) || blocks.iter().any(|handle| {
        document
            .object_xdata
            .get(handle)
            .and_then(|xdata| xdata.get_record("ACAD"))
            .is_some_and(|record| design_center_group(&record.values).is_some())
    });
    if !needs_change {
        return;
    }

    let document = document.to_mut();
    for handle in &dimstyles {
        if let Some(xdata) = document.object_xdata.get_mut(handle) {
            for app in DIMSTYLE_ROUNDTRIP_APPS {
                xdata.remove_record(app);
            }
            if xdata.is_empty() {
                document.object_xdata.remove(handle);
            }
        }
        if let Some(blocks) = document.eed_by_handle.get_mut(handle) {
            blocks.retain(|(app, _)| !roundtrip_apps.contains(app));
            if blocks.is_empty() {
                document.eed_by_handle.remove(handle);
            }
        }
    }
    for handle in &blocks {
        let Some(xdata) = document.object_xdata.get_mut(handle) else {
            continue;
        };
        let Some(record) = xdata.remove_record("ACAD") else {
            continue;
        };
        let mut record = record;
        if let Some(range) = design_center_group(&record.values) {
            record.values.drain(range);
            // The verbatim ACAD block carries the same group: it would bring
            // it back, so the record (re-encoded) replaces it.
            if let (Some(acad), Some(blocks)) = (acad_app, document.eed_by_handle.get_mut(handle)) {
                blocks.retain(|(app, _)| *app != acad);
            }
        }
        if !record.values.is_empty() {
            xdata.add_record(record);
        }
        if xdata.is_empty() {
            document.object_xdata.remove(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xdata::ExtendedDataRecord;

    fn record(app: &str, values: Vec<XDataValue>) -> ExtendedDataRecord {
        let mut record = ExtendedDataRecord::new(app);
        record.values = values;
        record
    }

    #[test]
    fn dimstyle_roundtrip_values_are_picked_by_type() {
        let mut xdata = ExtendedData::default();
        xdata.add_record(record(
            DSTYLE_DIM_LINETYPE,
            vec![
                XDataValue::Integer16(380),
                XDataValue::Handle(Handle::new(0x14)),
            ],
        ));
        xdata.add_record(record(
            DSTYLE_EXT2_LINETYPE,
            vec![
                XDataValue::Integer16(382),
                XDataValue::Handle(Handle::new(0x15)),
            ],
        ));
        xdata.add_record(record(
            DSTYLE_DIMEXT_LENGTH,
            vec![XDataValue::Integer16(378), XDataValue::Real(1.25)],
        ));
        xdata.add_record(record(
            DSTYLE_DIMEXT_ENABLED,
            vec![XDataValue::Integer16(383), XDataValue::Integer16(1)],
        ));
        let decoded = decode_dimstyle(&xdata);
        assert_eq!(decoded.dimltype, Some(Handle::new(0x14)));
        assert_eq!(decoded.dimltex1, None);
        assert_eq!(decoded.dimltex2, Some(Handle::new(0x15)));
        assert_eq!(decoded.dimfxl, Some(1.25));
        assert_eq!(decoded.dimfxlon, Some(true));
    }

    #[test]
    fn the_property_id_is_not_taken_for_the_value() {
        let mut xdata = ExtendedData::default();
        // Only the id: no value to lift.
        xdata.add_record(record(
            DSTYLE_DIMEXT_ENABLED,
            vec![XDataValue::Integer16(383)],
        ));
        xdata.add_record(record(
            DSTYLE_DIMEXT_LENGTH,
            vec![XDataValue::Integer16(378)],
        ));
        let decoded = decode_dimstyle(&xdata);
        assert_eq!(decoded, DimStyleRoundtrip::default());

        // A value without the id is still read.
        let mut bare = ExtendedData::default();
        bare.add_record(record(DSTYLE_DIMEXT_LENGTH, vec![XDataValue::Real(2.5)]));
        assert_eq!(decode_dimstyle(&bare).dimfxl, Some(2.5));
    }

    #[test]
    fn lift_fills_dimstyle_and_header_from_roundtrip_eed() {
        let mut document = CadDocument::new();
        let continuous = document
            .line_types
            .iter()
            .find(|lt| lt.name.eq_ignore_ascii_case("Continuous"))
            .map(|lt| lt.handle)
            .expect("Continuous linetype");
        let style = document
            .dim_styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case("Standard"))
            .cloned()
            .expect("Standard dimstyle");
        document.header.current_dimstyle_handle = style.handle;
        document.header.current_dimstyle_name = style.name.clone();
        let mut xdata = ExtendedData::default();
        xdata.add_record(record(
            DSTYLE_DIM_LINETYPE,
            vec![XDataValue::Integer16(380), XDataValue::Handle(continuous)],
        ));
        xdata.add_record(record(
            DSTYLE_EXT1_LINETYPE,
            // Not a linetype of the drawing: left alone.
            vec![
                XDataValue::Integer16(381),
                XDataValue::Handle(Handle::new(0xFFFF)),
            ],
        ));
        xdata.add_record(record(
            DSTYLE_DIMEXT_LENGTH,
            vec![XDataValue::Integer16(378), XDataValue::Real(1.25)],
        ));
        document.object_xdata.insert(style.handle, xdata);

        lift_pre_r2007(&mut document);

        let lifted = document.dim_styles.get(&style.name).unwrap();
        assert_eq!(lifted.dimltex_handle, continuous);
        assert_eq!(lifted.dimltex1_handle, style.dimltex1_handle);
        assert_eq!(lifted.dimfxl, 1.25);
        assert!((lifted.dimjogang - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
        assert_eq!(document.header.dim_fixed_ext_line_length, 1.25);
        assert_eq!(document.header.dim_linetype_handle, continuous);
        assert!((document.header.dim_jog_angle - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
    }

    #[test]
    fn a_layer_application_is_added_only_when_a_layer_needs_it() {
        let mut document = CadDocument::new();
        let _ = document.app_ids.remove("AcCmTransparency");
        let _ = document
            .app_ids
            .remove(crate::tables::layer::LAYER_DESCRIPTION_APP);
        let mut plain = Cow::Borrowed(&document);
        prepare_for_save(&mut plain);
        assert!(matches!(plain, Cow::Borrowed(_)), "nothing to add");

        let seed = document.header.handle_seed;
        document.layers.get_mut("0").unwrap().transparency =
            crate::types::Transparency::Explicit(100);
        let mut needed = Cow::Borrowed(&document);
        prepare_for_save(&mut needed);
        let app = needed.app_ids.get("AcCmTransparency").expect("added");
        assert!(app.handle.value() >= seed);
        assert!(needed
            .app_ids
            .get(crate::tables::layer::LAYER_DESCRIPTION_APP)
            .is_none());
    }

    #[test]
    fn polysolid_defaults_follow_the_measurement_system() {
        let mut metric = CadDocument::new();
        metric.header.measurement = 1;
        lift_pre_r2007(&mut metric);
        assert_eq!(metric.header.polysolid_width, 5.0);
        assert_eq!(metric.header.polysolid_height, 80.0);
        let mut imperial = CadDocument::new();
        imperial.header.measurement = 0;
        let width = imperial.header.polysolid_width;
        lift_pre_r2007(&mut imperial);
        assert_eq!(imperial.header.polysolid_width, width);
    }

    #[test]
    fn save_as_r2007_drops_only_the_lifted_eed() {
        let mut document = CadDocument::new();
        for name in [DSTYLE_DIMEXT_LENGTH, "ACAD_DSTYLE_DIMJAG"] {
            document
                .app_ids
                .add(crate::tables::AppId::new(name))
                .expect("appid");
        }
        let style = document.dim_styles.iter().next().unwrap().handle;
        let mut xdata = ExtendedData::default();
        xdata.add_record(record(
            DSTYLE_DIMEXT_LENGTH,
            vec![XDataValue::Integer16(378), XDataValue::Real(1.25)],
        ));
        xdata.add_record(record(
            "ACAD_DSTYLE_DIMJAG",
            vec![XDataValue::Integer16(388), XDataValue::Real(1.5)],
        ));
        document.object_xdata.insert(style, xdata.clone());
        document.dwg_source_version = Some(DxfVersion::AC1018);

        // Same version: kept.
        document.version = DxfVersion::AC1018;
        let mut same = Cow::Borrowed(&document);
        prepare_for_save(&mut same);
        assert!(matches!(same, Cow::Borrowed(_)));

        // Save as 2018: the DIMEXT_LENGTH app goes, the R2018 app stays.
        document.version = DxfVersion::AC1032;
        let mut up = Cow::Borrowed(&document);
        prepare_for_save(&mut up);
        let kept = up.object_xdata.get(&style).unwrap();
        assert!(kept.get_record(DSTYLE_DIMEXT_LENGTH).is_none());
        assert!(kept.get_record("ACAD_DSTYLE_DIMJAG").is_some());
    }

    #[test]
    fn design_center_units_are_lifted_and_dropped_on_upgrade() {
        let mut document = CadDocument::new();
        let mut block = crate::tables::BlockRecord::new("WINDOW");
        block.handle = Handle::new(0x7000);
        document.block_records.add(block).expect("block");
        let mut acad = record(
            "ACAD",
            crate::tables::block_record::design_center_units_values(4),
        );
        acad.values.push(XDataValue::String("other".to_string()));
        let mut xdata = ExtendedData::default();
        xdata.add_record(acad);
        document.object_xdata.insert(Handle::new(0x7000), xdata);

        lift_pre_r2007(&mut document);
        assert_eq!(document.block_records.get("WINDOW").unwrap().units, 4);

        document.dwg_source_version = Some(DxfVersion::AC1018);
        document.version = DxfVersion::AC1032;
        let mut up = Cow::Borrowed(&document);
        prepare_for_save(&mut up);
        let values = &up
            .object_xdata
            .get(&Handle::new(0x7000))
            .and_then(|xdata| xdata.get_record("ACAD"))
            .unwrap()
            .values;
        assert_eq!(values, &vec![XDataValue::String("other".to_string())]);
    }
}
