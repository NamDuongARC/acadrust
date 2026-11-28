use crate::io::dwg::dwg_stream_readers::merged_reader::DwgMergedReader;
use crate::objects::{
    DgnLineStyleData, DgnLsComponentData, DgnLsComponentType, DgnLsCompoundComponent,
    DgnLsCompoundEntry, DgnLsInternalComponent, DgnLsPhaseMode, DgnLsPointComponent, DgnLsStroke,
    DgnLsStrokePattern, DgnLsSymbolComponent, DgnLsSymbolReference,
};
use crate::types::Handle;

pub fn read_dgn_line_style_data(
    reader: &mut DwgMergedReader,
    dxf_name: &str,
) -> Option<DgnLineStyleData> {
    if dxf_name.eq_ignore_ascii_case("LSDEFINITION") {
        // AWE (T319): record layout as the reference CAD application writes
        // it, observed on its own saves of the same records as AC1018, AC1024
        // and AC1032: BL version, BL style number, BD, BL, BD and five flags,
        // then the description right before the 16-byte UID that ends the
        // data (inline before R2007, so reading it first put every later
        // field off; R2007+ keeps it in the string stream).
        let version = reader.read_bit_long();
        let style_number = reader.read_bit_long();
        let unit_definition = reader.read_bit_double();
        let units_type = reader.read_bit_long();
        let unit_scale = reader.read_bit_double();
        let is_continuous = reader.read_bit();
        let is_element = reader.read_bit();
        let is_physical = reader.read_bit();
        let is_scale_independent = reader.read_bit();
        let is_snappable = reader.read_bit();
        let description = reader.read_variable_text();
        let component_uid = read_uid(reader);
        return Some(DgnLineStyleData::Definition {
            description,
            version,
            style_number,
            component_uid,
            is_continuous,
            unit_definition,
            unit_scale,
            units_type,
            is_element,
            is_physical,
            is_scale_independent,
            is_snappable,
            root_component: Handle::from(reader.read_handle()),
            properties: Vec::new(),
        });
    }

    // AWE (T318): a component record stores its version and component type
    // before the description. From R2007 the description sits in the string
    // stream, so the order did not show; R2000/R2004 files keep it inline,
    // where reading it first shifted every field (no component of an AC1018
    // drawing decoded, and the reader dropped them all).
    let version = reader.read_bit_long();
    let component_type = reader.read_bit_long();
    let description = reader.read_variable_text();
    let component_uid = read_uid(reader);
    let kind = DgnLsComponentType::from_code(component_type)?;
    // The type stored in the record must be the one its class names; anything
    // else means the record was not read as written.
    if component_type_of_class(dxf_name) != Some(kind) {
        return None;
    }
    let scale = reader.read_bit_double();
    let property_flags = read_byte(reader);
    let component = match kind {
        DgnLsComponentType::Symbol => DgnLsComponentData::Symbol(DgnLsSymbolComponent {
            stored_unit_scale: reader.read_bit_double(),
            unit_scale: reader.read_bit_double(),
            has_unit_scale: reader.read_bit(),
            is_3d: reader.read_bit(),
            block: Handle::from(reader.read_handle()),
        }),
        DgnLsComponentType::Compound => {
            let count = safe_count(reader.read_bit_long(), reader);
            let offsets = (0..count)
                .map(|_| reader.read_bit_double())
                .collect::<Vec<_>>();
            let entries = offsets
                .into_iter()
                .map(|offset| DgnLsCompoundEntry {
                    component: Handle::from(reader.read_handle()),
                    offset,
                })
                .collect();
            DgnLsComponentData::Compound(DgnLsCompoundComponent { entries })
        }
        DgnLsComponentType::Stroke => DgnLsComponentData::Stroke(read_stroke_pattern(reader)),
        DgnLsComponentType::Point => {
            let count = safe_count(reader.read_bit_long(), reader);
            let mut symbols = Vec::with_capacity(count as usize);
            for _ in 0..count {
                symbols.push(DgnLsSymbolReference {
                    symbol_component: Handle::NULL,
                    partial_strokes: reader.read_bit(),
                    clip_partial: reader.read_bit(),
                    allow_stretch: reader.read_bit(),
                    partial_projected: reader.read_bit(),
                    use_symbol_color: reader.read_bit(),
                    use_symbol_lineweight: reader.read_bit(),
                    justify: reader.read_bit_long(),
                    rotation_type: reader.read_bit_long(),
                    vertex_mask: reader.read_bit_long(),
                    x_offset: reader.read_bit_double(),
                    y_offset: reader.read_bit_double(),
                    angle: reader.read_bit_double(),
                    stroke_number: reader.read_bit_long(),
                });
            }
            let stroke_component = Handle::from(reader.read_handle());
            for symbol in &mut symbols {
                symbol.symbol_component = Handle::from(reader.read_handle());
            }
            DgnLsComponentData::Point(DgnLsPointComponent {
                stroke_component,
                symbols,
            })
        }
        DgnLsComponentType::Internal => {
            let pattern = read_stroke_pattern(reader);
            DgnLsComponentData::Internal(DgnLsInternalComponent {
                pattern,
                internal_version: reader.read_bit_long(),
                hardware_style: reader.read_bit_long(),
                is_hardware_style: reader.read_bit(),
                line_code: reader.read_bit_long(),
            })
        }
    };

    Some(DgnLineStyleData::Component {
        kind,
        description,
        version,
        component_uid,
        scale,
        property_flags,
        component,
        properties: Vec::new(),
    })
}

/// AWE (T318): the component type a `LS*COMPONENT` class stores.
fn component_type_of_class(dxf_name: &str) -> Option<DgnLsComponentType> {
    match dxf_name.to_ascii_uppercase().as_str() {
        "LSSYMBOLCOMPONENT" => Some(DgnLsComponentType::Symbol),
        "LSCOMPOUNDCOMPONENT" => Some(DgnLsComponentType::Compound),
        "LSSTROKEPATTERNCOMPONENT" => Some(DgnLsComponentType::Stroke),
        "LSPOINTCOMPONENT" => Some(DgnLsComponentType::Point),
        "LSINTERNALCOMPONENT" => Some(DgnLsComponentType::Internal),
        _ => None,
    }
}

fn read_uid(reader: &mut DwgMergedReader) -> [u8; 16] {
    let bytes = reader.read_bytes(16);
    let mut uid = [0; 16];
    uid[..bytes.len().min(16)].copy_from_slice(&bytes[..bytes.len().min(16)]);
    uid
}

fn read_byte(reader: &mut DwgMergedReader) -> u8 {
    reader.read_bytes(1).first().copied().unwrap_or(0)
}

fn safe_count(value: i32, reader: &DwgMergedReader) -> i32 {
    reader.checked_count(i64::from(value)) as i32
}

fn read_stroke_pattern(reader: &mut DwgMergedReader) -> DgnLsStrokePattern {
    let has_iteration_limit = reader.read_bit();
    let is_single_segment = reader.read_bit();
    let iteration_limit = reader.read_bit_long();
    // AWE (T319): the phase mode is a BL right after the iteration limit, not
    // two bits after the phases. Mode 0 encodes as the bits `10`, which the
    // old reading took for two flags (mode 2); a record with mode 1 did not
    // decode at all and was kept as raw data.
    let phase_mode = DgnLsPhaseMode::from_code((reader.read_bit_long() & 3) as u8);
    let auto_phase = reader.read_bit_double();
    let phase = reader.read_bit_double();
    let count = safe_count(reader.read_bit_long(), reader);
    let mut strokes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        strokes.push(DgnLsStroke {
            is_dash: reader.read_bit(),
            bypass_corner: reader.read_bit(),
            can_be_scaled: reader.read_bit(),
            invert_at_origin: reader.read_bit(),
            invert_at_end: reader.read_bit(),
            length: reader.read_bit_double(),
            start_width: reader.read_bit_double(),
            end_width: reader.read_bit_double(),
            width_mode: reader.read_bit_long(),
            cap_mode: reader.read_bit_long(),
        });
    }
    DgnLsStrokePattern {
        has_iteration_limit,
        is_single_segment,
        iteration_limit,
        auto_phase,
        phase,
        phase_mode,
        strokes,
    }
}
