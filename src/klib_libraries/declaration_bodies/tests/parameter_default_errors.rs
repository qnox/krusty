use super::*;
use crate::metadata::klib_ir::tree::KlibIrParameter;
use crate::metadata::klib_ir::KlibIrConstant;

#[test]
fn a_non_member_parameter_default_owner_preserves_the_override_walk_error() {
    malformed_override(None, "an override names a declaration that is not a member");
}

#[test]
fn an_unjoined_parameter_default_owner_preserves_the_override_walk_error() {
    malformed_override(
        Some("missing"),
        "an overridden declaration reaches no serialized declaration",
    );
}

/// Bodies whose `call` reaches a member overriding `overridden`, which the override walk refuses
/// with `expected`, and the identity of `call`.
pub(crate) fn malformed_override(
    overridden: Option<&str>,
    expected: &'static str,
) -> (KlibDeclarationBodies, KlibDependencyCallable) {
    let mut arena = KlibIrArena::default();
    let owner = class_symbol("fixture", "Owner");
    let KlibIrSignature::Public(owner_signature) = owner.signature.clone() else {
        unreachable!();
    };
    let member = |name| KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(owner_signature.member_function(name, name)),
    };
    let identity = |symbol: &KlibIrSymbol| KlibDependencyCallable {
        module: "producer".into(),
        declaration: declaration_signature(&symbol.signature).unwrap(),
    };
    let selected = member("work");
    let caller = member("call");
    let mut work = empty_constructor(
        &mut arena,
        owner.clone(),
        constructor_symbol("kotlin", "Any"),
    );
    work.base.symbol = selected.clone();
    work.name = "work".into();
    work.constructor = false;
    work.body = None;
    work.overridden = vec![overridden.map(member).unwrap_or(KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::FileLocal { file: 0, slot: 77 },
    })];
    let ty = work.return_type;
    let parameter = |kind, slot, name: &str| KlibIrParameter {
        base: KlibIrDeclarationBase {
            symbol: KlibIrSymbol {
                kind,
                signature: KlibIrSignature::FileLocal { file: 0, slot },
            },
            origin: "DEFINED".into(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: name.into(),
        ty,
        vararg_element_type: None,
        default_value: None,
    };
    work.dispatch_receiver = Some(parameter(KlibIrSymbolKind::ReceiverParameter, 1, "this"));
    work.regular_parameters = vec![parameter(KlibIrSymbolKind::ValueParameter, 2, "value")];
    let work = arena.push_function(work);
    let receiver = arena.push_expr(None, KlibIrExprKind::Const(KlibIrConstant::Null));
    let call = arena.push_expr(
        None,
        KlibIrExprKind::Call {
            access: KlibIrMemberAccess {
                symbol: selected.clone(),
                arguments: KlibIrArguments::Flat(vec![Some(receiver), None]),
                type_arguments: Vec::new(),
                origin: None,
            },
            super_qualifier: None,
        },
    );
    let mut body = empty_constructor(
        &mut arena,
        owner.clone(),
        constructor_symbol("kotlin", "Any"),
    );
    body.base.symbol = caller.clone();
    body.name = "call".into();
    body.constructor = false;
    body.body = Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(call)]));
    let body = arena.push_function(body);
    let class = arena.push_class(KlibIrClass {
        base: KlibIrDeclarationBase {
            symbol: owner,
            origin: "DEFINED".into(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: "Owner".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: Vec::new(),
        members: vec![KlibIrMember::Function(work), KlibIrMember::Function(body)],
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    let trees = KlibIrModuleTrees::from_trees(vec![KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }])
    .unwrap();
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
        "producer".into(),
        [],
        trees,
    )])
    .unwrap();
    assert_eq!(
        bodies.inherited_defaults_supplier(&identity(&selected)),
        Err(expected)
    );
    let caller = identity(&caller);
    (bodies, caller)
}
