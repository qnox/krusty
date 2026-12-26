use super::*;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::KlibIrVariance;

fn class(name: &str) -> KlibIrSymbol {
    KlibIrSymbol {
        kind: KlibIrSymbolKind::Class,
        signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(
            crate::types::type_name(name),
        )),
    }
}

fn simple(arena: &mut KlibIrArena, name: &str, arguments: Vec<KlibIrTypeArgument>) -> KlibIrTypeId {
    arena.push_type(KlibIrType::Simple {
        classifier: class(name),
        nullability: KlibIrNullability::NotSpecified,
        arguments,
        annotations: Vec::new(),
        abbreviation: None,
    })
}

fn argument(ty: KlibIrTypeId) -> KlibIrTypeArgument {
    KlibIrTypeArgument::Type {
        variance: KlibIrVariance::Invariant,
        ty,
    }
}

/// A target function, `kotlin/Int` and `kotlin/reflect/<family><Int..., Int>`.
struct Fixture {
    arena: KlibIrArena,
    target: KlibIrSymbol,
    int: KlibIrTypeId,
    reference: KlibIrTypeId,
}

fn fixture(family: &str, arity: usize) -> Fixture {
    let mut arena = KlibIrArena::default();
    let int = simple(&mut arena, "kotlin/Int", Vec::new());
    let reference = simple(
        &mut arena,
        &format!("kotlin/reflect/{family}{arity}"),
        (0..=arity).map(|_| argument(int)).collect(),
    );
    let target = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(
            KlibPublicIdSignature::classifier(crate::types::type_name("fixture/Box"))
                .member_function("step", "step(kotlin.Int){}kotlin.Int"),
        ),
    };
    Fixture {
        arena,
        target,
        int,
        reference,
    }
}

fn access(target: &KlibIrSymbol, arguments: KlibIrArguments) -> KlibIrMemberAccess {
    KlibIrMemberAccess {
        symbol: target.clone(),
        arguments,
        type_arguments: Vec::new(),
        origin: None,
    }
}

fn split(
    dispatch_receiver: Option<KlibIrExprId>,
    extension_receiver: Option<KlibIrExprId>,
    values: Vec<Option<KlibIrExprId>>,
) -> KlibIrArguments {
    KlibIrArguments::Split {
        dispatch_receiver,
        extension_receiver,
        values,
    }
}

fn locals() -> impl FnMut() -> KlibIrSignature {
    let mut next = u32::MAX;
    move || {
        next -= 1;
        KlibIrSignature::FileLocal {
            file: 9,
            slot: next + 1,
        }
    }
}

fn invoke_member(arity: usize, class: &str) -> KlibIrSymbol {
    let operands = (0..arity)
        .map(|index| format!("1:{index}"))
        .collect::<Vec<_>>()
        .join(";");
    KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(
            KlibPublicIdSignature::classifier(crate::types::type_name(class))
                .member_function("invoke", &format!("invoke({operands}){{}}")),
        ),
    }
}

/// The parameter types of `invoke`, and the arguments its forwarding call passes, which must
/// read those parameters in order.
fn forwarding(
    arena: &KlibIrArena,
    invoke: KlibIrFunctionId,
) -> (Vec<KlibIrTypeId>, KlibIrMemberAccess) {
    let function = arena.function(invoke);
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        panic!("invoke has a block body: {:?}", function.body);
    };
    let [KlibIrStatement::Expression(returned)] = statements.as_slice() else {
        panic!("invoke returns one call: {statements:?}");
    };
    let KlibIrExprKind::Return { target, value } = &arena.expr(*returned).kind else {
        panic!("invoke returns: {:?}", arena.expr(*returned));
    };
    assert_eq!(target, &function.base.symbol);
    let KlibIrExprKind::Call {
        access,
        super_qualifier: None,
    } = &arena.expr(*value).kind
    else {
        panic!("invoke calls its target: {:?}", arena.expr(*value));
    };
    assert_eq!(arena.expr(*value).ty, Some(function.return_type));
    let KlibIrArguments::Flat(arguments) = &access.arguments else {
        panic!("one argument per parameter: {:?}", access.arguments);
    };
    assert_eq!(arguments.len(), function.regular_parameters.len());
    for (argument, parameter) in arguments.iter().zip(&function.regular_parameters) {
        let read = arena.expr(argument.expect("every parameter is forwarded"));
        assert_eq!(read.ty, Some(parameter.ty));
        // The serialized origin describes where the producer built this read. Upgrading a
        // legacy reference must preserve its forwarding symbol and type.
        let KlibIrExprKind::GetValue { symbol, .. } = &read.kind else {
            panic!("a forwarded argument reads its parameter: {:?}", read.kind);
        };
        assert_eq!(symbol, &parameter.base.symbol);
    }
    (
        function
            .regular_parameters
            .iter()
            .map(|parameter| parameter.ty)
            .collect(),
        access.clone(),
    )
}

#[test]
fn an_unbound_reference_becomes_an_invoke_function_forwarding_every_parameter() {
    let Fixture {
        mut arena,
        target,
        int,
        reference,
    } = fixture("KFunction", 2);
    let legacy = access(&target, split(None, None, vec![None]));
    let rich = upgrade(&mut arena, Some(reference), &legacy, None, &mut locals())
        .expect("a plain reference upgrades");
    let KlibIrExprKind::RichFunctionReference {
        bound_values,
        reflection_target,
        overridden,
        invoke,
        flags,
        origin,
    } = rich
    else {
        panic!("{rich:?}");
    };
    assert_eq!(bound_values, Vec::new());
    assert_eq!(reflection_target, Some(target.clone()));
    assert_eq!(overridden, invoke_member(2, "kotlin/reflect/KFunction2"));
    assert_eq!((flags, origin), (0, None));
    let function = arena.function(invoke);
    assert_eq!(function.name, "step");
    assert_eq!(function.base.origin, INVOKE_ORIGIN);
    assert_eq!(function.return_type, int);
    assert_eq!(
        function
            .regular_parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<Vec<_>>(),
        ["p0", "p1"]
    );
    let (parameters, call) = forwarding(&arena, invoke);
    assert_eq!(parameters, [int, int]);
    assert_eq!(call.symbol, target);
}

#[test]
fn a_reference_typed_as_a_plain_function_type_upgrades_over_that_types_invoke() {
    let Fixture {
        mut arena,
        target,
        int,
        ..
    } = fixture("KFunction", 1);
    let reference = simple(
        &mut arena,
        "kotlin/Function2",
        (0..3).map(|_| argument(int)).collect(),
    );
    let receiver = arena.push_expr(
        Some(int),
        KlibIrExprKind::Error {
            description: "receiver".to_owned(),
        },
    );
    let legacy = access(&target, split(Some(receiver), None, vec![None]));
    let rich = upgrade(&mut arena, Some(reference), &legacy, None, &mut locals())
        .expect("a plain reference of a function type upgrades");
    let KlibIrExprKind::RichFunctionReference {
        bound_values,
        overridden,
        invoke,
        ..
    } = rich
    else {
        panic!("{rich:?}");
    };
    assert_eq!(bound_values, [receiver]);
    assert_eq!(overridden, invoke_member(2, "kotlin/Function2"));
    let (parameters, call) = forwarding(&arena, invoke);
    assert_eq!(parameters, [int, int, int]);
    assert_eq!(call.symbol, target);
}

#[test]
fn a_bound_receiver_becomes_the_first_bound_value_and_parameter() {
    for receiver in [true, false] {
        let Fixture {
            mut arena,
            target,
            int,
            reference,
        } = fixture("KFunction", 1);
        let receiver_type = simple(&mut arena, "fixture/Box", Vec::new());
        let bound = arena.push_expr(
            Some(receiver_type),
            KlibIrExprKind::Error {
                description: "receiver".to_owned(),
            },
        );
        let arguments = if receiver {
            split(Some(bound), None, vec![None])
        } else {
            split(None, Some(bound), vec![None])
        };
        let reflected = KlibIrSymbol {
            kind: KlibIrSymbolKind::Function,
            signature: KlibIrSignature::FileLocal { file: 9, slot: 3 },
        };
        let rich = upgrade(
            &mut arena,
            Some(reference),
            &access(&target, arguments),
            Some(&reflected),
            &mut locals(),
        )
        .expect("a reference with one bound receiver upgrades");
        let KlibIrExprKind::RichFunctionReference {
            bound_values,
            reflection_target,
            invoke,
            ..
        } = rich
        else {
            panic!("{rich:?}");
        };
        assert_eq!(bound_values, [bound]);
        assert_eq!(reflection_target, Some(reflected));
        assert_eq!(
            arena.function(invoke).regular_parameters[0].name,
            "receiver"
        );
        assert_eq!(forwarding(&arena, invoke).0, [receiver_type, int]);
    }
}

/// A producer may type a reference as the plain function type, which the reference implements
/// through that class's own `invoke`.
#[test]
fn a_reference_typed_as_the_plain_function_type_implements_that_types_invoke() {
    let Fixture {
        mut arena,
        target,
        int,
        ..
    } = fixture("KFunction", 2);
    let plain = simple(
        &mut arena,
        "kotlin/Function2",
        (0..3).map(|_| argument(int)).collect(),
    );
    let legacy = access(&target, split(None, None, vec![None]));
    let rich = upgrade(&mut arena, Some(plain), &legacy, None, &mut locals())
        .expect("a plain reference of a function type upgrades");
    let KlibIrExprKind::RichFunctionReference {
        overridden, invoke, ..
    } = rich
    else {
        panic!("{rich:?}");
    };
    assert_eq!(overridden, invoke_member(2, "kotlin/Function2"));
    let (parameters, call) = forwarding(&arena, invoke);
    assert_eq!(parameters, [int, int]);
    assert_eq!(call.symbol, target);
}

#[test]
fn a_reference_that_is_not_plain_keeps_its_serialized_form() {
    let Fixture {
        mut arena,
        target,
        reference,
        ..
    } = fixture("KFunction", 1);
    let value = arena.push_expr(
        None,
        KlibIrExprKind::Error {
            description: "value".to_owned(),
        },
    );
    let mut adapted = access(&target, split(None, None, vec![None]));
    adapted.origin = Some("ADAPTED_FUNCTION_REFERENCE".to_owned());
    let two_receivers = access(&target, split(Some(value), Some(value), vec![None]));
    let regular = access(&target, split(None, None, vec![Some(value)]));
    for (case, legacy) in [
        ("an adapted reference", adapted),
        ("two bound receivers", two_receivers),
        ("a bound regular argument", regular),
    ] {
        assert_eq!(
            upgrade(&mut arena, Some(reference), &legacy, None, &mut locals()),
            None,
            "{case}"
        );
    }
    let plain = access(&target, split(None, None, vec![None]));
    let mut suspend = fixture("KSuspendFunction", 1);
    assert_eq!(
        upgrade(
            &mut suspend.arena,
            Some(suspend.reference),
            &plain,
            None,
            &mut locals()
        ),
        None,
        "a suspend reference"
    );
    let mut plain_suspend = fixture("KFunction", 1);
    let suspend_function = simple(
        &mut plain_suspend.arena,
        "kotlin/coroutines/SuspendFunction1",
        vec![argument(plain_suspend.int), argument(plain_suspend.int)],
    );
    assert_eq!(
        upgrade(
            &mut plain_suspend.arena,
            Some(suspend_function),
            &plain,
            None,
            &mut locals()
        ),
        None,
        "a plain suspend function type"
    );
    let star = simple(
        &mut arena,
        "kotlin/reflect/KFunction0",
        vec![KlibIrTypeArgument::Star],
    );
    assert_eq!(
        upgrade(&mut arena, Some(star), &plain, None, &mut locals()),
        None
    );
    assert_eq!(upgrade(&mut arena, None, &plain, None, &mut locals()), None);
}

/// The block a producer older than Kotlin 2.3 wrote for an adapted reference to `target` of the
/// function type `Function1<Int, Int>`: its adapter function, then a reference to that adapter.
fn adapted_block(
    arena: &mut KlibIrArena,
    target: &KlibIrSymbol,
    function_type: KlibIrTypeId,
    bound: Option<KlibIrExprId>,
    block_origin: &str,
) -> (KlibIrExprKind, KlibIrFunctionId) {
    let adapter_symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::FileLocal { file: 9, slot: 1 },
    };
    let int = arena.push_type(KlibIrType::Simple {
        classifier: class("kotlin/Int"),
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let adapter = KlibIrFunctionId(u32::try_from(arena.functions.len()).unwrap());
    arena.functions.push(KlibIrFunction {
        base: base(adapter_symbol.clone(), "ADAPTER_FOR_CALLABLE_REFERENCE"),
        name: "step".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type: int,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(Vec::new())),
    });
    let mut reference = access(&adapter_symbol, split(None, None, vec![None]));
    reference.origin = Some("ADAPTED_FUNCTION_REFERENCE".to_owned());
    if let Some(bound) = bound {
        reference.arguments = split(Some(bound), None, vec![None]);
    }
    let reference = arena.push_expr(
        Some(function_type),
        KlibIrExprKind::FunctionReference {
            access: reference,
            reflection_target: Some(target.clone()),
        },
    );
    (
        KlibIrExprKind::Block {
            statements: vec![
                KlibIrStatement::Function(adapter),
                KlibIrStatement::Expression(reference),
            ],
            origin: Some(block_origin.to_owned()),
        },
        adapter,
    )
}

#[test]
fn an_adapted_block_becomes_a_rich_reference_invoking_its_adapter() {
    let Fixture {
        mut arena,
        target,
        int,
        ..
    } = fixture("KFunction", 1);
    let function_type = simple(
        &mut arena,
        "kotlin/Function1",
        vec![argument(int), argument(int)],
    );
    let (block, adapter) = adapted_block(
        &mut arena,
        &target,
        function_type,
        None,
        "ADAPTED_FUNCTION_REFERENCE",
    );
    assert_eq!(
        upgrade_adapted_block(&arena, Some(function_type), &block),
        Some(KlibIrExprKind::RichFunctionReference {
            bound_values: Vec::new(),
            reflection_target: Some(target.clone()),
            overridden: invoke_member(1, "kotlin/Function1"),
            invoke: adapter,
            flags: 0,
            origin: Some("ADAPTED_FUNCTION_REFERENCE".to_owned()),
        })
    );
}

#[test]
fn an_adapted_block_with_a_bound_receiver_keeps_it_as_the_bound_value() {
    let Fixture {
        mut arena,
        target,
        int,
        ..
    } = fixture("KFunction", 1);
    let function_type = simple(
        &mut arena,
        "kotlin/Function1",
        vec![argument(int), argument(int)],
    );
    let receiver = arena.push_expr(
        Some(int),
        KlibIrExprKind::Error {
            description: "receiver".to_owned(),
        },
    );
    let (block, adapter) = adapted_block(
        &mut arena,
        &target,
        function_type,
        Some(receiver),
        "ADAPTED_FUNCTION_REFERENCE",
    );
    assert_eq!(
        upgrade_adapted_block(&arena, Some(function_type), &block),
        Some(KlibIrExprKind::RichFunctionReference {
            bound_values: vec![receiver],
            reflection_target: Some(target.clone()),
            overridden: invoke_member(1, "kotlin/Function1"),
            invoke: adapter,
            flags: 0,
            origin: Some("ADAPTED_FUNCTION_REFERENCE".to_owned()),
        })
    );
}

#[test]
fn a_block_that_is_not_a_plain_adapted_reference_keeps_its_serialized_form() {
    let Fixture {
        mut arena,
        target,
        int,
        reference,
    } = fixture("KFunction", 1);
    let function_type = simple(
        &mut arena,
        "kotlin/Function1",
        vec![argument(int), argument(int)],
    );
    let suspend_type = simple(
        &mut arena,
        "kotlin/coroutines/SuspendFunction1",
        vec![argument(int), argument(int)],
    );
    let (other_origin, _) = adapted_block(&mut arena, &target, function_type, None, "WHEN");
    let (adapted, _) = adapted_block(
        &mut arena,
        &target,
        function_type,
        None,
        "ADAPTED_FUNCTION_REFERENCE",
    );
    for (case, block, ty) in [
        ("another block origin", &other_origin, function_type),
        ("a reflective type", &adapted, reference),
        ("a suspend type", &adapted, suspend_type),
    ] {
        assert_eq!(
            upgrade_adapted_block(&arena, Some(ty), block),
            None,
            "{case}"
        );
    }
    assert_eq!(upgrade_adapted_block(&arena, None, &adapted), None);
}

/// Kotlin 2.4 serializes references in the rich form itself. Upgrading the plain reference an
/// older producer would have written for each of them yields the same reference: the same bound
/// values, reflected declaration and implemented `invoke` member, and an `invoke` function of the
/// same parameter types forwarding them in the same order.
#[test]
fn an_upgraded_reference_forwards_arguments_like_the_serialized_rich_form() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").filter(|value| !value.is_empty())
    else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "KRUSTY_REQUIRE_KLIB is set but KRUSTY_KOTLIN_NATIVE is not"
        );
        return;
    };
    let work =
        std::env::temp_dir().join(format!("krusty-reference-upgrade-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("References.kt");
    std::fs::write(
        &source,
        "package fixture\n\
         class Box(val base: Int) {\n\
             fun step(value: Int): Int = base + value\n\
             private fun hidden(value: Int, other: String): Int = value + other.length\n\
             fun unbound(): (Box, Int) -> Int = Box::step\n\
             fun bound(): (Int) -> Int = this::step\n\
             fun private(): (Box, Int, String) -> Int = Box::hidden\n\
         }\n\
         fun Int.twice(): Int = this * 2\n\
         fun top(value: Int, other: Long): Long = value + other\n\
         fun topLevel(): (Int, Long) -> Long = ::top\n\
         fun extension(): (Int) -> Int = Int::twice\n\
         fun boundExtension(): () -> Int = 3::twice\n",
    )
    .unwrap();
    let library = work.join("references");
    let output = std::process::Command::new(std::path::Path::new(&root).join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run the Native producer");
    assert!(
        output.status.success(),
        "producer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut trees = crate::metadata::klib_ir::read_declaration_trees(
        &crate::klib::KlibArchive::open(&library).expect("the library opens"),
    )
    .expect("the library decodes")
    .into_trees();
    let _ = std::fs::remove_dir_all(&work);
    let mut compared = Vec::new();
    for tree in &mut trees {
        let arena = &mut tree.arena;
        let references = (0..arena.expr_count())
            .map(|index| arena.expr_id(index))
            .filter(|id| {
                matches!(
                    arena.expr(*id).kind,
                    KlibIrExprKind::RichFunctionReference { .. }
                )
            })
            .collect::<Vec<_>>();
        for id in references {
            let expression = arena.expr(id).clone();
            let KlibIrExprKind::RichFunctionReference {
                bound_values,
                reflection_target,
                overridden,
                invoke,
                ..
            } = &expression.kind
            else {
                unreachable!("selected by kind");
            };
            let (parameters, call) = forwarding(arena, *invoke);
            // Which receiver the reference binds is what a pre-2.4 producer recorded; the rich
            // form does not depend on it.
            let receiver = bound_values.first().copied();
            let arguments = split(receiver, None, Vec::new());
            let legacy = access(&call.symbol, arguments);
            let rich = upgrade(
                arena,
                expression.ty,
                &legacy,
                reflection_target.as_ref(),
                &mut locals(),
            )
            .expect("the plain form of a 2.4 reference upgrades");
            let KlibIrExprKind::RichFunctionReference {
                bound_values: upgraded_bound,
                reflection_target: upgraded_target,
                overridden: upgraded_overridden,
                invoke: upgraded_invoke,
                flags,
                origin,
            } = rich
            else {
                panic!("{rich:?}");
            };
            assert_eq!(&upgraded_bound, bound_values);
            assert_eq!(&upgraded_target, reflection_target);
            assert_eq!(&upgraded_overridden, overridden);
            assert_eq!((flags, origin), (0, None));
            let (upgraded_parameters, upgraded_call) = forwarding(arena, upgraded_invoke);
            assert_eq!(upgraded_parameters, parameters);
            assert_eq!(upgraded_call.symbol, call.symbol);
            assert_eq!(
                arena.function(upgraded_invoke).name,
                arena.function(*invoke).name
            );
            compared.push(arena.function(*invoke).name.clone());
        }
    }
    compared.sort();
    assert_eq!(
        compared,
        ["hidden", "step", "step", "top", "twice", "twice"]
    );
}

#[test]
fn a_private_generic_reference_requires_an_explicit_matching_reflection_target() {
    let mut fixture = fixture("KFunction", 2);
    fixture.target.signature = KlibIrSignature::FileLocal { file: 9, slot: 2 };
    let mut different_target = fixture.target.clone();
    different_target.signature = KlibIrSignature::FileLocal { file: 9, slot: 3 };
    let mut access = access(&fixture.target, split(None, None, vec![None; 2]));
    access.type_arguments.push(Some(fixture.int));
    for reflection in [None, Some(&different_target)] {
        assert_eq!(
            upgrade(
                &mut fixture.arena,
                Some(fixture.reference),
                &access,
                reflection,
                &mut || panic!("a declined upgrade synthesizes no declarations"),
            ),
            None
        );
    }
    let bound = push(
        &mut fixture.arena,
        Some(fixture.int),
        KlibIrExprKind::Const(crate::metadata::klib_ir::KlibIrConstant::Int(1)),
    );
    for arguments in [
        split(None, None, vec![None]),
        split(None, None, vec![Some(bound), None]),
        split(Some(bound), None, vec![None; 2]),
    ] {
        let mut malformed = access.clone();
        malformed.arguments = arguments;
        assert_eq!(
            upgrade(
                &mut fixture.arena,
                Some(fixture.reference),
                &malformed,
                Some(&fixture.target),
                &mut || panic!("a declined upgrade synthesizes no declarations"),
            ),
            None
        );
    }

    let Some(KlibIrExprKind::RichFunctionReference {
        reflection_target,
        invoke,
        ..
    }) = upgrade(
        &mut fixture.arena,
        Some(fixture.reference),
        &access,
        Some(&fixture.target),
        &mut locals(),
    )
    else {
        panic!("the explicit private reflection target authenticates the wrapper");
    };
    assert_eq!(reflection_target, Some(fixture.target));
    let (_, forwarded) = forwarding(&fixture.arena, invoke);
    assert_eq!(forwarded.symbol, access.symbol);
    assert_eq!(forwarded.type_arguments, vec![Some(fixture.int)]);
}

#[test]
fn an_unbound_constructor_reference_forwards_to_the_exact_constructor() {
    let Fixture {
        mut arena,
        target: other_target,
        int,
        ..
    } = fixture("KFunction", 1);
    let result = simple(&mut arena, "fixture/Box", Vec::new());
    let reference = simple(
        &mut arena,
        "kotlin/reflect/KFunction1",
        vec![argument(int), argument(result)],
    );
    let target = KlibIrSymbol {
        kind: KlibIrSymbolKind::Constructor,
        signature: KlibIrSignature::Public(
            KlibPublicIdSignature::classifier(crate::types::type_name("fixture/Box"))
                .member_function("<init>", "<init>(kotlin.Int){}"),
        ),
    };
    let value = arena.push_expr(Some(int), KlibIrExprKind::Missing);
    let legacy = access(&target, split(None, None, vec![None]));
    let rejected = [
        access(&target, split(None, None, Vec::new())),
        access(&target, split(None, None, vec![None, None])),
        access(&target, split(None, None, vec![Some(value)])),
        access(&target, split(Some(value), None, vec![None])),
    ];
    for bad in rejected {
        assert!(upgrade(
            &mut arena,
            Some(reference),
            &bad,
            Some(&target),
            &mut locals()
        )
        .is_none());
    }
    for reflection in [None, Some(&other_target)] {
        assert!(upgrade(
            &mut arena,
            Some(reference),
            &legacy,
            reflection,
            &mut locals()
        )
        .is_none());
    }

    let Some(KlibIrExprKind::RichFunctionReference {
        bound_values,
        reflection_target,
        invoke,
        ..
    }) = upgrade(
        &mut arena,
        Some(reference),
        &legacy,
        Some(&target),
        &mut locals(),
    )
    else {
        panic!("plain constructor reference must upgrade");
    };
    assert!(bound_values.is_empty());
    assert_eq!(reflection_target.as_ref(), Some(&target));
    let function = arena.function(invoke);
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        panic!("constructor wrapper has a body");
    };
    let [KlibIrStatement::Expression(returned)] = statements.as_slice() else {
        panic!("constructor wrapper returns its call");
    };
    let KlibIrExprKind::Return {
        target: owner,
        value,
    } = &arena.expr(*returned).kind
    else {
        panic!("constructor wrapper returns its call");
    };
    assert_eq!(owner, &function.base.symbol);
    let KlibIrExprKind::ConstructorCall {
        access,
        constructor_type_arguments: 0,
    } = &arena.expr(*value).kind
    else {
        panic!("constructor wrapper must forward a constructor call");
    };
    assert_eq!(arena.expr(*value).ty, Some(result));
    assert_eq!(access.symbol, target);
    let KlibIrArguments::Flat(arguments) = &access.arguments else {
        panic!("constructor wrapper uses positional slot order");
    };
    let [Some(argument)] = arguments.as_slice() else {
        panic!("constructor wrapper forwards its value argument");
    };
    assert_eq!(arena.expr(*argument).ty, Some(int));
    assert!(matches!(
        &arena.expr(*argument).kind,
        KlibIrExprKind::GetValue { symbol, .. }
            if symbol == &function.regular_parameters[0].base.symbol
    ));
}
