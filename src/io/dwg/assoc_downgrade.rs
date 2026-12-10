//! AWE (T293): associative networks saved from the R2013+ layout to an older
//! DWG version.
//!
//! The reverse of T72/S3 (`object_writer::associative::AssocUpgrade`). From
//! R2013 an ACTION owns its action parameters and value parameters (class
//! version 2: `owned_parameters`, `values`) and the parameter-based action body
//! stores none; every action parameter carries the R2013 flag and a version
//! field. Before R2013 the body owns them and the parameter has neither.
//!
//! A drawing read from R2013+ and saved as 2004 kept the R2013 layout: actions
//! at class version 2, empty parameter bodies, parameters owned by the action
//! and flagged R2013 in a file that has no version field for them. The
//! reference CAD application refused the file (`ErrorStatus=53`) and its
//! RECOVER crashed (corpus G0, `c028`: an associative path array).
//!
//! Observed on that drawing, by comparing the DXF the reference application
//! writes as 2018 and as 2004 (public DXF group codes only), a down-save:
//! - writes every action (and the action part of every network) at class
//!   version 1, without the parameter and value lists;
//! - moves those lists to the action's parameter-based body, whose action-body
//!   version goes from 2 to 1;
//! - makes the body the owner of the moved parameters;
//! - writes every action parameter with the flag 0;
//! - lists, in a network's old owned-action list, the actions it references.
//!
//! The evaluation status of actions and dependencies, which the reference
//! application also changed, is left as read: it is not part of the layout.
//!
//! Runs only on the output copy, for R13–R2010 targets other than the version
//! the drawing was read from.

use std::borrow::Cow;

use crate::document::CadDocument;
use crate::objects::{
    AssocAction, AssocActionBody, AssocActionParam, AssocParamBasedActionBody, AssocValueParam,
    AssociativeData, ObjectType,
};
use crate::types::{DxfVersion, Handle};

/// Prepare the output copy of `document` for a pre-R2013 DWG save.
pub(crate) fn prepare_for_save(document: &mut Cow<'_, CadDocument>) {
    let target = document.version;
    if target <= DxfVersion::AC1009 || target >= DxfVersion::AC1027 {
        return;
    }
    // A save back to the version the drawing came from writes what it read.
    // AWE (T483): objects added after the read (no source version) are in the
    // R2013+ layout whatever the drawing was read from, so they alone still
    // go through the down-save.
    let new_only = document.dwg_source_version == Some(target);
    let plan = Plan::build(document.as_ref(), target, new_only);
    if plan.is_empty() {
        return;
    }
    plan.apply(document.to_mut(), target);
}

#[derive(Debug, Default)]
struct Plan {
    /// Objects holding an action to write at class version 1.
    actions: Vec<Handle>,
    /// Body handle -> parameters and values moved from its action.
    bodies: Vec<(Handle, Vec<Handle>, Vec<AssocValueParam>)>,
    /// Parameter handle -> its new owner (the body).
    param_owner: Vec<(Handle, Handle)>,
    /// Action parameters that carry the R2013 flag.
    flagged_params: Vec<Handle>,
    /// AWE (T601): parameter-based action bodies still at action-body
    /// version 2 that no planned action moves parameters to, among them
    /// bodies whose action is not in the drawing.
    body_versions: Vec<Handle>,
}

impl Plan {
    fn build(document: &CadDocument, target: DxfVersion, new_only: bool) -> Self {
        let mut plan = Self::default();
        let mut handles: Vec<Handle> = document.objects.keys().copied().collect();
        handles.sort_by_key(|handle| handle.value());
        for handle in handles {
            let Some(ObjectType::Associative(object)) = document.objects.get(&handle) else {
                continue;
            };
            if new_only && object.source_version.is_some() {
                continue;
            }
            if action_param(&object.data).is_some_and(|param| param.is_r2013 != 0) {
                plan.flagged_params.push(handle);
            }
            if action_body(&object.data, target).is_some_and(|body| body.version >= 2) {
                plan.body_versions.push(handle);
            }
            let Some(action) = action(&object.data) else {
                continue;
            };
            if action.class_version < 2 {
                continue;
            }
            if action.owned_parameters.is_empty() && action.values.is_empty() {
                plan.actions.push(handle);
                continue;
            }
            // The parameters need a pre-R2013 home: an empty parameter body.
            let body_free = match document.objects.get(&action.action_body) {
                Some(ObjectType::Associative(body)) => parameter_body(&body.data, target)
                    .is_some_and(|pb| pb.dependencies.is_empty() && pb.values.is_empty()),
                _ => false,
            };
            if !body_free {
                continue;
            }
            plan.actions.push(handle);
            plan.bodies.push((
                action.action_body,
                action.owned_parameters.clone(),
                action.values.clone(),
            ));
            for param in &action.owned_parameters {
                plan.param_owner.push((*param, action.action_body));
            }
        }
        plan
    }

    fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.flagged_params.is_empty() && self.body_versions.is_empty()
    }

    fn apply(self, document: &mut CadDocument, target: DxfVersion) {
        for handle in &self.actions {
            let Some(ObjectType::Associative(object)) = document.objects.get_mut(handle) else {
                continue;
            };
            if let Some(action) = action_mut(&mut object.data) {
                action.class_version = 1;
                action.owned_parameters.clear();
                action.values.clear();
            }
            if let AssociativeData::Network(network) = &mut object.data {
                if network.owned_actions.is_empty() {
                    network.owned_actions = network
                        .actions
                        .iter()
                        .map(|item| item.dependency)
                        .filter(|dependency| !dependency.is_null())
                        .collect();
                }
            }
        }
        for (handle, params, values) in self.bodies {
            let Some(ObjectType::Associative(object)) = document.objects.get_mut(&handle) else {
                continue;
            };
            if let Some((action_body, pb)) = body_mut(&mut object.data, target) {
                if action_body.version >= 2 {
                    action_body.version = 1;
                }
                pb.dependencies = params;
                pb.values = values;
            }
        }
        for (handle, owner) in self.param_owner {
            if let Some(ObjectType::Associative(object)) = document.objects.get_mut(&handle) {
                object.owner = owner;
            }
        }
        for handle in &self.flagged_params {
            if let Some(ObjectType::Associative(object)) = document.objects.get_mut(handle) {
                if let Some(param) = action_param_mut(&mut object.data) {
                    param.is_r2013 = 0;
                }
            }
        }
        // AWE (T601): the down-save writes every parameter-based body at
        // action-body version 1, also one whose action moved nothing to it or
        // is missing. A WORK drawing (2018) held two array action bodies whose
        // action was not in the file (the reference application leaves them
        // out of its DXF); saved as 2004 at version 2 the reference
        // application refused the file (`ErrorStatus=53`, RECOVER:
        // `eDwgObjectImproperlyRead` on both bodies). At version 1 it opens
        // with the AUDIT of the original.
        for handle in &self.body_versions {
            if let Some(ObjectType::Associative(object)) = document.objects.get_mut(handle) {
                if let Some((action_body, _)) = body_mut(&mut object.data, target) {
                    if action_body.version >= 2 {
                        action_body.version = 1;
                    }
                }
            }
        }
    }
}

fn action(data: &AssociativeData) -> Option<&AssocAction> {
    match data {
        AssociativeData::Action(value) => Some(value),
        AssociativeData::Network(value) => Some(&value.action),
        AssociativeData::Variable(value) => Some(&value.action),
        AssociativeData::ConstraintGroup(value) => Some(&value.action),
        _ => None,
    }
}

fn action_mut(data: &mut AssociativeData) -> Option<&mut AssocAction> {
    match data {
        AssociativeData::Action(value) => Some(value),
        AssociativeData::Network(value) => Some(&mut value.action),
        AssociativeData::Variable(value) => Some(&mut value.action),
        AssociativeData::ConstraintGroup(value) => Some(&mut value.action),
        _ => None,
    }
}

/// The parameter body a pre-R2013 `target` writes for this action body. An
/// annotation body has none from R2010 on (it writes a version and a
/// dependency instead).
fn parameter_body(
    data: &AssociativeData,
    target: DxfVersion,
) -> Option<&AssocParamBasedActionBody> {
    match data {
        AssociativeData::SurfaceActionBody(value) => Some(&value.parameter_body),
        AssociativeData::AnnotationActionBody(value) if target < DxfVersion::AC1024 => {
            Some(&value.annotation.parameter_body)
        }
        AssociativeData::ArrayActionBody(value) => Some(&value.parameter_body),
        AssociativeData::ArrayModifyActionBody(value) => Some(&value.body.parameter_body),
        AssociativeData::SmartCenterActionBody(value) => Some(&value.parameter_body),
        _ => None,
    }
}

fn action_body(data: &AssociativeData, target: DxfVersion) -> Option<&AssocActionBody> {
    match data {
        AssociativeData::SurfaceActionBody(value) => Some(&value.action_body),
        AssociativeData::AnnotationActionBody(value) if target < DxfVersion::AC1024 => {
            Some(&value.annotation.action_body)
        }
        AssociativeData::ArrayActionBody(value) => Some(&value.action_body),
        AssociativeData::ArrayModifyActionBody(value) => Some(&value.body.action_body),
        AssociativeData::SmartCenterActionBody(value) => Some(&value.action_body),
        _ => None,
    }
}

fn body_mut(
    data: &mut AssociativeData,
    target: DxfVersion,
) -> Option<(&mut AssocActionBody, &mut AssocParamBasedActionBody)> {
    match data {
        AssociativeData::SurfaceActionBody(value) => {
            Some((&mut value.action_body, &mut value.parameter_body))
        }
        AssociativeData::AnnotationActionBody(value) if target < DxfVersion::AC1024 => Some((
            &mut value.annotation.action_body,
            &mut value.annotation.parameter_body,
        )),
        AssociativeData::ArrayActionBody(value) => {
            Some((&mut value.action_body, &mut value.parameter_body))
        }
        AssociativeData::ArrayModifyActionBody(value) => {
            Some((&mut value.body.action_body, &mut value.body.parameter_body))
        }
        AssociativeData::SmartCenterActionBody(value) => {
            Some((&mut value.action_body, &mut value.parameter_body))
        }
        _ => None,
    }
}

fn action_param(data: &AssociativeData) -> Option<&AssocActionParam> {
    use AssociativeData as D;
    Some(match data {
        D::ActionParam(value) => value,
        D::EdgeActionParam(value) => &value.single_dependency.action_param,
        D::CompoundActionParam(value) | D::PointRefActionParam(value) => &value.action_param,
        D::OsnapPointRefActionParam(value) => &value.compound.action_param,
        D::ObjectActionParam(value) => &value.action_param,
        D::PathActionParam(value) => &value.compound.action_param,
        D::FaceActionParam(value) => &value.single_dependency.action_param,
        D::VertexActionParam(value) => &value.single_dependency.action_param,
        D::AsmBodyActionParam(value) => &value.single_dependency.action_param,
        D::ViewObjectActionParam(value) => &value.single_dependency.action_param,
        D::ViewRepHatchManager(value) => &value.compound.action_param,
        D::ViewRepHatchActionParam(value) => &value.single_dependency.action_param,
        D::ViewLabelActionParam(value) => &value.single_dependency.action_param,
        _ => return None,
    })
}

fn action_param_mut(data: &mut AssociativeData) -> Option<&mut AssocActionParam> {
    use AssociativeData as D;
    Some(match data {
        D::ActionParam(value) => value,
        D::EdgeActionParam(value) => &mut value.single_dependency.action_param,
        D::CompoundActionParam(value) | D::PointRefActionParam(value) => &mut value.action_param,
        D::OsnapPointRefActionParam(value) => &mut value.compound.action_param,
        D::ObjectActionParam(value) => &mut value.action_param,
        D::PathActionParam(value) => &mut value.compound.action_param,
        D::FaceActionParam(value) => &mut value.single_dependency.action_param,
        D::VertexActionParam(value) => &mut value.single_dependency.action_param,
        D::AsmBodyActionParam(value) => &mut value.single_dependency.action_param,
        D::ViewObjectActionParam(value) => &mut value.single_dependency.action_param,
        D::ViewRepHatchManager(value) => &mut value.compound.action_param,
        D::ViewRepHatchActionParam(value) => &mut value.single_dependency.action_param,
        D::ViewLabelActionParam(value) => &mut value.single_dependency.action_param,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::{AssocActionDependency, AssocArrayActionBody, AssocNetwork};
    use crate::objects::{AssocVertexActionParam, AssociativeObject};

    fn put(document: &mut CadDocument, handle: u64, owner: u64, name: &str, data: AssociativeData) {
        let mut object = AssociativeObject::new(name, "");
        object.handle = Handle::new(handle);
        object.owner = Handle::new(owner);
        object.data = data;
        document
            .objects
            .insert(Handle::new(handle), ObjectType::Associative(object));
    }

    /// Network 0x100 -> action 0x101 -> array body 0x102, vertex parameter
    /// 0x103 owned by the action (R2013+ layout).
    fn r2018_network() -> CadDocument {
        let mut document = CadDocument::new();
        document.version = DxfVersion::AC1032;
        let mut network = AssocNetwork::default();
        network.action.class_version = 2;
        network.actions.push(AssocActionDependency {
            is_owned: true,
            dependency: Handle::new(0x101),
        });
        put(
            &mut document,
            0x100,
            0,
            "ACDBASSOCNETWORK",
            AssociativeData::Network(network),
        );
        let mut action = AssocAction::default();
        action.class_version = 2;
        action.owning_network = Handle::new(0x100);
        action.action_body = Handle::new(0x102);
        action.owned_parameters = vec![Handle::new(0x103)];
        action.values = vec![AssocValueParam {
            name: "Items".into(),
            ..Default::default()
        }];
        put(
            &mut document,
            0x101,
            0x100,
            "ACDBASSOCACTION",
            AssociativeData::Action(action),
        );
        let mut body = AssocArrayActionBody::default();
        body.action_body.version = 2;
        put(
            &mut document,
            0x102,
            0x101,
            "ACDBASSOCARRAYACTIONBODY",
            AssociativeData::ArrayActionBody(body),
        );
        let mut param = AssocVertexActionParam::default();
        param.single_dependency.action_param.is_r2013 = 1;
        put(
            &mut document,
            0x103,
            0x101,
            "ACDBASSOCVERTEXACTIONPARAM",
            AssociativeData::VertexActionParam(param),
        );
        document
    }

    fn assoc(document: &CadDocument, handle: u64) -> &AssociativeObject {
        match document.objects.get(&Handle::new(handle)) {
            Some(ObjectType::Associative(object)) => object,
            other => panic!("0x{handle:X} is not associative: {other:?}"),
        }
    }

    #[test]
    fn r2004_target_moves_parameters_back_to_the_body() {
        let mut source = r2018_network();
        source.version = DxfVersion::AC1018;
        source.dwg_source_version = Some(DxfVersion::AC1032);
        let mut cow = Cow::Borrowed(&source);
        prepare_for_save(&mut cow);
        let out = cow.as_ref();

        let AssociativeData::Network(network) = &assoc(out, 0x100).data else {
            panic!()
        };
        assert_eq!(network.action.class_version, 1);
        assert_eq!(network.owned_actions, vec![Handle::new(0x101)]);
        let AssociativeData::Action(action) = &assoc(out, 0x101).data else {
            panic!()
        };
        assert_eq!(action.class_version, 1);
        assert!(action.owned_parameters.is_empty() && action.values.is_empty());
        let AssociativeData::ArrayActionBody(body) = &assoc(out, 0x102).data else {
            panic!()
        };
        assert_eq!(body.action_body.version, 1);
        assert_eq!(body.parameter_body.dependencies, vec![Handle::new(0x103)]);
        assert_eq!(body.parameter_body.values.len(), 1);
        assert_eq!(body.parameter_body.values[0].name, "Items");
        let param = assoc(out, 0x103);
        assert_eq!(param.owner, Handle::new(0x102));
        let AssociativeData::VertexActionParam(vertex) = &param.data else {
            panic!()
        };
        assert_eq!(vertex.single_dependency.action_param.is_r2013, 0);
    }

    #[test]
    fn r2013_plus_and_same_version_targets_are_left_alone() {
        for (target, source) in [
            (DxfVersion::AC1032, Some(DxfVersion::AC1032)),
            (DxfVersion::AC1027, Some(DxfVersion::AC1032)),
            (DxfVersion::AC1018, Some(DxfVersion::AC1018)),
        ] {
            let mut document = r2018_network();
            document.version = target;
            document.dwg_source_version = source;
            // Objects read from the source file carry its version.
            for object in document.objects.values_mut() {
                if let ObjectType::Associative(object) = object {
                    object.source_version = source;
                }
            }
            let mut cow = Cow::Borrowed(&document);
            prepare_for_save(&mut cow);
            assert!(
                matches!(cow, Cow::Borrowed(_)),
                "{target:?} from {source:?}"
            );
        }
    }

    /// AWE (T483): a network added to a drawing read from R2004 (no source
    /// version on its objects) is in the R2013+ layout and is still converted
    /// when the drawing is saved back as R2004.
    #[test]
    fn objects_added_after_the_read_are_converted_on_a_same_version_save() {
        let mut document = r2018_network();
        document.version = DxfVersion::AC1018;
        document.dwg_source_version = Some(DxfVersion::AC1018);
        let mut cow = Cow::Borrowed(&document);
        prepare_for_save(&mut cow);
        assert!(matches!(cow, Cow::Owned(_)));
        let AssociativeData::Action(action) = &assoc(&cow, 0x101).data else {
            panic!("action");
        };
        assert_eq!(action.class_version, 1);
        assert!(action.owned_parameters.is_empty() && action.values.is_empty());
        let AssociativeData::ArrayActionBody(body) = &assoc(&cow, 0x102).data else {
            panic!("body");
        };
        assert_eq!(body.parameter_body.dependencies, vec![Handle::new(0x103)]);
        assert_eq!(assoc(&cow, 0x103).owner, Handle::new(0x102));
    }

    /// AWE (T601): a body whose action is not in the drawing still goes to
    /// action-body version 1, and stays in the drawing.
    #[test]
    fn orphan_bodies_are_written_at_version_1() {
        let mut document = r2018_network();
        document.version = DxfVersion::AC1018;
        document.dwg_source_version = Some(DxfVersion::AC1032);
        let mut orphan = AssocArrayActionBody::default();
        orphan.action_body.version = 2;
        put(
            &mut document,
            0x200,
            0x1FF,
            "ACDBASSOCARRAYACTIONBODY",
            AssociativeData::ArrayActionBody(orphan),
        );
        let mut cow = Cow::Borrowed(&document);
        prepare_for_save(&mut cow);
        let AssociativeData::ArrayActionBody(body) = &assoc(&cow, 0x200).data else {
            panic!("orphan body");
        };
        assert_eq!(body.action_body.version, 1);
        assert_eq!(assoc(&cow, 0x200).owner, Handle::new(0x1FF));

        // A save as R2013+ keeps version 2.
        document.version = DxfVersion::AC1032;
        let mut cow = Cow::Borrowed(&document);
        prepare_for_save(&mut cow);
        let AssociativeData::ArrayActionBody(body) = &assoc(&cow, 0x200).data else {
            panic!("orphan body");
        };
        assert_eq!(body.action_body.version, 2);
    }

    #[test]
    fn parameters_without_a_free_body_stay_on_the_action() {
        let mut document = r2018_network();
        document.version = DxfVersion::AC1018;
        document.dwg_source_version = Some(DxfVersion::AC1032);
        document.objects.remove(&Handle::new(0x102));
        let mut cow = Cow::Borrowed(&document);
        prepare_for_save(&mut cow);
        let out = cow.as_ref();
        let AssociativeData::Action(action) = &assoc(out, 0x101).data else {
            panic!()
        };
        assert_eq!(action.class_version, 2);
        assert_eq!(action.owned_parameters, vec![Handle::new(0x103)]);
        assert_eq!(assoc(out, 0x103).owner, Handle::new(0x101));
    }
}
