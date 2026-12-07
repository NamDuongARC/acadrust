//! AWE (T275/E2): saving custom objects kept as source DWG bytes to another
//! DWG version.
//!
//! The reader keeps objects it cannot decode (unknown classes, AEC objects)
//! as the record bytes of the source file. Those bytes are only valid in the
//! source version: the common header (type code, size fields, EED strings,
//! data-store flag) and the string stream layout change between versions.
//!
//! A CAD host that saves an object whose application is not loaded keeps it
//! as a proxy: an `ACAD_PROXY_OBJECT` record whose common header is written
//! in the target version and whose body is the class data as it was filed,
//! tagged with the DWG version and maintenance release it was filed in. This
//! module does the same:
//!
//! - same version: the source bytes are written back unchanged;
//! - other version: the source record is split into its common header, class
//!   data bits, R2007+ string-stream bits and handle references; the writer
//!   emits a proxy object with the header re-encoded for the target and the
//!   class data bits unchanged;
//! - other version, R2007+ record saved as 2004 whose class data uses no
//!   string stream (AWE T563): the record is written as an object of its own
//!   class, header re-encoded for the target and class data bits unchanged,
//!   as the reference CAD application writes such objects;
//! - the object is left out only when it cannot be kept: no class entry to
//!   name it, a record that does not parse, or R2007+ string-stream data
//!   that an R13/R14 record has no place for (R2000/R2004 proxies carry it
//!   inline, AWE T545).
//!
//! [`CadDocument::custom_object_saves`] reports the outcome per object before
//! writing, so a host can warn the user.

use crate::document::CadDocument;
use crate::io::dwg::dwg_stream_readers::object_reader::{
    entities::read_proxy_payload, DwgObjectReader,
};
use crate::objects::{ObjectType, ProxyObjectReference, ProxyPayload};
use crate::types::{DxfVersion, Handle};

/// What a save to a given DWG version does with one custom object kept as
/// source bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomObjectSave {
    /// Same version as the source bytes: written back unchanged.
    Verbatim,
    /// Written as an `ACAD_PROXY_OBJECT` that carries the class data in the
    /// source format.
    Proxy,
    /// AWE (T563): written as an object of its own class in the target
    /// version, with the class data bits of the source record unchanged.
    /// Used for an R2007+ record saved as 2004 when its class data uses no
    /// string stream: the two versions file such data alike.
    Native,
    /// Left out of the saved file.
    Dropped(CustomObjectDropReason),
}

/// Why a custom object cannot be kept in a save to another version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomObjectDropReason {
    /// The class table has no entry for the object's class, so a proxy could
    /// not name it.
    NoClass,
    /// The source record does not parse as a DWG object record.
    Unreadable,
    /// The class data uses the R2007+ string stream, which an R13/R14
    /// proxy record has no place for (R2000/R2004 proxies carry it inline,
    /// AWE T545).
    TextStream,
    /// The target format (R12) has no non-graphical objects.
    NoObjects,
}

/// One custom object and what a save to a given version does with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomObjectReport {
    /// Object handle.
    pub handle: Handle,
    /// DXF class name.
    pub class_name: String,
    /// Outcome.
    pub save: CustomObjectSave,
}

/// A source object record split into the parts a proxy is built from.
pub(crate) struct RawObjectBody {
    pub reactors: Vec<Handle>,
    pub xdictionary: Option<Handle>,
    pub eed: Vec<(u64, Vec<u8>)>,
    pub payload: ProxyPayload,
    pub text: ProxyPayload,
    pub references: Vec<ProxyObjectReference>,
}

/// Split the record bytes `raw` read from a `source` DWG.
pub(crate) fn parse_raw_object(
    raw: &[u8],
    handle_bits: i64,
    source: DxfVersion,
) -> crate::error::Result<RawObjectBody> {
    let objects = DwgObjectReader::new(Vec::new(), source, Default::default())?;
    let (type_code, mut reader) = objects.read_raw_record(raw, handle_bits)?;
    let common = objects.read_common_non_entity_data(&mut reader, type_code);
    reader.check_error()?;
    let (payload, text, references) = read_proxy_payload(&mut reader, common.common.handle);
    reader.check_error()?;
    Ok(RawObjectBody {
        reactors: common.reactors.into_iter().map(Handle::from).collect(),
        xdictionary: common
            .xdictionary_handle
            .filter(|handle| *handle != 0)
            .map(Handle::from),
        eed: common.common.eed_raw,
        payload,
        text,
        references,
    })
}

/// The DWG format number a proxy names its data format with (the same
/// numbering the AuxHeader section uses for the file version).
pub(crate) fn proxy_data_format(source: DxfVersion) -> i32 {
    i32::from(crate::io::dwg::dwg_stream_writers::aux_header_writer::dwg_internal_version(source))
}

/// What saving one custom object to `target` does with it.
///
/// `source` is the version `raw` was read from; `None` means the bytes carry
/// no version and are written as they are (the writer's long-standing rule).
/// `native` allows [`CustomObjectSave::Native`] (objects of unknown classes;
/// AEC objects keep the proxy).
pub(crate) fn custom_object_save(
    document: &CadDocument,
    class_name: &str,
    raw: &[u8],
    handle_bits: i64,
    source: Option<DxfVersion>,
    target: DxfVersion,
    native: bool,
) -> CustomObjectSave {
    let Some(source) = source.filter(|source| *source != target) else {
        return CustomObjectSave::Verbatim;
    };
    if target == DxfVersion::AC1009 {
        return CustomObjectSave::Dropped(CustomObjectDropReason::NoObjects);
    }
    if !document.classes.contains(class_name) {
        return CustomObjectSave::Dropped(CustomObjectDropReason::NoClass);
    }
    let Ok(body) = parse_raw_object(raw, handle_bits, source) else {
        return CustomObjectSave::Dropped(CustomObjectDropReason::Unreadable);
    };
    // AWE (T545): an R2000/R2004 proxy carries R2007+ string data inline
    // after its class data, followed by the string size and a set bit (the
    // framing the reference CAD application writes, `write_proxy_object_fields`
    // since T293), so such objects are kept. Only R13/R14 targets, which have
    // no such framing, still leave them out.
    if target < DxfVersion::AC1015 && body.text.bit_count > 0 {
        return CustomObjectSave::Dropped(CustomObjectDropReason::TextStream);
    }
    // AWE (T563/E1-CLS): the reference CAD application reads a proxy of a
    // class it knows (`VLO-VL`, the Visual LISP data AutoLISP routines attach
    // to entities) by that class's own reader, and refuses an R2007 body in a
    // 2004 file: every such proxy became a zombie (`eOutOfRange`) and the
    // FIELD and TABLECONTENT records read after them failed with
    // `eWrongObjectType`, so the drawing needed RECOVER. When that application
    // saves such a drawing as 2004 it writes the object under its class, with
    // the class data bits of the 2007 record minus the trailing string-stream
    // flag; without string data the two versions file the class data alike.
    if native
        && source >= DxfVersion::AC1021
        && target == DxfVersion::AC1018
        && body.text.bit_count == 0
    {
        return CustomObjectSave::Native;
    }
    CustomObjectSave::Proxy
}

impl CadDocument {
    /// What a DWG save to `target` does with each custom object the reader
    /// kept as source bytes (unknown classes and AEC objects), in handle
    /// order.
    ///
    /// Saving to the source version writes every one back unchanged. Saving
    /// to another version keeps each as a proxy object (or, R2007+ to 2004
    /// without string data, as an object of its class) when it can, and
    /// leaves it out otherwise; see [`CustomObjectSave`].
    pub fn custom_object_saves(&self, target: DxfVersion) -> Vec<CustomObjectReport> {
        let mut reports: Vec<CustomObjectReport> = self
            .objects
            .values()
            .filter_map(|object| {
                let (handle, class_name, raw, handle_bits, source, native) = match object {
                    ObjectType::Unknown {
                        type_name,
                        handle,
                        raw_dwg_data: Some(raw),
                        raw_dwg_handle_bits,
                        raw_dwg_version,
                        ..
                    } => (
                        *handle,
                        type_name.as_str(),
                        raw.as_slice(),
                        *raw_dwg_handle_bits,
                        *raw_dwg_version,
                        true,
                    ),
                    ObjectType::Arch(value) => (
                        value.handle,
                        value.dxf_name.as_str(),
                        value.raw_dwg_data.as_deref()?,
                        value.raw_dwg_handle_bits,
                        value.raw_dwg_version,
                        false,
                    ),
                    _ => return None,
                };
                Some(CustomObjectReport {
                    handle,
                    class_name: class_name.to_string(),
                    save: custom_object_save(
                        self,
                        class_name,
                        raw,
                        handle_bits,
                        source,
                        target,
                        native,
                    ),
                })
            })
            .collect();
        reports.sort_by_key(|report| report.handle.value());
        reports
    }
}

/// AWE (T581): `true` when the source bytes of an unlisted record of fixed
/// type `type_code` filed in `source` are also a valid record of a `target`
/// file, so a save to `target` can write them back unchanged.
///
/// Such records (a symbol-table record its control does not list and AWE
/// cannot decode, an AcDbFontTableRecord) are only kept as bytes. The same
/// version always takes them. Of the other versions only R2013 (AC1027) and
/// R2018 (AC1032) file every fixed-type record alike: same record framing
/// (size, handle-stream size, object type), same common object data (the
/// R2013+ data-store bit) and the same table-record fields (the readers and
/// writers have no R2018 branch for them). Every other pair differs in the
/// framing or the common data, so the bytes are left out there. Class-based
/// type codes (500 and up) depend on the class table and are never moved.
pub(crate) fn unlisted_raw_record_portable(
    type_code: i16,
    source: DxfVersion,
    target: DxfVersion,
) -> bool {
    if source == target {
        return true;
    }
    let r2013_layout = |version| matches!(version, DxfVersion::AC1027 | DxfVersion::AC1032);
    (0..500).contains(&type_code) && r2013_layout(source) && r2013_layout(target)
}

/// AWE (T581): the record class an unlisted raw record of fixed type
/// `type_code` belongs to, as the DXF reference names the subclass, or
/// `DWG_OBJ_<code>` for another type.
pub(crate) fn unlisted_raw_record_class(type_code: i16) -> String {
    use crate::io::dwg::dwg_stream_readers::object_reader::common as types;
    match type_code {
        types::OBJ_FONT_TABLE_RECORD => "AcDbFontTableRecord",
        types::OBJ_BLOCK_HEADER => "AcDbBlockTableRecord",
        types::OBJ_LAYER => "AcDbLayerTableRecord",
        types::OBJ_STYLE => "AcDbTextStyleTableRecord",
        types::OBJ_LTYPE => "AcDbLinetypeTableRecord",
        types::OBJ_VIEW => "AcDbViewTableRecord",
        types::OBJ_UCS => "AcDbUCSTableRecord",
        types::OBJ_VPORT => "AcDbViewportTableRecord",
        types::OBJ_APPID => "AcDbRegAppTableRecord",
        types::OBJ_DIMSTYLE => "AcDbDimStyleTableRecord",
        _ => return format!("DWG_OBJ_{type_code}"),
    }
    .to_string()
}

impl CadDocument {
    /// AWE (T581): the unlisted records the reader kept only as source bytes
    /// (see [`is_unlisted_record`](Self::is_unlisted_record): symbol-table
    /// records their control does not list and that do not decode, the
    /// AcDbFontTableRecord records of [`font_table_records`](Self::font_table_records))
    /// that a DWG save to `target` leaves out, in handle order, each with its
    /// record class (`AcDbLayerTableRecord`, `AcDbFontTableRecord`,
    /// `DWG_OBJ_<code>`…).
    ///
    /// Empty for a save to the version the bytes were read from. A save to
    /// another version keeps them only between R2013 and R2018, which file
    /// these records alike; any other version change leaves them out, and a
    /// host should report them before it saves.
    pub fn unlisted_raw_records_dropped(&self, target: DxfVersion) -> Vec<(Handle, String)> {
        let mut dropped: Vec<(Handle, String)> = self
            .unlisted_records
            .iter()
            .filter(|handle| {
                !self.objects.contains_key(handle) && !self.entity_index.contains_key(handle)
            })
            .filter_map(|handle| {
                let (type_code, raw) = self.raw_records.get(&handle.value())?;
                (!unlisted_raw_record_portable(*type_code, raw.version, target))
                    .then(|| (*handle, unlisted_raw_record_class(*type_code)))
            })
            .collect();
        dropped.sort_unstable_by_key(|(handle, _)| handle.value());
        dropped
    }
}
