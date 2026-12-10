//! A stable source's member families are read once and shared.

use super::*;
use crate::symbol_resolver::source_view;
use crate::symbol_resolver::tests::{member_nullable_string_info, CountingSource, FakeSource};

fn box_source() -> CountingSource {
    CountingSource {
        inner: FakeSource {
            name: "maybe",
            receiver: Some(Ty::obj("demo/Box")),
            info: member_nullable_string_info(),
        },
        counted_name: "demo/Box",
        queries: 0.into(),
    }
}

#[test]
fn views_of_one_stable_source_unit_share_each_member_family() {
    let source = box_source();
    let cache = crate::symbol_source::SymbolQueryCache::default();
    let first = source_view::ResolverSource::direct(vec![&source]).memoize_in(&cache);
    let second = source_view::ResolverSource::direct(vec![&source]).memoize_in(&cache);
    let receiver = Ty::obj("demo/Box");

    let read = members_in_hierarchy_shared(&first, receiver, "maybe");
    let reread = members_in_hierarchy_shared(&second, receiver, "maybe");
    let declarations = member_declarations_in_hierarchy_shared(&first, receiver, "maybe");

    assert_eq!(read.functions().len(), 1);
    assert!(std::sync::Arc::ptr_eq(&read, &reread));
    assert!(!std::sync::Arc::ptr_eq(&read, &declarations));
    assert!(!std::sync::Arc::ptr_eq(
        &read,
        &members_in_hierarchy_shared(&first, receiver, "other")
    ));
}

#[test]
fn a_cached_view_shares_its_unit_member_families_with_a_resolver_view() {
    let source = box_source();
    let cache = crate::symbol_source::SymbolQueryCache::default();
    let resolver = source_view::ResolverSource::direct(vec![&source]).memoize_in(&cache);
    let checker = crate::symbol_source::CachedCompositeSource::new(vec![&source], &cache);
    let receiver = Ty::obj("demo/Box");

    let read = members_in_hierarchy_shared(&checker, receiver, "maybe");
    let reread = members_in_hierarchy_shared(&checker, receiver, "maybe");
    let through_resolver = members_in_hierarchy_shared(&resolver, receiver, "maybe");

    assert_eq!(read.functions().len(), 1);
    assert!(std::sync::Arc::ptr_eq(&read, &reread));
    assert!(std::sync::Arc::ptr_eq(&read, &through_resolver));
}

#[test]
fn a_source_without_a_memo_collects_its_member_family_each_time() {
    let source = box_source();
    let direct = source_view::ResolverSource::direct(vec![&source]);
    let receiver = Ty::obj("demo/Box");

    let first = members_in_hierarchy_shared(&direct, receiver, "maybe");
    let second = members_in_hierarchy_shared(&direct, receiver, "maybe");

    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(first.functions().len(), second.functions().len());
    assert_eq!(*source.queries.lock().unwrap(), 2);
}

#[test]
fn a_jvm_provider_reads_each_member_family_once_until_its_settings_change() {
    let Some(stdlib) = crate::toolchain::stdlib_jar() else {
        return;
    };
    let provider = crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
        crate::jvm::classpath::Classpath::new(vec![stdlib]),
    ))
    .expect("provider");
    let receiver = Ty::obj_args("kotlin/collections/MutableList", &[Ty::Int]);

    let first = members_in_hierarchy_shared(&provider, receiver, "iterator");
    let second = members_in_hierarchy_shared(&provider, receiver, "iterator");
    assert!(!first.functions().is_empty());
    assert!(std::sync::Arc::ptr_eq(&first, &second));

    let provider = provider.with_concurrent_map_purely_implemented(true);
    let after = members_in_hierarchy_shared(&provider, receiver, "iterator");
    assert!(!std::sync::Arc::ptr_eq(&first, &after));
}

#[test]
fn a_module_only_view_keeps_families_apart_from_the_federated_view() {
    let module = box_source();
    let library = box_source();
    let federated_cache = crate::symbol_source::SymbolQueryCache::default();
    let module_cache = crate::symbol_source::SymbolQueryCache::default();
    let federated =
        crate::symbol_source::CachedCompositeSource::new(vec![&module, &library], &federated_cache);
    let module_only =
        crate::symbol_source::CachedCompositeSource::new(vec![&module], &module_cache);
    let receiver = Ty::obj("demo/Box");

    let both = members_in_hierarchy_shared(&federated, receiver, "maybe");
    let alone = members_in_hierarchy_shared(&module_only, receiver, "maybe");
    let alone_again = members_in_hierarchy_shared(&module_only, receiver, "maybe");

    assert_eq!(alone.functions().len(), 1);
    assert!(!std::sync::Arc::ptr_eq(&both, &alone));
    assert!(std::sync::Arc::ptr_eq(&alone, &alone_again));
}
