//! A stable source unit answers a ground subtype question once.

use super::*;
use crate::symbol_resolver::source_view;
use crate::symbol_source::SymbolQueryCache;

fn box_source() -> FakeSource {
    FakeSource {
        name: "maybe",
        receiver: Some(Ty::obj("demo/Box")),
        info: member_nullable_string_info(),
    }
}

#[test]
fn a_stable_source_unit_keeps_a_ground_subtype_answer() {
    let source = box_source();
    let cache = SymbolQueryCache::default();
    let view = source_view::ResolverSource::direct(vec![&source]).memoize_in(&cache);
    let (sub, any, other) = (
        Ty::obj("demo/Box"),
        Ty::obj("kotlin/Any"),
        Ty::obj("demo/Other"),
    );

    assert!(resolution_subtype(&view, sub, any));
    assert!(!resolution_subtype(&view, sub, other));

    assert_eq!(cache.ground_subtypes().recorded(sub, any), Some(true));
    assert_eq!(cache.ground_subtypes().recorded(sub, other), Some(false));
    assert_eq!(cache.ground_subtypes().recorded(other, sub), None);
}

#[test]
fn a_question_about_a_type_parameter_is_never_kept() {
    let source = box_source();
    let cache = SymbolQueryCache::default();
    let view = source_view::ResolverSource::direct(vec![&source]).memoize_in(&cache);
    let any = Ty::obj("kotlin/Any");
    let parameter = Ty::ty_param("T", any);
    let applied = Ty::obj_args("demo/Box", &[parameter]);

    assert!(resolution_subtype(&view, parameter, any));
    assert!(resolution_subtype(&view, applied, any));

    assert_eq!(cache.ground_subtypes().recorded(parameter, any), None);
    assert_eq!(cache.ground_subtypes().recorded(applied, any), None);
}
