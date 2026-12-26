//! Moving a block definition's object graph between drawings.
//!
//! A dynamic block keeps its parameters, grips and actions in an evaluation
//! graph owned by the extension dictionary of its block record, and names
//! itself through the record's XDATA. Copying only the record's entities
//! into another drawing leaves a plain block behind; these carry the graph
//! too, onto fresh handles.

use std::collections::{HashMap, HashSet};

use super::CadDocument;
use crate::classes::DxfClass;
use crate::objects::{
    AssocDependency, AssocNetwork, AssociativeData, BlockVisibilityParameter, ObjectType,
};
use crate::types::Handle;
use crate::xdata::{ExtendedData, XDataValue};

/// A block record's object graph lifted out of one drawing. See
/// [`CadDocument::export_block_graph`].
#[derive(Debug, Clone)]
pub struct BlockGraph {
    record: Handle,
    root: Option<Handle>,
    objects: Vec<(Handle, ObjectType)>,
    visibility: Vec<BlockVisibilityParameter>,
    representations: Vec<(Handle, Handle)>,
    xdata: Vec<(Handle, ExtendedData)>,
    classes: Vec<DxfClass>,
    /// AWE (T738): entities of the block its associative network depends on.
    members: Vec<Handle>,
}

impl BlockGraph {
    /// AWE (T738): the source entities that need a copy in the target block
    /// before [`CadDocument::import_block_graph`] can place the graph: the
    /// constrained geometry. Empty for a block without constraints.
    pub fn required_members(&self) -> &[Handle] {
        &self.members
    }
}

/// AWE (T738): associative objects of a 2D constraint network. The other
/// associative families (arrays, annotation, views) name objects outside the
/// block, so a graph holding one is still refused as a whole.
fn is_constraint_data(data: &AssociativeData) -> bool {
    matches!(
        data,
        AssociativeData::Network(_)
            | AssociativeData::ConstraintGroup(_)
            | AssociativeData::Variable(_)
            | AssociativeData::Dependency(_)
            | AssociativeData::ValueDependency(_)
            | AssociativeData::GeomDependency(_)
    )
}

/// AWE (T738): the dependency part of an associative dependency object.
fn dependency_of(object: &ObjectType) -> Option<&AssocDependency> {
    let ObjectType::Associative(object) = object else {
        return None;
    };
    match &object.data {
        AssociativeData::Dependency(d) => Some(d),
        AssociativeData::ValueDependency(d) => Some(&d.dependency),
        AssociativeData::GeomDependency(d) => Some(&d.dependency),
        _ => None,
    }
}

fn dependency_of_mut(object: &mut ObjectType) -> Option<&mut AssocDependency> {
    let ObjectType::Associative(object) = object else {
        return None;
    };
    match &mut object.data {
        AssociativeData::Dependency(d) => Some(d),
        AssociativeData::ValueDependency(d) => Some(&mut d.dependency),
        AssociativeData::GeomDependency(d) => Some(&mut d.dependency),
        _ => None,
    }
}

fn network_mut(object: &mut ObjectType) -> Option<&mut AssocNetwork> {
    match object {
        ObjectType::Associative(object) => match &mut object.data {
            AssociativeData::Network(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// AWE (T738): the objects a constraint-network object owns.
fn owned_by(data: &AssociativeData) -> Vec<Handle> {
    let mut owned = Vec::new();
    let action = match data {
        AssociativeData::Network(n) => {
            owned.extend(n.actions.iter().filter(|a| a.is_owned).map(|a| a.dependency));
            owned.extend(&n.owned_actions);
            Some(&n.action)
        }
        AssociativeData::ConstraintGroup(g) => {
            owned.push(g.dependency);
            owned.extend(&g.actions);
            Some(&g.action)
        }
        AssociativeData::Variable(v) => {
            owned.extend(v.dependencies.iter().map(|d| d.dependency));
            Some(&v.action)
        }
        AssociativeData::Dependency(d) => {
            owned.push(d.dependency_body);
            None
        }
        AssociativeData::ValueDependency(d) => {
            owned.push(d.dependency.dependency_body);
            None
        }
        AssociativeData::GeomDependency(d) => {
            owned.push(d.dependency.dependency_body);
            None
        }
        _ => None,
    };
    if let Some(action) = action {
        owned.push(action.action_body);
        owned.extend(
            action
                .dependencies
                .iter()
                .filter(|d| d.is_owned)
                .map(|d| d.dependency),
        );
        owned.extend(&action.owned_parameters);
    }
    owned.retain(|h| !h.is_null());
    owned
}

/// Visit every handle `object` refers to except its own. `false` for an
/// object kind whose references are not modelled, so it cannot be moved.
fn visit_references(object: &mut ObjectType, visit: &mut impl FnMut(&mut Handle)) -> bool {
    match object {
        ObjectType::Dictionary(d) => {
            visit(&mut d.owner);
            for (_, handle) in &mut d.entries {
                visit(handle);
            }
            d.reactors.iter_mut().for_each(&mut *visit);
            d.xdictionary_handle.iter_mut().for_each(visit);
        }
        ObjectType::DictionaryWithDefault(d) => {
            visit(&mut d.owner);
            for (_, handle) in &mut d.entries {
                visit(handle);
            }
            visit(&mut d.default_handle);
        }
        ObjectType::XRecord(x) => {
            visit(&mut x.owner);
            x.reactors.iter_mut().for_each(&mut *visit);
            x.xdictionary_handle.iter_mut().for_each(&mut *visit);
            for entry in &mut x.entries {
                if let crate::objects::XRecordValue::Handle(handle) = &mut entry.value {
                    visit(handle);
                }
            }
            for reference in &mut x.object_references {
                visit(&mut reference.handle);
            }
        }
        ObjectType::DynamicBlock(b) => b.visit_handles_mut(visit),
        ObjectType::BlockVisibilityParameter(p) => {
            let own = p.handle;
            p.visit_handles_mut(visit);
            p.handle = own;
        }
        // AWE (T738)
        ObjectType::Associative(a) if is_constraint_data(&a.data) => a.visit_handles_mut(visit),
        _ => return false,
    }
    true
}

impl CadDocument {
    /// The objects `root` owns, itself included, in the order they are
    /// reached. `None` when one of them cannot be moved.
    fn collect_tree(&self, root: Handle) -> Option<Vec<(Handle, ObjectType)>> {
        let mut objects = Vec::new();
        let mut seen = HashSet::new();
        let mut pending = vec![root];
        while let Some(handle) = pending.pop() {
            let owned = handle == root || self.owner_chain_reaches(handle, root);
            if !seen.insert(handle) || !owned {
                continue;
            }
            let Some(object) = self.objects.get(&handle) else {
                continue;
            };
            // The record's draw order (ACAD_SORTENTS) sits in the same extension
            // dictionary but belongs to the block's entities, not the graph:
            // leave it behind rather than refuse the whole graph.
            if matches!(object, ObjectType::SortEntitiesTable(_)) {
                continue;
            }
            let mut object = object.clone();
            if !visit_references(&mut object, &mut |child| pending.push(*child)) {
                return None;
            }
            objects.push((handle, object));
        }
        // AWE (T738): a network with a missing piece is not copied in part.
        let kept: HashSet<Handle> = objects.iter().map(|(handle, _)| *handle).collect();
        let whole = objects.iter().all(|(_, object)| match object {
            ObjectType::Associative(a) => owned_by(&a.data).iter().all(|h| kept.contains(h)),
            _ => true,
        });
        whole.then_some(objects)
    }

    /// AWE (T738): what the dependencies among `objects` hang on outside of
    /// `objects`.
    fn outside_targets(objects: &[(Handle, ObjectType)]) -> Vec<Handle> {
        let kept: HashSet<Handle> = objects.iter().map(|(handle, _)| *handle).collect();
        let mut targets: Vec<Handle> = objects
            .iter()
            .filter_map(|(_, object)| Some(dependency_of(object)?.dependent_on))
            .filter(|target| !target.is_null() && !kept.contains(target))
            .collect();
        targets.sort_unstable_by_key(|h| h.value());
        targets.dedup();
        targets
    }

    /// Insert copies of `objects` with every handle sent through `remap`,
    /// which holds the new handle of each of them.
    fn place_tree(&mut self, objects: &[(Handle, ObjectType)], remap: &HashMap<Handle, Handle>) {
        let mut rewrite = |handle: &mut Handle| {
            if let Some(mapped) = remap.get(handle) {
                *handle = *mapped;
            }
        };
        for (handle, object) in objects {
            let mut object = object.clone();
            object.set_handle(remap[handle]);
            visit_references(&mut object, &mut rewrite);
            if let ObjectType::XRecord(x) = &mut object {
                // The source's DWG bytes name the source's handles.
                x.raw_dwg_data = None;
                x.raw_dwg_handle_bits = 0;
                x.raw_dwg_version = None;
                x.preserve_object_reference_stream = false;
            }
            self.objects.insert(remap[handle], object);
        }
        if objects
            .iter()
            .any(|(_, object)| matches!(object, ObjectType::Associative(_)))
        {
            self.settle_dependencies(objects, remap);
        }
    }

    /// AWE (T738): the copies in `place_tree` still list reactors of the
    /// source, and their dependencies sit in the source's lists. Every object
    /// lists the dependencies on it as reactors, and those dependencies form a
    /// list through `read_dependency` (previous) and `node` (next): measured on
    /// `cons-ac1032.dwg`, where the dependencies of a definition and of each of
    /// its `*U` blocks on one parameter are one list in file order.
    fn settle_dependencies(
        &mut self,
        objects: &[(Handle, ObjectType)],
        remap: &HashMap<Handle, Handle>,
    ) {
        let known: HashSet<Handle> = remap.values().copied().collect();
        for (handle, _) in objects {
            match self.objects.get_mut(&remap[handle]) {
                Some(ObjectType::Associative(o)) => o.reactors.retain(|r| known.contains(r)),
                Some(ObjectType::DynamicBlock(o)) => o.reactors.retain(|r| known.contains(r)),
                _ => {}
            }
        }
        // Source target -> its dependencies here, in the order of the source's list.
        let mut lists: Vec<(Handle, Vec<Handle>)> = Vec::new();
        for (handle, object) in objects {
            let Some(d) = dependency_of(object).filter(|d| !d.dependent_on.is_null()) else {
                continue;
            };
            match lists.iter_mut().find(|(target, _)| *target == d.dependent_on) {
                Some((_, list)) => list.push(*handle),
                None => lists.push((d.dependent_on, vec![*handle])),
            }
        }
        let previous: HashMap<Handle, Handle> = objects
            .iter()
            .filter_map(|(handle, object)| Some((*handle, dependency_of(object)?.read_dependency)))
            .collect();
        for (target, list) in lists {
            let mut ordered: Vec<Handle> = Vec::with_capacity(list.len());
            for &head in &list {
                if list.contains(&previous[&head]) {
                    continue;
                }
                let mut next = Some(head);
                while let Some(at) = next.filter(|h| !ordered.contains(h)) {
                    ordered.push(at);
                    next = list.iter().copied().find(|h| previous[h] == at);
                }
            }
            // A damaged list (a loop has no head) keeps the order found.
            for h in list {
                if !ordered.contains(&h) {
                    ordered.push(h);
                }
            }
            let target = remap.get(&target).copied().unwrap_or(target);
            let copies: Vec<Handle> = ordered.iter().map(|h| remap[h]).collect();
            self.append_dependencies(target, &copies);
        }
    }

    /// AWE (T738): put the dependencies `added` at the end of the list on
    /// `target`, and among its reactors.
    fn append_dependencies(&mut self, target: Handle, added: &[Handle]) {
        let listed = match self.objects.get(&target) {
            Some(ObjectType::Associative(o)) => o.reactors.clone(),
            Some(ObjectType::DynamicBlock(o)) => o.reactors.clone(),
            _ => self.persistent_reactors(target),
        };
        let mut last = None;
        for reactor in listed {
            let Some(on) = self
                .objects
                .get(&reactor)
                .and_then(dependency_of)
                .map(|d| d.dependent_on)
            else {
                continue;
            };
            if on != target {
                // A copied entity brings the reactors of its source.
                if self.get_entity(target).is_some() {
                    self.remove_persistent_reactor(target, reactor);
                }
            } else if !added.contains(&reactor) {
                last = Some(reactor);
            }
        }
        for (i, handle) in added.iter().enumerate() {
            if let Some(d) = last
                .and_then(|h| self.objects.get_mut(&h))
                .and_then(dependency_of_mut)
            {
                d.node = *handle;
            }
            if let Some(d) = self.objects.get_mut(handle).and_then(dependency_of_mut) {
                d.read_dependency = last.unwrap_or(Handle::NULL);
                d.node = added.get(i + 1).copied().unwrap_or(Handle::NULL);
            }
            last = Some(*handle);
            match self.objects.get_mut(&target) {
                Some(ObjectType::Associative(o)) => {
                    if !o.reactors.contains(handle) {
                        o.reactors.push(*handle);
                    }
                }
                Some(ObjectType::DynamicBlock(o)) => {
                    if !o.reactors.contains(handle) {
                        o.reactors.push(*handle);
                    }
                }
                _ => self.add_persistent_reactor(target, *handle),
            }
        }
    }

    /// AWE (T738): copy associative network `source` (a block's constraint
    /// group, its variables and their dependencies) under dictionary `holder`
    /// of the same drawing. `map` sends the constrained entities to the ones
    /// the copy constrains; dependencies on parameters of a block's evaluation
    /// graph stay on them. The caller adds the copy to `holder` and to the
    /// network that lists it.
    ///
    /// Returns the handle each object was given. `None`, and nothing placed,
    /// when the network holds something this cannot move, when an entity is not
    /// in `map`, or when `fresh` runs out.
    pub fn copy_constraint_network(
        &mut self,
        source: Handle,
        holder: Handle,
        map: &HashMap<Handle, Handle>,
        fresh: &mut dyn FnMut(&mut CadDocument) -> Option<Handle>,
    ) -> Option<HashMap<Handle, Handle>> {
        match self.objects.get(&source)? {
            ObjectType::Associative(a) if matches!(a.data, AssociativeData::Network(_)) => {}
            _ => return None,
        }
        let objects = self.collect_tree(source)?;
        let placed = Self::outside_targets(&objects).iter().all(|target| {
            map.contains_key(target)
                || matches!(self.objects.get(target), Some(ObjectType::DynamicBlock(_)))
        });
        if !placed {
            return None;
        }
        let mut remap = map.clone();
        remap.insert(self.object_owner(source)?, holder);
        for (handle, _) in &objects {
            let new = fresh(self)?;
            remap.insert(*handle, new);
        }
        self.place_tree(&objects, &remap);
        if let Some(n) = self.objects.get_mut(&remap[&source]).and_then(network_mut) {
            // The deleted actions of the source are not in the copy.
            n.network_action_index = n.actions.len() as i32;
        }
        Some(remap)
    }

    /// AWE (T738): the reverse of
    /// [`copy_constraint_network`](Self::copy_constraint_network): remove
    /// network `network` with all it owns, its place in the dependency lists
    /// and in the network that lists it. `false`, and nothing removed, when it
    /// holds something this cannot move. The caller removes it from its holder.
    pub fn remove_constraint_network(&mut self, network: Handle) -> bool {
        let parent = match self.objects.get_mut(&network).and_then(network_mut) {
            Some(n) => n.action.owning_network,
            None => return false,
        };
        let Some(objects) = self.collect_tree(network) else {
            return false;
        };
        let gone: HashSet<Handle> = objects.iter().map(|(handle, _)| *handle).collect();
        for (handle, _) in &objects {
            // Read again: the links move while the list shrinks.
            let Some(d) = self.objects.get(handle).and_then(dependency_of).cloned() else {
                continue;
            };
            if let Some(p) = self
                .objects
                .get_mut(&d.read_dependency)
                .and_then(dependency_of_mut)
            {
                p.node = d.node;
            }
            if let Some(n) = self.objects.get_mut(&d.node).and_then(dependency_of_mut) {
                n.read_dependency = d.read_dependency;
            }
            if gone.contains(&d.dependent_on) {
                continue;
            }
            match self.objects.get_mut(&d.dependent_on) {
                Some(ObjectType::Associative(o)) => o.reactors.retain(|r| r != handle),
                Some(ObjectType::DynamicBlock(o)) => o.reactors.retain(|r| r != handle),
                _ => {
                    self.remove_persistent_reactor(d.dependent_on, *handle);
                }
            }
        }
        for handle in &gone {
            self.objects.remove(handle);
        }
        if let Some(n) = self.objects.get_mut(&parent).and_then(network_mut) {
            n.actions.retain(|a| a.dependency != network);
        }
        true
    }

    /// Lift block record `record`'s object graph: its extension dictionary
    /// and every object that dictionary owns, with the record's XDATA.
    /// `None` when there is nothing to carry, or when the graph holds an
    /// object kind that cannot be moved (the block then copies plain).
    pub fn export_block_graph(&self, record: Handle) -> Option<BlockGraph> {
        let root = self.extension_dictionary_handle(record);
        let mut objects = match root {
            Some(root) => self.collect_tree(root)?,
            None => Vec::new(),
        };
        // AWE (T738): constraints may hang on the block's own entities only.
        let members = Self::outside_targets(&objects);
        if !members.is_empty() {
            let own: HashSet<Handle> = self
                .block_records
                .iter()
                .find(|b| b.handle == record)?
                .entity_handles
                .iter()
                .copied()
                .collect();
            if !members.iter().all(|m| own.contains(m)) {
                return None;
            }
        }
        let kept: HashSet<Handle> = objects.iter().map(|(handle, _)| *handle).collect();
        for (_, object) in &mut objects {
            if let ObjectType::Dictionary(d) = object {
                d.entries.retain(|(_, handle)| {
                    kept.contains(handle)
                        || !matches!(self.objects.get(handle), Some(ObjectType::SortEntitiesTable(_)))
                });
            }
        }
        let mut xdata: Vec<(Handle, ExtendedData)> = std::iter::once(record)
            .chain(objects.iter().map(|(handle, _)| *handle))
            .filter_map(|handle| Some((handle, self.object_xdata.get(&handle)?.clone())))
            .collect();
        for (_, data) in &mut xdata {
            data.raw_dwg_eed.clear();
        }
        if objects.is_empty() && xdata.is_empty() {
            return None;
        }
        let visibility = objects
            .iter()
            .filter_map(|(handle, _)| self.block_visibility_params.get(handle).cloned())
            .collect();
        let representations = objects
            .iter()
            .filter_map(|(handle, _)| Some((*handle, *self.block_representations.get(handle)?)))
            .collect();
        let classes = objects
            .iter()
            .filter_map(|(_, object)| match object {
                ObjectType::DynamicBlock(b) => Some(b.dxf_name.as_str()),
                ObjectType::BlockVisibilityParameter(_) => Some("BLOCKVISIBILITYPARAMETER"),
                ObjectType::Associative(a) => Some(a.dxf_name.as_str()),
                _ => None,
            })
            .filter_map(|name| self.classes.get_by_name(name).cloned())
            .collect();
        Some(BlockGraph {
            record,
            root,
            objects,
            visibility,
            representations,
            xdata,
            classes,
            members,
        })
    }

    /// Recreate `graph` on block record `record` of this drawing, on fresh
    /// handles. `map` sends the source handles the graph names outside
    /// itself (the definition's members) to their copies here; a reference
    /// neither in the graph nor in `map` is kept as it was.
    ///
    /// AWE (T738): `map` must hold [`BlockGraph::required_members`]. The
    /// constraint network arrives without an owning network: the caller lists
    /// it in the one of this drawing.
    pub fn import_block_graph(
        &mut self,
        graph: &BlockGraph,
        record: Handle,
        map: &HashMap<Handle, Handle>,
    ) {
        let mut remap = map.clone();
        remap.insert(graph.record, record);
        for (handle, _) in &graph.objects {
            let fresh = self.allocate_handle();
            remap.insert(*handle, fresh);
        }
        let mut rewrite = |handle: &mut Handle| {
            if let Some(mapped) = remap.get(handle) {
                *handle = *mapped;
            }
        };
        // AWE (T738): a copied entity still lists the source's dependencies.
        let sources: HashSet<Handle> = graph.objects.iter().map(|(handle, _)| *handle).collect();
        for member in graph.members.iter().filter_map(|m| map.get(m)) {
            for reactor in self.persistent_reactors(*member) {
                if sources.contains(&reactor) {
                    self.remove_persistent_reactor(*member, reactor);
                }
            }
        }
        self.place_tree(&graph.objects, &remap);
        for (handle, _) in &graph.objects {
            if let Some(n) = self.objects.get_mut(&remap[handle]).and_then(network_mut) {
                if !remap.values().any(|h| *h == n.action.owning_network) {
                    n.action.owning_network = Handle::NULL;
                }
            }
        }
        for parameter in &graph.visibility {
            let mut parameter = parameter.clone();
            parameter.visit_handles_mut(&mut rewrite);
            self.block_visibility_params
                .insert(parameter.handle, parameter);
        }
        for (data, definition) in &graph.representations {
            let mut definition = *definition;
            rewrite(&mut definition);
            self.block_representations.insert(remap[data], definition);
        }
        for (handle, data) in &graph.xdata {
            let mut copy = ExtendedData::new();
            for record in data.records() {
                let mut record = record.clone();
                for value in &mut record.values {
                    if let XDataValue::Handle(handle) = value {
                        rewrite(handle);
                    }
                }
                if !self.app_ids.contains(&record.application_name) {
                    let mut app = crate::tables::AppId::new(&record.application_name);
                    app.handle = self.allocate_handle();
                    let _ = self.app_ids.add(app);
                }
                copy.add_record(record);
            }
            self.object_xdata.insert(remap[handle], copy);
        }
        if let Some(root) = graph.root {
            self.xdic_by_handle.insert(record, remap[&root]);
        }
        for class in &graph.classes {
            if !self.classes.contains(&class.dxf_name) {
                self.classes.add_or_update(class.clone());
            }
        }
    }
}
