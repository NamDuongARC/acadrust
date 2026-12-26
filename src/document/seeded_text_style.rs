//! AWE (T740): the Standard text style a new document is seeded with.
//!
//! Both readers fill a new document, so a drawing whose Standard was renamed
//! got a second one on open and wrote it on save. The style leaves again when
//! the source has other text styles and nothing in the document needs it.

use std::collections::HashSet;

use super::CadDocument;
use crate::entities::{
    CellStyle, EntityType, ExtendedEntityData, LeaderContentType, MText, Table,
};
use crate::objects::ObjectType;
use crate::types::Handle;

const STANDARD: &str = "Standard";

fn is_standard(name: &str) -> bool {
    name.eq_ignore_ascii_case(STANDARD)
}

/// Remove the seeded Standard text style. The caller has made sure that the
/// source has no such record, that every source STYLE record decoded, and that
/// the header selects styles of the source.
///
/// The style stays, and `false` is returned, when the source has no text style
/// of its own, or when anything still falls back to Standard: a reference by
/// that name, or a handle that is null or names no text style. Such text must
/// draw and save as before.
pub(crate) fn drop_seeded_text_style(document: &mut CadDocument) -> bool {
    if !document.text_styles.contains(STANDARD) {
        return false;
    }
    let own: Vec<_> = document
        .text_styles
        .iter()
        .filter(|s| !is_standard(&s.name))
        .collect();
    if !own
        .iter()
        .any(|s| !s.name.is_empty() && !s.is_shape_file && !s.name.contains('|'))
    {
        return false;
    }
    // A source style may have the very handle of the seeded one (a Standard
    // that was renamed keeps its handle): that handle means the source style.
    let users = Users {
        styles: own
            .iter()
            .map(|s| s.handle)
            .filter(|handle| !handle.is_null())
            .collect(),
    };
    if users.any_in(document) {
        return false;
    }
    document.text_styles.remove(STANDARD).is_some()
}

/// Finds what still needs the seeded style.
struct Users {
    /// Handles of the other text styles.
    styles: HashSet<Handle>,
}

impl Users {
    fn resolves(&self, handle: Option<Handle>) -> bool {
        handle.is_some_and(|handle| self.styles.contains(&handle))
    }

    /// A reference that may have a handle, a name or both. Neither is no
    /// reference: the value is inherited.
    fn needs(&self, handle: Option<Handle>, name: &str) -> bool {
        if self.resolves(handle) {
            return false;
        }
        is_standard(name) || (name.is_empty() && handle.is_some_and(|handle| !handle.is_null()))
    }

    fn any_in(&self, document: &CadDocument) -> bool {
        document
            .dim_styles
            .iter()
            .any(|style| is_standard(&style.dimtxsty))
            || document.line_types.iter().any(|line_type| {
                line_type
                    .elements
                    .iter()
                    .filter_map(|element| element.complex.as_ref())
                    .any(|complex| !self.resolves(Some(complex.style_handle)))
            })
            || document.objects.values().any(|object| self.object(object))
            || document.entities().any(|entity| self.entity(entity))
    }

    fn object(&self, object: &ObjectType) -> bool {
        match object {
            ObjectType::MultiLeaderStyle(style) => !self.resolves(style.text_style_handle),
            ObjectType::TableStyle(style) => [
                &style.data_row_style,
                &style.header_row_style,
                &style.title_row_style,
            ]
            .into_iter()
            .any(|row| {
                !self.resolves(row.text_style_handle)
                    && (row.text_style_name.is_empty() || is_standard(&row.text_style_name))
            }),
            ObjectType::TableContent(table) => self.table(table),
            _ => false,
        }
    }

    fn mtext(mtext: Option<&MText>) -> bool {
        mtext.is_some_and(|mtext| is_standard(&mtext.style))
    }

    fn entity(&self, entity: &EntityType) -> bool {
        match entity {
            EntityType::Text(text) => is_standard(&text.style),
            EntityType::MText(mtext) => is_standard(&mtext.style),
            EntityType::AttributeDefinition(attribute) => {
                is_standard(&attribute.text_style)
                    || Self::mtext(attribute.embedded_mtext.as_deref())
            }
            EntityType::AttributeEntity(attribute) => {
                is_standard(&attribute.text_style)
                    || Self::mtext(attribute.embedded_mtext.as_deref())
            }
            EntityType::Insert(insert) => insert.attributes.iter().any(|attribute| {
                is_standard(&attribute.text_style)
                    || Self::mtext(attribute.embedded_mtext.as_deref())
            }),
            EntityType::Shape(shape) => is_standard(&shape.style_name),
            EntityType::MultiLeader(leader) => {
                leader.content_type == LeaderContentType::MText
                    && !self.resolves(
                        leader
                            .context
                            .text_style_handle
                            .or(leader.text_style_handle),
                    )
            }
            EntityType::Table(table) => self.table(table),
            EntityType::Extended(extended) => match &extended.data {
                ExtendedEntityData::ArcAlignedText(text) => is_standard(&text.style_name),
                ExtendedEntityData::RemoteText(text) => {
                    self.needs(Some(text.style_handle), &text.style_name)
                }
                ExtendedEntityData::GeoPositionMarker(marker) => {
                    Self::mtext(marker.embedded_mtext.as_ref())
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn table(&self, table: &Table) -> bool {
        let cell_style = |style: Option<&CellStyle>| {
            style.is_some_and(|s| self.needs(s.text_style_handle, &s.text_style_name))
        };
        let legacy = table.legacy_style_override.as_ref().is_some_and(|o| {
            let count = o.text_style_names.len().max(o.text_style_handles.len());
            (0..count).any(|i| {
                let name = o.text_style_names.get(i).map_or("", String::as_str);
                self.needs(o.text_style_handles.get(i).copied(), name)
            })
        });
        legacy
            || cell_style(table.base_style.as_ref())
            || table.columns.iter().any(|c| cell_style(c.style.as_ref()))
            || table.rows.iter().any(|row| {
                cell_style(row.style.as_ref())
                    || row.cells.iter().any(|cell| {
                        cell_style(cell.style.as_ref())
                            || cell.contents.iter().any(|content| {
                                self.needs(content.text_style_handle, &content.text_style_name)
                            })
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::{AttributeEntity, Insert, MultiLeader, Text};
    use crate::tables::{DimStyle, TextStyle};
    use crate::types::Vector3;

    /// A new document as a reader leaves it: the only style of the source,
    /// `CHU`, has the handle of the seeded Standard.
    fn document() -> CadDocument {
        let mut document = CadDocument::new();
        let mut style = TextStyle::new("CHU");
        style.handle = document.text_styles.get(STANDARD).unwrap().handle;
        document.text_styles.add(style).unwrap();
        for style in document.dim_styles.iter_mut() {
            style.dimtxsty = "CHU".into();
        }
        document
    }

    fn text(style: &str) -> EntityType {
        let mut text = Text::new();
        text.style = style.into();
        EntityType::Text(text)
    }

    fn row_handle(document: &mut CadDocument, handle: Option<Handle>, name: &str) {
        for object in document.objects.values_mut() {
            if let ObjectType::TableStyle(style) = object {
                style.data_row_style.text_style_handle = handle;
                style.data_row_style.text_style_name = name.into();
            }
        }
    }

    #[test]
    fn an_unused_seeded_style_leaves_and_shared_handles_mean_the_source_style() {
        let mut document = document();
        document.add_entity(text("CHU")).unwrap();
        assert!(drop_seeded_text_style(&mut document));
        let names: Vec<_> = document
            .text_styles
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(names, ["CHU"]);
        assert!(!drop_seeded_text_style(&mut document));
    }

    #[test]
    fn it_stays_without_another_usable_style() {
        assert!(!drop_seeded_text_style(&mut CadDocument::new()));
        for (name, shape) in [("", true), ("XREF|CHU", false)] {
            let mut document = CadDocument::new();
            let mut style = TextStyle::new(name);
            style.handle = document.allocate_handle();
            style.is_shape_file = shape;
            document.text_styles.add_allow_duplicate(style);
            assert!(!drop_seeded_text_style(&mut document), "{name:?}");
            assert!(document.text_styles.contains(STANDARD));
        }
    }

    #[test]
    fn it_stays_while_something_falls_back_to_it() {
        type Change = fn(&mut CadDocument);
        let cases: [(&str, Change); 7] = [
            ("text", |d| {
                d.add_entity(text("STANDARD")).unwrap();
            }),
            ("attribute", |d| {
                let mut insert = Insert::new("B", Vector3::ZERO);
                let mut attribute = AttributeEntity::new("TAG".into(), "1".into());
                attribute.text_style = STANDARD.into();
                insert.attributes.push(attribute);
                d.add_entity(EntityType::Insert(insert)).unwrap();
            }),
            ("multileader", |d| {
                let mut leader = MultiLeader::new();
                leader.set_text_content("1", Vector3::ZERO);
                leader.context.text_style_handle = None;
                leader.text_style_handle = None;
                d.add_entity(EntityType::MultiLeader(Box::new(leader)))
                    .unwrap();
            }),
            ("dimension style", |d| {
                d.dim_styles.add(DimStyle::new("KA")).unwrap();
            }),
            ("table style without a style", |d| row_handle(d, None, "")),
            ("table style by name", |d| row_handle(d, None, STANDARD)),
            ("table style with a dangling handle", |d| {
                row_handle(d, Some(Handle::new(0xFFFF)), STANDARD);
            }),
        ];
        for (what, change) in cases {
            let mut document = document();
            change(&mut document);
            assert!(!drop_seeded_text_style(&mut document), "{what}");
            assert!(document.text_styles.contains(STANDARD), "{what}");
        }
    }
}
