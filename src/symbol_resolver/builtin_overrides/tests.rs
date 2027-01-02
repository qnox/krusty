use super::*;
use crate::compilation_target::CompilationTarget;
use crate::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use crate::libraries::{CompilerIntrinsic, LibraryCallable};
use crate::symbol_source::BuiltinImplementationMemo;
use crate::types::{type_name, SemanticCallableOwner};

fn wasm_stdlibs() -> Vec<KlibLibraries> {
    [CompilationTarget::WasmJs, CompilationTarget::WasmWasi]
        .into_iter()
        .map(|target| {
            let path =
                crate::toolchain::kotlin_stdlib_klib_or_reason(target).unwrap_or_else(|reason| {
                    panic!("the exact target stdlib must be provisioned: {reason}")
                });
            KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
                path,
                KlibStdlibSemantics::Wasm,
            )])
            .unwrap()
        })
        .collect()
}

/// The provider identity of `owner`'s only member function `name`.
fn member(source: &dyn SymbolSource, owner: &str, name: &str) -> ExternalCallableId {
    let (functions, _) = declared_member_declarations(source, Ty::obj(owner), name).into_parts();
    let [function] = functions.overloads.as_slice() else {
        panic!("one `{owner}.{name}`, found {}", functions.overloads.len());
    };
    function
        .callable
        .external_identity
        .expect("a KLIB member carries its provider identity")
}

/// The provider identity of the getter of `owner`'s only member property `name`.
fn getter(source: &dyn SymbolSource, owner: &str, name: &str) -> ExternalCallableId {
    let (_, properties) = declared_member_declarations(source, Ty::obj(owner), name).into_parts();
    let [property] = properties.overloads.as_slice() else {
        panic!("one `{owner}.{name}`, found {}", properties.overloads.len());
    };
    property
        .getter
        .external_identity
        .expect("a KLIB property's getter carries its provider identity")
}

fn declaring_owner(callable: &LibraryCallable) -> Option<TypeName> {
    match callable.declaration_owner {
        Some(SemanticCallableOwner::Classifier(owner)) => Some(owner),
        _ => None,
    }
}

#[test]
fn each_number_primitive_runs_its_own_conversion_override() {
    for libraries in wasm_stdlibs() {
        let number = type_name("kotlin/Number");
        let identity = member(&libraries, "kotlin/Number", "toLong");
        let overrides = builtin_overrides(&libraries, number, "toLong", identity);
        let receivers = overrides
            .iter()
            .map(|implementation| implementation.receiver)
            .collect::<Vec<_>>();
        assert_eq!(
            receivers,
            [
                Ty::Byte,
                Ty::Short,
                Ty::Int,
                Ty::Long,
                Ty::Float,
                Ty::Double
            ]
        );
        for implementation in &overrides {
            let declaration = implementation
                .declaration
                .as_ref()
                .expect("every primitive classifier overrides `Number.toLong`");
            assert_eq!(
                declaring_owner(&declaration.callable),
                implementation.receiver.kotlin_class_internal()
            );
            assert_eq!(
                operation(&declaration.callable),
                Some(CompilerIntrinsic::NumericConversion)
            );
        }
    }
}

fn operation(callable: &LibraryCallable) -> Option<CompilerIntrinsic> {
    callable
        .compiler_intrinsic
        .or(callable.member_realization.compiler_intrinsic())
}

#[test]
fn every_primitive_compares_through_its_own_comparable_override() {
    for libraries in wasm_stdlibs() {
        let comparable = type_name("kotlin/Comparable");
        let identity = member(&libraries, "kotlin/Comparable", "compareTo");
        let overrides = builtin_overrides(&libraries, comparable, "compareTo", identity);
        let receivers = overrides
            .iter()
            .map(|implementation| implementation.receiver)
            .collect::<Vec<_>>();
        assert_eq!(receivers, REPRESENTED_BUILTINS);
        for implementation in &overrides {
            let declaration = implementation
                .declaration
                .as_ref()
                .expect("every builtin classifier overrides `Comparable.compareTo`");
            assert_eq!(
                declaring_owner(&declaration.callable),
                implementation.receiver.kotlin_class_internal()
            );
            assert_eq!(
                declaration.identity.params.as_ref(),
                [implementation.receiver]
            );
            let expected = match implementation.receiver {
                Ty::String => Some(CompilerIntrinsic::StringCompare),
                // Unsigned integers compare in their own library bodies.
                Ty::UByte | Ty::UShort | Ty::UInt | Ty::ULong => None,
                _ => Some(CompilerIntrinsic::PrimitiveCompare),
            };
            assert_eq!(operation(&declaration.callable), expected);
        }
    }
}

#[test]
fn a_primitive_classifier_own_member_has_no_overrides_below_it() {
    for libraries in wasm_stdlibs() {
        let identity = member(&libraries, "kotlin/Int", "toLong");
        assert!(
            builtin_overrides(&libraries, type_name("kotlin/Int"), "toLong", identity).is_empty()
        );
    }
}

#[test]
fn a_member_of_a_classifier_no_primitive_is_below_has_no_overrides() {
    for libraries in wasm_stdlibs() {
        let identity = member(&libraries, "kotlin/Throwable", "toString");
        assert!(builtin_overrides(
            &libraries,
            type_name("kotlin/Throwable"),
            "toString",
            identity
        )
        .is_empty());
    }
}

#[test]
fn a_string_reads_its_own_length_and_chars_through_char_sequence() {
    for libraries in wasm_stdlibs() {
        let char_sequence = type_name("kotlin/CharSequence");
        for (name, identity, intrinsic, params, ret) in [
            (
                "length",
                getter(&libraries, "kotlin/CharSequence", "length"),
                CompilerIntrinsic::StringLength,
                &[][..],
                Ty::Int,
            ),
            (
                "get",
                member(&libraries, "kotlin/CharSequence", "get"),
                CompilerIntrinsic::StringGet,
                &[Ty::Int][..],
                Ty::Char,
            ),
        ] {
            let overrides = builtin_overrides(&libraries, char_sequence, name, identity);
            let [implementation] = overrides.as_slice() else {
                panic!("only `String` is a builtin `CharSequence`");
            };
            assert_eq!(implementation.receiver, Ty::String);
            let declaration = implementation
                .declaration
                .as_ref()
                .expect("`String` overrides every member of `CharSequence`");
            assert_eq!(
                declaring_owner(&declaration.callable),
                Some(type_name("kotlin/String"))
            );
            assert_eq!(operation(&declaration.callable), Some(intrinsic));
            assert_eq!(declaration.identity.params.as_ref(), params);
            assert_eq!(declaration.identity.ret, ret);

            let facts = builtin_implementation_facts(&libraries, char_sequence, name, identity);
            let [fact] = facts.as_ref() else {
                panic!("the checked fact keeps the one represented String override");
            };
            assert_eq!(fact.receiver, Ty::String);
            let declaration = fact
                .declaration
                .as_ref()
                .expect("String provides its own CharSequence implementation");
            assert_eq!(declaration.operation, Some(intrinsic));
            assert_eq!(declaration.params.as_ref(), params);
            assert_eq!(declaration.ret, ret);
        }
    }
}

#[test]
fn the_builtin_subtypes_of_a_classifier_are_the_builtin_classes_below_it() {
    for libraries in wasm_stdlibs() {
        assert_eq!(
            builtin_subtypes(&libraries, type_name("kotlin/Comparable")),
            REPRESENTED_BUILTINS
        );
        assert_eq!(
            builtin_subtypes(&libraries, type_name("kotlin/CharSequence")),
            [Ty::String]
        );
        assert_eq!(
            builtin_subtypes(&libraries, type_name("kotlin/Number")),
            [
                Ty::Byte,
                Ty::Short,
                Ty::Int,
                Ty::Long,
                Ty::Float,
                Ty::Double
            ]
        );
        assert!(builtin_subtypes(&libraries, type_name("kotlin/collections/Iterable")).is_empty());
        // A builtin class is not its own proper subtype.
        assert!(builtin_subtypes(&libraries, type_name("kotlin/Int")).is_empty());
    }
}

#[test]
fn a_target_laid_out_class_carries_its_own_overrides_of_the_members_above_it() {
    let builder = type_name("kotlin/text/StringBuilder");
    for libraries in wasm_stdlibs() {
        let char_sequence = type_name("kotlin/CharSequence");
        let appendable = type_name("kotlin/text/Appendable");
        let (appends, _) =
            declared_member_declarations(&libraries, Ty::obj_name(appendable), "append")
                .into_parts();
        let append_char = appends
            .overloads
            .iter()
            .find(|function| function_declaration_identity(function).params.as_ref() == [Ty::Char])
            .and_then(|function| function.callable.external_identity)
            .expect("`Appendable` declares `append(Char)`");
        for (owner, name, identity, params) in [
            (
                char_sequence,
                "length",
                getter(&libraries, "kotlin/CharSequence", "length"),
                &[][..],
            ),
            (
                char_sequence,
                "get",
                member(&libraries, "kotlin/CharSequence", "get"),
                &[Ty::Int][..],
            ),
            (appendable, "append", append_char, &[Ty::Char][..]),
        ] {
            let facts =
                represented_implementation_facts(&libraries, &[builder], owner, name, identity);
            let [fact] = facts.as_slice() else {
                panic!("`StringBuilder` is the one laid-out class below `{owner:?}`");
            };
            assert_eq!(fact.receiver, Ty::obj_name(builder));
            let declaration = fact
                .declaration
                .as_ref()
                .expect("`StringBuilder` overrides the member itself");
            assert_eq!(declaration.operation, None);
            assert_eq!(declaration.params.as_ref(), params);
            // The builtin classes' facts stay as they were: no builtin class is an `Appendable`.
            if owner == appendable {
                assert!(builtin_implementation_facts(&libraries, owner, name, identity).is_empty());
            }
        }
        // A laid-out class not below the member's owner runs nothing for it.
        let number = type_name("kotlin/Number");
        let to_long = member(&libraries, "kotlin/Number", "toLong");
        assert!(represented_implementation_facts(
            &libraries,
            &[builder],
            number,
            "toLong",
            to_long
        )
        .is_empty());
    }
}

/// A generic laid-out class is read against its own formals: `ArrayList<E>.get` overrides
/// `List<E>.get`, which a bare `ArrayList` receiver would read as answering `Any`, missing it.
#[test]
fn a_generic_laid_out_class_overrides_the_members_above_it_at_its_own_formals() {
    let list = type_name("kotlin/collections/ArrayList");
    for libraries in wasm_stdlibs() {
        for (owner, name, params) in [
            ("kotlin/collections/List", "get", &[Ty::Int][..]),
            ("kotlin/collections/List", "listIterator", &[Ty::Int][..]),
        ] {
            let (functions, _) =
                declared_member_declarations(&libraries, Ty::obj(owner), name).into_parts();
            let identity = functions
                .overloads
                .iter()
                .find(|function| function_declaration_identity(function).params.as_ref() == params)
                .and_then(|function| function.callable.external_identity)
                .expect("`List` declares the member");
            let facts = represented_implementation_facts(
                &libraries,
                &[list],
                type_name(owner),
                name,
                identity,
            );
            let [fact] = facts.as_slice() else {
                panic!("`ArrayList` is the one laid-out class below `{owner}`");
            };
            assert_eq!(fact.receiver.obj_internal(), Some(list));
            let declaration = fact
                .declaration
                .as_ref()
                .expect("`ArrayList` overrides the member itself");
            assert_eq!(declaration.params.as_ref(), params);
        }
    }
}

#[test]
fn memo_computes_each_member_once_and_keeps_members_apart() {
    let stdlib = wasm_stdlibs().remove(0);
    let char_sequence = type_name("kotlin/CharSequence");
    let length = getter(&stdlib, "kotlin/CharSequence", "length");
    let get = member(&stdlib, "kotlin/CharSequence", "get");
    let memo = BuiltinImplementationMemo::default();
    let computed = std::cell::Cell::new(0);
    let facts = |identity, name: &str| {
        memo.get_or_compute(identity, || {
            computed.set(computed.get() + 1);
            builtin_implementation_facts(&stdlib, char_sequence, name, identity)
        })
    };
    let first = facts(length, "length");
    assert_eq!(facts(length, "length"), first);
    assert_eq!(computed.get(), 1);
    let other = facts(get, "get");
    assert_eq!(computed.get(), 2);
    assert_ne!(other, first);
    assert_eq!(facts(get, "get"), other);
    assert_eq!(computed.get(), 2);
}

#[test]
fn provider_publishes_one_memo_that_answers_like_a_fresh_query() {
    for stdlib in wasm_stdlibs() {
        let char_sequence = type_name("kotlin/CharSequence");
        let length = getter(&stdlib, "kotlin/CharSequence", "length");
        let fresh =
            implementation_facts(builtin_overrides(&stdlib, char_sequence, "length", length));
        assert!(stdlib.builtin_implementation_memo().is_some());
        for _ in 0..2 {
            assert_eq!(
                builtin_implementation_facts(&stdlib, char_sequence, "length", length),
                fresh
            );
        }
    }
}

#[test]
fn a_class_nothing_extends_names_the_member_it_overrides_each_supertype_member_with() {
    for stdlib in wasm_stdlibs() {
        let duration = type_name("kotlin/time/Duration");
        let compare_to = member(&stdlib, "kotlin/Comparable", "compareTo");
        let overrides = class_member_overrides(&stdlib, duration);
        let comparison = overrides
            .iter()
            .find(|declaration| declaration.overridden == compare_to)
            .expect("Duration overrides Comparable.compareTo");
        assert_eq!(
            comparison.function,
            member(&stdlib, "kotlin/time/Duration", "compareTo")
        );
        assert_eq!(*comparison.params, [Ty::obj_name(duration)]);
        assert_eq!(comparison.ret, Ty::Int);
        // `Duration` declares another `toString(unit, decimals)`, which overrides nothing.
        let (own, _) =
            declared_member_declarations(&stdlib, Ty::obj_name(duration), "toString").into_parts();
        let own_without_arguments = own
            .overloads
            .iter()
            .filter(|function| function_declaration_identity(function).params.is_empty())
            .map(|function| function.callable.external_identity.unwrap())
            .collect::<Vec<_>>();
        assert_eq!((own.overloads.len(), own_without_arguments.len()), (2, 1));
        let to_string = member(&stdlib, "kotlin/Any", "toString");
        assert_eq!(
            overrides
                .iter()
                .filter(|declaration| declaration.overridden == to_string)
                .map(|declaration| declaration.function)
                .collect::<Vec<_>>(),
            own_without_arguments
        );
    }
}

#[test]
fn an_extensible_a_generic_or_a_represented_class_names_no_overrides() {
    for stdlib in wasm_stdlibs() {
        for class in [
            "kotlin/Throwable",
            "kotlin/Comparable",
            "kotlin/Pair",
            "kotlin/String",
            "kotlin/Int",
        ] {
            assert!(
                class_member_overrides(&stdlib, type_name(class)).is_empty(),
                "{class}"
            );
        }
    }
}
