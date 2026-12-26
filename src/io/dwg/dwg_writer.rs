//! Top-level DWG file writer
//!
//! Orchestrates all section writers to produce a complete DWG binary file.
//! Supports three file formats:
//!
//! - **AC15** (R13/R14/R2000): Linear format with sequential sections
//! - **AC18** (R2004/R2010+): Page-based format with LZ77 compression
//! - **AC21** (R2007): RS-encoded pages with LZ77 AC21 compression and CRC-64
//!
//! ## Usage
//!
//! ```no_run
//! use acadrust::document::CadDocument;
//! use acadrust::io::dwg::DwgWriter;
//!
//! let doc = CadDocument::new();
//! DwgWriter::write_to_file("output.dwg", &doc).unwrap();
//! ```
//!
//! Based on the reference `DwgWriter` class.

use std::fs::File;
use std::io::{BufWriter, Cursor, Seek, Write};
use std::path::Path;

use crate::document::{CadDocument, HeaderVariables, SummaryInfo};
use crate::error::{DxfError, Result};
use crate::types::{DxfVersion, Handle};

use super::dwg_stream_writers::{
    app_info_writer, aux_header_writer, classes_writer, handle_writer, header_writer,
    DwgObjectWriter,
};
use super::file_headers::{
    section_names, DwgFileHeaderWriterAC15, DwgFileHeaderWriterAC18, DwgFileHeaderWriterAC21,
};

// ════════════════════════════════════════════════════════════════════════════
//  Public API
// ════════════════════════════════════════════════════════════════════════════

/// DWG binary file writer.
///
/// Produces a complete DWG file from a [`CadDocument`].
/// The output version is determined by [`CadDocument::version`].
pub struct DwgWriter;

impl DwgWriter {
    /// Write a DWG file to the given path.
    ///
    /// # Errors
    /// Returns an error if:
    /// - The version is `Unknown`
    /// - An I/O error occurs
    /// - The document contains invalid data
    pub fn write_to_file<P: AsRef<Path>>(path: P, document: &CadDocument) -> Result<()> {
        validate_unknown_records(document)?;
        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        Self::write_to_writer(writer, document)
    }

    /// Write a DWG file to any `Write + Seek` output.
    pub fn write_to_writer<W: Write + Seek>(mut output: W, document: &CadDocument) -> Result<()> {
        validate_unknown_records(document)?;
        if document.version == DxfVersion::AC1009 {
            let bytes = crate::io::dwg::r12::write_document(document)?;
            output.write_all(&bytes)?;
            return Ok(());
        }
        let mut prepared = crate::io::loft_parameters::prepared(document);
        prepare_surface_classes(&mut prepared);
        prepare_database_references(&mut prepared);
        prepare_table_keys(&mut prepared);
        prepare_active_viewport_elevation(&mut prepared);
        prepare_roundtrip_records(&mut prepared);
        // AWE (T572): R2007+ viewport (SUN) and material settings on 2004 saves.
        prepare_pre_r2007_roundtrip(&mut prepared);
        // AWE (T632, T742): LWPOLYLINE vertex ids and their pre-R2010 record.
        prepare_vertex_identifier_roundtrip(&mut prepared, document.version);
        // AWE (T738): the shaded-plot settings of a layout on 2000 saves.
        prepare_layout_shade_plot(&mut prepared);
        // AWE (T274/R5, R6): roundtrip EED lifted into R2007+ fields.
        crate::io::dwg::roundtrip_eed::prepare_for_save(&mut prepared);
        prepare_book_colors(&mut prepared)?;
        prepare_pre_r2000_upgrade(&mut prepared);
        // AWE (T610): no hatch view context data before R2007.
        prepare_pre_r2007_hatch_views(&mut prepared);
        // AWE (T618): a block's second sort table.
        prepare_superseded_sort_tables(&mut prepared);
        // AWE (T293): an R2013+ associative network written in the pre-R2013
        // layout (parameters back on the action body).
        crate::io::dwg::assoc_downgrade::prepare_for_save(&mut prepared);
        // AWE (T140/V1): pre-R2007 lock position lives in `AcDbAttr` EED.
        let target = prepared.version;
        crate::io::attribute_lock::prepare_for_save(&mut prepared, target, false);
        let document = prepared.as_ref();
        let perf = std::env::var_os("PERF").is_some();
        let started = web_time::Instant::now();
        validate_version(document.version)?;
        let version = document.version;

        // Programmatically added table entries may carry NULL handles
        // (Layer::new + layers.add never assigns one). DWG table records
        // must each carry a real handle - a record written under handle 0
        // is dropped by the handle map and disappears from the re-opened
        // drawing. Assign fresh handles on a cloned document up front so
        // the controls, entries and handle map all agree (issue #51/#64
        // class of bug).
        let mut owned;
        let document: &CadDocument = if document.has_null_table_entries()
            || document.version < DxfVersion::AC1027
            || has_missing_object_classes(document)
        {
            owned = document.clone();
            if owned.has_null_table_entries() {
                owned.assign_table_entry_handles();
            }
            if owned.version < DxfVersion::AC1027 {
                // A table read from a file of this version is already valid
                // for it, and the verbatim records copied from that file
                // carry its class numbers: leave it as it is.
                if owned.dwg_source_version != Some(owned.version) {
                    prepare_legacy_classes(&mut owned);
                }
            }
            // Objects added after reading (an evaluated dynamic block's
            // AcDbBlockRepresentationData, a drawing variable) need their
            // class whatever the version; the verbatim table only gains
            // entries at its end, so the numbers it carries stay valid.
            add_missing_object_classes(&mut owned);
            if owned.version < DxfVersion::AC1027 {
                prepare_legacy_document(&mut owned);
                crate::objects::store_table_style_roundtrip(&mut owned);
                crate::objects::store_visual_style_roundtrip(&mut owned);
                // AWE (T572, T738): viewport SUN and material settings on
                // 2000 and 2004.
                store_pre_r2007_roundtrip(&mut owned);
            }
            &owned
        } else {
            document
        };

        let result = if uses_ac21_format(version) {
            write_ac21(&mut output, document, version)
        } else if uses_paged_format(version) {
            write_ac18(&mut output, document, version)
        } else {
            write_ac15(&mut output, document, version)
        };
        if perf {
            eprintln!(
                "[perf] dwg-write total={:.1}ms version={:?} entities={} objects={}",
                started.elapsed().as_secs_f64() * 1000.0,
                version,
                document.entities().count(),
                document.objects.len(),
            );
        }
        result
    }

    /// Write an AC21 DWG file **without LZ77 compression** (diagnostic).
    ///
    /// Pages are still RS-encoded but LZ77 is bypassed, storing raw data.
    /// Useful for isolating whether a read error is caused by compression
    /// or by the object data itself.
    pub fn write_to_file_no_lz77<P: AsRef<Path>>(path: P, document: &CadDocument) -> Result<()> {
        validate_unknown_records(document)?;
        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        Self::write_to_writer_no_lz77(writer, document)
    }

    /// Write an AC21 DWG without LZ77 to any `Write + Seek` output.
    pub fn write_to_writer_no_lz77<W: Write + Seek>(
        mut output: W,
        document: &CadDocument,
    ) -> Result<()> {
        validate_unknown_records(document)?;
        validate_version(document.version)?;
        let mut prepared = crate::io::loft_parameters::prepared(document);
        prepare_surface_classes(&mut prepared);
        prepare_database_references(&mut prepared);
        prepare_table_keys(&mut prepared);
        prepare_active_viewport_elevation(&mut prepared);
        prepare_roundtrip_records(&mut prepared);
        // AWE (T572): R2007+ viewport (SUN) and material settings on 2004 saves.
        prepare_pre_r2007_roundtrip(&mut prepared);
        prepare_book_colors(&mut prepared)?;
        prepare_pre_r2000_upgrade(&mut prepared);
        write_ac21_impl(&mut output, prepared.as_ref(), document.version, true)
    }

    /// Write a DWG file to a byte vector (useful for testing).
    pub fn write_to_vec(document: &CadDocument) -> Result<Vec<u8>> {
        let mut buffer = Cursor::new(Vec::new());
        Self::write_to_writer(&mut buffer, document)?;
        Ok(buffer.into_inner())
    }
}

pub(crate) fn prepare_active_viewport_elevation(document: &mut std::borrow::Cow<'_, CadDocument>) {
    let elevation = document.header.elevation;
    let needs_elevation = elevation != 0.0
        && document.vports.iter().any(|viewport| {
            viewport.name.eq_ignore_ascii_case("*ACTIVE") && viewport.ucs_elevation == 0.0
        });
    if needs_elevation {
        // CAD hosts activate the VPORT's UCS elevation when loading the file,
        // so a default zero viewport would mask the nonzero header setting.
        for viewport in document.to_mut().vports.iter_mut() {
            if viewport.name.eq_ignore_ascii_case("*ACTIVE") && viewport.ucs_elevation == 0.0 {
                viewport.ucs_elevation = elevation;
            }
        }
    }
}

fn validate_unknown_records(document: &CadDocument) -> Result<()> {
    for entity in document.entities() {
        if document.version < DxfVersion::AC1018 {
            if let crate::entities::EntityType::Insert(insert) = entity {
                for attribute in &insert.attributes {
                    if attribute
                        .common
                        .color_name
                        .as_ref()
                        .is_some_and(|name| !name.is_empty())
                        || attribute
                            .common
                            .color_book_handle
                            .is_some_and(|handle| !handle.is_null())
                    {
                        return Err(DxfError::NotImplemented(format!(
                            "Named color on attribute {} requires DWG R2004 or later",
                            attribute.common.handle
                        )));
                    }
                }
            }
        }
        if document.version < DxfVersion::AC1018
            && (entity
                .common()
                .color_name
                .as_ref()
                .is_some_and(|name| !name.is_empty())
                || entity
                    .common()
                    .color_book_handle
                    .is_some_and(|handle| !handle.is_null()))
        {
            return Err(DxfError::NotImplemented(format!(
                "Named color on entity {} requires DWG R2004 or later",
                entity.common().handle
            )));
        }
        if let crate::entities::EntityType::Extended(entity) = entity {
            if let crate::entities::ExtendedEntityData::Arch(data) = &entity.data {
                if data.raw_dwg_data.is_none()
                    || data
                        .dwg_source_version
                        .is_some_and(|version| version != document.version)
                    || document.version == DxfVersion::AC1009
                {
                    return Err(DxfError::NotImplemented(format!(
                        "Cannot encode Arch entity {} at handle {} as DWG {:?}: compatible raw DWG data is required",
                        data.dxf_name, entity.common.handle, document.version
                    )));
                }
                crate::io::dwg::dwg_stream_writers::DwgObjectWriter::validate_architecture_record(
                    data,
                    document.version,
                )?;
            }
        }
        if let crate::entities::EntityType::Unknown(entity) = entity {
            if entity.raw_dwg_data.is_none()
                || entity
                    .dwg_source_version
                    .is_some_and(|version| version != document.version)
                || document.version == DxfVersion::AC1009
            {
                return Err(DxfError::NotImplemented(format!(
                    "Cannot encode custom entity {} at handle {} as DWG {:?}: compatible raw DWG data is required",
                    entity.dxf_name, entity.common.handle, document.version
                )));
            }
        }
    }
    for object in document.objects.values() {
        if let crate::objects::ObjectType::Arch(object) = object {
            if object.raw_dwg_data.is_none() || document.version == DxfVersion::AC1009 {
                return Err(DxfError::NotImplemented(format!(
                    "Cannot encode Arch object {} at handle {} as DWG {:?}: compatible raw DWG data is required",
                    object.dxf_name, object.handle, document.version
                )));
            }
            // AWE (T275/E2): bytes from another version are written as a proxy
            // object, or left out when they cannot be kept
            // (`CadDocument::custom_object_saves` reports which).
            if object
                .raw_dwg_version
                .is_none_or(|version| version == document.version)
            {
                DwgObjectWriter::validate_architecture_object(object, document.version)?;
            }
        }
        if let crate::objects::ObjectType::DynamicBlock(value) = object {
            if let crate::objects::DynamicBlockData::PropertiesTable(table) = &value.data {
                let supported = table
                    .fields
                    .iter()
                    .all(|field| match (field.code, &field.value) {
                        (90..=99, crate::objects::BlockPropertiesTableValue::Integer(_))
                        | (170..=179, crate::objects::BlockPropertiesTableValue::Integer(_))
                        | (290..=299, crate::objects::BlockPropertiesTableValue::Boolean(_))
                        | (140..=149, crate::objects::BlockPropertiesTableValue::Real(_))
                        | (300..=309, crate::objects::BlockPropertiesTableValue::Text(_))
                        | (340..=349, crate::objects::BlockPropertiesTableValue::Handle(_)) => true,
                        _ => false,
                    });
                if !supported {
                    return Err(DxfError::NotImplemented(format!(
                        "Cannot encode Block Properties Table at handle {} as DWG: a field uses an unsupported value type",
                        value.handle
                    )));
                }
            }
        }
        if let crate::objects::ObjectType::Unknown {
            type_name,
            handle,
            raw_dwg_data,
            ..
        } = object
        {
            // AWE (T275/E2): bytes from another version no longer block the
            // save; the writer keeps the object as a proxy, or leaves it out
            // when it cannot be kept (`CadDocument::custom_object_saves`).
            if raw_dwg_data.is_none() || document.version == DxfVersion::AC1009 {
                return Err(DxfError::NotImplemented(format!(
                    "Cannot encode custom object {type_name} at handle {handle} as DWG {:?}: compatible raw DWG data is required",
                    document.version
                )));
            }
        }
    }
    Ok(())
}

/// AWE (T610): the `ACDB_HATCHVIEWCONTEXTDATA_CLASS` objects of a document saved as `target`
/// before R2007. The reference application leaves them out of such a save, with the
/// `*A…` entries of the annotation-scale dictionaries that list them; kept, its RECOVER of
/// the file drops each one (`eWrongObjectType`; WORK w0147, 2018 → 2004).
pub(crate) fn pre_r2007_hatch_views(
    document: &CadDocument,
    target: DxfVersion,
) -> std::collections::HashSet<Handle> {
    use crate::objects::{ObjectContextKind, ObjectType};
    if target >= DxfVersion::AC1021 {
        return std::collections::HashSet::new();
    }
    document
        .objects
        .iter()
        .filter(|(_, object)| {
            matches!(object, ObjectType::ObjectContextData(data)
                if matches!(data.kind, ObjectContextKind::HatchView(_)))
        })
        .map(|(handle, _)| *handle)
        .collect()
}

/// AWE (T610): leave [`pre_r2007_hatch_views`] out of an R2004-or-earlier DWG save, with the
/// dictionary entries and reactors naming them.
fn prepare_pre_r2007_hatch_views(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::objects::ObjectType;
    let target = document.version;
    let views = pre_r2007_hatch_views(document, target);
    if views.is_empty() {
        return;
    }
    let document = document.to_mut();
    for handle in &views {
        document.objects.remove(handle);
    }
    for object in document.objects.values_mut() {
        if let ObjectType::Dictionary(dictionary) = object {
            dictionary
                .entries
                .retain(|(_, handle)| !views.contains(handle));
        }
    }
    for reactors in document.reactors_by_handle.values_mut() {
        reactors.retain(|handle| !views.contains(handle));
    }
}

/// AWE (T618): sort tables (`SORTENTSTABLE`) a save leaves out: a table whose owner dictionary
/// names another sort table under `ACAD_SORTENTS`, so the block it sorts has two.
///
/// Observed on a real AC1027 drawing (WORK w0611, E8): `*Model_Space` has the table its
/// extension dictionary names and a second one owned by the same dictionary but not in it
/// (its first entry names a null entity, the others map each entity to itself); another block
/// has an empty one of the same kind. Saved with both, the reference application opens the
/// drawing and its AUDIT reports `AcDbSortentsTable … eDuplicateKey` (DWG 12 lines, DXF 9).
/// Without the unnamed tables its AUDIT is 0, as after its RECOVER of the source.
pub(crate) fn superseded_sort_tables(document: &CadDocument) -> std::collections::HashSet<Handle> {
    use crate::objects::{ObjectType, SortEntitiesTable};
    document
        .objects
        .iter()
        .filter_map(|(handle, object)| {
            let ObjectType::SortEntitiesTable(table) = object else {
                return None;
            };
            let Some(ObjectType::Dictionary(owner)) = document.objects.get(&table.owner_handle)
            else {
                return None;
            };
            let named = owner
                .entries
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(SortEntitiesTable::DICTIONARY_KEY))
                .map(|(_, named)| *named)?;
            let superseded = named != *handle
                && matches!(
                    document.objects.get(&named),
                    Some(ObjectType::SortEntitiesTable(_))
                );
            superseded.then_some(*handle)
        })
        .collect()
}

/// AWE (T618): leave [`superseded_sort_tables`] out of a DWG save, with the reactors naming
/// them (no dictionary entry names them).
fn prepare_superseded_sort_tables(document: &mut std::borrow::Cow<'_, CadDocument>) {
    let tables = superseded_sort_tables(document);
    if tables.is_empty() {
        return;
    }
    let document = document.to_mut();
    for handle in &tables {
        document.objects.remove(handle);
    }
    for reactors in document.reactors_by_handle.values_mut() {
        reactors.retain(|handle| !tables.contains(handle));
    }
}

/// AWE (T275/E1a): complete the R2000 database objects an R13/R14 source
/// never had, when it is saved as R2000 or later.
///
/// R13/R14 drawings have no layout for paper space, no `ACAD_PLOTSTYLENAME`
/// dictionary and no plot style on their layers; the reader only adds the
/// model layout. Every R2000+ drawing a CAD host writes has all of them, and
/// one without them is not opened. The output copy gets:
///
/// - an empty `ACAD_PLOTSETTINGS` dictionary;
/// - `ACAD_PLOTSTYLENAME` with its `Normal` placeholder as the default, and
///   that placeholder as the plot style of every layer that names none;
/// - a layout for each paper-space record without one (`Layout1`,
///   `Layout2`…), with the header's paper-space limits and extents;
/// - the class entries of those objects.
///
/// Documents from R2000+ or from DXF are left as they are.
pub(crate) fn prepare_pre_r2000_upgrade(document: &mut std::borrow::Cow<'_, CadDocument>) {
    let target = document.version;
    prepare_pre_r2000_upgrade_to(document, target);
}

/// [`prepare_pre_r2000_upgrade`] for an explicit target version. AWE (T610/D8): the DXF
/// writer runs it with the version it emits; the reference application refuses an R2000+
/// DXF whose LAYER has no plot style (`390`): "Did not receive PlotStyleName".
pub(crate) fn prepare_pre_r2000_upgrade_to(
    document: &mut std::borrow::Cow<'_, CadDocument>,
    target: DxfVersion,
) {
    use crate::objects::{Dictionary, DictionaryWithDefault, Layout, ObjectType, PlaceHolder};
    let from_pre_r2000 = matches!(
        document.dwg_source_version,
        Some(DxfVersion::AC1012 | DxfVersion::AC1014)
    );
    if !from_pre_r2000 || target < DxfVersion::AC1015 {
        return;
    }
    let root = document.header.named_objects_dict_handle;
    let Some(ObjectType::Dictionary(root_dictionary)) = document.objects.get(&root) else {
        return;
    };
    let member = |name: &str| {
        root_dictionary
            .get(name)
            .filter(|handle| !handle.is_null() && document.objects.contains_key(handle))
    };
    let plot_settings = member("ACAD_PLOTSETTINGS");
    let plot_styles = member("ACAD_PLOTSTYLENAME");
    let layouts = member("ACAD_LAYOUT").filter(|handle| {
        matches!(
            document.objects.get(handle),
            Some(ObjectType::Dictionary(_))
        )
    });
    let laid_out: std::collections::HashSet<Handle> = document
        .objects
        .values()
        .filter_map(|object| match object {
            ObjectType::Layout(layout) => Some(layout.block_record),
            _ => None,
        })
        .collect();
    let bare_paper_spaces: Vec<Handle> = document
        .block_records
        .iter()
        .filter(|record| record.is_paper_space() && !laid_out.contains(&record.handle))
        .map(|record| record.handle)
        .collect();
    let default_style = plot_styles.and_then(|handle| match document.objects.get(&handle) {
        Some(ObjectType::DictionaryWithDefault(dictionary)) => Some(dictionary.default_handle),
        _ => None,
    });
    let layer_needs_style = document.layers.iter().any(|layer| {
        layer.plotstyle_handle.is_null() || !document.objects.contains_key(&layer.plotstyle_handle)
    });
    if plot_settings.is_some()
        && plot_styles.is_some()
        && (layouts.is_none() || bare_paper_spaces.is_empty())
        && (!layer_needs_style || default_style.is_none())
    {
        return;
    }

    let document = document.to_mut();
    document.synchronize_handle_allocator();
    let mut add_to_root = Vec::new();
    if plot_settings.is_none() {
        let mut dictionary = Dictionary::new();
        dictionary.handle = document.allocate_handle();
        dictionary.owner = root;
        add_to_root.push(("ACAD_PLOTSETTINGS", dictionary.handle));
        document.header.acad_plotsettings_dict_handle = dictionary.handle;
        document
            .objects
            .insert(dictionary.handle, ObjectType::Dictionary(dictionary));
    }
    let default_style = match plot_styles {
        Some(_) => default_style.filter(|handle| document.objects.contains_key(handle)),
        None => {
            let mut dictionary = DictionaryWithDefault::new();
            dictionary.handle = document.allocate_handle();
            dictionary.owner = root;
            let mut normal = PlaceHolder::new();
            normal.handle = document.allocate_handle();
            normal.owner = dictionary.handle;
            dictionary.default_handle = normal.handle;
            dictionary
                .entries
                .push(("Normal".to_string(), normal.handle));
            add_to_root.push(("ACAD_PLOTSTYLENAME", dictionary.handle));
            document.header.acad_plotstylename_dict_handle = dictionary.handle;
            let default = normal.handle;
            document
                .objects
                .insert(normal.handle, ObjectType::PlaceHolder(normal));
            document.objects.insert(
                dictionary.handle,
                ObjectType::DictionaryWithDefault(dictionary),
            );
            Some(default)
        }
    };
    if let Some(ObjectType::Dictionary(root_dictionary)) = document.objects.get_mut(&root) {
        for (name, handle) in add_to_root {
            root_dictionary.add_entry(name, handle);
        }
    }
    if let Some(style) = default_style {
        let objects = &document.objects;
        for layer in document.layers.iter_mut() {
            if layer.plotstyle_handle.is_null() || !objects.contains_key(&layer.plotstyle_handle) {
                layer.plotstyle_handle = style;
            }
        }
    }

    if let Some(layouts) = layouts {
        let mut tab_order = document
            .objects
            .values()
            .filter_map(|object| match object {
                ObjectType::Layout(layout) => Some(layout.tab_order),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        for record in bare_paper_spaces {
            let mut number = 1;
            let name = loop {
                let candidate = format!("Layout{number}");
                let taken = matches!(
                    document.objects.get(&layouts),
                    Some(ObjectType::Dictionary(dictionary)) if dictionary.get(&candidate).is_some()
                );
                if !taken {
                    break candidate;
                }
                number += 1;
            };
            tab_order += 1;
            let mut layout = Layout::new(name);
            layout.handle = document.allocate_handle();
            layout.owner = layouts;
            layout.tab_order = tab_order;
            layout.block_record = record;
            let header = &document.header;
            layout.min_limits = (
                header.paper_space_limits_min.x,
                header.paper_space_limits_min.y,
            );
            layout.max_limits = (
                header.paper_space_limits_max.x,
                header.paper_space_limits_max.y,
            );
            layout.insertion_base = (
                header.paper_space_insertion_base.x,
                header.paper_space_insertion_base.y,
                header.paper_space_insertion_base.z,
            );
            layout.min_extents = (
                header.paper_space_extents_min.x,
                header.paper_space_extents_min.y,
                header.paper_space_extents_min.z,
            );
            layout.max_extents = (
                header.paper_space_extents_max.x,
                header.paper_space_extents_max.y,
                header.paper_space_extents_max.z,
            );
            if let Some(ObjectType::Dictionary(dictionary)) = document.objects.get_mut(&layouts) {
                dictionary.add_entry(layout.name.clone(), layout.handle);
            }
            if let Some(block) = document
                .block_records
                .iter_mut()
                .find(|r| r.handle == record)
            {
                block.layout = layout.handle;
            }
            document
                .objects
                .insert(layout.handle, ObjectType::Layout(layout));
        }
    }

    let defaults = crate::classes::default_classes();
    for name in ["ACDBDICTIONARYWDFLT", "ACDBPLACEHOLDER", "LAYOUT"] {
        if document.classes.contains(name) {
            continue;
        }
        if let Some(mut class) = defaults
            .iter()
            .find(|class| class.dxf_name.eq_ignore_ascii_case(name))
            .cloned()
        {
            class.class_number = 0;
            document.classes.add_or_update(class);
        }
    }
}

fn prepare_book_colors(document: &mut std::borrow::Cow<'_, CadDocument>) -> Result<()> {
    use crate::objects::{BookColor, ObjectType};
    let mut missing = Vec::new();
    let mut collect = |owner, attribute_index, common: &crate::entities::EntityCommon| {
        let Some(name) = common.color_name.as_ref().filter(|name| !name.is_empty()) else {
            return;
        };
        let existing = common
            .color_book_handle
            .and_then(|handle| document.objects.get(&handle));
        if let Some(ObjectType::BookColor(color)) = existing {
            let identity = crate::io::dxf::join_color_book_name(
                Some(&color.book_name),
                Some(&color.color_name),
            );
            if identity
                .as_ref()
                .is_some_and(|identity| identity.eq_ignore_ascii_case(name))
                && color.color == common.color
            {
                return;
            }
        }
        missing.push((owner, attribute_index, common.color, name.clone()));
    };
    for entity in document.entities() {
        let owner = entity.common().handle;
        collect(owner, None, entity.common());
        if let crate::entities::EntityType::Insert(insert) = entity {
            for (index, attribute) in insert.attributes.iter().enumerate() {
                collect(owner, Some(index), &attribute.common);
            }
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    if document.version < DxfVersion::AC1018 {
        return Err(DxfError::NotImplemented(
            "Named entity colors require DWG R2004 or later".to_string(),
        ));
    }
    let output = document.to_mut();
    output.synchronize_handle_allocator();
    for (entity_handle, attribute_index, color, name) in missing {
        let (book_name, color_name) = crate::io::dxf::split_color_book_name(&name);
        let book_name = book_name.unwrap_or_default();
        let color_name = color_name.unwrap_or_default();
        let existing = output
            .objects
            .iter()
            .find_map(|(handle, object)| match object {
                ObjectType::BookColor(value)
                    if value.book_name == book_name
                        && value.color_name == color_name
                        && value.color == color =>
                {
                    Some(*handle)
                }
                _ => None,
            });
        let handle = existing.unwrap_or_else(|| {
            let handle = output.allocate_handle();
            let mut value = BookColor::new();
            value.handle = handle;
            value.owner = output.header.named_objects_dict_handle;
            value.color = color;
            value.book_name = book_name;
            value.color_name = color_name;
            output.objects.insert(handle, ObjectType::BookColor(value));
            handle
        });
        if let Some(entity) = output.get_entity_mut(entity_handle) {
            let common = if let Some(index) = attribute_index {
                let crate::entities::EntityType::Insert(insert) = entity else {
                    continue;
                };
                &mut insert.attributes[index].common
            } else {
                entity.common_mut()
            };
            common.color_book_handle = Some(handle);
        }
    }
    Ok(())
}

/// Repair relationships that are stored in both directions in a DWG database.
/// The caller's document stays unchanged; corrections exist only in the output
/// copy.
pub(crate) fn prepare_database_references(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::entities::EntityType;
    use crate::objects::ObjectType;
    use std::collections::{HashMap, HashSet};

    let mut missing_hatch_reactors = Vec::new();
    let mut invalid_hatches = Vec::new();
    let mut table_repairs = Vec::new();
    let mut table_style_repairs = Vec::new();
    let mut mline_repairs = Vec::new();
    let mut underlay_reactors = Vec::new();
    // AWE (T501): block records by handle, built on the first ACAD_TABLE. The
    // lookup used to scan the whole block table for every table entity: with a
    // block record per table that is quadratic in the number of tables.
    let mut records_by_handle: Option<HashMap<Handle, &crate::tables::BlockRecord>> = None;
    for entity in document.entities() {
        match entity {
            EntityType::Hatch(hatch) => {
                if !hatch.is_associative {
                    continue;
                }
                let boundaries: Vec<Handle> = hatch
                    .paths
                    .iter()
                    .flat_map(|path| path.boundary_handles.iter().copied())
                    .collect();
                if boundaries.is_empty()
                    || boundaries
                        .iter()
                        .any(|handle| document.get_entity(*handle).is_none())
                {
                    invalid_hatches.push(hatch.common.handle);
                    continue;
                }
                for boundary_handle in boundaries {
                    if document
                        .get_entity(boundary_handle)
                        .is_some_and(|boundary| {
                            !boundary.common().reactors.contains(&hatch.common.handle)
                        })
                    {
                        missing_hatch_reactors.push((boundary_handle, hatch.common.handle));
                    }
                }
            }
            EntityType::Table(table) => {
                if table
                    .table_style_handle
                    .is_none_or(|handle| handle.is_null())
                {
                    let style = document
                        .objects
                        .get(&document.header.named_objects_dict_handle)
                        .and_then(|object| match object {
                            ObjectType::Dictionary(root) => root.get("ACAD_TABLESTYLE"),
                            _ => None,
                        })
                        .and_then(|handle| document.objects.get(&handle))
                        .and_then(|object| match object {
                            ObjectType::Dictionary(styles) => styles
                                .get(&document.header.current_table_style_name)
                                .or_else(|| styles.get("Standard")),
                            _ => None,
                        })
                        .filter(|handle| {
                            matches!(
                                document.objects.get(handle),
                                Some(ObjectType::TableStyle(_))
                            )
                        });
                    if let Some(style) = style {
                        table_style_repairs.push((table.common.handle, style));
                    }
                }
                let resolved = table
                    .block_record_handle
                    .filter(|handle| !handle.is_null())
                    .and_then(|handle| {
                        records_by_handle
                            .get_or_insert_with(|| {
                                let mut map = HashMap::new();
                                for record in document.block_records.iter() {
                                    // First record wins, as the linear scan did.
                                    map.entry(record.handle).or_insert(record);
                                }
                                map
                            })
                            .get(&handle)
                            .copied()
                    })
                    .or_else(|| document.block_records.get(&table.block_name));
                if resolved.is_none_or(|record| {
                    // AWE (T501): the DWG reader leaves `block_name` empty (the
                    // record stores only the block handle, which is what the
                    // writer uses). An empty name with a handle that resolves
                    // is not a mismatch: treating it as one sent every table
                    // of a drawing read from DWG through the repair below on
                    // every save (whole-document copy, and each table lost its
                    // verbatim source record and was re-encoded).
                    let name_differs = if table.block_name.is_empty() {
                        record.name.starts_with("*T") && !record.flags.anonymous
                    } else {
                        table.block_name != record.name
                    };
                    table.block_record_handle != Some(record.handle)
                        || name_differs
                        || record.handle.is_null()
                        || record.block_entity_handle.is_null()
                        || record.block_end_handle.is_null()
                }) {
                    table_repairs.push((
                        table.common.handle,
                        resolved
                            .map(|record| record.name.clone())
                            .unwrap_or_else(|| table.block_name.clone()),
                    ));
                }
            }
            EntityType::MLine(mline)
                if mline.style_handle.is_none_or(|handle| handle.is_null()) =>
            {
                let style = document
                    .objects
                    .iter()
                    .find_map(|(handle, object)| match object {
                        ObjectType::MLineStyle(style)
                            if style.name.eq_ignore_ascii_case(&mline.style_name) =>
                        {
                            Some(*handle)
                        }
                        _ => None,
                    })
                    .unwrap_or(document.header.current_multiline_style_handle);
                if !style.is_null() {
                    mline_repairs.push((mline.common.handle, style));
                }
            }
            EntityType::Underlay(underlay) => {
                if let Some(ObjectType::UnderlayDefinition(definition)) =
                    document.objects.get(&underlay.definition_handle)
                {
                    if !definition.reactors.contains(&underlay.common.handle) {
                        underlay_reactors
                            .push((underlay.definition_handle, underlay.common.handle));
                    }
                }
            }
            _ => {}
        }
    }

    let root_handle = document.header.named_objects_dict_handle;
    let layout_dictionary = document
        .objects
        .get(&root_handle)
        .and_then(|object| match object {
            ObjectType::Dictionary(dictionary) => dictionary.get("ACAD_LAYOUT"),
            _ => None,
        })
        .unwrap_or(document.header.acad_layout_dict_handle);
    let layout_names: HashMap<Handle, String> = document
        .objects
        .iter()
        .filter_map(|(handle, object)| match object {
            ObjectType::Layout(layout) => Some((*handle, layout.name.clone())),
            _ => None,
        })
        .collect();
    let layout_dictionary_needs_repair = document
        .objects
        .get(&layout_dictionary)
        .and_then(|object| match object {
            ObjectType::Dictionary(dictionary) => Some(dictionary),
            _ => None,
        })
        .is_some_and(|dictionary| {
            let targets: HashSet<Handle> = dictionary
                .entries
                .iter()
                .filter_map(|(key, handle)| {
                    layout_names
                        .get(handle)
                        .filter(|name| *name == key)
                        .map(|_| *handle)
                })
                .collect();
            dictionary.entries.len() != targets.len() || targets.len() != layout_names.len()
        });

    if missing_hatch_reactors.is_empty()
        && invalid_hatches.is_empty()
        && table_repairs.is_empty()
        && table_style_repairs.is_empty()
        && mline_repairs.is_empty()
        && underlay_reactors.is_empty()
        && !layout_dictionary_needs_repair
    {
        return;
    }

    let output = document.to_mut();
    for (handle, style) in table_style_repairs {
        if let Some(EntityType::Table(table)) = output.get_entity_mut(handle) {
            table.table_style_handle = Some(style);
        }
    }
    for (definition, reactor) in underlay_reactors {
        if let Some(ObjectType::UnderlayDefinition(definition)) =
            output.objects.get_mut(&definition)
        {
            if !definition.reactors.contains(&reactor) {
                definition.reactors.push(reactor);
            }
        }
    }
    for (handle, style) in mline_repairs {
        if let Some(EntityType::MLine(mline)) = output.get_entity_mut(handle) {
            mline.style_handle = Some(style);
        }
    }
    if !table_repairs.is_empty() {
        output.synchronize_handle_allocator();
        for (table_handle, requested_name) in table_repairs {
            let existing = if !requested_name.is_empty() {
                output.block_records.get(&requested_name).cloned()
            } else {
                None
            };
            let (block_record_handle, block_name) = if let Some(mut record) = existing {
                if record.name.starts_with("*T") {
                    record.flags.anonymous = true;
                }
                if record.handle.is_null() {
                    record.handle = output.allocate_handle();
                }
                if record.block_entity_handle.is_null() {
                    record.block_entity_handle = output.allocate_handle();
                }
                if record.block_end_handle.is_null() {
                    record.block_end_handle = output.allocate_handle();
                }
                let result = (record.handle, record.name.clone());
                output.block_records.add_or_replace(record);
                result
            } else {
                let name = if requested_name.is_empty() {
                    let mut index = 1;
                    while output.block_records.get(&format!("*T{index}")).is_some() {
                        index += 1;
                    }
                    format!("*T{index}")
                } else {
                    requested_name
                };
                let mut record = crate::tables::BlockRecord::new(&name);
                record.handle = output.allocate_handle();
                record.block_entity_handle = output.allocate_handle();
                record.block_end_handle = output.allocate_handle();
                record.flags.anonymous = name.starts_with('*');
                let handle = record.handle;
                output
                    .block_records
                    .add(record)
                    .expect("new table block name is unique");
                (handle, name)
            };
            if let Some(EntityType::Table(table)) = output.get_entity_mut(table_handle) {
                table.block_record_handle = Some(block_record_handle);
                table.block_name = block_name;
            }
        }
    }
    for (boundary_handle, hatch_handle) in missing_hatch_reactors {
        if let Some(boundary) = output.get_entity_mut(boundary_handle) {
            if !boundary.common().reactors.contains(&hatch_handle) {
                boundary.common_mut().reactors.push(hatch_handle);
            }
        }
    }
    for hatch_handle in invalid_hatches {
        if let Some(EntityType::Hatch(hatch)) = output.get_entity_mut(hatch_handle) {
            hatch.is_associative = false;
            for path in &mut hatch.paths {
                path.boundary_handles.clear();
            }
        }
    }

    if layout_dictionary_needs_repair {
        if let Some(ObjectType::Dictionary(dictionary)) = output.objects.get_mut(&layout_dictionary)
        {
            dictionary.entries.clear();
            let mut layouts: Vec<_> = layout_names.into_iter().collect();
            layouts.sort_by_key(|(handle, _)| handle.value());
            let mut names = HashSet::new();
            for (handle, name) in layouts {
                if names.insert(name.clone()) {
                    dictionary.entries.push((name, handle));
                }
            }
        }
        for object in output.objects.values_mut() {
            if let ObjectType::Layout(layout) = object {
                layout.owner = layout_dictionary;
            }
        }
    }
}

/// Surface records use class numbers, not fixed object codes. Documents created
/// from scratch or opened before a surface subtype was added may lack its class.
/// Append only missing classes on the output copy, retaining existing class
/// order, numbers, and metadata for every other object in the drawing.
fn prepare_surface_classes(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::entities::{EntityType, SurfaceKind};

    let mut missing = Vec::new();
    for entity in document.entities() {
        let EntityType::Surface(surface) = entity else {
            continue;
        };
        let name = surface.kind.dxf_name();
        if document.classes.contains(name) || missing.iter().any(|(dxf, _)| *dxf == name) {
            continue;
        }
        let cpp = match surface.kind {
            SurfaceKind::Generic => "AcDbSurface",
            SurfaceKind::Plane => "AcDbPlaneSurface",
            SurfaceKind::Extruded => "AcDbExtrudedSurface",
            SurfaceKind::Lofted => "AcDbLoftedSurface",
            SurfaceKind::Revolved => "AcDbRevolvedSurface",
            SurfaceKind::Swept => "AcDbSweptSurface",
            SurfaceKind::Nurb => "AcDbNurbSurface",
        };
        missing.push((name, cpp));
    }
    if missing.is_empty() {
        return;
    }
    let output = document.to_mut();
    for (name, cpp) in missing {
        output
            .classes
            .add_or_update(crate::classes::DxfClass::new_entity(name, cpp));
    }
}

/// Re-key symbol-table entries that were renamed in place.
///
/// Tables key entries by the name captured at insertion, so a caller that
/// assigns `layer.name` through `layers.iter_mut()` leaves the entry reachable
/// only under its old name. The entity writer resolves an entity's layer by
/// name, so every entity on that layer would be written with a NULL layer hard
/// pointer — a required reference — and produces an invalid drawing (issue
/// #80). Repair the output copy only; the caller's document is untouched.
///
/// Shared with the DXF writer: the stale key desyncs the same name lookups
/// there, leaving entities pointing at a layer name the LAYER table no longer
/// defines.
pub(crate) fn prepare_table_keys(document: &mut std::borrow::Cow<'_, CadDocument>) {
    if !document.has_stale_table_keys() {
        return;
    }
    document.to_mut().resync_table_keys();
}

fn prepare_roundtrip_records(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::objects::{ObjectType, XRecordValue};
    if document.version < DxfVersion::AC1024 {
        return;
    }
    let key_of = |value: &XRecordValue| value.as_string().map(str::to_string);
    let mut drops: Vec<(Handle, Handle, String, bool)> = Vec::new();
    for (handle, object) in &document.objects {
        let roundtrip_owner = match object {
            ObjectType::VisualStyle(style) => style.properties.len() >= 58,
            ObjectType::TableStyle(style) => !style.modern_overrides.is_empty(),
            _ => false,
        };
        if !roundtrip_owner {
            continue;
        }
        let Some(dictionary) = document.extension_dictionary_handle(*handle) else {
            continue;
        };
        let Some(ObjectType::Dictionary(entries)) = document.objects.get(&dictionary) else {
            continue;
        };
        let is_visual_style = matches!(object, ObjectType::VisualStyle(_));
        for (name, child) in &entries.entries {
            let drop = match (name.as_str(), document.objects.get(child)) {
                (
                    "ACAD_ROUNDTRIP_2008_TABLESTYLE_CELLSTYLEMAP",
                    Some(ObjectType::DataObject(_)),
                ) => !is_visual_style,
                ("ACAD_XREC_ROUNDTRIP", Some(ObjectType::XRecord(record))) => {
                    let prefix = if is_visual_style {
                        "RTVS"
                    } else {
                        "ACAD_ROUNDTRIP_PRE2007_TABLESTYLE"
                    };
                    record
                        .entries
                        .iter()
                        .filter(|entry| entry.code == 102)
                        .filter_map(|entry| key_of(&entry.value))
                        .all(|key| key.starts_with(prefix) || (!is_visual_style && key.is_empty()))
                        && record.entries.iter().any(|entry| entry.code == 102)
                }
                _ => false,
            };
            if drop {
                drops.push((*handle, dictionary, name.clone(), is_visual_style));
            }
        }
    }
    if drops.is_empty() {
        return;
    }
    let document = document.to_mut();
    for (owner, dictionary, name, is_visual_style) in drops {
        let mut now_empty = false;
        if let Some(ObjectType::Dictionary(entries)) = document.objects.get_mut(&dictionary) {
            if let Some(child) = entries.get(&name) {
                entries.entries.retain(|(entry, _)| *entry != name);
                entries.hard_owner_entries.retain(|entry| *entry != name);
                now_empty = entries.entries.is_empty();
                document.objects.remove(&child);
            }
        }
        if is_visual_style && now_empty {
            document.objects.remove(&dictionary);
            document.xdic_by_handle.remove(&owner);
            if let Some(ObjectType::VisualStyle(style)) = document.objects.get_mut(&owner) {
                style.xdictionary_handle = None;
            }
        }
    }
}

/// AWE (T572): R2007+ viewport and material settings across 2004 saves.
///
/// The reference CAD application keeps them in `ACAD_XREC_ROUNDTRIP`
/// XRecords when it saves an R2007+ drawing as 2004, and puts them back when
/// it saves that file as 2007+ again (observed on its own saves of a drawing
/// built by `tools/acad-audit/t572/sun-material.lsp` and of real drawings):
///
/// - the viewport table's extension dictionary holds groups keyed
///   `VTR_<lower left x>_<y>_<upper right x>_<y>_<setting>` (three decimals)
///   for each VPORT record: visual style (340), grid display and major lines
///   (70), default lighting (280) and its type (70), brightness (141),
///   contrast (142) and the viewport's SUN (360, the record owns the SUN);
/// - each MATERIAL's extension dictionary holds a group led by `MATERIAL`:
///   translucence (148), self-illumination and reflectivity (149 twice),
///   illumination model (93), channel flags (94), mode (282) and the sources
///   of the diffuse, specular, reflection, opacity, bump and refraction maps
///   (72, 77, 171, 175, 179, 273).
///
/// Without them AWE's 2004 saves lost the SUN (written, but owned by no
/// one) and those material settings. A save to 2004 of a drawing read from an
/// R2007+ DWG writes the records from the document; a 2007+ save of a drawing
/// read from a pre-R2007 DWG puts their values back on the viewports and
/// materials and removes them, as that application does.
///
/// This is the 2007+ half; [`store_pre_r2007_roundtrip`] writes the records
/// on the copy a 2004 save already works on.
fn prepare_pre_r2007_roundtrip(document: &mut std::borrow::Cow<'_, CadDocument>) {
    if document.version < DxfVersion::AC1021 || !from_pre_r2007_dwg(document) {
        return;
    }
    if viewport_roundtrip_record(document).is_some() {
        restore_viewport_roundtrip(document.to_mut());
    }
    if !material_roundtrip_records(document).is_empty() {
        restore_material_roundtrip(document.to_mut());
    }
}

/// AWE (T572): the 2004 half of [`prepare_pre_r2007_roundtrip`] (2000 too,
/// T738: the reference application files the same records there), for a
/// drawing read from an R2007+ DWG. One read from a pre-R2007 DWG keeps the
/// records it was read with (its viewports and materials hold only the
/// pre-R2007 defaults). A drawing made in AWE or read from DXF is saved as
/// before: it has no SUN, and its viewport and material settings are the
/// defaults a 2004 file without the records stands for.
fn store_pre_r2007_roundtrip(document: &mut CadDocument) {
    let from_r2007_plus = document
        .dwg_source_version
        .is_some_and(|source| source >= DxfVersion::AC1021);
    if !(DxfVersion::AC1015..DxfVersion::AC1021).contains(&document.version) || !from_r2007_plus {
        return;
    }
    store_viewport_roundtrip(document);
    store_material_roundtrip(document);
}

fn from_pre_r2007_dwg(document: &CadDocument) -> bool {
    document
        .dwg_source_version
        .is_some_and(|source| source < DxfVersion::AC1021)
}

const ROUNDTRIP_RECORD: &str = "ACAD_XREC_ROUNDTRIP";

/// `VTR_<lower left>_<upper right>_` of a VPORT record's round-trip keys.
fn viewport_roundtrip_prefix(vport: &crate::tables::VPort) -> String {
    format!(
        "VTR_{:.3}_{:.3}_{:.3}_{:.3}_",
        vport.lower_left.x, vport.lower_left.y, vport.upper_right.x, vport.upper_right.y
    )
}

/// The round-trip XRecord in `owner`'s extension dictionary.
fn roundtrip_record_of(document: &CadDocument, owner: Handle) -> Option<Handle> {
    use crate::objects::ObjectType;
    let dictionary = document.extension_dictionary_handle(owner)?;
    let Some(ObjectType::Dictionary(dictionary)) = document.objects.get(&dictionary) else {
        return None;
    };
    let record = dictionary.get(ROUNDTRIP_RECORD)?;
    matches!(document.objects.get(&record), Some(ObjectType::XRecord(_))).then_some(record)
}

/// The viewport table's round-trip XRecord when it holds `VTR_` groups.
fn viewport_roundtrip_record(document: &CadDocument) -> Option<Handle> {
    use crate::objects::ObjectType;
    let record = roundtrip_record_of(document, document.header.vport_control_handle)?;
    let Some(ObjectType::XRecord(xrecord)) = document.objects.get(&record) else {
        return None;
    };
    xrecord
        .entries
        .iter()
        .any(|entry| entry.code == 102 && entry.value.as_string().is_some_and(is_viewport_key))
        .then_some(record)
}

fn is_viewport_key(key: &str) -> bool {
    key.starts_with("VTR_")
}

/// Materials whose round-trip XRecord holds a `MATERIAL` group.
fn material_roundtrip_records(document: &CadDocument) -> Vec<(Handle, Handle)> {
    use crate::objects::ObjectType;
    let mut found: Vec<(Handle, Handle)> = document
        .objects
        .iter()
        .filter(|(_, object)| matches!(object, ObjectType::Material(_)))
        .filter_map(|(handle, _)| {
            let record = roundtrip_record_of(document, *handle)?;
            match document.objects.get(&record) {
                Some(ObjectType::XRecord(xrecord))
                    if material_group(&xrecord.entries).is_some() =>
                {
                    Some((*handle, record))
                }
                _ => None,
            }
        })
        .collect();
    found.sort_by_key(|(handle, _)| handle.value());
    found
}

/// The entries of the `MATERIAL` group: from its key to the next 102 key.
fn material_group(entries: &[crate::objects::XRecordEntry]) -> Option<std::ops::Range<usize>> {
    let start = entries
        .iter()
        .position(|entry| entry.code == 102 && entry.value.as_string() == Some("MATERIAL"))?;
    let end = entries[start + 1..]
        .iter()
        .position(|entry| entry.code == 102)
        .map_or(entries.len(), |offset| start + 1 + offset);
    Some(start..end)
}

/// Replace `record`'s entries; its decoded source bytes no longer apply.
fn set_roundtrip_entries(
    document: &mut CadDocument,
    record: Handle,
    entries: Vec<crate::objects::XRecordEntry>,
) {
    if let Some(crate::objects::ObjectType::XRecord(xrecord)) = document.objects.get_mut(&record) {
        xrecord.entries = entries;
        xrecord.entries_complete = true;
        xrecord.raw_data.clear();
        xrecord.raw_dwg_data = None;
        xrecord.object_references.clear();
        xrecord.synchronize_object_references();
    }
}

/// Remove `owner`'s round-trip XRecord from its extension dictionary, and the
/// dictionary too when `drop_empty_dictionary` and nothing else is left.
fn remove_roundtrip_record(
    document: &mut CadDocument,
    owner: Handle,
    record: Handle,
    drop_empty_dictionary: bool,
) {
    use crate::objects::ObjectType;
    document.objects.remove(&record);
    let Some(dictionary) = document.extension_dictionary_handle(owner) else {
        return;
    };
    let mut now_empty = false;
    if let Some(ObjectType::Dictionary(entries)) = document.objects.get_mut(&dictionary) {
        entries.entries.retain(|(_, handle)| *handle != record);
        entries
            .hard_owner_entries
            .retain(|name| !name.eq_ignore_ascii_case(ROUNDTRIP_RECORD));
        now_empty = entries.entries.is_empty();
    }
    if drop_empty_dictionary && now_empty {
        document.objects.remove(&dictionary);
        document.xdic_by_handle.remove(&owner);
        if let Some(ObjectType::Material(material)) = document.objects.get_mut(&owner) {
            material.xdictionary_handle = None;
        }
    }
}

fn is_sun(document: &CadDocument, handle: Handle) -> bool {
    matches!(
        document.objects.get(&handle),
        Some(crate::objects::ObjectType::ClassObject(object))
            if matches!(object.data, crate::objects::ClassObjectData::Sun(_))
    )
}

fn set_sun_owner(document: &mut CadDocument, sun: Handle, owner: Handle) {
    if let Some(crate::objects::ObjectType::ClassObject(object)) = document.objects.get_mut(&sun) {
        object.owner = owner;
    }
}

fn store_viewport_roundtrip(document: &mut CadDocument) {
    use crate::objects::{ObjectType, XRecordEntry, XRecordValue};
    let control = document.header.vport_control_handle;
    if control.is_null() || document.vports.iter().next().is_none() {
        return;
    }
    let mut group = Vec::new();
    let mut suns = Vec::new();
    for vport in document.vports.iter() {
        let prefix = viewport_roundtrip_prefix(vport);
        let mut push = |name: &str, value: XRecordEntry| {
            group.push(XRecordEntry::string(102, format!("{prefix}{name}")));
            group.push(value);
        };
        let style = vport.visual_style_handle;
        if !style.is_null()
            && matches!(
                document.objects.get(&style),
                Some(ObjectType::VisualStyle(_))
            )
        {
            push("VISUALSTYLE", XRecordEntry::handle(340, style));
        }
        push(
            "GRIDDISPLAY",
            XRecordEntry::int16(70, vport.grid_flags.to_bits()),
        );
        push("GRIDMAJOR", XRecordEntry::int16(70, vport.grid_major));
        push(
            "DEFAULTLIGHTING",
            XRecordEntry::new(280, XRecordValue::Byte(u8::from(vport.use_default_lights))),
        );
        push(
            "DEFAULTLIGHTINGTYPE",
            XRecordEntry::int16(70, vport.default_lighting_type),
        );
        push("BRIGHTNESS", XRecordEntry::double(141, vport.brightness));
        push("CONTRAST", XRecordEntry::double(142, vport.contrast));
        if is_sun(document, vport.sun_handle) {
            push("SUNID", XRecordEntry::handle(360, vport.sun_handle));
            suns.push(vport.sun_handle);
        }
    }
    let record = document.ensure_xrecord(control, ROUNDTRIP_RECORD);
    let mut entries: Vec<XRecordEntry> = match document.objects.get(&record) {
        Some(ObjectType::XRecord(xrecord)) => xrecord.entries.clone(),
        _ => return,
    };
    // Replace earlier `VTR_` groups, keep anything else.
    let mut kept = Vec::with_capacity(entries.len() + group.len());
    let mut iter = std::mem::take(&mut entries).into_iter();
    while let Some(entry) = iter.next() {
        if entry.code == 102 && entry.value.as_string().is_some_and(is_viewport_key) {
            iter.next();
            continue;
        }
        kept.push(entry);
    }
    kept.extend(group);
    set_roundtrip_entries(document, record, kept);
    for sun in suns {
        set_sun_owner(document, sun, record);
    }
}

fn restore_viewport_roundtrip(document: &mut CadDocument) {
    use crate::objects::{ObjectType, XRecordValue};
    let Some(record) = viewport_roundtrip_record(document) else {
        return;
    };
    let entries = match document.objects.get(&record) {
        Some(ObjectType::XRecord(xrecord)) => xrecord.entries.clone(),
        _ => return,
    };
    let number = |value: &XRecordValue| match value {
        XRecordValue::Bool(flag) => Some(i32::from(*flag)),
        other => other.as_i32(),
    };
    let mut suns = Vec::new();
    let styles: Vec<Handle> = entries
        .iter()
        .filter_map(|entry| entry.value.as_handle())
        .filter(|handle| {
            matches!(
                document.objects.get(handle),
                Some(ObjectType::VisualStyle(_))
            )
        })
        .collect();
    let sun_handles: Vec<Handle> = entries
        .iter()
        .filter_map(|entry| entry.value.as_handle())
        .filter(|handle| is_sun(document, *handle))
        .collect();
    for vport in document.vports.iter_mut() {
        let prefix = viewport_roundtrip_prefix(vport);
        for pair in entries.windows(2) {
            if pair[0].code != 102 {
                continue;
            }
            let Some(name) = pair[0]
                .value
                .as_string()
                .and_then(|key| key.strip_prefix(prefix.as_str()))
            else {
                continue;
            };
            let value = &pair[1].value;
            match name {
                "VISUALSTYLE" => {
                    if let Some(style) = value.as_handle().filter(|style| styles.contains(style)) {
                        vport.visual_style_handle = style;
                    }
                }
                "GRIDDISPLAY" => {
                    if let Some(bits) = number(value) {
                        vport.grid_flags = crate::entities::GridFlags::from_bits(bits as i16);
                    }
                }
                "GRIDMAJOR" => {
                    if let Some(major) = number(value) {
                        vport.grid_major = major as i16;
                    }
                }
                "DEFAULTLIGHTING" => {
                    if let Some(flag) = number(value) {
                        vport.use_default_lights = flag != 0;
                    }
                }
                "DEFAULTLIGHTINGTYPE" => {
                    if let Some(kind) = number(value) {
                        vport.default_lighting_type = kind as i16;
                    }
                }
                "BRIGHTNESS" => {
                    if let Some(brightness) = value.as_double() {
                        vport.brightness = brightness;
                    }
                }
                "CONTRAST" => {
                    if let Some(contrast) = value.as_double() {
                        vport.contrast = contrast;
                    }
                }
                "SUNID" => {
                    if let Some(sun) = value.as_handle().filter(|sun| sun_handles.contains(sun)) {
                        vport.sun_handle = sun;
                        suns.push((sun, vport.handle));
                    }
                }
                _ => {}
            }
        }
    }
    for (sun, vport) in suns {
        set_sun_owner(document, sun, vport);
    }
    // The R2007+ fields hold the values now; other groups stay.
    let mut kept = Vec::with_capacity(entries.len());
    let mut iter = entries.into_iter();
    while let Some(entry) = iter.next() {
        if entry.code == 102 && entry.value.as_string().is_some_and(is_viewport_key) {
            iter.next();
            continue;
        }
        kept.push(entry);
    }
    let control = document.header.vport_control_handle;
    if kept.is_empty() {
        // The reference application keeps the (now empty) dictionary.
        remove_roundtrip_record(document, control, record, false);
    } else {
        set_roundtrip_entries(document, record, kept);
    }
}

fn store_material_roundtrip(document: &mut CadDocument) {
    use crate::objects::{ObjectType, XRecordEntry, XRecordValue};
    if document.classes.get_by_name("MATERIAL").is_none() {
        return;
    }
    let mut materials: Vec<(Handle, Vec<XRecordEntry>)> = document
        .objects
        .iter()
        .filter_map(|(handle, object)| match object {
            ObjectType::Material(material) => Some((
                *handle,
                vec![
                    XRecordEntry::string(102, "MATERIAL"),
                    XRecordEntry::double(148, material.translucence),
                    XRecordEntry::double(149, material.self_illumination),
                    XRecordEntry::double(149, material.reflectivity),
                    XRecordEntry::int32(93, material.illumination_model),
                    XRecordEntry::int32(94, material.channel_flags),
                    XRecordEntry::new(282, XRecordValue::Byte(material.mode as u8)),
                    XRecordEntry::int16(72, i16::from(material.diffuse_map.source)),
                    XRecordEntry::int16(77, i16::from(material.specular_map.source)),
                    XRecordEntry::int16(171, i16::from(material.reflection_map.source)),
                    XRecordEntry::int16(175, i16::from(material.opacity_map.source)),
                    XRecordEntry::int16(179, i16::from(material.bump_map.source)),
                    XRecordEntry::int16(273, i16::from(material.refraction_map.source)),
                ],
            )),
            _ => None,
        })
        .collect();
    // Records are created in handle order so the output is deterministic.
    materials.sort_by_key(|(handle, _)| handle.value());
    for (material, group) in materials {
        let record = document.ensure_xrecord(material, ROUNDTRIP_RECORD);
        let dictionary = document.extension_dictionary_handle(material);
        if let Some(ObjectType::Material(value)) = document.objects.get_mut(&material) {
            if value.xdictionary_handle.is_none() {
                value.xdictionary_handle = dictionary;
            }
        }
        let mut entries = match document.objects.get(&record) {
            Some(ObjectType::XRecord(xrecord)) => xrecord.entries.clone(),
            _ => continue,
        };
        if let Some(range) = material_group(&entries) {
            entries.drain(range);
        }
        entries.extend(group);
        set_roundtrip_entries(document, record, entries);
    }
}

fn restore_material_roundtrip(document: &mut CadDocument) {
    use crate::objects::ObjectType;
    for (material, record) in material_roundtrip_records(document) {
        let mut entries = match document.objects.get(&record) {
            Some(ObjectType::XRecord(xrecord)) => xrecord.entries.clone(),
            _ => continue,
        };
        let Some(range) = material_group(&entries) else {
            continue;
        };
        let group: Vec<_> = entries.drain(range).skip(1).collect();
        if let Some(ObjectType::Material(value)) = document.objects.get_mut(&material) {
            let mut self_illumination_read = false;
            for entry in &group {
                let number = entry.value.as_double();
                let integer = entry.value.as_i32();
                match entry.code {
                    148 => value.translucence = number.unwrap_or(value.translucence),
                    149 if !self_illumination_read => {
                        value.self_illumination = number.unwrap_or(value.self_illumination);
                        self_illumination_read = true;
                    }
                    149 => value.reflectivity = number.unwrap_or(value.reflectivity),
                    93 => value.illumination_model = integer.unwrap_or(value.illumination_model),
                    94 => value.channel_flags = integer.unwrap_or(value.channel_flags),
                    282 => value.mode = integer.unwrap_or(value.mode),
                    code => {
                        let map = match code {
                            72 => &mut value.diffuse_map,
                            77 => &mut value.specular_map,
                            171 => &mut value.reflection_map,
                            175 => &mut value.opacity_map,
                            179 => &mut value.bump_map,
                            273 => &mut value.refraction_map,
                            _ => continue,
                        };
                        if let Some(source) = integer.and_then(|source| u8::try_from(source).ok()) {
                            map.source = source;
                        }
                    }
                }
            }
        }
        if entries.is_empty() {
            remove_roundtrip_record(document, material, record, true);
        } else {
            set_roundtrip_entries(document, record, entries);
        }
    }
}

/// AWE (T738): the shaded-plot settings of layouts across a 2000 save.
///
/// R2004 gave a layout its shaded-plot mode, quality level and DPI (DXF 76,
/// 77, 78). When the reference CAD application saves a drawing as 2000 it
/// keeps them in the `ACAD_XREC_ROUNDTRIP` XRecord of the layout, as the
/// groups `SHADEPLOT`, `SHADEPLOTRESLEVEL` and `SHADEPLOTCUSTOMDPI`, each with
/// one 70 value (`sun-material-ac1015.dwg`).
///
/// [`restore_layout_shade_plot`] puts them on the layouts when a 2000 file is
/// read; the layouts are the truth from then on. A 2000 save writes the groups
/// from the layouts (left out when absent and at their defaults), a newer save
/// drops them.
fn prepare_layout_shade_plot(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::objects::{ObjectType, XRecordEntry};
    if document.version < DxfVersion::AC1015 {
        return;
    }
    let to_2000 = document.version < DxfVersion::AC1018;
    let source: &CadDocument = &**document;
    // Layout, the entries its record gets.
    let mut changes: Vec<(Handle, Vec<XRecordEntry>)> = Vec::new();
    for (handle, object) in &source.objects {
        let ObjectType::Layout(layout) = object else {
            continue;
        };
        let old = roundtrip_record_of(source, *handle)
            .and_then(|record| match source.objects.get(&record) {
                Some(ObjectType::XRecord(xrecord)) => Some(xrecord.entries.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let mut entries = old.clone();
        let values = [
            layout.shade_plot_mode,
            layout.shade_plot_resolution,
            layout.shade_plot_dpi,
        ];
        // Nothing to record: a layout read from a 2000 file without the groups
        // (zeros), one with the application's defaults, and one that
        // `Layout::new` made and nobody set. A record per untouched layout
        // would add objects to every 2000 save of a drawing made here.
        let is_default = matches!(values, [0, 0, 0] | [0, 2, 300] | [0, 0, 300]);
        for (key, value) in SHADE_PLOT_KEYS.into_iter().zip(values) {
            match roundtrip_group(&entries, key) {
                // In place: an unchanged layout keeps the record it has.
                Some(range) if to_2000 => {
                    if let Some(entry) = entries[range].iter_mut().find(|e| e.code == 70) {
                        if entry.value.as_i32() != Some(i32::from(value)) {
                            *entry = XRecordEntry::int16(70, value);
                        }
                    }
                }
                Some(range) => {
                    entries.drain(range);
                }
                None if to_2000 && !is_default => {
                    entries.push(XRecordEntry::string(102, key));
                    entries.push(XRecordEntry::int16(70, value));
                }
                None => {}
            }
        }
        if entries != old {
            changes.push((*handle, entries));
        }
    }
    if changes.is_empty() {
        return;
    }
    // Records are created in handle order so the output is deterministic.
    changes.sort_by_key(|(handle, _)| handle.value());
    let document = document.to_mut();
    document.synchronize_handle_allocator();
    for (layout, entries) in changes {
        let record = document.ensure_xrecord(layout, ROUNDTRIP_RECORD);
        if entries.is_empty() {
            remove_roundtrip_record(document, layout, record, false);
        } else {
            set_roundtrip_entries(document, record, entries);
        }
    }
}

const SHADE_PLOT_KEYS: [&str; 3] = ["SHADEPLOT", "SHADEPLOTRESLEVEL", "SHADEPLOTCUSTOMDPI"];

/// AWE (T738): read half of [`prepare_layout_shade_plot`], for files older
/// than R2004.
pub(crate) fn restore_layout_shade_plot(document: &mut CadDocument) {
    use crate::objects::ObjectType;
    if document.version >= DxfVersion::AC1018 {
        return;
    }
    let mut found: Vec<(Handle, [Option<i16>; 3])> = Vec::new();
    for (handle, object) in &document.objects {
        if !matches!(object, ObjectType::Layout(_)) {
            continue;
        }
        let Some(ObjectType::XRecord(xrecord)) =
            roundtrip_record_of(document, *handle).and_then(|record| document.objects.get(&record))
        else {
            continue;
        };
        let values = SHADE_PLOT_KEYS.map(|key| {
            let range = roundtrip_group(&xrecord.entries, key)?;
            xrecord.entries[range]
                .iter()
                .find(|entry| entry.code == 70)
                .and_then(|entry| entry.value.as_i32())
                .and_then(|value| i16::try_from(value).ok())
        });
        found.push((*handle, values));
    }
    for (handle, [mode, resolution, dpi]) in found {
        if let Some(ObjectType::Layout(layout)) = document.objects.get_mut(&handle) {
            layout.shade_plot_mode = mode.unwrap_or(layout.shade_plot_mode);
            layout.shade_plot_resolution = resolution.unwrap_or(layout.shade_plot_resolution);
            layout.shade_plot_dpi = dpi.unwrap_or(layout.shade_plot_dpi);
        }
    }
}

/// AWE (T632, T742): LWPOLYLINE vertex identifiers across pre-R2010 saves.
///
/// R2010 gave LWPOLYLINE vertices an identifier (DXF 91) that geometric
/// constraints and associative dimensions refer to. When the reference CAD
/// application saves such a polyline as 2004 it keeps the ids in the
/// `VERTEXIDENTIFIER` group of an `ACAD_XREC_ROUNDTRIP` XRecord under the
/// polyline's extension dictionary: binary data (310) of little-endian int32
/// values, the first being the vertex count plus one, then one id per vertex
/// (0 for a vertex without one). Its own R2010+ save of that file puts the ids
/// back on the vertices and drops the record, and the extension dictionary
/// with it when nothing else is left (observed on a WORK drawing, w0085: 11
/// polylines, ids matching the record one for one; the 2004 record also in
/// `cons5-ac1018.dwg`).
///
/// The readers put the ids on the vertices ([`restore_vertex_identifiers`]);
/// the vertices are the truth from then on. Every save works on the copy it
/// writes:
///
/// - R2010+: the record goes, the ids are written with the vertices;
/// - older: the record is written from the vertices. Without it the
///   application loses every attribute of a dynamic block whose constraints
///   name those vertices (T743: `AWE-C2-SLOT`, `AWE-C2-QUAT`).
///
/// Other groups of the record stay. A record that does not match a polyline
/// without ids is not understood and is kept as it is.
pub(crate) fn prepare_vertex_identifier_roundtrip(
    document: &mut std::borrow::Cow<'_, CadDocument>,
    target: DxfVersion,
) {
    if target >= DxfVersion::AC1024 {
        lift_vertex_identifiers(document);
    } else if target >= DxfVersion::AC1015 {
        store_vertex_identifiers(document);
    }
}

/// Polylines whose round-trip XRecord has a `VERTEXIDENTIFIER` group, with
/// that record, in handle order.
fn vertex_identifier_records(document: &CadDocument) -> Vec<(Handle, Handle)> {
    use crate::entities::EntityType;
    use crate::objects::ObjectType;
    let mut found: Vec<(Handle, Handle)> = document
        .objects
        .iter()
        .filter_map(|(handle, object)| {
            let ObjectType::XRecord(xrecord) = object else {
                return None;
            };
            roundtrip_group(&xrecord.entries, VERTEX_IDENTIFIER_KEY)?;
            let Some(ObjectType::Dictionary(dictionary)) = document.objects.get(&xrecord.owner)
            else {
                return None;
            };
            if dictionary.get(ROUNDTRIP_RECORD) != Some(*handle) {
                return None;
            }
            matches!(
                document.get_entity(dictionary.owner),
                Some(EntityType::LwPolyline(_))
            )
            .then_some((dictionary.owner, *handle))
        })
        .collect();
    found.sort_by_key(|(owner, _)| owner.value());
    found
}

/// The ids `record` holds for a polyline of `vertex_count` vertices.
fn recorded_vertex_identifiers(
    document: &CadDocument,
    record: Handle,
    vertex_count: usize,
) -> Option<Vec<i32>> {
    let Some(crate::objects::ObjectType::XRecord(xrecord)) = document.objects.get(&record) else {
        return None;
    };
    let range = roundtrip_group(&xrecord.entries, VERTEX_IDENTIFIER_KEY)?;
    decode_vertex_identifiers(&xrecord.entries[range], vertex_count)
}

/// AWE (T742): read half: put recorded ids on the vertices of polylines that
/// have none. The record stays in the document, so a save in the same version
/// writes the file's own record again.
pub(crate) fn restore_vertex_identifiers(document: &mut CadDocument) {
    use crate::entities::EntityType;
    let mut ids: std::collections::HashMap<Handle, Vec<i32>> = std::collections::HashMap::new();
    for (owner, record) in vertex_identifier_records(document) {
        let Some(EntityType::LwPolyline(polyline)) = document.get_entity(owner) else {
            continue;
        };
        if polyline.vertices.iter().any(|vertex| vertex.vertex_id != 0) {
            continue;
        }
        if let Some(found) = recorded_vertex_identifiers(document, record, polyline.vertices.len())
        {
            ids.insert(owner, found);
        }
    }
    if ids.is_empty() {
        return;
    }
    // Before R2010 the entity's own bytes hold no ids, so they stay valid.
    let bytes_hold_ids = document.version >= DxfVersion::AC1024;
    for entity in document.entities_mut_keep_raw() {
        let EntityType::LwPolyline(polyline) = entity else {
            continue;
        };
        let Some(found) = ids.get(&polyline.common.handle) else {
            continue;
        };
        for (vertex, id) in polyline.vertices.iter_mut().zip(found) {
            vertex.vertex_id = *id;
        }
        if bytes_hold_ids {
            polyline.common.raw_record = None;
        }
    }
}

/// R2010+ half: ids on the vertices, no `VERTEXIDENTIFIER` group.
fn lift_vertex_identifiers(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::entities::EntityType;
    use crate::objects::ObjectType;
    // `None`: the vertices already hold their ids.
    let mut found: Vec<(Handle, Handle, Option<Vec<i32>>)> = Vec::new();
    {
        let source: &CadDocument = &**document;
        for (owner, record) in vertex_identifier_records(source) {
            let Some(EntityType::LwPolyline(polyline)) = source.get_entity(owner) else {
                continue;
            };
            if polyline.vertices.iter().any(|vertex| vertex.vertex_id != 0) {
                found.push((owner, record, None));
            } else if let Some(ids) =
                recorded_vertex_identifiers(source, record, polyline.vertices.len())
            {
                found.push((owner, record, Some(ids)));
            }
        }
    }
    if found.is_empty() {
        return;
    }
    let document = document.to_mut();
    for (owner, record, ids) in found {
        if let Some(ids) = ids {
            if let Some(EntityType::LwPolyline(polyline)) = document.get_entity_mut(owner) {
                for (vertex, id) in polyline.vertices.iter_mut().zip(&ids) {
                    vertex.vertex_id = *id;
                }
            }
        }
        let mut entries = match document.objects.get(&record) {
            Some(ObjectType::XRecord(xrecord)) => xrecord.entries.clone(),
            _ => continue,
        };
        if let Some(range) = roundtrip_group(&entries, VERTEX_IDENTIFIER_KEY) {
            entries.drain(range);
        }
        if !entries.is_empty() {
            set_roundtrip_entries(document, record, entries);
            continue;
        }
        let dictionary = document.extension_dictionary_handle(owner);
        remove_roundtrip_record(document, owner, record, true);
        if let Some(dictionary) = dictionary {
            if !document.objects.contains_key(&dictionary) {
                if let Some(entity) = document.get_entity_mut(owner) {
                    entity.common_mut().xdictionary_handle = None;
                }
            }
        }
    }
}

/// AWE (T742): pre-R2010 half: the record holds the ids of the vertices.
fn store_vertex_identifiers(document: &mut std::borrow::Cow<'_, CadDocument>) {
    use crate::entities::EntityType;
    use crate::objects::{DictionaryCloningFlags, ObjectType};
    let mut stale: Vec<(Handle, Vec<i32>)> = Vec::new();
    {
        let source: &CadDocument = &**document;
        let mut records: Option<std::collections::HashMap<Handle, Handle>> = None;
        for entity in source.entities() {
            let EntityType::LwPolyline(polyline) = entity else {
                continue;
            };
            if polyline.vertices.iter().all(|vertex| vertex.vertex_id == 0) {
                continue;
            }
            let owner = polyline.common.handle;
            let ids: Vec<i32> = polyline.vertices.iter().map(|v| v.vertex_id).collect();
            let recorded = records
                .get_or_insert_with(|| vertex_identifier_records(source).into_iter().collect())
                .get(&owner)
                .and_then(|record| recorded_vertex_identifiers(source, *record, ids.len()));
            // An up-to-date record is written as it was read.
            if recorded.as_ref() != Some(&ids) {
                stale.push((owner, ids));
            }
        }
    }
    if stale.is_empty() {
        return;
    }
    let document = document.to_mut();
    for (owner, ids) in stale {
        let record = document.ensure_xrecord(owner, ROUNDTRIP_RECORD);
        let mut entries = match document.objects.get_mut(&record) {
            Some(ObjectType::XRecord(xrecord)) => {
                if xrecord.entries.is_empty() {
                    // As in the reference application's own files.
                    xrecord.cloning_flags = DictionaryCloningFlags::KeepExisting;
                }
                xrecord.entries.clone()
            }
            _ => continue,
        };
        let range = roundtrip_group(&entries, VERTEX_IDENTIFIER_KEY)
            .unwrap_or(entries.len()..entries.len());
        entries.splice(range, encode_vertex_identifiers(&ids));
        set_roundtrip_entries(document, record, entries);
    }
}

/// The `VERTEXIDENTIFIER` group for `ids`, key included. A binary value holds
/// at most 127 bytes (254 hexadecimal digits in DXF); a longer list continues
/// in the next value.
fn encode_vertex_identifiers(ids: &[i32]) -> Vec<crate::objects::XRecordEntry> {
    use crate::objects::{XRecordEntry, XRecordValue};
    let mut bytes = Vec::with_capacity((ids.len() + 1) * 4);
    bytes.extend_from_slice(&(ids.len() as i32 + 1).to_le_bytes());
    for id in ids {
        bytes.extend_from_slice(&id.to_le_bytes());
    }
    let mut group = vec![XRecordEntry::string(102, VERTEX_IDENTIFIER_KEY)];
    group.extend(
        bytes
            .chunks(127)
            .map(|chunk| XRecordEntry::new(310, XRecordValue::Chunk(chunk.to_vec()))),
    );
    group
}

const VERTEX_IDENTIFIER_KEY: &str = "VERTEXIDENTIFIER";

/// The entries of the round-trip group `key`: from its 102 key to the next one.
fn roundtrip_group(
    entries: &[crate::objects::XRecordEntry],
    key: &str,
) -> Option<std::ops::Range<usize>> {
    let start = entries
        .iter()
        .position(|entry| entry.code == 102 && entry.value.as_string() == Some(key))?;
    let end = entries[start + 1..]
        .iter()
        .position(|entry| entry.code == 102)
        .map_or(entries.len(), |offset| start + 1 + offset);
    Some(start..end)
}

/// The vertex ids of a `VERTEXIDENTIFIER` group (key included) for a polyline
/// of `vertex_count` vertices; `None` unless the group is binary chunks
/// holding exactly the count plus one followed by one id per vertex.
fn decode_vertex_identifiers(
    group: &[crate::objects::XRecordEntry],
    vertex_count: usize,
) -> Option<Vec<i32>> {
    use crate::objects::XRecordValue;
    if vertex_count == 0 || group.len() < 2 {
        return None;
    }
    let mut bytes = Vec::new();
    for entry in &group[1..] {
        match &entry.value {
            XRecordValue::Chunk(chunk) => bytes.extend_from_slice(chunk),
            _ => return None,
        }
    }
    if bytes.len() != (vertex_count + 1) * 4 {
        return None;
    }
    let values: Vec<i32> = bytes
        .chunks_exact(4)
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    (usize::try_from(values[0]).ok() == Some(vertex_count + 1)).then(|| values[1..].to_vec())
}

/// The DXF class name an entity is declared under in the CLASSES section.
fn entity_class_name(entity: &crate::entities::EntityType) -> &str {
    match entity {
        crate::entities::EntityType::Surface(surface) => surface.kind.dxf_name(),
        crate::entities::EntityType::Extended(entity) => entity.class_name(),
        crate::entities::EntityType::Underlay(entity) => entity.entity_name(),
        crate::entities::EntityType::Hatch(hatch) if hatch.is_mpolygon => "MPOLYGON",
        crate::entities::EntityType::Insert(insert) if insert.view_rep_handle.is_some() => {
            "ACDBVIEWREPBLOCKREFERENCE"
        }
        _ => entity.as_entity().entity_type(),
    }
}

/// Walk `document.objects` in handle order.
///
/// `objects` is a `HashMap`, so it iterates in an order seeded per instance:
/// reading the same file twice and writing both gives two different orders.
/// The callers below turn that walk into on-disk structure - the class table
/// is positional (`500 + index`, see `DxfClassCollection::add_or_update`) and
/// names the type code of every class-registered record - so a random walk
/// would hand out a different type code on every write. Lowest handle first
/// makes the result the same file after file.
fn objects_in_handle_order(document: &CadDocument) -> Vec<(Handle, &crate::objects::ObjectType)> {
    let mut objects: Vec<_> = document
        .objects
        .iter()
        .map(|(handle, obj)| (*handle, obj))
        .collect();
    objects.sort_by_key(|(handle, _)| handle.value());
    objects
}

/// Shrink the class table to the pre-R2013 profile, keeping every class a
/// record of the document is written under.
///
/// Classes are positional: the writer numbers them 500 + index, and each
/// class-registered record takes its type code from that number. A class the
/// profile would drop while an entity or object still uses it leaves the
/// record without a valid type code, so it is kept, after the profile.
fn prepare_legacy_classes(document: &mut CadDocument) {
    let entity_classes = document.entities().map(entity_class_name);
    let object_classes = objects_in_handle_order(document)
        .into_iter()
        .flat_map(|(_, object)| {
            crate::io::dwg::dwg_stream_writers::object_writer::objects::object_class_names(object)
        });
    // FIELD / FIELDLIST records exist from R2004 on and are written from the
    // document's field table, not from `objects`.
    let field_classes: &[&str] = if document.version >= DxfVersion::AC1018 {
        &["FIELD", "FIELDLIST"]
    } else {
        &[]
    };
    let field_classes = field_classes
        .iter()
        .map(|name| std::borrow::Cow::Owned(name.to_string()));
    // AWE (T293): an array action body names its parameter class
    // (`AcDbAssocArrayPathParameters`…) inside its record instead of being an
    // object of that class. The reference application keeps that class entry
    // when it saves an R2013+ drawing as 2004; keep it too.
    let embedded_classes: Vec<String> = objects_in_handle_order(document)
        .into_iter()
        .filter_map(|(_, object)| match object {
            crate::objects::ObjectType::Associative(value) => match &value.data {
                crate::objects::AssociativeData::ArrayActionBody(body) => {
                    Some(body.parameter_block.as_str())
                }
                crate::objects::AssociativeData::ArrayModifyActionBody(body) => {
                    Some(body.body.parameter_block.as_str())
                }
                _ => None,
            },
            _ => None,
        })
        .filter(|name| !name.is_empty())
        .filter_map(|name| {
            document
                .classes
                .iter()
                .find(|class| class.cpp_class_name.eq_ignore_ascii_case(name))
                .map(|class| class.dxf_name.clone())
        })
        .collect();
    let embedded_classes = embedded_classes.into_iter().map(std::borrow::Cow::Owned);
    // AWE (T293): a proxy object whose subclass text names no class in the
    // table (an R2018 source writes e.g. `cn:AcDbRapidRTRenderSettings`) is
    // tied to its class by number only. Keep that class, found by the number
    // in the source table, and renumber the proxy below; otherwise the
    // legacy table dropped the class and the proxy named another class or none
    // (corpus G0 `c010`).
    let proxy_classes: Vec<(crate::types::Handle, String)> = objects_in_handle_order(document)
        .into_iter()
        .filter_map(|(handle, object)| match object {
            crate::objects::ObjectType::ProxyObject(proxy)
                if document.classes.get_by_name(&proxy.dxf_subclass).is_none() =>
            {
                document
                    .classes
                    .iter()
                    .find(|class| i32::from(class.class_number) == proxy.class_id)
                    .map(|class| (handle, class.dxf_name.clone()))
            }
            _ => None,
        })
        .collect();
    let proxy_class_names: Vec<String> =
        proxy_classes.iter().map(|(_, name)| name.clone()).collect();
    let proxy_class_names = proxy_class_names.into_iter().map(std::borrow::Cow::Owned);
    let mut seen = std::collections::HashSet::new();
    let required: Vec<_> = entity_classes
        .map(std::borrow::Cow::Borrowed)
        .chain(object_classes)
        .chain(field_classes)
        .chain(embedded_classes)
        .chain(proxy_class_names)
        .filter_map(|name| document.classes.get_by_name(&name).cloned())
        .filter(|class| seen.insert(class.dxf_name.to_ascii_uppercase()))
        .collect();

    document.classes.retain_legacy_dwg_classes();
    for mut class in required {
        if !document.classes.contains(&class.dxf_name) {
            class.class_number = 0;
            document.classes.add_or_update(class);
        }
    }
    // AWE (T293): the proxies above take their class's number in the new table.
    for (handle, name) in proxy_classes {
        let Some(number) = document.classes.get_by_name(&name).map(|c| c.class_number) else {
            continue;
        };
        if let Some(crate::objects::ObjectType::ProxyObject(proxy)) =
            document.objects.get_mut(&handle)
        {
            proxy.class_id = i32::from(number);
        }
    }
}

/// Class names of objects whose class the table lacks.
fn missing_object_class_names(document: &CadDocument) -> Vec<Vec<std::borrow::Cow<'_, str>>> {
    objects_in_handle_order(document)
        .into_iter()
        .map(|(_, object)| {
            crate::io::dwg::dwg_stream_writers::object_writer::objects::object_class_names(object)
        })
        .filter(|names| !names.iter().any(|name| document.classes.contains(name)))
        .collect()
}

/// True when an object the defaults can declare has no class in the table.
fn has_missing_object_classes(document: &CadDocument) -> bool {
    let defaults = crate::classes::default_classes();
    missing_object_class_names(document).iter().any(|names| {
        defaults.iter().any(|class| {
            names
                .iter()
                .any(|name| class.dxf_name.eq_ignore_ascii_case(name))
        })
    })
}

/// Declare the class of every object whose source file never used that
/// class. Such records take their type code from the class table; without an
/// entry they fall back to a fixed or placeholder code (500 for dynamic block
/// records), which readers resolve to another class or drop: an evaluated
/// dynamic block reference then loses its link to the definition.
fn add_missing_object_classes(document: &mut CadDocument) {
    let defaults = crate::classes::default_classes();
    let missing: Vec<_> = missing_object_class_names(document)
        .into_iter()
        .filter_map(|names| {
            defaults
                .iter()
                .find(|class| {
                    names
                        .iter()
                        .any(|name| class.dxf_name.eq_ignore_ascii_case(name))
                })
                .cloned()
        })
        .collect();
    for mut class in missing {
        class.class_number = 0;
        document.classes.add_or_update(class);
    }
}

/// Bring a document into shape for a version older than the one it came from.
///
/// R14 and older expect a VxTable record per viewport. Style dictionaries are
/// removed before the version that introduced their objects.
fn prepare_legacy_document(document: &mut CadDocument) {
    if document.version <= DxfVersion::AC1014 {
        let missing: Vec<_> = document
            .entities()
            .filter_map(|entity| match entity {
                crate::entities::EntityType::Viewport(viewport)
                    if !document
                        .vx_table
                        .iter()
                        .any(|record| record.viewport == viewport.common.handle) =>
                {
                    Some((viewport.common.handle, viewport.is_on()))
                }
                _ => None,
            })
            .collect();
        if !missing.is_empty() && document.vx_table.is_empty() {
            let mut reserved = crate::tables::VxTableRecord::new("");
            reserved.handle = document.allocate_handle();
            reserved.is_xref_reference = true;
            document.vx_table.add_allow_duplicate(reserved);
        }
        for (viewport, is_on) in missing {
            let first = document.header.current_vx_handle.is_null();
            let mut record = crate::tables::VxTableRecord::new(if first { "1" } else { "" });
            record.handle = document.allocate_handle();
            record.viewport = viewport;
            record.is_on = is_on;
            record.is_xref_reference = true;
            if first {
                document.header.current_vx_handle = record.handle;
            }
            document.vx_table.add_allow_duplicate(record);
        }
    }

    // TABLESTYLE is an R2004 object. MLEADERSTYLE is an R2007 object.
    // AWE (T738): the reference CAD application still writes both, as ordinary
    // objects of their class in the pre-R2010 record layout, when it saves a
    // newer drawing as 2000 or 2004 (`acad2k.dwg`, `sun-material-ac1015.dwg`:
    // same body in both versions). Dropping them on a 2000 save moved every
    // table to another style and left MULTILEADER entities with a style handle
    // that names no object, which that application's AUDIT cannot repair.
    // Only R13/R14 saves drop the dictionaries and the styles they hold.
    use crate::objects::ObjectType;
    // AWE (T545): a save back to the version the drawing was read from keeps
    // what that file held. CAD hosts that know table and multileader styles
    // write them into the R2000 files they save (class entries TABLESTYLE and
    // MLEADERSTYLE, dictionaries in the named-object dictionary); dropping
    // them lost every table and multileader style of 9 of 587 real R2000
    // drawings on a plain same-version save.
    let same_version = document.dwg_source_version == Some(document.version);
    let keep = document.version >= DxfVersion::AC1015 || same_version;
    let keep_mleader_style = keep && document.classes.get_by_name("MLEADERSTYLE").is_some();
    let keep_table_style = keep && document.classes.get_by_name("TABLESTYLE").is_some();
    let root_handle = document.header.named_objects_dict_handle;
    let mut obsolete = Vec::new();
    if let Some(ObjectType::Dictionary(root)) = document.objects.get_mut(&root_handle) {
        root.entries.retain(|(name, handle)| {
            let remove = (name == "ACAD_MLEADERSTYLE"
                && document.version < DxfVersion::AC1021
                && !keep_mleader_style)
                || (name == "ACAD_TABLESTYLE"
                    && document.version < DxfVersion::AC1018
                    && !keep_table_style);
            if remove {
                obsolete.push(*handle);
            }
            !remove
        });
    }

    for handle in obsolete {
        if let Some(ObjectType::Dictionary(dictionary)) = document.objects.remove(&handle) {
            for (_, child) in dictionary.entries {
                document.objects.remove(&child);
            }
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
//  Validation
// ════════════════════════════════════════════════════════════════════════════

/// Validate that the document version is supported for DWG writing.
fn validate_version(version: DxfVersion) -> Result<()> {
    match version {
        DxfVersion::Unknown => Err(DxfError::UnsupportedVersion("Unknown version".to_string())),
        _ => Ok(()),
    }
}

/// Build class records from the objects that were actually encoded.
///
/// A zero-version class with no emitted instances is an unloaded declaration,
/// not a live runtime class. Describing it as live leaves class dictionary
/// slots that a database audit has to replace with dummy entries. Fixed object
/// classes remain registered even when their records use fixed type codes.
fn reconciled_classes(
    document: &CadDocument,
    instance_counts: &std::collections::HashMap<i16, i32>,
    counts_complete: bool,
) -> Vec<crate::classes::DxfClass> {
    const FIXED_CLASSES: &[&str] = &[
        "ACDBDICTIONARYWDFLT",
        "DICTIONARYVAR",
        "LAYOUT",
        "ACDBPLACEHOLDER",
        "PLOTSETTINGS",
        "SCALE",
    ];

    document
        .classes
        .iter()
        .cloned()
        .map(|mut class| {
            if let Some(&count) = instance_counts.get(&class.class_number) {
                class.instance_count = count;
                class.was_zombie = false;
            } else if counts_complete {
                class.instance_count = 0;
                if class.dwg_version == 0
                    && class.maintenance_version == 0
                    && !FIXED_CLASSES
                        .iter()
                        .any(|name| class.dxf_name.eq_ignore_ascii_case(name))
                {
                    class.was_zombie = true;
                }
            }
            class
        })
        .collect()
}

fn acds_data<'a>(
    document: &'a CadDocument,
    version: DxfVersion,
    sab_entries: &[(Handle, Vec<u8>)],
) -> std::borrow::Cow<'a, [u8]> {
    let fingerprint = super::sab_fingerprint(
        sab_entries
            .iter()
            .map(|(handle, bytes)| (*handle, bytes.as_slice())),
    );
    if document.dwg_source_version == Some(version) && fingerprint == document.raw_acds_fingerprint
    {
        if let Some(raw) = document.raw_acds_data.as_deref() {
            return std::borrow::Cow::Borrowed(raw.as_slice());
        }
    }
    std::borrow::Cow::Owned(build_acds_prototype(sab_entries))
}

/// Whether the version uses the AC21 (R2007) file format.
///
/// AC1021 uses RS-encoded pages, LZ77 AC21 compression, and CRC-64
/// checksums — distinct from both the AC18 and AC15 formats.
fn uses_ac21_format(version: DxfVersion) -> bool {
    version == DxfVersion::AC1021
}

/// Whether the version uses the AC18 page-based file format.
fn uses_paged_format(version: DxfVersion) -> bool {
    version >= DxfVersion::AC1018
}

/// Prepare the header for writing by synchronizing all handle references
/// from the actual document objects and correcting the handle seed.
///
/// This is critical because after a DWG read-roundtrip, header handle
/// references may be NULL (the header reader for R2007+ doesn't correctly
/// read handles from the three-stream merged format). Without syncing,
/// the header would write NULL handles for table controls and the root
/// dictionary, causing IntelliCAD (and other CAD apps) to report
/// "null object id" for every object.
///
/// A document without EXTMIN/EXTMAX (the 1e20 defaults) gets the computed
/// model-space extents, so that "Zoom Extents" works when the file is first
/// opened; extents the document holds are kept.
fn prepare_header(
    document: &CadDocument,
    handle_map: &[(u64, u32)],
    extents: &Option<crate::types::BoundingBox3D>,
) -> HeaderVariables {
    let mut h = document.header.clone();
    let emitted = |handle: Handle| {
        !handle.is_null() && handle_map.iter().any(|(value, _)| *value == handle.value())
    };

    // ── Sync table control handles from actual table objects ──
    // The tables always have valid handles from initialize_defaults(),
    // but the header might have NULL handles after a DWG read.
    h.block_control_handle = document.block_records.handle();
    h.layer_control_handle = document.layers.handle();
    h.style_control_handle = document.text_styles.handle();
    h.linetype_control_handle = document.line_types.handle();
    h.view_control_handle = document.views.handle();
    h.ucs_control_handle = document.ucss.handle();
    h.vport_control_handle = document.vports.handle();
    h.appid_control_handle = document.app_ids.handle();
    h.dimstyle_control_handle = document.dim_styles.handle();

    // ── Sync root dictionary handle ──
    // Find the root dictionary by scanning document.objects for a
    // Dictionary with owner == NULL. Prefer non-0x0C handles (file's
    // root dict) over the initialize_defaults() one.
    if h.named_objects_dict_handle.is_null() {
        h.named_objects_dict_handle = find_root_dict_handle(&document.objects);
    }
    // Verify the root dict handle actually exists in objects
    if !h.named_objects_dict_handle.is_null()
        && !document.objects.contains_key(&h.named_objects_dict_handle)
    {
        // Handle points to nonexistent object — try to find the real root dict
        h.named_objects_dict_handle = find_root_dict_handle(&document.objects);
    }

    // ── Sync child dictionary handles from root dict entries ──
    // Always overwrite — reader may produce garbage handles.
    // If root dict doesn't have an entry, set handle to NULL.
    let root_dict_entries = match document.objects.get(&h.named_objects_dict_handle) {
        Some(crate::objects::ObjectType::Dictionary(root_dict)) => Some(root_dict),
        _ => None,
    };
    h.acad_group_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_GROUP"))
        .unwrap_or(Handle::NULL);
    h.acad_mlinestyle_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_MLINESTYLE"))
        .unwrap_or(Handle::NULL);
    h.acad_layout_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_LAYOUT"))
        .unwrap_or(Handle::NULL);
    h.acad_plotsettings_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_PLOTSETTINGS"))
        .unwrap_or(Handle::NULL);
    h.acad_plotstylename_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_PLOTSTYLENAME"))
        .unwrap_or(Handle::NULL);
    h.acad_material_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_MATERIAL"))
        .unwrap_or(Handle::NULL);
    h.acad_color_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_COLOR"))
        .unwrap_or(Handle::NULL);
    h.acad_visualstyle_dict_handle = root_dict_entries
        .and_then(|d| d.get("ACAD_VISUALSTYLE"))
        .unwrap_or(Handle::NULL);

    // ── Sync linetype handles by name ──
    if let Some(lt) = document.line_types.get("ByLayer") {
        h.bylayer_linetype_handle = lt.handle;
    }
    if let Some(lt) = document.line_types.get("ByBlock") {
        h.byblock_linetype_handle = lt.handle;
    }
    if let Some(lt) = document.line_types.get("Continuous") {
        h.continuous_linetype_handle = lt.handle;
    }

    // ── Sync model/paper space block handles ──
    if let Some(br) = document.block_records.get("*Model_Space") {
        h.model_space_block_handle = br.handle;
    }
    h.paper_space_block_handle =
        super::dwg_stream_writers::object_writer::paper_space_block_handle(document);

    // ── Sync current style handles (validate against actual objects) ──
    // CLAYER: must point to an actual layer; fall back to "0" if invalid
    {
        let clayer_valid = !h.current_layer_handle.is_null()
            && document
                .layers
                .iter()
                .any(|l| l.handle == h.current_layer_handle);
        if !clayer_valid {
            if let Some(layer) = document.layers.get("0") {
                h.current_layer_handle = layer.handle;
            }
        }
    }

    // ── Current text and dimension styles by name ──
    // A DXF names them ($TEXTSTYLE, $DIMSTYLE); the handles read with it need not be those styles' handles
    // in this document, and the DWG stores only handles, so AutoCAD opened the drawing with Standard current.
    // Ported from CADCraft's DWG bridge (storytold/cadcraft #1051, #1650; MIT OR Apache-2.0).
    if let Some(s) = document
        .text_styles
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(&h.current_text_style_name))
    {
        let is_default_name = h.current_text_style_name.eq_ignore_ascii_case("Standard");
        let handle_is_valid_custom = !h.current_text_style_handle.is_null()
            && document.text_styles.iter().any(|t| {
                t.handle == h.current_text_style_handle && !t.name.eq_ignore_ascii_case("Standard")
            });
        if !is_default_name || !handle_is_valid_custom {
            h.current_text_style_handle = s.handle;
        }
    }
    if let Some(s) = document
        .dim_styles
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(&h.current_dimstyle_name))
    {
        let is_default_name = h.current_dimstyle_name.eq_ignore_ascii_case("Standard");
        let handle_is_valid_custom = !h.current_dimstyle_handle.is_null()
            && document.dim_styles.iter().any(|d| {
                d.handle == h.current_dimstyle_handle && !d.name.eq_ignore_ascii_case("Standard")
            });
        if !is_default_name || !handle_is_valid_custom {
            h.current_dimstyle_handle = s.handle;
        }
    }

    // The header reader can produce garbage (multi-byte) handle values
    // when the bit stream is misaligned.  Unconditionally sync every
    // "current style" handle so that garbage values are overwritten
    // with valid handles from the document model.
    {
        let text_valid = !h.current_text_style_handle.is_null()
            && document
                .text_styles
                .iter()
                .any(|s| s.handle == h.current_text_style_handle);
        if !text_valid {
            h.current_text_style_handle = document
                .text_styles
                .get("Standard")
                .map(|s| s.handle)
                .unwrap_or(Handle::NULL);
        }
    }
    {
        let ds_valid = !h.current_dimstyle_handle.is_null()
            && document
                .dim_styles
                .iter()
                .any(|ds| ds.handle == h.current_dimstyle_handle);
        if !ds_valid {
            h.current_dimstyle_handle = document
                .dim_styles
                .get("Standard")
                .map(|ds| ds.handle)
                .unwrap_or(Handle::NULL);
        }
    }
    {
        let lt_valid = !h.current_linetype_handle.is_null()
            && document
                .line_types
                .iter()
                .any(|lt| lt.handle == h.current_linetype_handle);
        if !lt_valid {
            h.current_linetype_handle = h.bylayer_linetype_handle;
        }
    }
    {
        let mls_valid = !h.current_multiline_style_handle.is_null()
            && document.objects.iter().any(|(_, obj)| {
                if let crate::objects::ObjectType::MLineStyle(mls) = obj {
                    mls.handle == h.current_multiline_style_handle
                } else {
                    false
                }
            });
        if !mls_valid {
            let dictionary_standard = document
                .objects
                .get(&h.acad_mlinestyle_dict_handle)
                .and_then(|object| match object {
                    crate::objects::ObjectType::Dictionary(dictionary) => {
                        dictionary.get("Standard")
                    }
                    _ => None,
                })
                .filter(|handle| {
                    matches!(
                        document.objects.get(handle),
                        Some(crate::objects::ObjectType::MLineStyle(style))
                            if style.handle == *handle
                    )
                });

            h.current_multiline_style_handle = dictionary_standard
                .or_else(|| {
                    document
                        .objects
                        .values()
                        .filter_map(|object| match object {
                            crate::objects::ObjectType::MLineStyle(style)
                                if style.name.eq_ignore_ascii_case("Standard")
                                    && !style.handle.is_null() =>
                            {
                                Some(style.handle)
                            }
                            _ => None,
                        })
                        .min_by_key(|handle| handle.value())
                })
                .unwrap_or(Handle::NULL);
        }
    }

    // R2007+: current_material_handle — validate against emitted objects.
    // Unsupported raw materials may be dropped during a version conversion.
    // AWE (T43/M3): a pre-R2007 drawing has no CMATERIAL. AutoCAD stores the
    // ByLayer material there in every R2007+ file it writes.
    {
        if !emitted(h.current_material_handle) {
            h.current_material_handle =
                super::dwg_stream_writers::object_writer::named_object_entry(
                    document,
                    "ACAD_MATERIAL",
                    "ByLayer",
                )
                .filter(|handle| emitted(*handle))
                .unwrap_or(Handle::NULL);
        }
    }

    // dim_text_style_handle — DXF names the style, a DWG stores its handle.
    // A null or dangling handle selects the style the name gives; when that
    // names nothing, fall back to Standard.
    {
        let dts_valid = !h.dim_text_style_handle.is_null()
            && document
                .text_styles
                .iter()
                .any(|s| s.handle == h.dim_text_style_handle);
        if !dts_valid {
            h.dim_text_style_handle = document
                .text_styles
                .get(&h.dim_text_style_name)
                .or_else(|| document.text_styles.get("Standard"))
                .map(|s| s.handle)
                .unwrap_or(Handle::NULL);
        }
    }

    // UCS ortho ref handles — validate against UCS table
    {
        let ucs_valid = |handle: Handle| -> bool {
            handle.is_null() || document.ucss.iter().any(|u| u.handle == handle)
        };
        if !ucs_valid(h.paper_ucs_ortho_ref) {
            h.paper_ucs_ortho_ref = Handle::NULL;
        }
        if !ucs_valid(h.ucs_ortho_ref) {
            h.ucs_ortho_ref = Handle::NULL;
        }
    }

    // ── Resolve and validate dim linetype handles against actual linetypes ──
    // DXF names them and a DWG stores their handles, so a null or dangling
    // handle takes the handle of the linetype the name gives.
    {
        let names = [
            h.dim_linetype_name.clone(),
            h.dim_linetype1_name.clone(),
            h.dim_linetype2_name.clone(),
        ];
        for (handle, name) in [
            (&mut h.dim_linetype_handle, &names[0]),
            (&mut h.dim_linetype1_handle, &names[1]),
            (&mut h.dim_linetype2_handle, &names[2]),
        ] {
            let valid =
                !handle.is_null() && document.line_types.iter().any(|lt| lt.handle == *handle);
            if !valid {
                *handle = document
                    .line_types
                    .get(name)
                    .map(|lt| lt.handle)
                    .unwrap_or(Handle::NULL);
            }
        }
    }

    // DIMBLK / DIMBLK1 / DIMBLK2 / DIMLDRBLK. DXF stores the names; a DWG
    // stores the block handles. A null handle is the default closed-filled arrow.
    // A name such as ArchTick selects the block _ArchTick, and a handle that
    // names no block is cleared.
    crate::document::apply_dimension_arrow_header(&document.block_records, &mut h);

    // ── Correct HANDSEED ──
    let max_handle = handle_map.iter().map(|&(ha, _)| ha).max().unwrap_or(0);
    if h.handle_seed <= max_handle {
        h.handle_seed = max_handle + 1;
    }

    // ── Update model-space extents ──
    // Extents the document already holds (read from a file, or set by the
    // caller) are kept: EXTMIN/EXTMAX are what the authoring application last
    // computed, and the entity bounding boxes are no substitute (an XLINE or
    // RAY is unbounded, and block references are boxed by their insertion
    // point). Only a document without extents gets the computed ones.
    let (min, max) = (h.model_space_extents_min, h.model_space_extents_max);
    let has_extents = [min.x, min.y, min.z, max.x, max.y, max.z]
        .iter()
        .all(|c| c.is_finite() && c.abs() < 1e20)
        && min.x <= max.x
        && min.y <= max.y
        && min.z <= max.z;
    if let Some(ref ext) = extents {
        if !has_extents {
            h.model_space_extents_min = ext.min;
            h.model_space_extents_max = ext.max;
        }
    }

    h
}

/// Find the root dictionary handle by scanning the objects map.
///
/// The root dictionary is a Dictionary with `owner == Handle::NULL`.
/// If multiple candidates exist (e.g., from `initialize_defaults` and
/// from file data), prefer the one with more entries (the file's root dict).
fn find_root_dict_handle(
    objects: &std::collections::HashMap<crate::types::Handle, crate::objects::ObjectType>,
) -> crate::types::Handle {
    use crate::objects::ObjectType;
    use crate::types::Handle;

    let mut best_handle = Handle::NULL;
    let mut best_entry_count = 0usize;

    for (handle, obj) in objects {
        if let ObjectType::Dictionary(dict) = obj {
            if dict.owner.is_null() {
                // Prefer the dictionary with more entries (richer = file's root dict);
                // on tie, prefer higher handle (likely from file, not initialize_defaults)
                if dict.entries.len() > best_entry_count
                    || (dict.entries.len() == best_entry_count
                        && handle.value() > best_handle.value())
                {
                    best_handle = *handle;
                    best_entry_count = dict.entries.len();
                }
            }
        }
    }

    best_handle
}

// ════════════════════════════════════════════════════════════════════════════
//  AC15 format (R13/R14/R2000) — linear file layout
// ════════════════════════════════════════════════════════════════════════════

fn write_ac15<W: Write + Seek>(
    output: &mut W,
    document: &CadDocument,
    version: DxfVersion,
) -> Result<()> {
    let mut fhw = DwgFileHeaderWriterAC15::new(version);
    // New documents do not carry source maintenance metadata. AC15 files use
    // the established R2000-era default rather than zero, which strict
    // readers reject in the file header.
    fhw.set_maintenance_version(if document.maintenance_version == 0 {
        15
    } else {
        document.maintenance_version
    });
    fhw.set_code_page(crate::io::dxf::code_page::dwg_code_page_index(
        &document.header.code_page,
    ));

    // ── Phase 1: Compute objects FIRST to get handle map ──
    let objects_started = web_time::Instant::now();
    let obj_writer = DwgObjectWriter::new(document)?;
    let (
        obj_data,
        handle_map_u32,
        extents,
        _sab_entries,
        class_instance_counts,
        class_counts_complete,
    ) = obj_writer.write_with_class_metadata();
    super::flat_table_check::check(document, &obj_data, &handle_map_u32)?;
    if std::env::var_os("PERF").is_some() {
        eprintln!(
            "[perf] dwg-write objects={:.1}ms bytes={} handles={} format=ac15",
            objects_started.elapsed().as_secs_f64() * 1000.0,
            obj_data.len(),
            handle_map_u32.len(),
        );
    }

    // ── Phase 2: Prepare header (sync handles + correct HANDSEED) ──
    let corrected_header = prepare_header(document, &handle_map_u32, &extents);

    // ── Section: Header (uses synced + corrected header) ──
    let maint = document.maintenance_version;
    let header_encoding = crate::io::dxf::code_page::encoding_from_dwg_code_page(
        crate::io::dxf::code_page::dwg_code_page_index(&document.header.code_page),
    );
    let header_data = header_writer::write_header_with_encoding(
        version,
        &corrected_header,
        maint,
        header_encoding,
    );
    fhw.add_section(section_names::HEADER, header_data);

    // ── Section: Classes ──
    let classes = reconciled_classes(document, &class_instance_counts, class_counts_complete);
    let classes_data =
        classes_writer::write_classes_with_encoding(version, &classes, maint, header_encoding);
    fhw.add_section(section_names::CLASSES, classes_data);

    // ── Section: AcDbObjects (pre-computed) ──
    fhw.add_section(section_names::ACDB_OBJECTS, obj_data);

    // ── Section: ObjFreeSpace ──
    let obj_free_space = build_obj_free_space(version, document, handle_map_u32.len());
    fhw.add_section(section_names::OBJ_FREE_SPACE, obj_free_space);

    // ── Section: Template ──
    let template = build_template(&[], document.header.measurement)?;
    fhw.add_section(section_names::TEMPLATE, template);

    // ── Section: AuxHeader (uses corrected HANDSEED) ──
    let aux_data = aux_header_writer::write_aux_header(version, &corrected_header);
    fhw.add_section(section_names::AUX_HEADER, aux_data);

    // ── Section: Handles (must be last — needs objects offset) ──
    let section_offset = fhw.handle_section_offset() as i32;
    let handle_map_i64: Vec<(u64, i64)> =
        handle_map_u32.iter().map(|&(h, o)| (h, o as i64)).collect();
    let handles_data = handle_writer::write_handles(&handle_map_i64, section_offset);
    fhw.add_section(section_names::HANDLES, handles_data);

    // ── Section: Preview ──
    // Preview is the last section, so its file offset is known now; the
    // container's image `start` fields are absolute file offsets relative to it.
    let preview_base = fhw.pending_section_offset() as u64;
    let preview_data =
        crate::io::dwg::preview::build_preview(document.preview.as_ref(), preview_base);
    fhw.add_section(section_names::PREVIEW, preview_data);

    // ── Write final file ──
    fhw.write_file(output)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════
//  AC18 format (R2004/R2010/R2013/R2018) — page-based with LZ77
// ════════════════════════════════════════════════════════════════════════════

fn write_ac18<W: Write + Seek>(
    output: &mut W,
    document: &CadDocument,
    version: DxfVersion,
) -> Result<()> {
    // The maintenance-release version must match the value the AuxHeader
    // writes AND the file-header metadata byte, because readers gate the
    // R2010+ per-section "extra RL" (which locates the header/classes string
    // stream) on `maintenance_version > 3`. A fresh document defaults to 0,
    // which for R2013 (AC1027) omits that RL and makes the header string
    // stream unreadable in ACAD/TrueView. Use the canonical per-version
    // value so R2013 files are always well-formed.
    let maint = aux_header_writer::dwg_maintenance_version(version) as u8;

    // AC18 writer reserves 0x100 bytes at file start for metadata
    let mut fhw = DwgFileHeaderWriterAC18::new(version, maint, output)?;
    fhw.set_code_page(crate::io::dxf::code_page::dwg_code_page_index(
        &document.header.code_page,
    ));

    // R2004+ default page size for most sections
    const PAGE_SIZE: usize = 0x7400;
    // Smaller page for metadata-style sections
    const SMALL_PAGE: usize = 0x80;

    // ── Phase 1: Compute objects FIRST to get handle map ──
    let objects_started = web_time::Instant::now();
    let obj_writer = DwgObjectWriter::new(document)?;
    let (
        obj_data,
        handle_map_u32,
        extents,
        sab_entries,
        class_instance_counts,
        class_counts_complete,
    ) = obj_writer.write_with_class_metadata();
    super::flat_table_check::check(document, &obj_data, &handle_map_u32)?;
    if std::env::var_os("PERF").is_some() {
        eprintln!(
            "[perf] dwg-write objects={:.1}ms bytes={} handles={} format=ac18",
            objects_started.elapsed().as_secs_f64() * 1000.0,
            obj_data.len(),
            handle_map_u32.len(),
        );
    }

    // ── Phase 2: Prepare header (sync handles + correct HANDSEED) ──
    let corrected_header = prepare_header(document, &handle_map_u32, &extents);

    // ── Section: Header (uses synced + corrected header) ──
    let header_encoding = crate::io::dxf::code_page::encoding_from_dwg_code_page(
        crate::io::dxf::code_page::dwg_code_page_index(&document.header.code_page),
    );
    let header_data = header_writer::write_header_with_encoding(
        version,
        &corrected_header,
        maint,
        header_encoding,
    );
    fhw.add_section(output, section_names::HEADER, &header_data, true, PAGE_SIZE)?;

    // ── Section: Classes ──
    let classes = reconciled_classes(document, &class_instance_counts, class_counts_complete);
    let classes_data =
        classes_writer::write_classes_with_encoding(version, &classes, maint, header_encoding);
    fhw.add_section(
        output,
        section_names::CLASSES,
        &classes_data,
        true,
        PAGE_SIZE,
    )?;

    // ── Section: SummaryInfo ──
    let summary_data =
        build_summary_info(version, &document.summary_info, summary_encoding(document));
    fhw.add_section(
        output,
        section_names::SUMMARY_INFO,
        &summary_data,
        false,
        0x100,
    )?;

    // ── Section: Preview ──
    // The image `start` fields are absolute file offsets, so the preview page's
    // data position must be known BEFORE building the container (the ODA page
    // checksum covers the final bytes — patching offsets afterward would break
    // it). `add_section` aligns via `write_magic_number` (pads by `pos % 0x20`)
    // then writes a 0x20 page header; the header's preview seeker points at
    // `page + 0x20`, which is where the container lands.
    let cur = output.seek(std::io::SeekFrom::Current(0))? as u64;
    let preview_base = (cur + cur % 0x20) + 0x20;
    let preview_data =
        crate::io::dwg::preview::build_preview(document.preview.as_ref(), preview_base);
    // Keep the whole preview in one contiguous page (a split would scatter the
    // container across page headers): a decompressed size ≥ its length, rounded
    // up to a 0x20 multiple so the uncompressed page needs no compression pad.
    let preview_page = ((preview_data.len() + 0x1F) & !0x1F).max(0x20);
    fhw.add_section(
        output,
        section_names::PREVIEW,
        &preview_data,
        false,
        preview_page,
    )?;

    // ── Section: AppInfo ──
    let app_info_data = app_info_writer::write_app_info(version);
    fhw.add_section(
        output,
        section_names::APP_INFO,
        &app_info_data,
        false,
        SMALL_PAGE,
    )?;

    // ── Section: FileDepList ──
    let file_dep_data = build_file_dep_list();
    fhw.add_section(
        output,
        section_names::FILE_DEP_LIST,
        &file_dep_data,
        false,
        SMALL_PAGE,
    )?;

    // ── Section: RevHistory ──
    let rev_history_data = build_rev_history();
    fhw.add_section(
        output,
        section_names::REV_HISTORY,
        &rev_history_data,
        true,
        PAGE_SIZE,
    )?;

    // ── Section: AuxHeader (uses corrected HANDSEED) ──
    let aux_data = aux_header_writer::write_aux_header(version, &corrected_header);
    fhw.add_section(
        output,
        section_names::AUX_HEADER,
        &aux_data,
        true,
        PAGE_SIZE,
    )?;

    // ── Section: AcDbObjects (pre-computed) ──
    fhw.add_section(
        output,
        section_names::ACDB_OBJECTS,
        &obj_data,
        true,
        PAGE_SIZE,
    )?;

    // ── Section: AcDsPrototype_1b (AC1027+ ACIS SAB storage) ──
    if !sab_entries.is_empty()
        || (document.dwg_source_version == Some(version) && document.raw_acds_data.is_some())
    {
        let acds_data = acds_data(document, version, &sab_entries);
        fhw.add_section(
            output,
            section_names::ACDS_PROTOTYPE,
            &acds_data,
            true,
            PAGE_SIZE,
        )?;
    }

    // ── Section: ObjFreeSpace ──
    let obj_free_space = build_obj_free_space(version, document, handle_map_u32.len());
    fhw.add_section(
        output,
        section_names::OBJ_FREE_SPACE,
        &obj_free_space,
        true,
        PAGE_SIZE,
    )?;

    // ── Section: Template ──
    let template = build_template(&[], document.header.measurement)?;
    fhw.add_section(output, section_names::TEMPLATE, &template, true, PAGE_SIZE)?;

    // ── Section: Handles (last — needs objects data) ──
    let section_offset = fhw.handle_section_offset() as i32;
    let handle_map_i64: Vec<(u64, i64)> =
        handle_map_u32.iter().map(|&(h, o)| (h, o as i64)).collect();
    let handles_data = handle_writer::write_handles(&handle_map_i64, section_offset);
    fhw.add_section(
        output,
        section_names::HANDLES,
        &handles_data,
        true,
        PAGE_SIZE,
    )?;

    // ── Write file header, section map, and page map ──
    fhw.write_file(output)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════
//  AC21 format (R2007) — RS-encoded pages with LZ77 AC21 compression
// ════════════════════════════════════════════════════════════════════════════

/// AWE (T610c): page layouts of an AC1021 save. By default `AcDb:AcDbObjects`
/// pages end where an object starts (see `ac21_diagnostic_layout`); the
/// environment can ask for variants, to have the reference application open
/// them (WORK w0533, T601/T610c):
///
/// - `AWE_AC21_OBJECTS_PAGES=fixed:<n>`: `AcDb:AcDbObjects` pages of `n` bytes
///   (`fixed:63488` is the layout before T610c);
/// - `AWE_AC21_OBJECTS_PAGES=objects:<n>`: pages of at most `n` bytes that end
///   where an object starts (the default with 63 488);
/// - `AWE_AC21_HANDLES_ONE_PAGE=1`: `AcDb:Handles` in one page, as the
///   reference application writes it (63 669 bytes in one page for w0533);
/// - `AWE_AC21_NO_LZ77=1`: data pages stored without LZ77.
///
/// Read by `Ac21Layout::from_env`; tests set the layout directly.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Ac21Layout {
    /// `("fixed" | "objects", size)` for `AcDb:AcDbObjects`.
    pub objects: Option<(String, usize)>,
    pub handles_one_page: bool,
    pub no_lz77: bool,
}

thread_local! {
    /// AWE (T610c): a layout tests set for the saves of their own thread.
    static AC21_LAYOUT_OVERRIDE: std::cell::RefCell<Option<Ac21Layout>> =
        const { std::cell::RefCell::new(None) };
}

impl Ac21Layout {
    /// The layout of the next AC1021 save on this thread: a test's override,
    /// else the environment.
    pub(crate) fn current() -> Self {
        AC21_LAYOUT_OVERRIDE
            .with(|layout| layout.borrow().clone())
            .unwrap_or_else(Self::from_env)
    }

    /// Run `f` with `layout` as this thread's AC1021 save layout.
    #[cfg(test)]
    pub(crate) fn with<T>(layout: Self, f: impl FnOnce() -> T) -> T {
        AC21_LAYOUT_OVERRIDE.with(|cell| *cell.borrow_mut() = Some(layout));
        let result = f();
        AC21_LAYOUT_OVERRIDE.with(|cell| *cell.borrow_mut() = None);
        result
    }

    pub(crate) fn from_env() -> Self {
        let objects = std::env::var("AWE_AC21_OBJECTS_PAGES")
            .ok()
            .and_then(|spec| {
                let (mode, size) = spec.split_once(':').unwrap_or(("fixed", spec.as_str()));
                let size = size.trim().parse::<usize>().ok().filter(|size| *size > 0)?;
                Some((mode.trim().to_string(), size))
            });
        Self {
            objects,
            handles_one_page: std::env::var_os("AWE_AC21_HANDLES_ONE_PAGE").is_some(),
            no_lz77: std::env::var_os("AWE_AC21_NO_LZ77").is_some(),
        }
    }
}

fn ac21_diagnostic_layout(
    fhw: &mut DwgFileHeaderWriterAC21,
    obj_data: &[u8],
    handle_map: &[(u64, u32)],
    layout: &Ac21Layout,
) {
    if layout.no_lz77 {
        fhw.skip_lz77 = true;
    }
    // AWE (T610c): by default the object pages end where an object starts, at
    // most 0xF800 bytes each. Cut every 0xF800 bytes (`fixed:63488`, the old
    // layout) WORK w0533's 2007 save crashed the reference application on
    // open; cut at object starts it opens with AUDIT 0 at every page size
    // tried (57 344 to 70 400), while fixed cuts crash at 63 488 and 65 536.
    let (mode, size) = layout
        .objects
        .clone()
        .unwrap_or_else(|| ("objects".to_string(), AC21_OBJECTS_PAGE_SIZE));
    fhw.set_page_ends(
        section_names::ACDB_OBJECTS,
        ac21_page_ends(&mode, size, obj_data.len(), handle_map),
    );
    if layout.handles_one_page {
        // One page: no cut before the end.
        fhw.set_page_ends(section_names::HANDLES, Vec::new());
    }
}

/// AWE (T610c): the largest `AcDb:AcDbObjects` page (the spec page size).
pub(crate) const AC21_OBJECTS_PAGE_SIZE: usize = 0xF800;

/// AWE (T610c): page ends of `len` bytes cut every `size` bytes (`fixed`), or
/// at the last object start within each `size` bytes (`objects`).
pub(crate) fn ac21_page_ends(
    mode: &str,
    size: usize,
    len: usize,
    handle_map: &[(u64, u32)],
) -> Vec<usize> {
    let mut ends = Vec::new();
    if mode == "objects" {
        let mut starts: Vec<usize> = handle_map.iter().map(|&(_, o)| o as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        let mut page_start = 0usize;
        loop {
            let limit = page_start + size;
            if limit >= len {
                break;
            }
            let cut = starts
                .iter()
                .rev()
                .find(|&&s| s > page_start && s <= limit)
                .copied()
                .unwrap_or(limit);
            ends.push(cut);
            page_start = cut;
        }
    } else {
        let mut end = size;
        while end < len {
            ends.push(end);
            end += size;
        }
    }
    ends.push(len);
    ends
}

fn write_ac21<W: Write + Seek>(
    output: &mut W,
    document: &CadDocument,
    version: DxfVersion,
) -> Result<()> {
    write_ac21_impl(output, document, version, false)
}

fn write_ac21_impl<W: Write + Seek>(
    output: &mut W,
    document: &CadDocument,
    version: DxfVersion,
    skip_lz77: bool,
) -> Result<()> {
    write_ac21_with_layout(output, document, version, skip_lz77, &Ac21Layout::current())
}

fn write_ac21_with_layout<W: Write + Seek>(
    output: &mut W,
    document: &CadDocument,
    version: DxfVersion,
    skip_lz77: bool,
    layout: &Ac21Layout,
) -> Result<()> {
    // AC21 writer reserves 0x480 bytes at file start (0x80 metadata + 0x400 file header)
    let mut fhw = DwgFileHeaderWriterAC21::new(version, output)?;
    fhw.skip_lz77 = skip_lz77;

    // ── Phase 1: Compute objects FIRST to get handle map ──
    let objects_started = web_time::Instant::now();
    let obj_writer = DwgObjectWriter::new(document)?;
    let (
        obj_data,
        handle_map_u32,
        extents,
        sab_entries,
        class_instance_counts,
        class_counts_complete,
    ) = obj_writer.write_with_class_metadata();
    super::flat_table_check::check(document, &obj_data, &handle_map_u32)?;
    if std::env::var_os("PERF").is_some() {
        eprintln!(
            "[perf] dwg-write objects={:.1}ms bytes={} handles={} format=ac21",
            objects_started.elapsed().as_secs_f64() * 1000.0,
            obj_data.len(),
            handle_map_u32.len(),
        );
    }

    // ── Phase 2: Prepare header (sync handles + correct HANDSEED) ──
    let corrected_header = prepare_header(document, &handle_map_u32, &extents);

    // ── Sections in spec §5.1 stream order ──
    // AC21 add_section looks up encoding/encryption/page_size automatically
    // from ac21_section_info, so no page_size or compressed flag needed.

    // SummaryInfo
    let summary_data =
        build_summary_info(version, &document.summary_info, summary_encoding(document));
    fhw.add_section(output, section_names::SUMMARY_INFO, &summary_data)?;

    // Preview
    // AC21 encoding=1 stores contiguous data followed by RS parity. The preview
    // stays in one page, so its image offsets address the data at this position.
    // Compute them before encoding, since the page CRC covers the final bytes.
    let preview_base = output.seek(std::io::SeekFrom::Current(0))? as u64;
    let preview_data =
        crate::io::dwg::preview::build_preview(document.preview.as_ref(), preview_base);
    fhw.add_section(output, section_names::PREVIEW, &preview_data)?;

    // AppInfo
    let app_info_data = app_info_writer::write_app_info(version);
    fhw.add_section(output, section_names::APP_INFO, &app_info_data)?;

    // FileDepList
    let file_dep_data = build_file_dep_list();
    fhw.add_section(output, section_names::FILE_DEP_LIST, &file_dep_data)?;

    // RevHistory
    let rev_history_data = build_rev_history();
    fhw.add_section(output, section_names::REV_HISTORY, &rev_history_data)?;

    // AWE (T610c): page layout knobs for the w0533 investigation (no effect
    // unless set; see `ac21_diagnostic_layout`).
    ac21_diagnostic_layout(&mut fhw, &obj_data, &handle_map_u32, layout);

    // AcDbObjects (pre-computed)
    fhw.add_section(output, section_names::ACDB_OBJECTS, &obj_data)?;

    // AcDsPrototype_1b (AC1027+ ACIS SAB storage)
    if !sab_entries.is_empty()
        || (document.dwg_source_version == Some(version) && document.raw_acds_data.is_some())
    {
        let acds_data = acds_data(document, version, &sab_entries);
        fhw.add_section(output, section_names::ACDS_PROTOTYPE, &acds_data)?;
    }

    // ObjFreeSpace
    let obj_free_space = build_obj_free_space(version, document, handle_map_u32.len());
    fhw.add_section(output, section_names::OBJ_FREE_SPACE, &obj_free_space)?;

    // Template
    let template = build_template(&[], document.header.measurement)?;
    fhw.add_section(output, section_names::TEMPLATE, &template)?;

    // Handles (needs objects data for offsets)
    let section_offset = fhw.handle_section_offset() as i32;
    let handle_map_i64: Vec<(u64, i64)> =
        handle_map_u32.iter().map(|&(h, o)| (h, o as i64)).collect();
    let handles_data = handle_writer::write_handles(&handle_map_i64, section_offset);
    fhw.add_section(output, section_names::HANDLES, &handles_data)?;

    // Classes
    let classes = reconciled_classes(document, &class_instance_counts, class_counts_complete);
    let maint = document.maintenance_version;
    let header_encoding = crate::io::dxf::code_page::encoding_from_dwg_code_page(
        crate::io::dxf::code_page::dwg_code_page_index(&document.header.code_page),
    );
    let classes_data =
        classes_writer::write_classes_with_encoding(version, &classes, maint, header_encoding);
    fhw.add_section(output, section_names::CLASSES, &classes_data)?;

    // AuxHeader (uses corrected HANDSEED)
    let aux_data = aux_header_writer::write_aux_header(version, &corrected_header);
    fhw.add_section(output, section_names::AUX_HEADER, &aux_data)?;

    // Header (uses corrected HANDSEED)
    let header_data = header_writer::write_header_with_encoding(
        version,
        &corrected_header,
        maint,
        header_encoding,
    );
    fhw.add_section(output, section_names::HEADER, &header_data)?;

    // ── Finalize: section map, page map, file header, metadata ──
    fhw.write_file(output)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════
//  Section data builders for simple/metadata sections
// ════════════════════════════════════════════════════════════════════════════

/// Build ObjFreeSpace section data.
///
/// Contains approximate object count and a fixed data template.
/// Matches the reference `writeObjFreeSpace`.
fn build_obj_free_space(
    version: DxfVersion,
    document: &CadDocument,
    handle_count: usize,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(64);

    // Int32: 0
    data.extend_from_slice(&0i32.to_le_bytes());
    // UInt32: approximate number of objects (handles)
    data.extend_from_slice(&(handle_count as u32).to_le_bytes());

    // Julian datetime (8 bytes)
    // For simplicity, write zeros (ODA-compatible)
    if version >= DxfVersion::AC1015 {
        let _ = &document.header; // future: use TDUPDATE
    }
    data.extend_from_slice(&0i32.to_le_bytes()); // jdate
    data.extend_from_slice(&0i32.to_le_bytes()); // milli

    // UInt32: offset of objects section (0 for paged format)
    data.extend_from_slice(&0u32.to_le_bytes());

    // UInt8: number of 64-bit values that follow (ODA writes 4)
    data.push(4);
    // 4 × (u32 + u32) = 4 × 8 bytes of fixed ODA values
    data.extend_from_slice(&0x00000032u32.to_le_bytes());
    data.extend_from_slice(&0x00000000u32.to_le_bytes());
    data.extend_from_slice(&0x00000064u32.to_le_bytes());
    data.extend_from_slice(&0x00000000u32.to_le_bytes());
    data.extend_from_slice(&0x00000200u32.to_le_bytes());
    data.extend_from_slice(&0x00000000u32.to_le_bytes());
    data.extend_from_slice(&0xFFFFFFFFu32.to_le_bytes());
    data.extend_from_slice(&0x00000000u32.to_le_bytes());

    data
}

/// Build Template section data.
///
/// Contains a two-byte description length, the encoded description, and the
/// two-byte MEASUREMENT value.
fn build_template(description: &[u8], measurement: i16) -> Result<Vec<u8>> {
    let description_len = i16::try_from(description.len())
        .map_err(|_| DxfError::InvalidFormat("Template description is too long".into()))?;
    if !matches!(measurement, 0 | 1) {
        return Err(DxfError::InvalidFormat(format!(
            "Invalid MEASUREMENT value: {measurement}"
        )));
    }

    let mut data = Vec::with_capacity(description.len() + 4);
    data.extend_from_slice(&description_len.to_le_bytes());
    data.extend_from_slice(description);
    data.extend_from_slice(&measurement.to_le_bytes());
    Ok(data)
}

fn summary_encoding(document: &CadDocument) -> crate::io::dxf::code_page::LegacyEncoding {
    crate::io::dxf::code_page::encoding_from_dwg_code_page(
        crate::io::dxf::code_page::dwg_code_page_index(&document.header.code_page),
    )
}

///
/// Writes empty summary info fields (all empty strings).
///
/// **AC1018 (R2004)**: Windows-1252 (ANSI) strings.
///   Format: UInt16(byte_count_incl_null) + bytes + null.
///   Empty → UInt16(1) + 0x00 = 3 bytes.
///
/// **AC1021 (R2007)**: UTF-16LE strings.
///   Format: UInt16(char_count_incl_null) + UTF-16LE chars.
///   Empty → UInt16(1) + 0x00 0x00 = 4 bytes.
fn build_summary_info(
    version: DxfVersion,
    info: &SummaryInfo,
    encoding: crate::io::dxf::code_page::LegacyEncoding,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(128);
    let is_utf16 = version >= DxfVersion::AC1021;

    // The UInt16 count includes the terminating null; longer text is cut.
    let push_text = |data: &mut Vec<u8>, text: &str| {
        if is_utf16 {
            let units: Vec<u16> = text.encode_utf16().take(u16::MAX as usize - 1).collect();
            data.extend_from_slice(&(units.len() as u16 + 1).to_le_bytes());
            for unit in units {
                data.extend_from_slice(&unit.to_le_bytes());
            }
            // UTF-16LE null terminator: 2 bytes
            data.extend_from_slice(&[0, 0]);
        } else {
            let mut bytes = crate::io::dxf::code_page::encode_legacy_string(text, encoding);
            bytes.truncate(u16::MAX as usize - 1);
            data.extend_from_slice(&(bytes.len() as u16 + 1).to_le_bytes());
            data.extend_from_slice(&bytes);
            // ANSI null terminator: 1 byte
            data.push(0);
        }
    };

    for text in [
        &info.title,
        &info.subject,
        &info.author,
        &info.keywords,
        &info.comments,
        &info.last_saved_by,
        &info.revision_number,
        &info.hyperlink_base,
    ] {
        push_text(&mut data, text);
    }

    // Total editing time: 2 × Int32 (zeros)
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());

    // Created date: 8 bytes (zeros)
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());

    // Modified date: 8 bytes (zeros)
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());

    // Custom properties: Int16 count, then name/value string pairs
    let properties: Vec<&(String, String)> = info
        .custom_properties
        .iter()
        .filter(|(name, value)| !(name.is_empty() && value.is_empty()))
        .take(u16::MAX as usize)
        .collect();
    data.extend_from_slice(&(properties.len() as u16).to_le_bytes());
    for (name, value) in properties {
        push_text(&mut data, name);
        push_text(&mut data, value);
    }

    // 2 × Int32 (trailing zeros)
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());

    data
}

/// Build FileDepList section data (AC18+ only).
///
/// Empty dependency list (0 features, 0 files).
fn build_file_dep_list() -> Vec<u8> {
    let mut data = Vec::with_capacity(8);
    // Int32: feature count (0)
    data.extend_from_slice(&0u32.to_le_bytes());
    // Int32: file count (0)
    data.extend_from_slice(&0u32.to_le_bytes());
    data
}

/// Build RevHistory section data (AC18+ only).
///
/// Empty revision history (3 × Int32 zeros).
fn build_rev_history() -> Vec<u8> {
    let mut data = Vec::with_capacity(16);
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes()); // revision counter
    data.extend_from_slice(&0u32.to_le_bytes());
    data
}

/// Build AcDsPrototype_1b section data (AC1027+ only).
///
/// This section stores SAB binary ACIS data for 3DSOLID, REGION, and BODY
/// entities in R2013+ DWG files.  The entity stream writes `acis_empty=true`
/// and the actual SAB data lives here, linked by entity handle.
///
/// ## Binary format (reverse-engineered from IntelliCAD-saved reference files)
///
/// The section consists of a 128-byte "jard" header followed by 7 segments:
///
/// | Segment   | ID | Description                                   |
/// |-----------|----|-----------------------------------------------|
/// | `_data_`  | 2  | SAB binary data records (one per entity)      |
/// | `_data_`  | 3  | Thumbnail data table (empty, boilerplate)     |
/// | `datidx`  | 4  | Data index                                    |
/// | `schdat`  | 5  | Schema column definitions                     |
/// | `schidx`  | 6  | Schema index + schema names                   |
/// | `search`  | 7  | Handle-based search/lookup index              |
/// | `segidx`  | 1  | Segment index (offsets of all other segments)  |
///
/// Each segment has a 48-byte header:
///   `marker[8] + id[4] + pad[4] + size[8] + records[8] + meta[8] + fill[8]`
///
/// Segments are padded with 0x70 bytes to 16-byte alignment.
fn build_acds_prototype(sab_entries: &[(Handle, Vec<u8>)]) -> Vec<u8> {
    if sab_entries.is_empty() {
        return Vec::new();
    }

    // ── Segment 1: _data_ id=2 (SAB data records, one per ACIS entity) ──
    let data2 = build_acds_data2_segment(sab_entries);

    // ── Segment 2: _data_ id=3 (thumbnail, empty boilerplate) ─────
    #[rustfmt::skip]
    let data3: &[u8] = &[
        0xAC, 0xD5, 0x5F, 0x64, 0x61, 0x74, 0x61, 0x5F, // marker "_data_"
        0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // id=3
        0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // size=64
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // records=1
        0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, // meta: 0, cols=4
        0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, // fill "UUUUUUUU"
        0x62, 0x62, 0x62, 0x62, 0x62, 0x62, 0x62, 0x62, // content "bbbb..."
        0x62, 0x62, 0x62, 0x62, 0x62, 0x62, 0x62, 0x62,
    ];

    // ── Segment 3: datidx id=4 ────────────────────────────────────
    let datidx = build_acds_datidx(sab_entries.len());

    // ── Segment 4: schdat id=5 (schema definitions, fixed) ────────
    let schdat = ACDS_SCHDAT_TEMPLATE;

    // ── Segment 5: schidx id=6 (schema index, fixed) ─────────────
    let schidx = ACDS_SCHIDX_TEMPLATE;

    // ── Segment 6: search id=7 ───────────────────────────────────
    let handles: Vec<u32> = sab_entries.iter().map(|(h, _)| h.value() as u32).collect();
    let search = build_acds_search_segment(&handles);

    // ── Segment 7: segidx id=1 ───────────────────────────────────
    // Compute offsets (all relative to section start = after jard header)
    let off_data2 = 0x80u32;
    let off_data3 = off_data2 + data2.len() as u32;
    let off_datidx = off_data3 + data3.len() as u32;
    let off_schdat = off_datidx + datidx.len() as u32;
    let off_schidx = off_schdat + schdat.len() as u32;
    let off_search = off_schidx + schidx.len() as u32;
    let off_segidx = off_search + search.len() as u32;
    let segidx_size = 192u32;

    let segidx = build_acds_segidx(
        off_segidx,
        segidx_size,
        off_data2,
        data2.len() as u32,
        off_data3,
        data3.len() as u32,
        off_datidx,
        datidx.len() as u32,
        off_schdat,
        schdat.len() as u32,
        off_schidx,
        schidx.len() as u32,
        off_search,
        search.len() as u32,
    );

    // ── Jard header ──────────────────────────────────────────────
    let total_size = off_segidx + segidx_size;
    let segidx_offset = off_segidx;
    let header = build_acds_jard_header(segidx_offset, total_size);

    // ── Assemble ─────────────────────────────────────────────────
    let mut result = Vec::with_capacity(total_size as usize);
    result.extend_from_slice(&header);
    result.extend_from_slice(&data2);
    result.extend_from_slice(data3);
    result.extend_from_slice(&datidx);
    result.extend_from_slice(schdat);
    result.extend_from_slice(schidx);
    result.extend_from_slice(&search);
    result.extend_from_slice(&segidx);

    debug_assert_eq!(result.len(), total_size as usize);
    result
}

/// Build the AcDsPrototype_1b file header ("jard", 128 bytes).
///
/// Fourteen little-endian 32-bit fields in ODA §24.1 order, followed by zero
/// padding to the declared header size. Data storage revision is distinct
/// from the preceding version field. The segment ordering emitted
/// by [`build_acds_prototype`] is fixed (segidx=1, _data_=2, thumbnail=3,
/// datidx=4, schdat=5, schidx=6, search=7), so the `*_segidx` pointers are
/// constant.
fn build_acds_jard_header(segidx_offset: u32, file_size: u32) -> Vec<u8> {
    let fields = [
        u32::from_le_bytes(*b"jard"), // file signature
        128,                          // file header size
        2,                            // unknown 1
        2,                            // version
        0,                            // unknown 2
        1,                            // data storage revision
        segidx_offset,                // segment index offset
        0,                            // segment index unknown
        8,                            // segment index entry count (null + 7)
        6,                            // schema index segment index
        4,                            // data index segment index
        7,                            // search segment index
        0,                            // previous save index
        file_size,
    ];
    let mut header = Vec::with_capacity(fields[1] as usize);
    for field in fields {
        header.extend_from_slice(&field.to_le_bytes());
    }
    header.resize(fields[1] as usize, 0);
    header
}

/// Build `_data_` segment id=2 containing one SAB record per ACIS entity.
///
/// A contiguous 20-byte record table precedes the length-prefixed SAB blobs.
/// Offsets in the table are relative to the aligned blob area, not the segment.
fn build_acds_data2_segment(entries: &[(Handle, Vec<u8>)]) -> Vec<u8> {
    let table_size = align16(entries.len() * 20);
    let records_size: usize = entries.iter().map(|(_, sab)| 4 + sab.len()).sum();
    let raw_size = 48 + table_size + records_size;
    let seg_size = align16(raw_size);
    let padding = seg_size - raw_size;

    let mut seg = Vec::with_capacity(seg_size);

    // Segment header (48 bytes)
    seg.extend_from_slice(&[0xAC, 0xD5, 0x5F, 0x64, 0x61, 0x74, 0x61, 0x5F]); // "_data_"
    seg.extend_from_slice(&2u32.to_le_bytes()); // segment_idx=2
    seg.extend_from_slice(&0u32.to_le_bytes()); // is_blob01
    seg.extend_from_slice(&(seg_size as u64).to_le_bytes()); // segment size
    seg.extend_from_slice(&1u32.to_le_bytes()); // ds_version (always 1, NOT the record count)
    seg.extend_from_slice(&0u32.to_le_bytes()); // unknown_3
    seg.extend_from_slice(&0u32.to_le_bytes()); // meta field1 = 0
    seg.extend_from_slice(&((48 + table_size) as u32 / 16).to_le_bytes()); // objdata_algn_offset
    seg.extend_from_slice(&[0x55; 8]); // fill "UUUUUUUU"

    let mut blob_offset = 0u32;
    for (handle, sab_data) in entries {
        seg.extend_from_slice(&0x14u32.to_le_bytes()); // col0 = 20
        seg.extend_from_slice(&1u32.to_le_bytes()); // schema revision, not record index
        seg.extend_from_slice(&handle.value().to_le_bytes());
        seg.extend_from_slice(&blob_offset.to_le_bytes());
        blob_offset += 4 + sab_data.len() as u32;
    }
    seg.resize(48 + table_size, 0x62);
    for (_, sab_data) in entries {
        seg.extend_from_slice(&(sab_data.len() as u32).to_le_bytes()); // SAB blob size
        seg.extend_from_slice(sab_data);
    }

    // Padding with 0x70 to 16-byte alignment
    seg.extend(std::iter::repeat(0x70u8).take(padding));

    debug_assert_eq!(seg.len(), seg_size);
    seg
}

/// Write the 48-byte AcDs segment header (signature + 6-char name + the fixed
/// field block: segment_idx, is_blob01=0, segsize, unknown_2=0, ds_version=1,
/// unknown_3=0, align offsets=0, 8× 0x55 fill).
fn acds_segment_header(seg: &mut [u8], name: &[u8; 6], segment_idx: u32) {
    let seg_len = seg.len() as u64;
    seg[0..2].copy_from_slice(&[0xAC, 0xD5]);
    seg[2..8].copy_from_slice(name);
    seg[8..12].copy_from_slice(&segment_idx.to_le_bytes());
    seg[12..16].copy_from_slice(&0u32.to_le_bytes()); // is_blob01
    seg[16..24].copy_from_slice(&seg_len.to_le_bytes()); // segsize + unknown_2
    seg[24..28].copy_from_slice(&1u32.to_le_bytes()); // ds_version (always 1)
    seg[28..32].copy_from_slice(&0u32.to_le_bytes()); // unknown_3
    seg[32..40].copy_from_slice(&0u64.to_le_bytes()); // data/objdata align offsets
    seg[40..48].copy_from_slice(&[0x55; 8]); // fill
}

/// Build `datidx` segment id=4 — one index entry per ACIS record.
///
/// Layout (matches the documented datastore reference): the 48-byte header,
/// then `num_entries` (RL), `di_unknown` (RL = 0), then one 12-byte index entry
/// per record — `(segidx = 2 [the _data_ segment], offset = i*20, schidx = 1)`.
fn build_acds_datidx(num_records: usize) -> Vec<u8> {
    let num = num_records.max(1);
    let raw = 48 + 8 + num * 12;
    let seg_size = align16(raw).max(128);
    let mut seg = vec![0x70u8; seg_size];
    acds_segment_header(&mut seg, b"datidx", 4);

    seg[48..52].copy_from_slice(&(num as u32).to_le_bytes()); // num_entries
    seg[52..56].copy_from_slice(&0u32.to_le_bytes()); // di_unknown
    let mut pos = 56;
    for i in 0..num {
        seg[pos..pos + 4].copy_from_slice(&2u32.to_le_bytes()); // segidx (→ _data_ id=2)
        seg[pos + 4..pos + 8].copy_from_slice(&((i as u32) * 20).to_le_bytes()); // offset
        seg[pos + 8..pos + 12].copy_from_slice(&1u32.to_le_bytes()); // schidx
        pos += 12;
    }
    seg
}

/// Build `search` segment id=7 — the datastore's two per-schema sorted lookup
/// indexes (matching the documented DWG datastore layout).
///
/// Both schemas start with `namidx (RL)` + `count (RL)`. Schema 0 (the record-ID
/// schema, namidx=1) then holds `count` 8-byte keys `i << 32` (sorted by record
/// index) followed by `num_ididxs = 0` and `unknown = 1`. Schema 1 (the data
/// schema, namidx=0) holds `count` 24-byte entries `(handle, 1, record_index)`
/// **sorted ascending by handle** — the handle→record lookup — followed by a
/// fixed 24-byte tail. `handles[i]` is the handle of the i-th SAB record, so the
/// record index stored is the pre-sort position.
fn build_acds_search_segment(handles: &[u32]) -> Vec<u8> {
    let n = handles.len();
    let mut content: Vec<u8> = Vec::new();
    content.extend_from_slice(&2u32.to_le_bytes()); // num_search = 2 schemas

    // Schema 0: keyed by record index.
    content.extend_from_slice(&1u32.to_le_bytes()); // schema_namidx
    content.extend_from_slice(&(n as u32).to_le_bytes()); // count
    for i in 0..n {
        content.extend_from_slice(&((i as u64) << 32).to_le_bytes());
    }
    content.extend_from_slice(&0u32.to_le_bytes()); // num_ididxs
    content.extend_from_slice(&1u32.to_le_bytes()); // unknown

    // Schema 1: keyed by entity handle → (handle, 1, record_index), sorted by
    // handle so a reader can binary-search a handle to its SAB record.
    content.extend_from_slice(&0u32.to_le_bytes()); // schema_namidx
    content.extend_from_slice(&(n as u32).to_le_bytes()); // count
    let mut by_handle: Vec<(u32, usize)> = handles
        .iter()
        .copied()
        .enumerate()
        .map(|(i, h)| (h, i))
        .collect();
    by_handle.sort_by_key(|&(h, _)| h);
    for &(handle, record_index) in &by_handle {
        content.extend_from_slice(&(handle as u64).to_le_bytes());
        content.extend_from_slice(&1u64.to_le_bytes());
        content.extend_from_slice(&(record_index as u64).to_le_bytes());
    }
    // Fixed 24-byte schema-1 tail from the reference layout.
    for v in [0u32, 0, 0, 1, 0, 0] {
        content.extend_from_slice(&v.to_le_bytes());
    }

    let raw = 48 + content.len();
    let seg_size = align16(raw).max(192);
    let mut seg = vec![0x70u8; seg_size];
    acds_segment_header(&mut seg, b"search", 7);
    seg[48..48 + content.len()].copy_from_slice(&content);
    seg
}

/// Build `segidx` segment id=1 with offsets for all other segments.
#[allow(clippy::too_many_arguments)]
fn build_acds_segidx(
    off_segidx: u32,
    sz_segidx: u32,
    off_data2: u32,
    sz_data2: u32,
    off_data3: u32,
    sz_data3: u32,
    off_datidx: u32,
    sz_datidx: u32,
    off_schdat: u32,
    sz_schdat: u32,
    off_schidx: u32,
    sz_schidx: u32,
    off_search: u32,
    sz_search: u32,
) -> Vec<u8> {
    let mut seg = vec![0x70u8; sz_segidx as usize];

    // Segment header
    seg[0..8].copy_from_slice(&[0xAC, 0xD5, 0x73, 0x65, 0x67, 0x69, 0x64, 0x78]); // "segidx"
    seg[8..12].copy_from_slice(&1u32.to_le_bytes()); // id=1
    seg[12..16].copy_from_slice(&0u32.to_le_bytes()); // pad
    seg[16..24].copy_from_slice(&(sz_segidx as u64).to_le_bytes()); // segment size
    seg[24..32].copy_from_slice(&1u64.to_le_bytes()); // record count
    seg[32..40].copy_from_slice(&0u64.to_le_bytes()); // meta
    seg[40..48].copy_from_slice(&[0x55; 8]); // fill

    // Content: 8 entries × 12 bytes = 96 bytes
    // Entry format: (u32 offset, u32 pad=0, u32 size)
    let mut pos = 48;

    // Entry 0: null
    write_segidx_entry(&mut seg, pos, 0, 0);
    pos += 12;
    // Entry 1: segidx
    write_segidx_entry(&mut seg, pos, off_segidx, sz_segidx);
    pos += 12;
    // Entry 2: _data_ id=2
    write_segidx_entry(&mut seg, pos, off_data2, sz_data2);
    pos += 12;
    // Entry 3: _data_ id=3
    write_segidx_entry(&mut seg, pos, off_data3, sz_data3);
    pos += 12;
    // Entry 4: datidx
    write_segidx_entry(&mut seg, pos, off_datidx, sz_datidx);
    pos += 12;
    // Entry 5: schdat
    write_segidx_entry(&mut seg, pos, off_schdat, sz_schdat);
    pos += 12;
    // Entry 6: schidx
    write_segidx_entry(&mut seg, pos, off_schidx, sz_schidx);
    pos += 12;
    // Entry 7: search
    write_segidx_entry(&mut seg, pos, off_search, sz_search);
    // Rest is padding (already 0x70)

    seg
}

/// Write one segidx entry: (offset u32, pad u32, size u32).
fn write_segidx_entry(buf: &mut [u8], pos: usize, offset: u32, size: u32) {
    buf[pos..pos + 4].copy_from_slice(&offset.to_le_bytes());
    buf[pos + 4..pos + 8].copy_from_slice(&0u32.to_le_bytes());
    buf[pos + 8..pos + 12].copy_from_slice(&size.to_le_bytes());
}

/// Round up to next 16-byte boundary.
fn align16(n: usize) -> usize {
    (n + 15) & !15
}

/// Schema data template (448 bytes) — fixed content defining column
/// types and names for AcDb_Thumbnail_Schema and AcDb3DSolid_ASM_Data.
#[rustfmt::skip]
const ACDS_SCHDAT_TEMPLATE: &[u8] = &[
    // Segment header
    0xAC, 0xD5, 0x73, 0x63, 0x68, 0x64, 0x61, 0x74, // "schdat"
    0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // id=5
    0xC0, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // size=448
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // records=1
    0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // meta: field_count=20
    0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, // fill
    // Column type definitions (8 bytes each: type u32, flags u32)
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    // Schema field descriptors
    0x02, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x0A, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x0A, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x00,
    // Schema records (sub-structures)
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x08, 0x00, 0x00, 0x00, 0x06, 0x00,
    0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00,
    // NUL-terminated schema field name strings
    0x73, 0x73, 0x73, // "sss" (separator/padding?)
    0x07, 0x00, 0x00, 0x00,
    // "AcDbDs::ID"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x49, 0x44, 0x00,
    // "Thumbnail_Data"
    0x54, 0x68, 0x75, 0x6D, 0x62, 0x6E, 0x61, 0x69, 0x6C, 0x5F, 0x44, 0x61, 0x74, 0x61, 0x00,
    // "ASM_Data"
    0x41, 0x53, 0x4D, 0x5F, 0x44, 0x61, 0x74, 0x61, 0x00,
    // "AcDbDs::TreatedAsObjectData"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A,
    0x54, 0x72, 0x65, 0x61, 0x74, 0x65, 0x64, 0x41, 0x73, 0x4F, 0x62, 0x6A, 0x65, 0x63, 0x74, 0x44,
    0x61, 0x74, 0x61, 0x00,
    // "AcDbDs::Legacy"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x4C, 0x65, 0x67, 0x61, 0x63, 0x79, 0x00,
    // "AcDs:Indexable"
    0x41, 0x63, 0x44, 0x73, 0x3A, 0x49, 0x6E, 0x64, 0x65, 0x78, 0x61, 0x62, 0x6C, 0x65, 0x00,
    // "AcDbDs::HandleAttribute"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x48, 0x61, 0x6E, 0x64, 0x6C, 0x65, 0x41,
    0x74, 0x74, 0x72, 0x69, 0x62, 0x75, 0x74, 0x65, 0x00,
    // Padding to 448 bytes
    0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70,
];

/// Schema index template (448 bytes) — fixed content listing schema
/// names and column offset tables.
#[rustfmt::skip]
const ACDS_SCHIDX_TEMPLATE: &[u8] = &[
    // Segment header
    0xAC, 0xD5, 0x73, 0x63, 0x68, 0x69, 0x64, 0x78, // "schidx"
    0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // id=6
    0xC0, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // size=448
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // records=1
    0x0F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // meta: 15
    0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, // fill
    // Schema index content
    0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0xC0, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0xD2, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0xE4, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0xF6, 0x00, 0x00, 0x00,
    0x0C, 0xF1, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x08, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x18, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x28, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
    0x05, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x38, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    // Schema names (NUL-terminated strings)
    0x06, 0x00, 0x00, 0x00,
    // "AcDb_Thumbnail_Schema"
    0x41, 0x63, 0x44, 0x62, 0x5F, 0x54, 0x68, 0x75, 0x6D, 0x62, 0x6E, 0x61,
    0x69, 0x6C, 0x5F, 0x53, 0x63, 0x68, 0x65, 0x6D, 0x61, 0x00,
    // "AcDb3DSolid_ASM_Data"
    0x41, 0x63, 0x44, 0x62, 0x33, 0x44,
    0x53, 0x6F, 0x6C, 0x69, 0x64, 0x5F, 0x41, 0x53, 0x4D, 0x5F, 0x44, 0x61, 0x74, 0x61, 0x00,
    // "AcDbDs::TreatedAsObjectDataSchema"
    0x41,
    0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x54, 0x72, 0x65, 0x61, 0x74, 0x65, 0x64, 0x41, 0x73,
    0x4F, 0x62, 0x6A, 0x65, 0x63, 0x74, 0x44, 0x61, 0x74, 0x61, 0x53, 0x63, 0x68, 0x65, 0x6D, 0x61,
    0x00,
    // "AcDbDs::LegacySchema"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x4C, 0x65, 0x67, 0x61, 0x63, 0x79,
    0x53, 0x63, 0x68, 0x65, 0x6D, 0x61, 0x00,
    // "AcDbDs::IndexedPropertySchema"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x49, 0x6E,
    0x64, 0x65, 0x78, 0x65, 0x64, 0x50, 0x72, 0x6F, 0x70, 0x65, 0x72, 0x74, 0x79, 0x53, 0x63, 0x68,
    0x65, 0x6D, 0x61, 0x00,
    // "AcDbDs::HandleAttributeSchema"
    0x41, 0x63, 0x44, 0x62, 0x44, 0x73, 0x3A, 0x3A, 0x48, 0x61, 0x6E, 0x64,
    0x6C, 0x65, 0x41, 0x74, 0x74, 0x72, 0x69, 0x62, 0x75, 0x74, 0x65, 0x53, 0x63, 0x68, 0x65, 0x6D,
    0x61, 0x00,
    // Padding
    0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70,
    0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70,
    0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70, 0x70,
];

// ════════════════════════════════════════════════════════════════════════════
//  Tests
// ════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::CadDocument;
    use crate::types::{DxfVersion, Handle};

    #[test]
    fn unchanged_history_keeps_source_bytes_without_hiding_edits() {
        use crate::objects::{
            DynamicBlockData, DynamicBlockObject, ObjectType, SolidHistoryOperation,
            SolidHistorySweep,
        };
        use crate::{
            entities::{EntityType, Line},
            types::Vector3,
            DwgReader,
        };
        use std::io::Cursor;
        let mut doc = CadDocument::new();
        let mut history = DynamicBlockObject::new("ACSH_EXTRUSION_CLASS", "AcDbShExtrusion");
        history.handle = doc.allocate_handle();
        let handle = history.handle;
        history.data = DynamicBlockData::SolidHistoryNode(SolidHistoryOperation::Extrusion(
            SolidHistorySweep {
                direction: Vector3::UNIT_Z,
                ..Default::default()
            },
        ));
        doc.objects
            .insert(handle, ObjectType::DynamicBlock(history));
        let mut source =
            DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&doc).unwrap()))
                .read()
                .unwrap();
        let original = source.raw_records[&handle.value()].1.data.clone();
        source
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::ZERO,
                Vector3::UNIT_X,
            )))
            .unwrap();
        let saved = DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&source).unwrap()))
            .read()
            .unwrap();
        assert_eq!(saved.raw_records[&handle.value()].1.data, original);
        assert_eq!(saved.model_space_entities().count(), 1);
        let ObjectType::DynamicBlock(history) = source.objects.get_mut(&handle).unwrap() else {
            panic!("History missing")
        };
        let DynamicBlockData::SolidHistoryNode(SolidHistoryOperation::Extrusion(history)) =
            &mut history.data
        else {
            panic!("Extrusion missing")
        };
        history.direction = Vector3::new(0.0, 0.0, 12.0);
        let edited = DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&source).unwrap()))
            .read()
            .unwrap();
        assert_ne!(edited.raw_records[&handle.value()].1.data, original);
        assert_eq!(edited.objects[&handle], source.objects[&handle]);
    }

    /// AWE (T566): the reader keeps an as-read image only of the objects the
    /// writer compares (dynamic block, associative, DGN line style), not of
    /// every object, and the image still tells an edit apart.
    #[test]
    fn original_objects_hold_only_the_compared_kinds() {
        use crate::objects::{
            DynamicBlockData, DynamicBlockObject, ObjectType, SolidHistoryOperation,
            SolidHistorySweep, XRecord,
        };
        use crate::{types::Vector3, DwgReader};
        use std::io::Cursor;
        let mut doc = CadDocument::new();
        let mut history = DynamicBlockObject::new("ACSH_EXTRUSION_CLASS", "AcDbShExtrusion");
        history.handle = doc.allocate_handle();
        let handle = history.handle;
        history.data = DynamicBlockData::SolidHistoryNode(SolidHistoryOperation::Extrusion(
            SolidHistorySweep {
                direction: Vector3::UNIT_Z,
                ..Default::default()
            },
        ));
        doc.objects
            .insert(handle, ObjectType::DynamicBlock(history));
        let mut record = XRecord::named("T566");
        record.handle = doc.allocate_handle();
        record.owner = doc.header.named_objects_dict_handle;
        doc.objects
            .insert(record.handle, ObjectType::XRecord(record));
        let mut source =
            DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&doc).unwrap()))
                .read()
                .unwrap();
        assert!(
            source.objects.len() > 2,
            "the drawing has its standard objects too"
        );
        assert_eq!(
            source.original_objects.keys().copied().collect::<Vec<_>>(),
            vec![handle],
            "only the history node is kept"
        );
        assert!(source.original_objects[&handle].describes(&source.objects[&handle]));
        let ObjectType::DynamicBlock(history) = source.objects.get_mut(&handle).unwrap() else {
            panic!("History missing")
        };
        let DynamicBlockData::SolidHistoryNode(SolidHistoryOperation::Extrusion(history)) =
            &mut history.data
        else {
            panic!("Extrusion missing")
        };
        history.direction = Vector3::new(0.0, 0.0, 3.0);
        assert!(!source.original_objects[&handle].describes(&source.objects[&handle]));
        let other = *source
            .objects
            .keys()
            .find(|other| **other != handle)
            .unwrap();
        assert!(!source.original_objects[&handle].describes(&source.objects[&other]));
    }
    /// AWE (T292): an LSDEFINITION whose record holds more than the model
    /// reads (here: 64 bits after the modeled fields) keeps its source bytes
    /// on a save to the same version, and an edit is still written.
    #[test]
    fn unchanged_dgn_line_style_keeps_source_bytes_without_hiding_edits() {
        use crate::classes::DxfClass;
        use crate::objects::{
            DgnLineStyleData, DgnLineStyleObject, ObjectType, ProxyObjectReference, ProxyPayload,
            ProxyReferenceKind,
        };
        use crate::DwgReader;
        use std::io::Cursor;

        // Definition fields as the reader takes them, then an unmodeled tail.
        let mut bits: Vec<bool> = Vec::new();
        let mut push = |pattern: &str| bits.extend(pattern.chars().map(|c| c == '1'));
        // AWE (T319): field order of the reference application's records.
        push("10"); // version: BL 0
        push("10"); // style number: BL 0
        push("01"); // unit_definition: BD 1.0
        push("10"); // units_type: BL 0
        push("01"); // unit_scale: BD 1.0
        push("00000"); // continuous / element / physical / scale independent / snappable
        push("10"); // description: BS 0 (empty)
        for _ in 0..16 {
            push("00010001"); // component uid: 16 x 0x11
        }
        for byte in [0xA7u8, 0x29, 0x2C, 0x3E, 0x51, 0x96, 0xD4, 0x0B] {
            push(&format!("{byte:08b}"));
        }
        let mut data = vec![0u8; bits.len().div_ceil(8)];
        for (index, bit) in bits.iter().enumerate() {
            if *bit {
                data[index / 8] |= 0x80 >> (index % 8);
            }
        }

        let mut doc = CadDocument::new();
        doc.classes
            .add_or_update(DxfClass::new("LSDEFINITION", "AcDbLSDefinition"));
        let root = doc.header.named_objects_dict_handle;
        let handle = doc.allocate_handle();
        doc.objects.insert(
            handle,
            ObjectType::DgnLineStyle(DgnLineStyleObject {
                handle,
                owner: root,
                reactors: vec![root],
                xdictionary_handle: None,
                data: DgnLineStyleData::Registered {
                    dxf_name: "LSDEFINITION".into(),
                    properties: Vec::new(),
                    payload: ProxyPayload::from_bits(&data, bits.len() as u32),
                    object_ids: vec![ProxyObjectReference {
                        handle: Handle::NULL,
                        kind: ProxyReferenceKind::HardPointer,
                    }],
                },
            }),
        );
        if let Some(ObjectType::Dictionary(dictionary)) = doc.objects.get_mut(&root) {
            dictionary.add_entry("AWE_T292_LSDEF", handle);
        }
        doc.version = DxfVersion::AC1018;

        let mut source =
            DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&doc).unwrap()))
                .read()
                .unwrap();
        let Some(ObjectType::DgnLineStyle(read)) = source.objects.get(&handle) else {
            panic!("LSDEFINITION missing")
        };
        assert!(
            matches!(read.data, DgnLineStyleData::Definition { unit_scale, .. } if unit_scale == 1.0),
            "{:?}",
            read.data
        );
        let original = source.raw_records[&handle.value()].1.data.clone();

        let saved = DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&source).unwrap()))
            .read()
            .unwrap();
        assert_eq!(saved.raw_records[&handle.value()].1.data, original);
        assert_eq!(saved.objects[&handle], source.objects[&handle]);

        let Some(ObjectType::DgnLineStyle(definition)) = source.objects.get_mut(&handle) else {
            panic!("LSDEFINITION missing")
        };
        let DgnLineStyleData::Definition { unit_scale, .. } = &mut definition.data else {
            panic!("not a definition")
        };
        *unit_scale = 2.0;
        let edited = DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(&source).unwrap()))
            .read()
            .unwrap();
        assert_ne!(edited.raw_records[&handle.value()].1.data, original);
        assert_eq!(edited.objects[&handle], source.objects[&handle]);
    }

    #[test]
    fn acds_record_table_indexes_each_length_prefixed_blob() {
        for count in [1, 2, 7, 8, 16] {
            let entries: Vec<_> = (0..count)
                .map(|index| {
                    (
                        Handle::new(0x100 + index as u64),
                        vec![index as u8; 31 + index * 19],
                    )
                })
                .collect();
            let data = build_acds_data2_segment(&entries);
            let index = build_acds_datidx(count);
            let read_u32 = |bytes: &[u8], offset| {
                u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
            };
            let blob_base = read_u32(&data, 36) * 16;
            assert_eq!(blob_base, 48 + align16(count * 20));
            let mut expected_offset = 0;
            for (i, (handle, blob)) in entries.iter().enumerate() {
                let record = 48 + read_u32(&index, 60 + i * 12);
                assert_eq!(record, 48 + i * 20);
                assert_eq!(read_u32(&data, record), 20);
                assert_eq!(read_u32(&data, record + 4), 1);
                assert_eq!(
                    u64::from_le_bytes(data[record + 8..record + 16].try_into().unwrap()),
                    handle.value()
                );
                let offset = read_u32(&data, record + 16);
                assert_eq!(offset, expected_offset);
                assert_eq!(read_u32(&data, blob_base + offset), blob.len());
                assert_eq!(
                    &data[blob_base + offset + 4..blob_base + offset + 4 + blob.len()],
                    blob
                );
                expected_offset += 4 + blob.len();
            }
        }
    }

    fn class_names(classes: &crate::classes::DxfClassCollection) -> Vec<String> {
        classes
            .iter()
            .map(|class| class.dxf_name.to_ascii_uppercase())
            .collect()
    }

    fn layer_filter_document() -> CadDocument {
        use crate::objects::{ClassObject, ClassObjectData, LayerFilter, ObjectType};

        let mut document = CadDocument::new();
        let mut filter = ClassObject::new(ClassObjectData::LayerFilter(LayerFilter {
            names: vec!["WALLS".into()],
        }));
        filter.handle = document.allocate_handle();
        document
            .objects
            .insert(filter.handle, ObjectType::ClassObject(filter));
        document
    }

    #[test]
    fn legacy_class_table_keeps_the_classes_objects_are_written_under() {
        let mut document = layer_filter_document();
        document.version = DxfVersion::AC1024;
        let mut legacy = document.classes.clone();
        legacy.retain_legacy_dwg_classes();
        assert!(!legacy.contains("LAYERFILTER"));

        prepare_legacy_classes(&mut document);

        // The legacy profile first, then the class the layer filter needs.
        let mut expected = class_names(&legacy);
        expected.push("LAYERFILTER".to_string());
        assert_eq!(class_names(&document.classes), expected);
    }

    #[test]
    fn legacy_write_keeps_class_registered_objects() {
        use crate::objects::{ClassObjectData, ObjectType};

        let mut document = layer_filter_document();
        document.version = DxfVersion::AC1024;
        let bytes = DwgWriter::write_to_vec(&document).unwrap();
        let decoded = crate::io::dwg::DwgReader::from_stream(Cursor::new(bytes))
            .read()
            .unwrap();

        let filters: Vec<_> = decoded
            .objects
            .values()
            .filter_map(|object| match object {
                ObjectType::ClassObject(object) => match &object.data {
                    ClassObjectData::LayerFilter(filter) => Some(filter.names.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(filters, [vec!["WALLS".to_string()]]);
    }

    #[test]
    fn same_version_legacy_write_keeps_the_source_class_table() {
        let mut document = CadDocument::new();
        document.version = DxfVersion::AC1024;
        document.dwg_source_version = Some(DxfVersion::AC1024);

        let bytes = DwgWriter::write_to_vec(&document).unwrap();
        let decoded = crate::io::dwg::DwgReader::from_stream(Cursor::new(bytes))
            .read()
            .unwrap();

        assert_eq!(
            class_names(&decoded.classes),
            class_names(&document.classes)
        );
        for class in document.classes.iter() {
            assert_eq!(
                decoded
                    .classes
                    .get_by_name(&class.dxf_name)
                    .map(|c| c.class_number),
                Some(class.class_number),
                "{} was renumbered",
                class.dxf_name
            );
        }
    }

    #[test]
    fn object_without_its_class_gets_it_declared_instead_of_written_as_class_500() {
        use crate::objects::{ClassObjectData, ObjectType};

        let mut document = layer_filter_document();
        document.version = DxfVersion::AC1024;
        document.dwg_source_version = Some(DxfVersion::AC1024);
        let mut classes = crate::classes::DxfClassCollection::new();
        for class in document.classes.iter() {
            if !class.dxf_name.eq_ignore_ascii_case("LAYERFILTER") {
                classes.push_preserving(class.clone());
            }
        }
        let numbers: Vec<_> = classes
            .iter()
            .map(|class| (class.dxf_name.clone(), class.class_number))
            .collect();
        document.classes = classes;
        let source_objects = document.objects.len();

        let bytes = DwgWriter::write_to_vec(&document).unwrap();
        let decoded = crate::io::dwg::DwgReader::from_stream(Cursor::new(bytes))
            .read()
            .unwrap();

        assert_eq!(decoded.objects.len(), source_objects);
        assert!(decoded.classes.contains("LAYERFILTER"));
        for (name, number) in numbers {
            assert_eq!(
                decoded.classes.get_by_name(&name).map(|c| c.class_number),
                Some(number)
            );
        }
        assert!(decoded.objects.values().any(|object| matches!(
            object,
            ObjectType::ClassObject(o)
                if matches!(&o.data, ClassObjectData::LayerFilter(f) if f.names == ["WALLS"])
        )));
    }

    #[test]
    fn test_validate_version_r2007_ok() {
        assert!(validate_version(DxfVersion::AC1021).is_ok());
    }

    #[test]
    fn test_validate_version_unknown_rejected() {
        let result = validate_version(DxfVersion::Unknown);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_version_r2000_ok() {
        assert!(validate_version(DxfVersion::AC1015).is_ok());
    }

    #[test]
    fn test_validate_version_r2004_ok() {
        assert!(validate_version(DxfVersion::AC1018).is_ok());
    }

    #[test]
    fn test_validate_version_r2010_ok() {
        assert!(validate_version(DxfVersion::AC1024).is_ok());
    }

    #[test]
    fn class_metadata_matches_emitted_records() {
        let document = CadDocument::with_version(DxfVersion::AC1032);
        let action_param = document
            .classes
            .get_by_name("ACDBASSOCCOMPOUNDACTIONPARAM")
            .expect("action parameter class");
        let point_ref = document
            .classes
            .get_by_name("ACDBASSOCOSNAPPOINTREFACTIONPARAM")
            .expect("point reference class");
        assert!(!action_param.was_zombie);
        assert!(!point_ref.was_zombie);

        let (_, _, _, _, counts, complete) = DwgObjectWriter::new(&document)
            .expect("object writer")
            .write_with_class_metadata();
        let classes = reconciled_classes(&document, &counts, complete);
        let by_name = |name: &str| {
            classes
                .iter()
                .find(|class| class.dxf_name.eq_ignore_ascii_case(name))
                .expect("class entry")
        };

        assert!(by_name("ACDBASSOCCOMPOUNDACTIONPARAM").was_zombie);
        assert!(by_name("ACDBASSOCOSNAPPOINTREFACTIONPARAM").was_zombie);
        assert!(by_name("ACDBDICTIONARYWDFLT").instance_count > 0);
    }

    #[test]
    fn output_copy_repairs_associative_hatch_reactors() {
        use crate::entities::{BoundaryPath, Circle, EntityType, Hatch};

        let mut document = CadDocument::with_version(DxfVersion::AC1032);
        let boundary = document
            .add_entity(EntityType::Circle(Circle::new()))
            .expect("boundary");
        let mut hatch = Hatch::solid();
        hatch.is_associative = true;
        let mut path = BoundaryPath::new();
        path.boundary_handles.push(boundary);
        hatch.paths.push(path);
        let hatch_handle = document
            .add_entity(EntityType::Hatch(Box::new(hatch)))
            .expect("hatch");

        let mut prepared = std::borrow::Cow::Borrowed(&document);
        prepare_database_references(&mut prepared);

        assert!(document
            .get_entity(boundary)
            .unwrap()
            .common()
            .reactors
            .is_empty());
        assert!(prepared
            .get_entity(boundary)
            .unwrap()
            .common()
            .reactors
            .contains(&hatch_handle));
    }

    #[test]
    fn output_copy_synchronizes_layout_dictionary_names() {
        use crate::objects::ObjectType;

        let mut document = CadDocument::with_version(DxfVersion::AC1032);
        let dictionary_handle = document.header.acad_layout_dict_handle;
        let layout_handle = match document.objects.get(&dictionary_handle) {
            Some(ObjectType::Dictionary(dictionary)) => dictionary.entries[0].1,
            _ => panic!("layout dictionary"),
        };
        if let Some(ObjectType::Layout(layout)) = document.objects.get_mut(&layout_handle) {
            layout.name = "Renamed".to_string();
        }

        let mut prepared = std::borrow::Cow::Borrowed(&document);
        prepare_database_references(&mut prepared);

        let dictionary = match prepared.objects.get(&dictionary_handle) {
            Some(ObjectType::Dictionary(dictionary)) => dictionary,
            _ => panic!("layout dictionary"),
        };
        assert_eq!(dictionary.get("Renamed"), Some(layout_handle));
    }

    #[test]
    fn same_version_roundtrip_preserves_non_entity_data_store_section() {
        use crate::io::dwg::DwgReader;
        use crate::objects::ObjectType;
        use std::sync::Arc;

        let mut document = CadDocument::with_version(DxfVersion::AC1032);
        let layout_handle = document
            .objects
            .iter()
            .find_map(|(handle, object)| matches!(object, ObjectType::Layout(_)).then_some(*handle))
            .expect("default layout");
        document.dwg_source_version = Some(DxfVersion::AC1032);
        document.dwg_data_store_handles.insert(layout_handle);
        document.raw_acds_data = Some(Arc::new(build_acds_prototype(&[])));

        let bytes = DwgWriter::write_to_vec(&document).expect("write drawing");
        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let roundtripped = reader.read().expect("read drawing");

        assert!(roundtripped.raw_acds_data.is_some());
        assert!(roundtripped.dwg_data_store_handles.contains(&layout_handle));
    }

    #[test]
    fn test_build_template() {
        let t = build_template(&[], 1).unwrap();
        assert_eq!(t.len(), 4);
        assert_eq!(t, [0, 0, 1, 0]);
    }

    #[test]
    fn test_build_template_with_description() {
        let t = build_template(b"metric", 1).unwrap();
        assert_eq!(&t[..2], &6i16.to_le_bytes());
        assert_eq!(&t[2..8], b"metric");
        assert_eq!(&t[8..], &1i16.to_le_bytes());
        assert!(build_template(&[], 2).is_err());
    }

    #[test]
    fn test_build_obj_free_space() {
        let doc = CadDocument::new();
        let data = build_obj_free_space(DxfVersion::AC1015, &doc, 42);
        // Int32(0) + UInt32(42) + 8 date + UInt32(0) + 1 + 32
        assert_eq!(data.len(), 4 + 4 + 8 + 4 + 1 + 32);
        // Check handle count at offset 4
        let count = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        assert_eq!(count, 42);
    }

    #[test]
    fn test_build_file_dep_list() {
        let d = build_file_dep_list();
        assert_eq!(d.len(), 8);
    }

    #[test]
    fn test_build_rev_history() {
        let d = build_rev_history();
        assert_eq!(d.len(), 16);
    }

    #[test]
    fn test_build_summary_info_ac18() {
        let d = build_summary_info(
            DxfVersion::AC1018,
            &SummaryInfo::default(),
            encoding_rs::WINDOWS_1252.into(),
        );
        // 8 × 3 bytes (u16(1) + ANSI null) + 8 + 16 + 2 + 8 = 58
        assert_eq!(d.len(), 58);
        assert_eq!(u16::from_le_bytes([d[0], d[1]]), 1);
        assert_eq!(d[2], 0);
        // Next string starts at offset 3
        assert_eq!(u16::from_le_bytes([d[3], d[4]]), 1);
    }

    #[test]
    fn test_build_summary_info_ac21() {
        let d = build_summary_info(
            DxfVersion::AC1021,
            &SummaryInfo::default(),
            encoding_rs::WINDOWS_1252.into(),
        );
        // 8 × 4 bytes (u16(1) + UTF-16LE null) + 8 + 16 + 2 + 8 = 66
        assert_eq!(d.len(), 66);
        // First string: u16(1) + 00 00
        assert_eq!(u16::from_le_bytes([d[0], d[1]]), 1);
        assert_eq!(d[2], 0);
        assert_eq!(d[3], 0);
        // Next string starts at offset 4
        assert_eq!(u16::from_le_bytes([d[4], d[5]]), 1);
    }

    #[test]
    fn test_build_summary_info_writes_properties() {
        let info = SummaryInfo {
            title: "Kanal S\u{fc}d".into(),
            custom_properties: vec![
                ("Plan".into(), "B-1".into()),
                (String::new(), String::new()),
            ],
            ..SummaryInfo::default()
        };
        // R2004: drawing code page, one byte per character
        let d = build_summary_info(DxfVersion::AC1018, &info, encoding_rs::WINDOWS_1252.into());
        assert_eq!(u16::from_le_bytes([d[0], d[1]]), 10);
        assert_eq!(&d[2..12], b"Kanal S\xfcd\0");
        // Seven empty strings, 24 bytes of timers, then one property (the empty pair is skipped)
        let count_at = 12 + 7 * 3 + 24;
        assert_eq!(u16::from_le_bytes([d[count_at], d[count_at + 1]]), 1);
        assert_eq!(&d[count_at + 2..count_at + 9], b"\x05\0Plan\0");
        assert_eq!(d.len(), count_at + 2 + 7 + 6 + 8);
        // R2007+: UTF-16LE, count in code units
        let d = build_summary_info(DxfVersion::AC1021, &info, encoding_rs::WINDOWS_1252.into());
        assert_eq!(u16::from_le_bytes([d[0], d[1]]), 10);
        assert_eq!(u16::from_le_bytes([d[16], d[17]]), 0xfc);
    }

    #[test]
    fn test_write_to_vec_r2000() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
        let bytes = result.unwrap();
        // AC15 file header magic: "AC1015"
        assert!(bytes.len() > 100);
        let magic = std::str::from_utf8(&bytes[0..6]).unwrap_or("");
        assert_eq!(magic, "AC1015");
    }

    #[test]
    fn test_write_to_vec_r2004() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1018;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
        let bytes = result.unwrap();
        assert!(bytes.len() > 0x100);
        // AC18 magic at offset 0
        let magic = std::str::from_utf8(&bytes[0..6]).unwrap_or("");
        assert_eq!(magic, "AC1018");
    }

    #[test]
    fn test_write_to_vec_r2010() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1024;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
        let bytes = result.unwrap();
        assert!(bytes.len() > 0x100);
    }

    #[test]
    fn test_write_to_vec_r2013() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1027;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
    }

    #[test]
    fn test_write_to_vec_r2018() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1032;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
    }

    #[test]
    fn test_write_to_vec_r2007() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1021;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok(), "AC1021 writing should succeed");
        let bytes = result.unwrap();
        assert!(
            bytes.len() > 0x480,
            "AC1021 file should be larger than header"
        );
        let magic = std::str::from_utf8(&bytes[0..6]).unwrap_or("");
        assert_eq!(magic, "AC1021");
    }

    #[test]
    fn test_uses_ac21_format() {
        assert!(uses_ac21_format(DxfVersion::AC1021));
        assert!(!uses_ac21_format(DxfVersion::AC1018));
        assert!(!uses_ac21_format(DxfVersion::AC1024));
        assert!(!uses_ac21_format(DxfVersion::AC1015));
    }

    #[test]
    fn test_write_to_vec_r14() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1014;
        let result = DwgWriter::write_to_vec(&doc);
        assert!(result.is_ok());
        let bytes = result.unwrap();
        let magic = std::str::from_utf8(&bytes[0..6]).unwrap_or("");
        assert_eq!(magic, "AC1014");
    }

    #[test]
    fn test_roundtrip_file_write() {
        let doc = CadDocument::new();
        let mut doc2 = doc.clone();
        doc2.version = DxfVersion::AC1015;

        let bytes = DwgWriter::write_to_vec(&doc2).unwrap();
        // Verify non-trivial output
        assert!(bytes.len() > 200, "DWG file should be non-trivial");
    }

    #[test]
    fn test_pre_r2013_write_uses_legacy_document_profile() {
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;

        let bytes = DwgWriter::write_to_vec(&doc).unwrap();
        let mut reader = crate::io::dwg::DwgReader::from_stream(std::io::Cursor::new(bytes));
        let decoded = reader.read().unwrap();

        // Mirrors the compact profile in validated R2000 fixtures.
        let mut expected = doc.classes.clone();
        expected.retain_legacy_dwg_classes();
        assert_eq!(decoded.classes.len(), expected.len());
        // 13 and, AWE (T738), the two style dictionaries with a `Standard` each.
        assert_eq!(decoded.objects.len(), 17);
        let count = |wanted: fn(&crate::objects::ObjectType) -> bool| {
            decoded.objects.values().filter(|o| wanted(o)).count()
        };
        use crate::objects::ObjectType;
        assert_eq!(count(|o| matches!(o, ObjectType::TableStyle(_))), 1);
        assert_eq!(count(|o| matches!(o, ObjectType::MultiLeaderStyle(_))), 1);
        assert_eq!(count(|o| matches!(o, ObjectType::XRecord(_))), 0);
    }

    #[test]
    fn test_prepare_header_syncs_null_handles() {
        // Simulate the bug: create a document and zero out all header handles
        // (as would happen after reading a DWG with a broken header reader).
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;

        // Save correct handles for later verification
        let correct_block_control = doc.block_records.handle();
        let correct_layer_control = doc.layers.handle();
        let correct_style_control = doc.text_styles.handle();
        let correct_ltype_control = doc.line_types.handle();
        let correct_view_control = doc.views.handle();
        let correct_ucs_control = doc.ucss.handle();
        let correct_vport_control = doc.vports.handle();
        let correct_appid_control = doc.app_ids.handle();
        let correct_dimstyle_control = doc.dim_styles.handle();
        let correct_root_dict = doc.header.named_objects_dict_handle;

        // Zero out all header handles (simulate the reader bug)
        doc.header.block_control_handle = Handle::NULL;
        doc.header.layer_control_handle = Handle::NULL;
        doc.header.style_control_handle = Handle::NULL;
        doc.header.linetype_control_handle = Handle::NULL;
        doc.header.view_control_handle = Handle::NULL;
        doc.header.ucs_control_handle = Handle::NULL;
        doc.header.vport_control_handle = Handle::NULL;
        doc.header.appid_control_handle = Handle::NULL;
        doc.header.dimstyle_control_handle = Handle::NULL;
        doc.header.named_objects_dict_handle = Handle::NULL;
        doc.header.acad_group_dict_handle = Handle::NULL;
        doc.header.acad_mlinestyle_dict_handle = Handle::NULL;
        doc.header.acad_layout_dict_handle = Handle::NULL;
        doc.header.bylayer_linetype_handle = Handle::NULL;
        doc.header.byblock_linetype_handle = Handle::NULL;
        doc.header.continuous_linetype_handle = Handle::NULL;
        doc.header.current_layer_handle = Handle::NULL;
        doc.header.current_text_style_handle = Handle::NULL;
        doc.header.current_dimstyle_handle = Handle::NULL;
        doc.header.current_linetype_handle = Handle::NULL;

        // prepare_header should sync all handles from document objects
        let handle_map = vec![(1u64, 0u32), (2, 100), (3, 200)]; // dummy
        let prepared = prepare_header(&doc, &handle_map, &None);

        // Table control handles must be synced from the actual table objects
        assert_eq!(
            prepared.block_control_handle, correct_block_control,
            "block_control_handle should be synced from block_records.handle()"
        );
        assert_eq!(
            prepared.layer_control_handle, correct_layer_control,
            "layer_control_handle should be synced from layers.handle()"
        );
        assert_eq!(
            prepared.style_control_handle, correct_style_control,
            "style_control_handle should be synced from text_styles.handle()"
        );
        assert_eq!(
            prepared.linetype_control_handle, correct_ltype_control,
            "linetype_control_handle should be synced from line_types.handle()"
        );
        assert_eq!(
            prepared.view_control_handle, correct_view_control,
            "view_control_handle should be synced from views.handle()"
        );
        assert_eq!(
            prepared.ucs_control_handle, correct_ucs_control,
            "ucs_control_handle should be synced from ucss.handle()"
        );
        assert_eq!(
            prepared.vport_control_handle, correct_vport_control,
            "vport_control_handle should be synced from vports.handle()"
        );
        assert_eq!(
            prepared.appid_control_handle, correct_appid_control,
            "appid_control_handle should be synced from app_ids.handle()"
        );
        assert_eq!(
            prepared.dimstyle_control_handle, correct_dimstyle_control,
            "dimstyle_control_handle should be synced from dim_styles.handle()"
        );

        // Root dictionary must be found
        assert_eq!(
            prepared.named_objects_dict_handle, correct_root_dict,
            "named_objects_dict_handle should be found by scanning objects"
        );
        assert!(
            !prepared.named_objects_dict_handle.is_null(),
            "named_objects_dict_handle must not be NULL"
        );

        // Dict handles from root dict entries must be resolved
        assert!(
            !prepared.acad_group_dict_handle.is_null(),
            "acad_group_dict_handle must be resolved from root dict"
        );
        assert!(
            !prepared.acad_mlinestyle_dict_handle.is_null(),
            "acad_mlinestyle_dict_handle must be resolved from root dict"
        );
        assert!(
            !prepared.acad_layout_dict_handle.is_null(),
            "acad_layout_dict_handle must be resolved from root dict"
        );

        // Linetype handles must be resolved
        assert!(
            !prepared.bylayer_linetype_handle.is_null(),
            "bylayer_linetype_handle must be resolved"
        );
        assert!(
            !prepared.byblock_linetype_handle.is_null(),
            "byblock_linetype_handle must be resolved"
        );
        assert!(
            !prepared.continuous_linetype_handle.is_null(),
            "continuous_linetype_handle must be resolved"
        );

        // Current style handles must be resolved
        assert!(
            !prepared.current_layer_handle.is_null(),
            "current_layer_handle must be resolved"
        );
        assert!(
            !prepared.current_text_style_handle.is_null(),
            "current_text_style_handle must be resolved"
        );
        assert!(
            !prepared.current_dimstyle_handle.is_null(),
            "current_dimstyle_handle must be resolved"
        );
        assert!(
            !prepared.current_linetype_handle.is_null(),
            "current_linetype_handle must be resolved (default to ByLayer)"
        );
    }

    #[test]
    fn test_prepare_header_prefers_dictionary_standard_mlinestyle() {
        let mut doc = CadDocument::new();
        let dictionary_standard = doc.header.current_multiline_style_handle;
        let orphan_handle = (1..dictionary_standard.value())
            .map(Handle::new)
            .find(|handle| !doc.objects.contains_key(handle))
            .expect("an unused lower handle");
        let mut orphan = crate::objects::MLineStyle::standard();
        orphan.handle = orphan_handle;
        doc.objects.insert(
            orphan_handle,
            crate::objects::ObjectType::MLineStyle(orphan),
        );
        doc.header.current_multiline_style_handle = Handle::NULL;

        let prepared = prepare_header(&doc, &[], &None);

        assert_eq!(
            prepared.current_multiline_style_handle, dictionary_standard,
            "the ACAD_MLINESTYLE dictionary entry should be authoritative"
        );
    }

    #[test]
    fn test_prepare_header_mlinestyle_recovery_is_deterministic() {
        let mut doc = CadDocument::new();
        let dictionary_handle = doc.header.acad_mlinestyle_dict_handle;
        let original_standard = doc.header.current_multiline_style_handle;
        let recovery_handle = (1..original_standard.value())
            .map(Handle::new)
            .find(|handle| !doc.objects.contains_key(handle))
            .expect("an unused lower handle");
        let mut recovery = crate::objects::MLineStyle::standard();
        recovery.handle = recovery_handle;
        doc.objects.insert(
            recovery_handle,
            crate::objects::ObjectType::MLineStyle(recovery),
        );
        let crate::objects::ObjectType::Dictionary(dictionary) = doc
            .objects
            .get_mut(&dictionary_handle)
            .expect("ACAD_MLINESTYLE dictionary")
        else {
            panic!("ACAD_MLINESTYLE handle should reference a dictionary");
        };
        dictionary
            .entries
            .retain(|(name, _)| !name.eq_ignore_ascii_case("Standard"));
        doc.header.current_multiline_style_handle = Handle::NULL;

        let prepared = prepare_header(&doc, &[], &None);

        assert_eq!(prepared.current_multiline_style_handle, recovery_handle);
    }

    #[test]
    fn test_prepare_header_null_handles_write_produces_valid_dwg() {
        // Simulate bug and verify the written DWG file is still valid
        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;

        // Zero out all header handles
        doc.header.block_control_handle = Handle::NULL;
        doc.header.layer_control_handle = Handle::NULL;
        doc.header.named_objects_dict_handle = Handle::NULL;

        // Writing should succeed (prepare_header syncs handles)
        let result = DwgWriter::write_to_vec(&doc);
        assert!(
            result.is_ok(),
            "Writing with NULL headers should succeed after sync"
        );
        let bytes = result.unwrap();
        assert!(bytes.len() > 200, "Output should be non-trivial");
    }

    // ── File-level DWG roundtrip tests for 3DSOLID / REGION / BODY ──

    fn make_sat_sample() -> &'static str {
        include_str!("../../../examples/entity_atlas_assets/region.sat")
    }

    /// Write a Solid3D with SAT data to DWG R2000, read back, verify SAT preserved.
    #[test]
    fn test_roundtrip_solid3d_r2000() {
        use crate::entities::solid3d::Solid3D;
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;
        let solid = Solid3D::from_sat(make_sat_sample());
        let _ = doc.add_entity(EntityType::Solid3D(solid));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2000 should succeed");
        assert!(bytes.len() > 200);

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2000 should succeed");

        let solids: Vec<&Solid3D> = doc2
            .entities()
            .filter_map(|e| {
                if let EntityType::Solid3D(s) = e {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(solids.len(), 1, "should have exactly one Solid3D");
        assert!(!solids[0].acis_data.is_binary, "R2000 should use SAT text");
        assert!(
            solids[0].acis_data.sat_data.contains("body"),
            "SAT data must contain 'body'"
        );
        assert!(
            solids[0].acis_data.sat_data.contains("plane-surface"),
            "SAT data must contain 'plane-surface'"
        );
    }

    /// Write a Solid3D with SAT data to DWG R2004, read back, verify SAT preserved.
    #[test]
    fn test_roundtrip_solid3d_r2004() {
        use crate::entities::solid3d::Solid3D;
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1018;
        let solid = Solid3D::from_sat(make_sat_sample());
        let _ = doc.add_entity(EntityType::Solid3D(solid));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2004 should succeed");
        assert!(bytes.len() > 200);

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2004 should succeed");

        let solids: Vec<&Solid3D> = doc2
            .entities()
            .filter_map(|e| {
                if let EntityType::Solid3D(s) = e {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(solids.len(), 1, "should have exactly one Solid3D");
        // AWE (T277): a body that did not come from this library (here a
        // `Reference ASM` SAT file) stays encrypted SAT text (modeler version
        // 1) in R2004; only library-built bodies take the SAB path there.
        assert!(
            !solids[0].acis_data.is_binary,
            "R2004 keeps a foreign body as SAT text"
        );
        assert!(solids[0].acis_data.sat_data.contains("plane-surface"));
        assert_eq!(solids[0].acis_data.parse().unwrap().bodies().len(), 1);
    }

    /// Write a Solid3D with SAT data to DWG R2007 (SAB binary format), read back.
    #[test]
    fn test_roundtrip_solid3d_r2007() {
        use crate::entities::solid3d::Solid3D;
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1021;
        let solid = Solid3D::from_sat(make_sat_sample());
        let _ = doc.add_entity(EntityType::Solid3D(solid));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2007 should succeed");
        assert!(bytes.len() > 200);

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2007 should succeed");

        let solids: Vec<&Solid3D> = doc2
            .entities()
            .filter_map(|e| {
                if let EntityType::Solid3D(s) = e {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(solids.len(), 1, "should have exactly one Solid3D");
        // R2007 should use SAT text format since we provided SAT text —
        // the version in acis_data controls what's written, not the DWG version alone.
        assert!(solids[0].acis_data.has_data(), "should have ACIS data");
    }

    /// Write a Region with SAT data to DWG R2000, read back.
    #[test]
    fn test_roundtrip_region_r2000() {
        use crate::entities::solid3d::Region;
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1015;
        let region = Region::from_sat(make_sat_sample());
        let _ = doc.add_entity(EntityType::Region(region));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2000 should succeed");

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2000 should succeed");

        let regions: Vec<&Region> = doc2
            .entities()
            .filter_map(|e| {
                if let EntityType::Region(r) = e {
                    Some(r)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(regions.len(), 1, "should have exactly one Region");
        assert!(regions[0].acis_data.sat_data.contains("body"));
    }

    /// Write a Body with SAT data to DWG R2004, read back.
    #[test]
    fn test_roundtrip_body_r2004() {
        use crate::entities::solid3d::Body;
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1018;
        let body = Body::from_sat(make_sat_sample());
        let _ = doc.add_entity(EntityType::Body(body));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2004 should succeed");

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2004 should succeed");

        let bodies: Vec<&Body> = doc2
            .entities()
            .filter_map(|e| {
                if let EntityType::Body(b) = e {
                    Some(b)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(bodies.len(), 1, "should have exactly one Body");
        assert_eq!(bodies[0].acis_data.parse().unwrap().bodies().len(), 1);
    }

    /// Write multiple ACIS entities to a single DWG at R2010, read back all three.
    #[test]
    fn test_roundtrip_mixed_acis_r2010() {
        use crate::entities::solid3d::{Body, Region, Solid3D};
        use crate::entities::EntityType;
        use crate::io::dwg::DwgReader;

        let mut doc = CadDocument::new();
        doc.version = DxfVersion::AC1024;

        let _ = doc.add_entity(EntityType::Solid3D(Solid3D::from_sat(make_sat_sample())));
        let _ = doc.add_entity(EntityType::Region(Region::from_sat(make_sat_sample())));
        let _ = doc.add_entity(EntityType::Body(Body::from_sat(make_sat_sample())));

        let bytes = DwgWriter::write_to_vec(&doc).expect("write R2010 should succeed");

        let mut reader = DwgReader::from_stream(std::io::Cursor::new(bytes));
        let doc2 = reader.read().expect("read R2010 should succeed");

        let n_solid = doc2
            .entities()
            .filter(|e| matches!(e, EntityType::Solid3D(_)))
            .count();
        let n_region = doc2
            .entities()
            .filter(|e| matches!(e, EntityType::Region(_)))
            .count();
        let n_body = doc2
            .entities()
            .filter(|e| matches!(e, EntityType::Body(_)))
            .count();
        assert_eq!(n_solid, 1, "should have 1 Solid3D");
        assert_eq!(n_region, 1, "should have 1 Region");
        assert_eq!(n_body, 1, "should have 1 Body");

        // Verify data integrity on each
        for e in doc2.entities() {
            match e {
                EntityType::Solid3D(s) => {
                    assert_eq!(s.acis_data.parse().unwrap().bodies().len(), 1)
                }
                EntityType::Region(r) => assert_eq!(r.acis_data.parse().unwrap().bodies().len(), 1),
                EntityType::Body(b) => assert_eq!(b.acis_data.parse().unwrap().bodies().len(), 1),
                _ => {}
            }
        }
    }

    fn constraint_group_document(version: DxfVersion) -> CadDocument {
        use crate::objects::{
            Assoc2dConstraintGroup, AssocAction, AssocConstraintNode, AssocConstraintNodeData,
            AssociativeData, AssociativeObject, ObjectType,
        };

        let mut document = CadDocument::new();
        document.version = version;
        let handle = document.allocate_handle();
        let owner = document.header.named_objects_dict_handle;
        document.objects.insert(
            handle,
            ObjectType::Associative(AssociativeObject {
                handle,
                owner,
                dxf_name: "ASSOC2DCONSTRAINTGROUP".to_string(),
                cpp_class_name: "AcDbAssoc2dConstraintGroup".to_string(),
                data: AssociativeData::ConstraintGroup(Assoc2dConstraintGroup {
                    action: AssocAction {
                        class_version: 2,
                        ..Default::default()
                    },
                    version: 2,
                    nodes: vec![
                        AssocConstraintNode {
                            status: 1,
                            connections: vec![7],
                            ..Default::default()
                        },
                        AssocConstraintNode {
                            node_id: 1,
                            class_name: "AcFixedConstraint".to_string(),
                            status: 3,
                            data: AssocConstraintNodeData::Geometrical {
                                owner_id: 0,
                                is_implied: false,
                                is_active: true,
                            },
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }),
                ..Default::default()
            }),
        );
        document
    }

    fn constraint_group_of(document: &CadDocument) -> &crate::objects::Assoc2dConstraintGroup {
        use crate::objects::{AssociativeData, AssociativeObject, ObjectType};
        document
            .objects
            .values()
            .find_map(|object| match object {
                ObjectType::Associative(AssociativeObject {
                    data: AssociativeData::ConstraintGroup(group),
                    ..
                }) => Some(group),
                _ => None,
            })
            .expect("constraint group should round-trip")
    }

    #[test]
    fn constraint_group_below_r2013_round_trips_without_serialized_root() {
        use crate::objects::{AssocConstraintNode, AssocConstraintNodeData};
        use crate::DwgReader;
        use std::io::Cursor;

        let document = constraint_group_document(DxfVersion::AC1018);
        let decoded = DwgReader::from_stream(Cursor::new(
            DwgWriter::write_to_vec(&document).expect("write DWG"),
        ))
        .read()
        .expect("read DWG");
        let group = constraint_group_of(&decoded);

        assert_eq!(group.nodes.len(), 2);
        assert_eq!(
            group.nodes[0],
            AssocConstraintNode::default(),
            "pre-R2013 layouts serialize no root node; the reader rebuilds a placeholder"
        );
        assert_eq!(group.nodes[1].node_id, 1);
        assert_eq!(group.nodes[1].class_name, "AcFixedConstraint");
        assert_eq!(group.nodes[1].status, 3);
        assert!(matches!(
            group.nodes[1].data,
            AssocConstraintNodeData::Geometrical {
                is_active: true,
                ..
            }
        ));
    }

    #[test]
    fn constraint_group_r2013_plus_round_trips_with_serialized_root() {
        use crate::objects::AssocConstraintNodeData;
        use crate::DwgReader;
        use std::io::Cursor;

        let document = constraint_group_document(DxfVersion::AC1032);
        let decoded = DwgReader::from_stream(Cursor::new(
            DwgWriter::write_to_vec(&document).expect("write DWG"),
        ))
        .read()
        .expect("read DWG");
        let group = constraint_group_of(&decoded);

        assert_eq!(group.nodes.len(), 2);
        assert_eq!(group.nodes[0].node_id, 0);
        assert_eq!(group.nodes[0].status, 1);
        assert_eq!(group.nodes[0].connections, vec![7]);
        assert_eq!(group.nodes[1].class_name, "AcFixedConstraint");
        assert_eq!(group.nodes[1].status, 3);
        assert!(matches!(
            group.nodes[1].data,
            AssocConstraintNodeData::Geometrical {
                is_active: true,
                ..
            }
        ));
    }

    /// AWE (T632): a polyline with `count` vertices whose round-trip record
    /// holds `ids` (`declared` as the leading count), as a 2004 save keeps it.
    fn vertex_identifier_case(count: usize, declared: i32, ids: &[i32]) -> (CadDocument, Handle) {
        use crate::entities::{EntityType, LwPolyline, LwVertex};
        use crate::objects::{ObjectType, XRecordEntry, XRecordValue};
        let mut doc = CadDocument::new();
        let mut polyline = LwPolyline::new();
        for i in 0..count {
            polyline.add_vertex(LwVertex::from_coords(i as f64 * 10.0, (i % 2) as f64));
        }
        let owner = doc.add_entity(EntityType::LwPolyline(polyline)).unwrap();
        let record = doc.ensure_xrecord(owner, ROUNDTRIP_RECORD);
        let mut bytes = declared.to_le_bytes().to_vec();
        for id in ids {
            bytes.extend_from_slice(&id.to_le_bytes());
        }
        if let Some(ObjectType::XRecord(xrecord)) = doc.objects.get_mut(&record) {
            xrecord.entries = vec![
                XRecordEntry::string(102, VERTEX_IDENTIFIER_KEY),
                XRecordEntry::new(310, XRecordValue::Chunk(bytes)),
            ];
        }
        (doc, owner)
    }

    fn saved_polyline(
        doc: &mut CadDocument,
        version: DxfVersion,
        owner: Handle,
    ) -> (Vec<i32>, bool, CadDocument) {
        use crate::entities::EntityType;
        use crate::DwgReader;
        use std::io::Cursor;
        doc.version = version;
        let back = DwgReader::from_stream(Cursor::new(DwgWriter::write_to_vec(doc).unwrap()))
            .read()
            .unwrap();
        let Some(EntityType::LwPolyline(polyline)) = back.get_entity(owner) else {
            panic!("polyline {owner:?} read back");
        };
        let ids = polyline.vertices.iter().map(|v| v.vertex_id).collect();
        let has_record = roundtrip_record_of(&back, owner).is_some();
        (ids, has_record, back)
    }

    #[test]
    fn vertex_identifier_record_becomes_vertex_ids_on_r2010_plus_saves() {
        for version in [DxfVersion::AC1024, DxfVersion::AC1027, DxfVersion::AC1032] {
            let (mut doc, owner) = vertex_identifier_case(4, 5, &[0, 18, 19, 0]);
            let (ids, has_record, back) = saved_polyline(&mut doc, version, owner);
            assert_eq!(ids, vec![0, 18, 19, 0], "{version:?}");
            assert!(!has_record, "{version:?}: record dropped");
            assert_eq!(
                back.extension_dictionary_handle(owner),
                None,
                "{version:?}: empty extension dictionary dropped"
            );
            // The document being saved keeps its record (the save works on a copy).
            assert!(roundtrip_record_of(&doc, owner).is_some());
        }
    }

    #[test]
    fn vertex_identifier_record_stays_on_pre_r2010_saves_and_when_it_does_not_fit() {
        for version in [DxfVersion::AC1018, DxfVersion::AC1021] {
            let (mut doc, owner) = vertex_identifier_case(4, 5, &[0, 18, 19, 0]);
            let (ids, has_record, _) = saved_polyline(&mut doc, version, owner);
            assert_eq!(ids, vec![0, 18, 19, 0], "{version:?}: read from the record");
            assert!(has_record, "{version:?}: record kept");
        }
        // Five vertices now, the record still describes four: left as it is.
        let (mut doc, owner) = vertex_identifier_case(5, 5, &[0, 18, 19, 0]);
        let (ids, has_record, _) = saved_polyline(&mut doc, DxfVersion::AC1032, owner);
        assert_eq!(ids, vec![0; 5]);
        assert!(has_record);
        // Leading count that does not match the ids that follow.
        let (mut doc, owner) = vertex_identifier_case(4, 4, &[0, 18, 19, 0]);
        let (ids, has_record, _) = saved_polyline(&mut doc, DxfVersion::AC1032, owner);
        assert_eq!(ids, vec![0; 4]);
        assert!(has_record);
    }

    /// AWE (T742): the round-trip entries of `owner`, empty without a record.
    fn vertex_identifier_entries(
        doc: &CadDocument,
        owner: Handle,
    ) -> Vec<crate::objects::XRecordEntry> {
        doc.xrecord(owner, ROUNDTRIP_RECORD)
            .map(|record| record.entries.clone())
            .unwrap_or_default()
    }

    /// AWE (T742): a polyline with one vertex per id and no record.
    fn polyline_with_ids(ids: &[i32]) -> (CadDocument, Handle) {
        use crate::entities::{EntityType, LwPolyline, LwVertex};
        let mut doc = CadDocument::new();
        let mut polyline = LwPolyline::new();
        for (i, id) in ids.iter().enumerate() {
            let mut vertex = LwVertex::from_coords(i as f64 * 10.0, (i % 2) as f64);
            vertex.vertex_id = *id;
            polyline.add_vertex(vertex);
        }
        let owner = doc.add_entity(EntityType::LwPolyline(polyline)).unwrap();
        (doc, owner)
    }

    #[test]
    fn pre_r2010_saves_record_the_vertex_ids() {
        use crate::objects::{XRecordEntry, XRecordValue};
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            let (mut doc, owner) = polyline_with_ids(&[1, 2, 3, 4]);
            let (ids, has_record, mut back) = saved_polyline(&mut doc, version, owner);
            assert_eq!(ids, vec![1, 2, 3, 4], "{version:?}");
            assert!(has_record, "{version:?}");
            // The bytes of `cons5-ac1018.dwg`.
            let bytes = vec![5, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0];
            assert_eq!(
                vertex_identifier_entries(&back, owner),
                vec![
                    XRecordEntry::string(102, VERTEX_IDENTIFIER_KEY),
                    XRecordEntry::new(310, XRecordValue::Chunk(bytes)),
                ],
                "{version:?}"
            );
            // The save worked on a copy.
            assert!(roundtrip_record_of(&doc, owner).is_none());

            let (ids, has_record, _) = saved_polyline(&mut back, DxfVersion::AC1032, owner);
            assert_eq!(ids, vec![1, 2, 3, 4], "{version:?} to 2018");
            assert!(!has_record, "{version:?} to 2018");
        }
        // No ids, no record.
        let (mut doc, owner) = polyline_with_ids(&[0, 0, 0]);
        let (_, has_record, _) = saved_polyline(&mut doc, DxfVersion::AC1018, owner);
        assert!(!has_record);
    }

    #[test]
    fn the_recorded_ids_follow_the_vertices_and_keep_other_groups() {
        use crate::entities::EntityType;
        use crate::objects::{ObjectType, XRecordEntry};
        let other = vec![
            XRecordEntry::string(102, "OTHERGROUP"),
            XRecordEntry::int16(70, 3),
        ];
        let (mut doc, owner) = vertex_identifier_case(4, 5, &[1, 2, 3, 4]);
        let record = roundtrip_record_of(&doc, owner).unwrap();
        if let Some(ObjectType::XRecord(xrecord)) = doc.objects.get_mut(&record) {
            xrecord.entries.extend(other.iter().cloned());
        }
        let (ids, _, mut back) = saved_polyline(&mut doc, DxfVersion::AC1018, owner);
        assert_eq!(ids, vec![1, 2, 3, 4]);
        // One vertex less: the list is written again for three.
        if let Some(EntityType::LwPolyline(polyline)) = back.get_entity_mut(owner) {
            polyline.vertices.remove(1);
        }
        let (ids, _, down) = saved_polyline(&mut back, DxfVersion::AC1018, owner);
        assert_eq!(ids, vec![1, 3, 4]);
        let mut expected = encode_vertex_identifiers(&[1, 3, 4]);
        expected.extend(other.iter().cloned());
        assert_eq!(vertex_identifier_entries(&down, owner), expected);
        // 2018: the vertices win over the older list, the other group stays.
        let (ids, _, up) = saved_polyline(&mut back, DxfVersion::AC1032, owner);
        assert_eq!(ids, vec![1, 3, 4]);
        assert_eq!(vertex_identifier_entries(&up, owner), other);
    }

    #[test]
    fn a_long_vertex_id_list_is_split_and_read_back() {
        use crate::objects::XRecordValue;
        let long: Vec<i32> = (1..=100).collect();
        let (mut doc, owner) = polyline_with_ids(&long);
        let (ids, _, back) = saved_polyline(&mut doc, DxfVersion::AC1018, owner);
        assert_eq!(ids, long);
        let entries = vertex_identifier_entries(&back, owner);
        assert_eq!(entries.len(), 5, "key and 404 bytes in four values");
        for entry in &entries[1..] {
            assert!(matches!(&entry.value, XRecordValue::Chunk(chunk) if chunk.len() <= 127));
        }
    }

    #[test]
    fn vertex_identifier_group_leaves_the_rest_of_the_record() {
        use crate::objects::{ObjectType, XRecordEntry};
        let (mut doc, owner) = vertex_identifier_case(4, 5, &[5, 6, 0, 0]);
        let record = roundtrip_record_of(&doc, owner).unwrap();
        if let Some(ObjectType::XRecord(xrecord)) = doc.objects.get_mut(&record) {
            xrecord
                .entries
                .push(XRecordEntry::string(102, "OTHERGROUP"));
            xrecord.entries.push(XRecordEntry::int16(70, 3));
        }
        let (ids, has_record, back) = saved_polyline(&mut doc, DxfVersion::AC1032, owner);
        assert_eq!(ids, vec![5, 6, 0, 0]);
        assert!(has_record);
        let record = roundtrip_record_of(&back, owner).unwrap();
        let Some(ObjectType::XRecord(xrecord)) = back.objects.get(&record) else {
            panic!("record read back");
        };
        assert_eq!(
            xrecord.entries,
            vec![
                XRecordEntry::string(102, "OTHERGROUP"),
                XRecordEntry::int16(70, 3)
            ]
        );
    }
}
