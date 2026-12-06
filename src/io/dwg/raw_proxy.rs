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
