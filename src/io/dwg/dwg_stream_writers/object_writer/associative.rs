use std::collections::{HashMap, HashSet};

use crate::document::CadDocument;
use crate::io::dwg::dwg_reference_type::DwgReferenceType;
use crate::objects::*;
use crate::types::Handle;

use super::DwgObjectWriter;

/// AWE (T72/S3): conversion of associative networks read in the pre-R2013
/// layout when the drawing is saved as R2013+.
///
/// Before R2013 a parameter-based action body (array, surface, annotation,
/// smart-centre…) owns its action parameters and value parameters. From
/// R2013 the ACTION owns them (class version 2: `owned_parameters`,
/// `values`) and the body stores none. Writing the old model in the new
/// layout leaves the parameters owned by nobody, and AutoCAD 2023 refuses to
/// open the drawing (c001: two associative rectangular arrays). This mirrors
/// what AutoCAD writes when it saves the same drawing as 2018: the action
/// (and its network) at class version 2 with the body's parameters and values,
/// the parameters owned by the action, the body at version 2, the network's
/// old owned-action list empty.
///
/// AWE (T126/G5): the DXF writer applies the same conversion to DXF AC1027+.
#[derive(Debug, Default)]
pub struct AssocUpgrade {
    /// Action handle -> parameters and values moved from its body.
    pub(crate) actions: HashMap<Handle, (Vec<Handle>, Vec<AssocValueParam>)>,
    /// Parameter handle -> its new owner (the action).
    pub(crate) param_owner: HashMap<Handle, Handle>,
    /// Action bodies whose parameters moved.
    pub(crate) bodies: HashSet<Handle>,
    /// Networks that own an upgraded action.
    pub(crate) networks: HashSet<Handle>,
}

fn parameter_body(data: &AssociativeData) -> Option<&AssocParamBasedActionBody> {
    match data {
        AssociativeData::SurfaceActionBody(v) => Some(&v.parameter_body),
        AssociativeData::AnnotationActionBody(v) => Some(&v.annotation.parameter_body),
        AssociativeData::ArrayActionBody(v) => Some(&v.parameter_body),
        AssociativeData::ArrayModifyActionBody(v) => Some(&v.body.parameter_body),
        AssociativeData::SmartCenterActionBody(v) => Some(&v.parameter_body),
        _ => None,
    }
}

impl AssocUpgrade {
    pub fn build(document: &CadDocument, r2013_plus: bool) -> Self {
        let mut up = Self::default();
        if !r2013_plus {
            return up;
        }
        let assoc = |h: &Handle| match document.objects.get(h) {
            Some(ObjectType::Associative(a)) => Some(a),
            _ => None,
        };
        for (handle, object) in &document.objects {
            let ObjectType::Associative(a) = object else { continue };
            let AssociativeData::Action(action) = &a.data else { continue };
            if action.class_version >= 2 {
                continue;
            }
            let Some(body) = assoc(&action.action_body) else { continue };
            let Some(pb) = parameter_body(&body.data) else { continue };
            if pb.dependencies.is_empty() && pb.values.is_empty() {
                continue;
            }
            for p in &pb.dependencies {
                up.param_owner.insert(*p, *handle);
            }
            up.actions
                .insert(*handle, (pb.dependencies.clone(), pb.values.clone()));
            up.bodies.insert(action.action_body);
            if !action.owning_network.is_null() {
                up.networks.insert(action.owning_network);
            }
        }
        // A network is also the owner of its actions.
        for (handle, object) in &document.objects {
            if let ObjectType::Associative(a) = object {
                if matches!(a.data, AssociativeData::Network(_))
                    && up.actions.keys().any(|h| assoc(h).is_some_and(|x| x.owner == *handle))
                {
                    up.networks.insert(*handle);
                }
            }
        }
        up
    }
}

impl<'a> DwgObjectWriter<'a> {
    fn write_assoc_handle(&mut self, kind: DwgReferenceType, value: Handle) {
        self.writer.write_handle(kind, value.value());
    }

    fn write_assoc_handles(&mut self, kind: DwgReferenceType, values: &[Handle]) {
        for value in values {
            self.write_assoc_handle(kind, *value);
        }
    }

    fn write_assoc_eval(&mut self, value: &AssocEvalVariant) {
        self.writer.write_bit_short(value.code);
        match &value.value {
            AssocEvalValue::None => {}
            AssocEvalValue::Real(value) => self.writer.write_bit_double(*value),
            AssocEvalValue::Long(value) => self.writer.write_bit_long(*value),
            AssocEvalValue::Short(value) => self.writer.write_bit_short(*value),
            AssocEvalValue::Byte(value) => self.writer.write_byte(*value),
            AssocEvalValue::Text(value) => self.writer.write_variable_text(value),
            AssocEvalValue::Handle(value) => {
                self.write_assoc_handle(DwgReferenceType::HardPointer, *value)
            }
        }
    }

    fn write_assoc_value_param(&mut self, value: &AssocValueParam) {
        self.writer.write_bit_long(value.class_version);
        self.writer.write_variable_text(&value.name);
        self.writer.write_bit_long(value.unit_type);
        self.writer.write_bit_long(value.variables.len() as i32);
        for variable in &value.variables {
            self.write_assoc_eval(&variable.value);
            self.write_assoc_handle(DwgReferenceType::SoftPointer, variable.handle);
        }
        self.write_assoc_handle(
            DwgReferenceType::SoftPointer,
            value.controlled_object_dependency,
        );
    }

    fn write_assoc_values(&mut self, values: &[AssocValueParam]) {
        for value in values {
            self.write_assoc_value_param(value);
        }
    }

    fn write_assoc_dependency(&mut self, value: &AssocDependency) {
        self.writer.write_bit_short(value.class_version);
        self.writer.write_bit_long(value.status);
        self.writer.write_bit(value.is_read_dependency);
        self.writer.write_bit(value.is_write_dependency);
        self.writer.write_bit(value.is_attached_to_object);
        self.writer.write_bit(value.is_delegating_to_owning_action);
        self.writer.write_bit_long(value.order);
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.dependent_on);
        self.writer.write_bit(value.name.is_some());
        if let Some(name) = &value.name {
            self.writer.write_variable_text(name);
        }
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.read_dependency);
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.node);
        self.write_assoc_handle(DwgReferenceType::HardOwnership, value.dependency_body);
        self.writer.write_bit_long(value.dependency_body_id);
    }

    fn write_assoc_action(&mut self, value: &AssocAction) {
        self.write_assoc_action_as(value, None, false);
    }

    /// `moved`: S3 parameters and values moved from the action body;
    /// `network`: S3 network of an upgraded action (class version 2, no
    /// parameters of its own).
    fn write_assoc_action_as(
        &mut self,
        value: &AssocAction,
        moved: Option<&(Vec<Handle>, Vec<AssocValueParam>)>,
        network: bool,
    ) {
        let upgraded = moved.is_some() || network;
        let class_version = if upgraded {
            value.class_version.max(2)
        } else {
            value.class_version
        };
        self.writer.write_bit_short(class_version);
        self.writer.write_bit_long(value.geometry_status);
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.owning_network);
        self.write_assoc_handle(DwgReferenceType::HardOwnership, value.action_body);
        self.writer.write_bit_long(value.action_index);
        self.writer.write_bit_long(value.max_dependency_index);
        self.writer.write_bit_long(value.dependencies.len() as i32);
        for dependency in &value.dependencies {
            self.writer.write_bit(dependency.is_owned);
            self.write_assoc_handle(
                if dependency.is_owned {
                    DwgReferenceType::HardOwnership
                } else {
                    DwgReferenceType::SoftPointer
                },
                dependency.dependency,
            );
        }
        if class_version > 1 {
            let (params, values) = match moved {
                Some((p, v)) => (p.as_slice(), v.as_slice()),
                None => (value.owned_parameters.as_slice(), value.values.as_slice()),
            };
            self.writer.write_bit_short(0);
            self.writer.write_bit_long(params.len() as i32);
            self.write_assoc_handles(DwgReferenceType::HardOwnership, params);
            self.writer.write_bit_short(0);
            self.writer.write_bit_long(values.len() as i32);
            self.write_assoc_values(values);
        }
    }

    fn write_assoc_action_param(&mut self, value: &AssocActionParam) {
        // AWE (T72/S3): a parameter moved from a pre-R2013 body to its action
        // gets the flag AutoCAD writes for it (1); others keep their value.
        let r2013 = self.version.r2013_plus(self.dxf_version);
        self.writer.write_bit_short(if self.assoc_upgrading_param {
            value.is_r2013.max(1)
        } else {
            value.is_r2013
        });
        if r2013 {
            self.writer.write_bit_long(value.version);
        }
        self.writer.write_variable_text(&value.name);
    }

    fn write_assoc_action_body(&mut self, value: &AssocActionBody) {
        // AWE (T72/S3): AutoCAD writes version 2 for a body upgraded to R2013+.
        self.writer.write_bit_long(if self.assoc_upgrading_body {
            value.version.max(2)
        } else {
            value.version
        });
    }

    fn write_assoc_parameter_body(&mut self, value: &AssocParamBasedActionBody) {
        if self.version.r2013_plus(self.dxf_version) {
            return;
        }
        self.writer.write_bit_long(value.version);
        self.writer.write_bit_long(value.minor);
        self.writer.write_bit_long(value.dependencies.len() as i32);
        self.write_assoc_handles(DwgReferenceType::SoftPointer, &value.dependencies);
        self.writer.write_bit_long(value.marker);
        self.writer.write_bit_long(value.values.len() as i32);
        if value.values.is_empty() {
            self.writer.write_bit_long(value.empty_value_marker);
            self.write_assoc_handle(DwgReferenceType::HardPointer, value.dependency);
        }
        self.write_assoc_values(&value.values);
    }

    fn write_assoc_surface(&mut self, value: &AssocSurfaceActionBody) {
        self.write_assoc_action_body(&value.action_body);
        self.write_assoc_parameter_body(&value.parameter_body);
        self.writer.write_bit_long(value.surface_body.version);
        self.write_assoc_handle(DwgReferenceType::HardPointer, value.surface_body.dependency);
        self.writer
            .write_bit(value.surface_body.is_semi_associative);
        self.writer.write_bit_long(value.surface_body.marker);
        self.writer.write_bit(value.surface_body.is_semi_override);
        self.writer.write_bit_short(value.surface_body.grip_status);
        self.writer.write_bit_long(value.path_status);
        match value.kind {
            AssocSurfaceActionKind::Network
            | AssocSurfaceActionKind::Patch
            | AssocSurfaceActionKind::EdgeChamfer
            | AssocSurfaceActionKind::EdgeFillet => {}
            _ => self.writer.write_bit_long(value.class_version),
        }
        match value.kind {
            AssocSurfaceActionKind::Extend => self.writer.write_byte(value.option),
            AssocSurfaceActionKind::Offset => self.writer.write_bit(value.flags[0]),
            AssocSurfaceActionKind::Trim => {
                self.writer.write_bit(value.flags[0]);
                self.writer.write_bit(value.flags[1]);
                self.writer.write_bit_double(value.distance);
            }
            AssocSurfaceActionKind::Blend => {
                self.writer.write_bit(value.flags[0]);
                self.writer.write_bit(value.flags[1]);
                self.writer.write_bit(value.flags[2]);
                self.writer.write_bit_short(value.status);
                self.writer.write_bit(value.flags[3]);
                self.writer.write_bit(value.flags[4]);
                self.writer.write_bit_short(value.secondary_status);
            }
            AssocSurfaceActionKind::Fillet => {
                self.writer.write_bit_short(value.status);
                self.writer.write_2raw_double(value.first_point);
                self.writer.write_2raw_double(value.second_point);
            }
            _ => {}
        }
    }

    fn write_assoc_annotation_base(&mut self, value: &AssocAnnotationBase) {
        if self.version.r2010_plus() {
            self.writer.write_bit_short(value.version);
            self.write_assoc_handle(DwgReferenceType::HardPointer, value.dependency);
        } else {
            self.write_assoc_action_body(&value.action_body);
            self.write_assoc_parameter_body(&value.parameter_body);
        }
    }

    fn write_assoc_annotation(&mut self, value: &AssocAnnotationActionBody) {
        if value.kind == AssocAnnotationKind::RestoreEntityState {
            self.write_assoc_action_body(&value.action_body);
            self.writer.write_bit_long(value.class_version);
            self.write_assoc_handle(DwgReferenceType::HardPointer, value.entity);
            return;
        }
        self.write_assoc_annotation_base(&value.annotation);
        match value.kind {
            AssocAnnotationKind::ThreePointAngularDimension
            | AssocAnnotationKind::RotatedDimension => {
                self.writer.write_bit_short(value.class_version as i16)
            }
            _ => self.writer.write_bit_long(value.class_version),
        }
        match value.kind {
            AssocAnnotationKind::MLeader => {
                self.writer.write_bit_long(value.actions.len() as i32);
                for action in &value.actions {
                    self.writer.write_bit_long(action.dependency_id);
                    self.write_assoc_handle(DwgReferenceType::HardPointer, action.dependency);
                }
            }
            AssocAnnotationKind::AlignedDimension => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, value.read_node);
                self.write_assoc_handle(DwgReferenceType::SoftPointer, value.dimension_node);
            }
            AssocAnnotationKind::ThreePointAngularDimension => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, value.read_node);
                self.write_assoc_handle(DwgReferenceType::SoftPointer, value.dimension_node);
                self.write_assoc_handle(DwgReferenceType::HardPointer, value.dependency);
            }
            AssocAnnotationKind::OrdinateDimension | AssocAnnotationKind::RotatedDimension => {
                self.write_assoc_handle(DwgReferenceType::HardPointer, value.read_node);
                self.write_assoc_handle(DwgReferenceType::HardPointer, value.dimension_node);
            }
            AssocAnnotationKind::RestoreEntityState => {}
        }
    }

    fn write_assoc_single_dependency(&mut self, value: &AssocSingleDependencyActionParam) {
        self.write_assoc_action_param(&value.action_param);
        self.writer.write_bit_long(value.dependency_class_version);
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.dependency);
        self.writer.write_bit_long(value.class_version);
    }

    fn write_assoc_compound(&mut self, value: &AssocCompoundActionParam) {
        self.write_assoc_action_param(&value.action_param);
        self.writer.write_bit_short(value.class_version);
        self.writer.write_bit_short(value.status);
        self.writer.write_bit_long(value.parameters.len() as i32);
        self.write_assoc_handles(DwgReferenceType::SoftPointer, &value.parameters);
        if let Some(child) = &value.child_parameter {
            self.writer.write_bit_short(child.status);
            self.writer.write_bit_long(child.id);
            self.write_assoc_handle(DwgReferenceType::HardOwnership, child.parameter);
            if child.id != 0 {
                self.write_assoc_handle(DwgReferenceType::HardOwnership, child.secondary_parameter);
                self.writer.write_bit_long(child.marker);
                self.write_assoc_handle(DwgReferenceType::HardOwnership, child.tertiary_parameter);
            }
        }
    }

    fn write_assoc_array_body(&mut self, value: &AssocArrayActionBody) {
        self.write_assoc_action_body(&value.action_body);
        self.write_assoc_parameter_body(&value.parameter_body);
        self.writer.write_bit_long(value.version);
        self.writer.write_variable_text(&value.parameter_block);
        self.writer.write_bit_long(value.item_list_version);
        self.writer.write_bit_long(value.items.len() as i32);
        self.writer.write_variable_text(&value.item_class);
        for item in &value.items {
            self.write_assoc_array_item(item);
        }
        for item in value.transform {
            self.writer.write_bit_double(item);
        }
    }

    fn write_assoc_array_item(&mut self, item: &AssocArrayItem) {
        self.writer.write_bit_long(item.class_version);
        for location in item.location {
            self.writer.write_bit_long(location);
        }
        self.writer.write_bit_long(item.flags);
        if item.uses_default_transform {
            self.writer.write_3bit_double(item.x_direction);
        } else {
            for value in item.transform {
                self.writer.write_bit_double(value);
            }
        }
        if let Some(matrix) = item.relative_transform {
            for value in matrix {
                self.writer.write_bit_double(value);
            }
        }
        self.write_assoc_handle(
            DwgReferenceType::SoftPointer,
            item.first_handle.unwrap_or(Handle::NULL),
        );
        if item.flags & 0x10 != 0 {
            self.write_assoc_handle(
                DwgReferenceType::SoftPointer,
                item.second_handle.unwrap_or(Handle::NULL),
            );
        }
    }

    fn write_assoc_array_parameters(&mut self, value: &AssocArrayParameters) {
        self.writer.write_bit_long(value.version);
        self.writer.write_bit_long(value.items.len() as i32);
        self.writer.write_variable_text(&value.class_name);
        for item in &value.items {
            self.writer.write_bit_long(item.class_version);
            for location in item.location {
                self.writer.write_bit_long(location);
            }
            self.writer.write_bit_long(item.flags);
            if item.uses_default_transform {
                self.writer.write_3bit_double(item.x_direction);
            } else {
                for matrix_value in item.transform {
                    self.writer.write_bit_double(matrix_value);
                }
            }
            if let Some(matrix) = item.relative_transform {
                for matrix_value in matrix {
                    self.writer.write_bit_double(matrix_value);
                }
            }
            if let Some(first) = item.first_handle {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, first);
            }
            if item.flags & 0x10 != 0 {
                self.write_assoc_handle(
                    DwgReferenceType::SoftPointer,
                    item.second_handle.unwrap_or(Handle::NULL),
                );
            }
        }
        self.writer.write_bit_long(value.item_count);
        self.writer.write_bit_long(value.row_count);
        self.writer.write_bit_long(value.level_count);
    }

    fn write_dimension_association(&mut self, value: &AssocDimensionAssociation) {
        self.writer.write_bit_long(value.associativity);
        self.writer.write_bit(value.trans_space);
        self.writer.write_byte(value.rotated_type);
        self.write_assoc_handle(DwgReferenceType::SoftPointer, value.dimension);
        for slot in 0..4 {
            if value.associativity & (1 << slot) == 0 {
                continue;
            }
            let fallback = AssocDimensionReference::default();
            let stored = value
                .references
                .get(slot)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let references = if stored.is_empty() {
                std::slice::from_ref(&fallback)
            } else {
                stored
            };
            for (index, reference) in references.iter().enumerate() {
                self.writer.write_variable_text(&reference.class_name);
                self.writer.write_byte(reference.osnap_type);
                self.writer.write_bit_long(reference.xrefs.len() as i32);
                self.write_assoc_handles(DwgReferenceType::SoftPointer, &reference.xrefs);
                if AssocDimensionReference::stores_main_subentity(
                    reference.osnap_type,
                    reference.xrefs.len(),
                ) {
                    self.writer.write_bit_long(reference.main_subent_type);
                    self.writer.write_bit_long(reference.main_gs_marker);
                    self.writer
                        .write_bit_long(reference.xref_paths.len() as i32);
                    for path in &reference.xref_paths {
                        self.writer.write_variable_text(path);
                    }
                }
                self.writer.write_bit_double(reference.osnap_distance);
                self.writer.write_3bit_double(reference.osnap_point);
                if reference.osnap_type == 6 || reference.osnap_type == 11 {
                    self.writer
                        .write_bit_long(reference.intersection_objects.len() as i32);
                    self.write_assoc_handles(
                        DwgReferenceType::HardPointer,
                        &reference.intersection_objects,
                    );
                    self.writer
                        .write_bit_long(reference.intersection_subent_type);
                    self.writer.write_bit_long(reference.intersection_gs_marker);
                    self.writer
                        .write_bit_long(reference.intersection_xref_paths.len() as i32);
                    for path in &reference.intersection_xref_paths {
                        self.writer.write_variable_text(path);
                    }
                }
                self.writer.write_bit(index + 1 < references.len());
            }
        }
    }

    fn write_static_pers_subent_manager(&mut self, value: &PersSubentManager) {
        self.writer.write_bit_long(value.class_version);
        self.writer.write_bit_long(value.marker_zero);
        self.writer.write_bit_long(value.marker_two);
        self.writer.write_bit_long(value.associative_step_count);
        self.writer.write_bit_long(value.associative_subent_count);
        for item in &value.values {
            self.writer.write_bit_long(*item);
        }
    }

    fn write_constraint_node_common(&mut self, node: &AssocConstraintNode) {
        self.writer.write_bit_long(node.node_id);
        if !self.version.r2013_plus(self.dxf_version) {
            self.writer.write_byte(node.status);
        }
        self.writer.write_bit_long(node.connections.len() as i32);
        for connection in &node.connections {
            self.writer.write_bit_long(*connection);
        }
        if self.version.r2013_plus(self.dxf_version) {
            self.writer.write_byte(node.status);
        }
    }

    fn write_geometrical_constraint(&mut self, owner_id: i32, is_implied: bool, is_active: bool) {
        self.writer.write_bit_long(owner_id);
        self.writer.write_bit(is_implied);
        self.writer.write_bit(is_active);
    }

    fn write_explicit_constraint(
        &mut self,
        owner_id: i32,
        is_implied: bool,
        is_active: bool,
        value_dependency: Handle,
        dimension_dependency: Handle,
    ) {
        self.write_geometrical_constraint(owner_id, is_implied, is_active);
        self.write_assoc_handle(DwgReferenceType::HardPointer, value_dependency);
        self.write_assoc_handle(DwgReferenceType::HardPointer, dimension_dependency);
    }

    fn write_constraint_node_data(&mut self, node: &AssocConstraintNode) {
        match &node.data {
            AssocConstraintNodeData::None => {}
            AssocConstraintNodeData::Geometrical {
                owner_id,
                is_implied,
                is_active,
            } => self.write_geometrical_constraint(*owner_id, *is_implied, *is_active),
            AssocConstraintNodeData::Composite {
                owner_id,
                is_implied,
                is_active,
                owned_constraint_ids,
            } => {
                self.write_geometrical_constraint(*owner_id, *is_implied, *is_active);
                self.writer
                    .write_bit_long(owned_constraint_ids.len() as i32);
                for constraint_id in owned_constraint_ids {
                    self.writer.write_bit_long(*constraint_id);
                }
            }
            AssocConstraintNodeData::HelpParameter { value, reserved } => {
                self.writer.write_bit_double(*value);
                self.writer.write_bit(*reserved);
            }
            AssocConstraintNodeData::Angle {
                owner_id,
                is_implied,
                is_active,
                value_dependency,
                dimension_dependency,
                sector_type,
            } => {
                self.write_explicit_constraint(
                    *owner_id,
                    *is_implied,
                    *is_active,
                    *value_dependency,
                    *dimension_dependency,
                );
                self.writer.write_byte(*sector_type);
            }
            AssocConstraintNodeData::Parallel {
                owner_id,
                is_implied,
                is_active,
                datum_line_index,
            } => {
                self.write_geometrical_constraint(*owner_id, *is_implied, *is_active);
                // AWE (T734): by class, as the reader; 0 names no node.
                if has_datum_line_index(&node.class_name) {
                    self.writer
                        .write_bit_long(datum_line_index.unwrap_or_default());
                }
            }
            AssocConstraintNodeData::Distance {
                owner_id,
                is_implied,
                is_active,
                value_dependency,
                dimension_dependency,
                direction_type,
                distance,
            } => {
                self.write_explicit_constraint(
                    *owner_id,
                    *is_implied,
                    *is_active,
                    *value_dependency,
                    *dimension_dependency,
                );
                self.writer.write_byte(*direction_type);
                if *direction_type != 0 {
                    self.writer
                        .write_3bit_double(distance.unwrap_or(crate::types::Vector3::ZERO));
                }
            }
            AssocConstraintNodeData::RadiusDiameter {
                owner_id,
                is_implied,
                is_active,
                value_dependency,
                dimension_dependency,
                mode,
            } => {
                self.write_explicit_constraint(
                    *owner_id,
                    *is_implied,
                    *is_active,
                    *value_dependency,
                    *dimension_dependency,
                );
                self.writer.write_byte(*mode);
            }
            AssocConstraintNodeData::ImplicitPoint {
                geometry_dependency,
                geometry_node_id,
                point,
                point_type,
                point_index,
                curve_id,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                if !geometry_dependency.is_null() {
                    self.writer
                        .write_3bit_double(point.unwrap_or(crate::types::Vector3::ZERO));
                }
                self.writer.write_byte(*point_type);
                self.writer.write_bit_long(*point_index);
                self.writer.write_bit_long(*curve_id);
            }
            AssocConstraintNodeData::Point {
                geometry_dependency,
                geometry_node_id,
                point,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                if !geometry_dependency.is_null() {
                    self.writer
                        .write_3bit_double(point.unwrap_or(crate::types::Vector3::ZERO));
                }
            }
            AssocConstraintNodeData::RigidSet {
                geometry_dependency,
                geometry_node_id,
                reserved,
                transform,
                geometry_ids,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_bit(*reserved);
                for value in transform {
                    self.writer.write_bit_double(*value);
                }
                self.writer.write_bit_long(geometry_ids.len() as i32);
                for geometry_id in geometry_ids {
                    self.writer.write_bit_long(*geometry_id);
                }
            }
            AssocConstraintNodeData::Line {
                geometry_dependency,
                geometry_node_id,
                point,
                direction,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*point);
                self.writer.write_3bit_double(*direction);
            }
            AssocConstraintNodeData::BoundedLine {
                geometry_dependency,
                geometry_node_id,
                point,
                direction,
                is_ray,
                start_point,
                end_point,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*point);
                self.writer.write_3bit_double(*direction);
                self.writer.write_bit(*is_ray);
                self.writer.write_3bit_double(*start_point);
                self.writer.write_3bit_double(*end_point);
            }
            AssocConstraintNodeData::Circle {
                geometry_dependency,
                geometry_node_id,
                center,
                normal,
                direction,
                radius,
                start_parameter,
                end_parameter,
                reserved,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*center);
                self.writer.write_3bit_double(*normal);
                self.writer.write_3bit_double(*direction);
                self.writer.write_bit_double(*radius);
                self.writer.write_bit_double(*start_parameter);
                self.writer.write_bit_double(*end_parameter);
                if self.version.r2013_plus(self.dxf_version) {
                    self.writer.write_bit_double(*reserved);
                }
            }
            AssocConstraintNodeData::Arc {
                geometry_dependency,
                geometry_node_id,
                center,
                normal,
                direction,
                radius,
                start_parameter,
                end_parameter,
                reserved,
                start_point,
                end_point,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*center);
                self.writer.write_3bit_double(*normal);
                self.writer.write_3bit_double(*direction);
                self.writer.write_bit_double(*radius);
                self.writer.write_bit_double(*start_parameter);
                self.writer.write_bit_double(*end_parameter);
                if self.version.r2013_plus(self.dxf_version) {
                    self.writer.write_bit_double(*reserved);
                }
                self.writer.write_3bit_double(*start_point);
                self.writer.write_3bit_double(*end_point);
            }
            AssocConstraintNodeData::Ellipse {
                geometry_dependency,
                geometry_node_id,
                center,
                major_axis,
                axis_ratio,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*center);
                self.writer.write_3bit_double(*major_axis);
                self.writer.write_bit_double(*axis_ratio);
            }
            AssocConstraintNodeData::BoundedEllipse {
                geometry_dependency,
                geometry_node_id,
                center,
                major_axis,
                axis_ratio,
                start_point,
                end_point,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_3bit_double(*center);
                self.writer.write_3bit_double(*major_axis);
                self.writer.write_bit_double(*axis_ratio);
                self.writer.write_3bit_double(*start_point);
                self.writer.write_3bit_double(*end_point);
            }
            AssocConstraintNodeData::Spline {
                geometry_dependency,
                geometry_node_id,
                rational,
                periodic,
                degree,
                knot_tolerance,
                knot_physical_length,
                knot_grow_length,
                knots,
                weight_physical_length,
                weight_grow_length,
                weights,
                control_point_physical_length,
                control_point_grow_length,
                control_points,
                implicit_point_ids,
            } => {
                self.write_assoc_handle(DwgReferenceType::SoftPointer, *geometry_dependency);
                self.writer.write_bit_long(*geometry_node_id);
                self.writer.write_bit(*rational);
                self.writer.write_bit(*periodic);
                self.writer.write_bit_long(*degree);
                self.writer.write_bit_double(*knot_tolerance);
                self.writer.write_bit_long(knots.len() as i32);
                self.writer.write_bit_long(*knot_physical_length);
                self.writer.write_bit_long(*knot_grow_length);
                for knot in knots {
                    self.writer.write_bit_double(*knot);
                }
                self.writer.write_bit_long(weights.len() as i32);
                self.writer.write_bit_long(*weight_physical_length);
                self.writer.write_bit_long(*weight_grow_length);
                for weight in weights {
                    self.writer.write_bit_double(*weight);
                }
                self.writer.write_bit_long(control_points.len() as i32);
                self.writer.write_bit_long(*control_point_physical_length);
                self.writer.write_bit_long(*control_point_grow_length);
                for point in control_points {
                    self.writer.write_3bit_double(*point);
                }
                self.writer.write_bit_long(implicit_point_ids.len() as i32);
                for point_id in implicit_point_ids {
                    self.writer.write_bit_long(*point_id);
                }
            }
        }
    }

    pub(super) fn write_associative_object(&mut self, object: &AssociativeObject) {
        let canonical = associative_canonical_name(&object.dxf_name);
        let prefixed = format!("ACDB{canonical}");
        let type_code = self
            .document
            .classes
            .get_by_name(&object.dxf_name)
            .or_else(|| self.document.classes.get_by_name(&prefixed))
            .map(|class| class.class_number)
            .unwrap_or(500);
        // AWE (T72/S3): an action parameter moved to its action is owned by it.
        let upgrade = self.assoc_upgrade.clone();
        let owner = upgrade
            .param_owner
            .get(&object.handle)
            .copied()
            .unwrap_or(object.owner);
        self.assoc_upgrading_body = upgrade.bodies.contains(&object.handle);
        self.assoc_upgrading_param = upgrade.param_owner.contains_key(&object.handle);
        if matches!(&object.data, AssociativeData::ViewRepActionBody(_)) {
            self.write_common_non_entity_data_relative_owner(
                type_code,
                object.handle,
                object.owner,
                &object.reactors,
                &object.xdictionary_handle,
            );
        } else {
            self.write_common_non_entity_data(
                type_code,
                object.handle,
                owner,
                &object.reactors,
                &object.xdictionary_handle,
            );
        }
        match &object.data {
            AssociativeData::Unknown => {}
            AssociativeData::Dependency(value) => self.write_assoc_dependency(value),
            AssociativeData::ValueDependency(value) => {
                self.write_assoc_dependency(&value.dependency);
                self.writer.write_bit_long(value.class_version);
                self.writer.write_variable_text(&value.name);
                self.write_assoc_eval(&value.value);
            }
            AssociativeData::GeomDependency(value) => {
                self.write_assoc_dependency(&value.dependency);
                self.writer.write_bit_short(value.class_version);
                self.writer.write_bit(value.enabled);
                let subent = &value.persistent_subent;
                if self.version.r2013_plus(self.dxf_version) {
                    self.writer.write_bit(subent.leading_flag);
                    self.writer.write_bit_long(
                        AssocPersistentSubentId::code_for_class_name(&subent.class_name)
                            .unwrap_or(subent.class_code),
                    );
                    for item in &subent.values {
                        self.writer.write_bit_long(*item);
                    }
                } else {
                    self.writer
                        .write_variable_text(subent.resolved_class_name());
                    // AWE (T319): the class fields follow the name before
                    // R2013 as well (see `read_persistent_subent`).
                    for item in &subent.values {
                        self.writer.write_bit_long(*item);
                    }
                }
                self.writer.write_bit(subent.dependent_on_compound_object);
            }
            AssociativeData::SurfaceActionBody(value) => self.write_assoc_surface(value),
            AssociativeData::Action(value) => {
                self.write_assoc_action_as(value, upgrade.actions.get(&object.handle), false)
            }
            AssociativeData::Network(value) => {
                let network = upgrade.networks.contains(&object.handle);
                self.write_assoc_action_as(&value.action, None, network);
                self.writer.write_bit_short(value.network_version);
                self.writer.write_bit_long(value.network_action_index);
                self.writer.write_bit_long(value.actions.len() as i32);
                for action in &value.actions {
                    self.writer.write_bit(action.is_owned);
                    self.write_assoc_handle(
                        if action.is_owned {
                            DwgReferenceType::HardOwnership
                        } else {
                            DwgReferenceType::SoftPointer
                        },
                        action.dependency,
                    );
                }
                // AWE (T72/S3): AutoCAD empties this list on the upgrade.
                let owned: &[Handle] = if network { &[] } else { &value.owned_actions };
                self.writer.write_bit_long(owned.len() as i32);
                self.write_assoc_handles(DwgReferenceType::SoftPointer, owned);
            }
            AssociativeData::AnnotationActionBody(value) => self.write_assoc_annotation(value),
            AssociativeData::PersSubentManager(value) => {
                self.writer.write_bit_long(value.class_version);
                for marker in value.markers {
                    self.writer.write_bit_long(marker);
                }
                for item in &value.values {
                    self.writer.write_bit_long(*item);
                }
                self.writer.write_bit(value.final_flag);
            }
            AssociativeData::EdgeActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.write_assoc_handle(DwgReferenceType::HardOwnership, value.parameter);
                self.writer.write_bit(value.has_action);
                self.writer.write_bit_long(value.action_type);
                // AWE (T483): before R2013 an arc or ellipse has no trailing
                // real. Writing it shifted everything after it by two bits:
                // the reference application dropped the path dependency of a
                // path array saved as 2007, and refused a 2010 file whose
                // path was a single arc.
                let skipped = if self.version.r2013_plus(self.dxf_version) {
                    Vec::new()
                } else {
                    value.r2013_only_curve_values()
                };
                for (index, item) in value.curve.iter().enumerate() {
                    if skipped.contains(&index) {
                        continue;
                    }
                    match item {
                        AssocCurveValue::Bool(value) => self.writer.write_bit(*value),
                        AssocCurveValue::Int(value) => self.writer.write_bit_long(*value),
                        AssocCurveValue::Real(value) => self.writer.write_bit_double(*value),
                        AssocCurveValue::Point(value) => self.writer.write_3bit_double(*value),
                    }
                }
            }
            AssociativeData::ConstraintGroup(value) => {
                self.write_assoc_action(&value.action);
                self.writer
                    .write_bit_long(if value.version == 0 { 2 } else { value.version });
                self.writer.write_bit(value.flag);
                for point in value.work_plane {
                    self.writer.write_3bit_double(point);
                }
                self.write_assoc_handle(DwgReferenceType::HardOwnership, value.dependency);
                self.writer.write_bit_long(value.actions.len() as i32);
                self.write_assoc_handles(DwgReferenceType::HardOwnership, &value.actions);
                if !self.version.r2013_plus(self.dxf_version) {
                    let registered: Vec<_> = value
                        .nodes
                        .iter()
                        .filter(|node| !node.class_name.is_empty())
                        .collect();
                    self.writer.write_bit_long(value.effective_next_node_id());
                    self.writer.write_bit_long(registered.len() as i32);
                    for node in registered {
                        self.writer.write_variable_text(&node.class_name);
                        self.write_constraint_node_common(node);
                        self.write_constraint_node_data(node);
                    }
                } else if let Some(first) = value.nodes.first() {
                    let registered: Vec<&AssocConstraintNode> = value
                        .nodes
                        .iter()
                        .skip(1)
                        .filter(|node| !node.class_name.is_empty())
                        .collect();
                    self.writer.write_bit_long(value.effective_next_node_id());
                    self.writer.write_bit_long(first.node_id);
                    self.writer.write_bit_long(first.connections.len() as i32);
                    for connection in &first.connections {
                        self.writer.write_bit_long(*connection);
                    }
                    self.writer.write_bit(first.status != 0);
                    let mut class_types: Vec<&str> = Vec::new();
                    for node in &registered {
                        if !class_types
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(&node.class_name))
                        {
                            class_types.push(&node.class_name);
                        }
                    }
                    self.writer.write_bit_long(class_types.len() as i32);
                    for class_name in &class_types {
                        self.writer.write_variable_text(class_name);
                    }
                    self.writer.write_bit_long(registered.len() as i32);
                    for node in &registered {
                        self.writer.write_bit(node.registry_flag);
                        let class_index = class_types
                            .iter()
                            .position(|name| name.eq_ignore_ascii_case(&node.class_name))
                            .map(|index| index as i32 + 1)
                            .unwrap_or(0);
                        self.writer.write_bit_long(class_index);
                        self.writer.write_bit_long(node.node_id);
                    }
                    for node in registered {
                        self.write_constraint_node_common(node);
                        self.write_constraint_node_data(node);
                    }
                } else {
                    // R2013+ keeps the registry fields even when the group has
                    // no nodes. BricsCAD rejects the shorter BL-only form.
                    self.writer.write_bit_long(value.effective_next_node_id());
                    self.writer.write_bit_long(0);
                    self.writer.write_bit_long(0);
                    self.writer.write_bit(false);
                    self.writer.write_bit_long(0);
                    self.writer.write_bit_long(0);
                }
            }
            AssociativeData::Variable(value) => {
                self.write_assoc_action(&value.action);
                self.writer.write_bit_long(value.class_version);
                self.writer.write_variable_text(&value.name);
                self.writer.write_variable_text(&value.expression);
                self.writer.write_variable_text(&value.evaluator);
                self.writer.write_variable_text(&value.description);
                self.write_assoc_eval(&value.value);
                self.writer.write_bit(value.has_cached_value);
                if value.has_cached_value {
                    self.writer.write_variable_text(&value.cached_value);
                }
                self.writer.write_bit(value.flag);
                self.writer.write_bit_long(value.dependencies.len() as i32);
                for dependency in &value.dependencies {
                    self.write_assoc_handle(DwgReferenceType::HardOwnership, dependency.dependency);
                    self.writer.write_bit_long(dependency.flags);
                }
            }
            AssociativeData::ActionParam(value) => self.write_assoc_action_param(value),
            AssociativeData::CompoundActionParam(value)
            | AssociativeData::PointRefActionParam(value) => self.write_assoc_compound(value),
            AssociativeData::OsnapPointRefActionParam(value) => {
                self.write_assoc_compound(&value.compound);
                self.writer.write_bit_short(value.status);
                self.writer.write_byte(value.osnap_mode);
                self.writer.write_bit_double(value.parameter);
            }
            AssociativeData::ObjectActionParam(value) => self.write_assoc_single_dependency(value),
            AssociativeData::PathActionParam(value) => {
                self.write_assoc_compound(&value.compound);
                self.writer.write_bit_long(value.version);
            }
            AssociativeData::DimDependencyBody(value) => {
                self.writer.write_bit_short(value.dependency_body_version);
                self.writer.write_bit_short(value.base_version);
                self.writer.write_variable_text(&value.name);
                self.writer.write_bit_short(value.class_version);
            }
            AssociativeData::FaceActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.writer.write_bit_long(value.index);
            }
            AssociativeData::VertexActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.writer.write_3bit_double(value.point);
            }
            AssociativeData::AsmBodyActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.write_acis_data(
                    value.point_of_reference,
                    &value.acis_data,
                    &value.wires,
                    &value.silhouettes,
                );
                if value.acis_data.is_binary {
                    self.write_assoc_handle(DwgReferenceType::SoftPointer, value.history);
                }
            }
            AssociativeData::ArrayParameters(value) => self.write_assoc_array_parameters(value),
            AssociativeData::ArrayActionBody(value) => self.write_assoc_array_body(value),
            AssociativeData::ArrayModifyActionBody(value) => {
                self.write_assoc_array_body(&value.body);
                self.writer.write_bit_short(value.status);
                self.writer
                    .write_bit_long(value.item_locations.len() as i32);
                for location in &value.item_locations {
                    for item in location {
                        self.writer.write_bit_long(*item);
                    }
                }
            }
            AssociativeData::DimensionAssociation(value) => self.write_dimension_association(value),
            AssociativeData::PersSubentManagerStatic(value) => {
                self.write_static_pers_subent_manager(value)
            }
            AssociativeData::ViewRepActionBody(value) => {
                self.write_assoc_action_body(&value.action_body);
                self.writer.write_bit_short(value.class_version);
                self.write_assoc_handle(DwgReferenceType::HardOwnership, value.view_rep);
                self.writer.write_bit_long(value.view_type);
                self.writer.write_bit_double(value.rotation);
            }
            AssociativeData::ViewObjectActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.writer.write_bit_short(value.class_version);
            }
            AssociativeData::ViewRepHatchManager(value) => {
                self.write_assoc_compound(&value.compound);
                self.writer.write_bit_short(value.class_version);
                self.writer.write_bit_long(value.items.len() as i32);
                for item in &value.items {
                    self.writer.write_bit_long_long(item.first_id);
                    self.writer.write_bit_long_long(item.second_id);
                    self.writer.write_bit_long(item.status);
                    self.write_assoc_handle(DwgReferenceType::SoftPointer, item.parameter);
                }
            }
            AssociativeData::ViewRepHatchActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.writer.write_bit_short(value.class_version);
                self.writer.write_3bit_double(value.normal);
                self.writer.write_bit_long(value.hatch_index);
                self.writer.write_bit_long(value.flags);
            }
            AssociativeData::SmartCenterActionBody(value) => {
                self.write_assoc_action_body(&value.action_body);
                self.write_assoc_parameter_body(&value.parameter_body);
                self.writer.write_bit_long(value.version);
            }
            AssociativeData::ViewLabelActionParam(value) => {
                self.write_assoc_single_dependency(&value.single_dependency);
                self.writer.write_bit_short(value.class_version);
                self.writer.write_bit_short(value.label_version);
                self.writer.write_2raw_double(value.offset);
                self.writer.write_byte(value.flag);
            }
        }
        self.assoc_upgrading_body = false;
        self.assoc_upgrading_param = false;
        self.register_object(object.handle);
    }
}
