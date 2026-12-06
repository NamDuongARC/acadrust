//! AWE (T275/E2): write a custom object kept as source DWG bytes as an
//! `ACAD_PROXY_OBJECT` when the save targets another version, or (AWE T563)
//! as an object of its own class when its class data needs no re-encoding.
//! See [`crate::io::dwg::raw_proxy`].

use super::{common, DwgObjectWriter};
use crate::io::dwg::raw_proxy::{
    custom_object_save, parse_raw_object, proxy_data_format, CustomObjectSave,
};
use crate::objects::ProxyObject;
use crate::types::{DxfVersion, Handle};

impl DwgObjectWriter<'_> {
    /// Whether a custom object read from `source` is written to this
    /// writer's target as a proxy, or (`native`, AWE T563) as an object of
    /// its own class.
    pub(super) fn raw_proxy_writable(
        &self,
        class_name: &str,
        raw: &[u8],
        handle_bits: i64,
        source: Option<DxfVersion>,
        native: bool,
    ) -> bool {
        matches!(
            custom_object_save(
                self.document,
                class_name,
                raw,
                handle_bits,
                source,
                self.dxf_version,
                native,
            ),
            CustomObjectSave::Proxy | CustomObjectSave::Native
        )
    }

    /// Write the source record `raw` of a custom object as a proxy object.
    ///
    /// `links` gives the reactors and extension dictionary from the document
    /// model when it keeps them (AEC objects); otherwise they come from the
    /// source record. Objects that cannot be kept are not written; the
    /// dictionaries that list them leave them out through
    /// `is_writable_object`. `native` allows writing the object under its own
    /// class instead ([`CustomObjectSave::Native`], AWE T563).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn write_raw_object_as_proxy(
        &mut self,
        handle: Handle,
        owner: Handle,
        class_name: &str,
        cpp_class_name: &str,
        raw: &[u8],
        handle_bits: i64,
        source: DxfVersion,
        links: Option<(&[Handle], Option<Handle>)>,
        native: bool,
    ) {
        let save = custom_object_save(
            self.document,
            class_name,
            raw,
            handle_bits,
            Some(source),
            self.dxf_version,
            native,
        );
        if !matches!(save, CustomObjectSave::Proxy | CustomObjectSave::Native) {
            return;
        }
        let Ok(body) = parse_raw_object(raw, handle_bits, source) else {
            return;
        };
        // AWE (T545): the C++ name picks the class when two share the DXF name.
        let class_id = self.class_type_code_of(class_name, cpp_class_name, 0);
        if class_id < 500 {
            return;
        }
        let (reactors, xdictionary) = match links {
            Some((reactors, xdictionary)) => (reactors.to_vec(), xdictionary),
            None => (body.reactors, body.xdictionary),
        };
        let xdictionary = xdictionary.filter(|dictionary| {
            !dictionary.is_null() && self.document.objects.contains_key(dictionary)
        });
        // EED kept by handle is written by the common-data writer; EED that
        // only the record carries is re-encoded for the target.
        let eed = if self.document.eed_by_handle.contains_key(&handle) {
            Vec::new()
        } else {
            self.transcode_source_eed(body.eed, source)
        };
        if save == CustomObjectSave::Native {
            // AWE (T563/E1-CLS): the record of its own class, as the reference
            // CAD application writes it: common header for the target, the
            // class data bits as filed, then the handle references. An R2004
            // record has no string-stream flag; the bit the R2007 record ends
            // its data with is not part of `payload`.
            self.write_complete_non_entity_data(
                class_id,
                handle,
                owner,
                &reactors,
                &xdictionary,
                eed,
                false,
            );
            self.write_payload_bits(&body.payload);
            self.write_proxy_references(&body.references);
            self.register_object(handle);
            return;
        }
        let dwg_version = proxy_data_format(source);
        // The maintenance release the bytes were filed in: the file header's
        // when they come from the drawing's own source file.
        let maintenance_version = if self.document.dwg_source_version == Some(source) {
            i32::from(self.document.maintenance_version)
        } else {
            i32::from(
                crate::io::dwg::dwg_stream_writers::aux_header_writer::dwg_maintenance_version(
                    source,
                ),
            )
        };
        let proxy = ProxyObject {
            handle,
            owner,
            reactors,
            xdictionary_handle: xdictionary,
            proxy_id: i32::from(common::OBJ_PROXY_OBJECT),
            class_id: i32::from(class_id),
            dxf_subclass: class_name.to_string(),
            version: (maintenance_version << 16) | (dwg_version & 0xffff),
            dwg_version,
            maintenance_version,
            from_dxf: false,
            payload: body.payload,
            text_payload: body.text,
            object_ids: body.references,
        };
        // The data-store section is only carried over to the source version,
        // so a proxy written elsewhere has no data-store record.
        self.write_complete_non_entity_data(
            common::OBJ_PROXY_OBJECT,
            proxy.handle,
            proxy.owner,
            &proxy.reactors,
            &proxy.xdictionary_handle,
            eed,
            false,
        );
        self.write_proxy_object_fields(&proxy);
    }

    /// Re-encode EED blocks read from a `source` record for this writer's
    /// target. Blocks keep their bytes within one string encoding (code page
    /// before R2007, UTF-16 from R2007); across it they are decoded and
    /// encoded again, and a block that does not decode is left out rather
    /// than written in the wrong encoding.
    fn transcode_source_eed(
        &self,
        eed: Vec<(u64, Vec<u8>)>,
        source: DxfVersion,
    ) -> Vec<(u64, Vec<u8>)> {
        let source_wide = source >= DxfVersion::AC1021;
        if source_wide == self.version.r2007_plus() {
            return eed;
        }
        eed.into_iter()
            .filter_map(|(app_handle, bytes)| {
                let values =
                    crate::io::dwg::eed_codec::decode_values(&bytes, source_wide, |handle| {
                        self.document
                            .layers
                            .iter()
                            .find(|layer| layer.handle.value() == handle)
                            .map(|layer| layer.name.clone())
                    })?;
                let application = self
                    .document
                    .app_ids
                    .iter()
                    .find(|app| app.handle.value() == app_handle)?;
                let mut record = crate::xdata::ExtendedDataRecord::new(application.name.clone());
                record.values = values;
                self.encode_xdata_record(&record)
            })
            .collect()
    }
}
