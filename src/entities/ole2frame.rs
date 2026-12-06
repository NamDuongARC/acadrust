//! OLE2FRAME entity — embedded OLE object in a drawing

use super::{Entity, EntityCommon};
use crate::types::{BoundingBox3D, Transform, Vector3};

#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OleFrameEnvelope {
    #[default]
    None,
    Geometry {
        marker: u16,
        extension_records: Vec<crate::compound_file::BinaryRecord>,
    },
    Legacy {
        records: Vec<crate::compound_file::BinaryRecord>,
    },
}

/// OLE object type
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(i16)]
pub enum OleObjectType {
    /// Linked OLE object
    Link = 1,
    /// Embedded OLE object
    Embedded = 2,
    /// Static OLE object
    Static = 3,
}

impl OleObjectType {
    /// Create from DXF code value
    pub fn from_i16(v: i16) -> Self {
        match v {
            1 => OleObjectType::Link,
            3 => OleObjectType::Static,
            _ => OleObjectType::Embedded,
        }
    }
}

/// An embedded OLE2 object entity.
///
/// Stores the decoded OLE compound storage and bounding rectangle.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Ole2Frame {
    /// Common entity data
    pub common: EntityCommon,
    /// OLE version (typically 2)
    pub version: i16,
    /// Name of the source application (e.g. "Excel.Sheet.12")
    pub source_application: String,
    /// Upper-left corner of the OLE frame
    pub upper_left_corner: Vector3,
    /// Lower-right corner of the OLE frame
    pub lower_right_corner: Vector3,
    /// Object type (link, embedded, static)
    pub ole_object_type: OleObjectType,
    /// Whether the object is in paper space
    pub is_paper_space: bool,
    /// OLE wrapper records and decoded compound-file storage.
    pub storage: crate::compound_file::StructuredStoragePayload,
    /// Typed DWG wrapper preceding the compound file.
    pub envelope: OleFrameEnvelope,
    /// DWG tile mode descriptor (0=model, 1=paper, 2=model in layout)
    pub dwg_mode: i16,
    /// Preserve the OLE object's aspect ratio while resizing.
    pub lock_aspect: u8,
    /// AWE (T290): the first BS of the DWG record exactly as read. `ole_object_type` keeps only
    /// 1, 2 and 3 (any other value reads as Embedded), so the writer emits this value while it
    /// still maps to `ole_object_type`. `None` for frames not read from DWG.
    pub dwg_object_type: Option<i16>,
    /// AWE (T290): the OLE data bytes (DXF 310) exactly as read from the file. Re-encoding the
    /// decoded storage is not byte-exact (frame corners are matched with a tolerance and the
    /// two derived corners are rebuilt from the stored ones, compound-file sectors are laid out
    /// anew), so [`Ole2Frame::payload_bytes`] returns these bytes while they still decode to the
    /// frame's current corners, envelope and storage.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub source_payload: Option<std::sync::Arc<Vec<u8>>>,
}

impl Ole2Frame {
    /// Create a new OLE2FRAME with defaults
    pub fn new() -> Self {
        Ole2Frame {
            common: EntityCommon::new(),
            version: 2,
            source_application: String::new(),
            upper_left_corner: Vector3::new(1.0, 1.0, 0.0),
            lower_right_corner: Vector3::ZERO,
            ole_object_type: OleObjectType::Embedded,
            is_paper_space: false,
            storage: crate::compound_file::StructuredStoragePayload::default(),
            envelope: OleFrameEnvelope::None,
            dwg_mode: 0,
            lock_aspect: 0,
            dwg_object_type: None,
            source_payload: None,
        }
    }

    /// The OLE data to write: the bytes read from the file when they still describe this frame
    /// (same corners, envelope and storage), otherwise [`Ole2Frame::encoded_payload`].
    ///
    /// AWE (T290, `docs/qa/roundtrip-fidelity.md` R8): an untouched OLE2FRAME keeps its data
    /// byte for byte on save, whatever path re-encodes the record.
    pub fn payload_bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        if let Some(source) = &self.source_payload {
            if self.describes_payload(source) {
                return std::borrow::Cow::Borrowed(source.as_slice());
            }
        }
        std::borrow::Cow::Owned(self.encoded_payload())
    }

    /// Whether `data` decodes to this frame's envelope, storage and (for the geometry
    /// envelope, the only one that stores them) corners.
    fn describes_payload(&self, data: &[u8]) -> bool {
        let (storage, envelope, upper_left, lower_right) = Self::decode_payload(data);
        if storage != self.storage || envelope != self.envelope {
            return false;
        }
        !matches!(envelope, OleFrameEnvelope::Geometry { .. })
            || (upper_left == self.upper_left_corner && lower_right == self.lower_right_corner)
    }

    /// The DWG record's first BS: the value read while it still maps to `ole_object_type`.
    pub fn dwg_object_type_code(&self) -> i16 {
        match self.dwg_object_type {
            Some(raw) if OleObjectType::from_i16(raw) == self.ole_object_type => raw,
            _ => self.ole_object_type as i16,
        }
    }

    /// Split an OLE data blob into its storage, DWG wrapper and frame corners.
    /// AWE (T290): public so callers can rebuild a frame from the bytes as read.
    pub fn decode_payload(
        data: &[u8],
    ) -> (
        crate::compound_file::StructuredStoragePayload,
        OleFrameEnvelope,
        Vector3,
        Vector3,
    ) {
        let mut storage = crate::compound_file::StructuredStoragePayload::decode(data);
        let leading = crate::compound_file::BinaryRecord::join(&storage.leading_records);
        let default = (Vector3::new(1.0, 1.0, 0.0), Vector3::new(0.0, 0.0, 0.0));
        if leading.len() < 98 {
            return (storage, OleFrameEnvelope::None, default.0, default.1);
        }
        let read_f64 = |offset: usize| {
            leading
                .get(offset..offset + 8)
                .and_then(|bytes| bytes.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let values = [
            read_f64(2),
            read_f64(10),
            read_f64(18),
            read_f64(26),
            read_f64(34),
            read_f64(42),
            read_f64(50),
            read_f64(58),
            read_f64(66),
            read_f64(74),
            read_f64(82),
            read_f64(90),
        ];
        let Some(values) = values.into_iter().collect::<Option<Vec<f64>>>() else {
            let records = std::mem::take(&mut storage.leading_records);
            return (
                storage,
                OleFrameEnvelope::Legacy { records },
                default.0,
                default.1,
            );
        };
        let finite = values
            .iter()
            .all(|value| value.is_finite() && value.abs() < 1e15);
        let close = |left: f64, right: f64| {
            (left - right).abs() <= 1e-6 * (1.0 + left.abs().max(right.abs()))
        };
        let rectangle = close(values[1], values[4])
            && close(values[7], values[10])
            && close(values[0], values[9])
            && close(values[3], values[6]);
        if !finite || !rectangle {
            let records = std::mem::take(&mut storage.leading_records);
            return (
                storage,
                OleFrameEnvelope::Legacy { records },
                default.0,
                default.1,
            );
        }
        storage.leading_records.clear();
        (
            storage,
            OleFrameEnvelope::Geometry {
                marker: u16::from_le_bytes([leading[0], leading[1]]),
                extension_records: crate::compound_file::BinaryRecord::split(&leading[98..], 4096),
            },
            Vector3::new(values[0], values[1], values[2]),
            Vector3::new(values[6], values[7], values[8]),
        )
    }

    pub fn encoded_payload(&self) -> Vec<u8> {
        let mut output = self.envelope_bytes();
        output.extend_from_slice(&self.storage.encode());
        output
    }

    /// The DWG wrapper that [`Ole2Frame::encoded_payload`] writes before the storage.
    /// AWE (T566): split out so the picture can be found without encoding the storage.
    pub(crate) fn envelope_bytes(&self) -> Vec<u8> {
        match &self.envelope {
            OleFrameEnvelope::None => Vec::new(),
            OleFrameEnvelope::Legacy { records } => {
                crate::compound_file::BinaryRecord::join(records)
            }
            OleFrameEnvelope::Geometry {
                marker,
                extension_records,
            } => {
                let upper_right = Vector3::new(
                    self.lower_right_corner.x,
                    self.upper_left_corner.y,
                    self.upper_left_corner.z,
                );
                let lower_left = Vector3::new(
                    self.upper_left_corner.x,
                    self.lower_right_corner.y,
                    self.lower_right_corner.z,
                );
                let mut bytes = marker.to_le_bytes().to_vec();
                for point in [
                    self.upper_left_corner,
                    upper_right,
                    self.lower_right_corner,
                    lower_left,
                ] {
                    bytes.extend_from_slice(&point.x.to_le_bytes());
                    bytes.extend_from_slice(&point.y.to_le_bytes());
                    bytes.extend_from_slice(&point.z.to_le_bytes());
                }
                bytes.extend_from_slice(&crate::compound_file::BinaryRecord::join(
                    extension_records,
                ));
                bytes
            }
        }
    }
}

impl Default for Ole2Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Entity for Ole2Frame {
    fn common(&self) -> &super::EntityCommon {
        &self.common
    }

    fn common_mut(&mut self) -> &mut super::EntityCommon {
        &mut self.common
    }

    fn bounding_box(&self) -> BoundingBox3D {
        BoundingBox3D::from_points(&[self.upper_left_corner, self.lower_right_corner])
            .unwrap_or_else(|| BoundingBox3D::from_point(self.upper_left_corner))
    }
    fn translate(&mut self, offset: Vector3) {
        super::translate::translate_ole2frame(self, offset);
    }
    fn entity_type(&self) -> &'static str {
        "OLE2FRAME"
    }
    fn apply_transform(&mut self, transform: &Transform) {
        super::transform::transform_ole2frame(self, transform);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DWG OLE data blob with the geometry wrapper (marker, four corners) and a few
    /// opaque bytes after it. The upper-right corner's Z (0.5) differs from the upper-left
    /// one's and its Y is off by 1e-9: both decode as a rectangle, but re-encoding rebuilds
    /// the derived corners from the stored ones, so `encoded_payload` is not byte-exact.
    fn blob() -> Vec<u8> {
        let corners = [
            [10.0, 40.0, 0.0],
            [70.0, 40.000_000_001, 0.5],
            [70.0, 5.0, 0.0],
            [10.0, 5.0, 0.0],
        ];
        let mut data = 0x0080u16.to_le_bytes().to_vec();
        for corner in corners {
            for value in corner {
                data.extend_from_slice(&f64::to_le_bytes(value));
            }
        }
        data.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7]);
        data
    }

    fn read(data: &[u8]) -> Ole2Frame {
        let (storage, envelope, upper_left, lower_right) = Ole2Frame::decode_payload(data);
        let mut ole = Ole2Frame::new();
        ole.storage = storage;
        ole.envelope = envelope;
        ole.upper_left_corner = upper_left;
        ole.lower_right_corner = lower_right;
        ole.source_payload = Some(std::sync::Arc::new(data.to_vec()));
        ole
    }

    #[test]
    fn t290_untouched_frame_keeps_its_data_bytes() {
        let data = blob();
        let ole = read(&data);
        assert!(matches!(ole.envelope, OleFrameEnvelope::Geometry { .. }));
        assert_ne!(ole.encoded_payload(), data, "re-encoding is not byte-exact");
        assert_eq!(ole.payload_bytes().as_ref(), data.as_slice());
    }

    #[test]
    fn t290_moved_frame_re_encodes_its_corners() {
        let data = blob();
        let mut ole = read(&data);
        ole.translate(Vector3::new(1.0, 0.0, 0.0));
        let out = ole.payload_bytes().into_owned();
        assert_ne!(out, data);
        let (_, _, upper_left, lower_right) = Ole2Frame::decode_payload(&out);
        assert_eq!(upper_left, Vector3::new(11.0, 40.0, 0.0));
        assert_eq!(lower_right, Vector3::new(71.0, 5.0, 0.0));
    }

    #[test]
    fn t290_changed_storage_re_encodes() {
        let data = blob();
        let mut ole = read(&data);
        if let OleFrameEnvelope::Geometry {
            extension_records, ..
        } = &mut ole.envelope
        {
            extension_records[0].data[0] = 9;
        }
        let out = ole.payload_bytes().into_owned();
        assert_eq!(out, ole.encoded_payload());
        assert_eq!(out[98], 9);
    }

    #[test]
    fn t290_dwg_object_type_kept_while_it_maps() {
        let mut ole = Ole2Frame::new();
        ole.dwg_object_type = Some(0);
        ole.ole_object_type = OleObjectType::from_i16(0);
        assert_eq!(ole.dwg_object_type_code(), 0);
        ole.ole_object_type = OleObjectType::Link;
        assert_eq!(ole.dwg_object_type_code(), 1);
        ole.dwg_object_type = None;
        ole.ole_object_type = OleObjectType::Static;
        assert_eq!(ole.dwg_object_type_code(), 3);
    }
}
