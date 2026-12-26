//! AWE (T738): copying the 2D constraint network of a block, within a drawing
//! and to another one. The drawings are the repository's own fixtures (T735),
//! saved by the reference application.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use acadrust::objects::{AssocDependency, AssociativeData, ObjectType};
use acadrust::{CadDocument, DwgReader, Handle};

const NETWORK: &str = "ACAD_ASSOCNETWORK";

fn fixture(name: &str) -> CadDocument {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/acad/dynblocks")
        .join(name);
    DwgReader::from_file(path).unwrap().read().unwrap()
}

fn block(doc: &CadDocument, name: &str) -> (Handle, Vec<Handle>) {
    let b = doc.block_records.get(name).unwrap();
    (b.handle, b.entity_handles.clone())
}

fn entry(doc: &CadDocument, dictionary: Handle, key: &str) -> Handle {
    match doc.objects.get(&dictionary) {
        Some(ObjectType::Dictionary(d)) => d.entries.iter().find(|(k, _)| k == key).unwrap().1,
        other => panic!("{:?}", other),
    }
}

/// (the dictionary holding the network of `block`, the network).
fn network(doc: &CadDocument, block: Handle) -> (Handle, Handle) {
    let xdict = doc.extension_dictionary_handle(block).unwrap();
    let holder = entry(doc, xdict, NETWORK);
    (holder, entry(doc, holder, NETWORK))
}

fn dependency(object: &ObjectType) -> Option<&AssocDependency> {
    let ObjectType::Associative(o) = object else {
        return None;
    };
    match &o.data {
        AssociativeData::Dependency(d) => Some(d),
        AssociativeData::ValueDependency(d) => Some(&d.dependency),
        AssociativeData::GeomDependency(d) => Some(&d.dependency),
        _ => None,
    }
}

/// Every dependency of the drawing sits in one list with the others on its
/// target: `node` and `read_dependency` answer each other.
fn assert_linked(doc: &CadDocument) {
    for (handle, object) in &doc.objects {
        let Some(d) = dependency(object) else {
            continue;
        };
        if let Some(next) = doc.objects.get(&d.node).and_then(dependency) {
            assert_eq!(next.read_dependency, *handle);
            assert_eq!(next.dependent_on, d.dependent_on);
        }
        if let Some(previous) = doc.objects.get(&d.read_dependency).and_then(dependency) {
            assert_eq!(previous.node, *handle);
        }
    }
}

#[test]
fn a_copy_is_linked_in_and_removed_without_trace() {
    let mut doc = fixture("cons-ac1032.dwg");
    let (rect, members) = block(&doc, "AWE-CN-RECT");
    let (holder, source) = network(&doc, rect);
    let before: HashSet<Handle> = doc.objects.keys().copied().collect();
    let reactors: Vec<Vec<Handle>> = members.iter().map(|m| doc.persistent_reactors(*m)).collect();
    assert_linked(&doc);

    let mut fresh = |doc: &mut CadDocument| Some(doc.allocate_handle());
    // An entity without a counterpart: nothing is placed.
    assert!(doc
        .copy_constraint_network(source, holder, &HashMap::new(), &mut fresh)
        .is_none());
    assert_eq!(doc.objects.len(), before.len());

    // The block's own entities stand in for the copies.
    let map: HashMap<Handle, Handle> = members.iter().map(|m| (*m, *m)).collect();
    let copy = doc
        .copy_constraint_network(source, holder, &map, &mut fresh)
        .unwrap();
    let new = copy[&source];
    assert!(!before.contains(&new));
    assert_linked(&doc);
    let added = doc
        .objects
        .keys()
        .filter(|h| !before.contains(*h))
        .count();
    assert!(added > 10, "{}", added);
    assert!(members
        .iter()
        .zip(&reactors)
        .any(|(m, was)| doc.persistent_reactors(*m).len() > was.len()));

    assert!(doc.remove_constraint_network(new));
    let after: HashSet<Handle> = doc.objects.keys().copied().collect();
    assert_eq!(after, before);
    for (m, was) in members.iter().zip(&reactors) {
        assert_eq!(doc.persistent_reactors(*m), *was);
    }
    assert_linked(&doc);
    // Not a network.
    assert!(!doc.remove_constraint_network(holder));
}

#[test]
fn a_graph_with_constraints_names_the_entities_it_needs() {
    let mut doc = fixture("cons-ac1032.dwg");
    let (rect, members) = block(&doc, "AWE-CN-RECT");
    let graph = doc.export_block_graph(rect).unwrap();
    assert!(!graph.required_members().is_empty());
    assert!(graph.required_members().iter().all(|m| members.contains(m)));

    // A piece of the network is gone: the graph is not copied in part.
    let (_, source) = network(&doc, rect);
    let Some(ObjectType::Associative(o)) = doc.objects.get(&source) else {
        panic!("no network");
    };
    let AssociativeData::Network(n) = &o.data else {
        panic!("not a network");
    };
    let group = n.actions[0].dependency;
    doc.objects.remove(&group);
    assert!(doc.export_block_graph(rect).is_none());
}

#[test]
fn a_block_without_constraints_needs_nothing() {
    let doc = fixture("dynblocks-ac1032.dwg");
    let mut graphs = 0;
    for b in doc.block_records.iter() {
        if let Some(graph) = doc.export_block_graph(b.handle) {
            assert!(graph.required_members().is_empty(), "{}", b.name);
            graphs += 1;
        }
    }
    assert!(graphs > 0);
}
