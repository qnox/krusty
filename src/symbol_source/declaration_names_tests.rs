use super::name_records::{record, top_name};
use super::*;
use crate::libraries::ClassifierDeclarationKey as Key;
use crate::types::{type_name, ClassifierDeclarationName};

#[test]
fn declaration_name_query_preserves_selected_unknown_before_a_known_later_record() {
    let selected = record(None);
    let later = record(Some(top_name()));
    let source = CompositeSource::new(vec![&selected, &later]);
    assert_eq!(
        source.classifier_declaration_name(Key::Ordinary(selected.identity)),
        Some(None)
    );
    assert_eq!(selected.probes.get(), 1);
    assert_eq!(later.probes.get(), 0);
}

#[test]
fn declaration_name_query_caches_absent_unknown_and_known_records_per_snapshot() {
    for name in [None, Some(top_name())] {
        let selected = record(name.clone());
        let cache = SymbolQueryCache::default();
        let source = CachedCompositeSource::new(vec![&selected], &cache);
        let absent = type_name("name_query/Absent");
        for _ in 0..2 {
            assert_eq!(
                source.classifier_declaration_name(Key::Ordinary(selected.identity)),
                Some(name.clone())
            );
            assert_eq!(
                source.classifier_declaration_name(Key::Ordinary(absent)),
                None
            );
        }
        assert_eq!(selected.probes.get(), 2);
    }
    let nested = ClassifierDeclarationName::Nested {
        owner: type_name("name_query/Literal"),
        name: "Name".into(),
    };
    let top = record(Some(top_name()));
    let child = record(Some(nested.clone()));
    let top_cache = SymbolQueryCache::default();
    let child_cache = SymbolQueryCache::default();
    let top_source = CachedCompositeSource::new(vec![&top], &top_cache);
    let child_source = CachedCompositeSource::new(vec![&child], &child_cache);
    assert_eq!(
        top_source.classifier_declaration_name(Key::Ordinary(top.identity)),
        Some(Some(top_name()))
    );
    assert_eq!(
        child_source.classifier_declaration_name(Key::Ordinary(child.identity)),
        Some(Some(nested))
    );
}
