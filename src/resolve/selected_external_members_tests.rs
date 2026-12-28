use super::*;
use crate::ast::ExprId;

fn member(raw: u32) -> crate::libraries::LibraryMember {
    let mut member = crate::libraries::enum_values(crate::types::type_name("lib/Id$Companion"));
    member.external_identity = Some(ExternalCallableId::from_raw(raw));
    member
}

/// A provider that realizes nothing, so every identity orders by its own number.
struct Missing;

impl crate::symbol_source::SymbolSource for Missing {}

#[test]
fn committing_a_selection_records_every_declaration_it_names() {
    let ledger = SelectedExternalMembers::default();
    let mut calls = SelectionTable::<ExprId, ResolvedCall>::new(&ledger);
    let mut lowerings = SelectionTable::<ExprId, ExprLowering>::new(&ledger);

    calls.insert(ExprId(0), ResolvedCall::Companion(member(1)));
    lowerings.insert(
        ExprId(1),
        ExprLowering::Invoke {
            receiver: ExprId(2),
            params: Vec::new(),
            kind: InvokeKind::Operator {
                receiver_ty: crate::types::Ty::Int,
                target: Box::new(ResolvedCall::Companion(member(2))),
                param_default_values: Vec::new(),
            },
        },
    );
    lowerings.insert(
        ExprId(3),
        ExprLowering::AssociatedPropertyRead {
            stable_declaration: None,
            external_identity: Some(ExternalPropertyId::from_raw(3)),
            mutable: false,
            singleton_dispatch: None,
            owner: crate::types::type_name("lib/Id"),
            name: "v".to_owned(),
            metadata_constant_read: false,
        },
    );

    assert_eq!(
        ledger.snapshot(&Missing),
        vec![
            SelectedExternal::Callable(ExternalCallableId::from_raw(1)),
            SelectedExternal::Callable(ExternalCallableId::from_raw(2)),
            SelectedExternal::Property(ExternalPropertyId::from_raw(3)),
        ]
    );
}

/// Realizes each identity it was given as the KLIB declaration of that signature.
struct Declared(Vec<(u32, &'static str)>, Vec<(u32, u32)>);

impl crate::symbol_source::SymbolSource for Declared {
    fn external_callable(
        &self,
        identity: ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        use crate::metadata::id_signature::KlibPublicIdSignature;
        let (_, name) = self.0.iter().find(|(raw, _)| *raw == identity.raw())?;
        let callable = crate::libraries::LibraryCallable::library(
            crate::types::type_name("lib/Id"),
            *name,
            Vec::new(),
            crate::types::Ty::Int,
            crate::types::Ty::Int,
            "()I",
        );
        Some(crate::libraries::ExternalCallableRealization {
            callable,
            kind: crate::libraries::ExternalCallableKind::Member,
            declaration_owner: None,
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: Some(crate::libraries::KlibDependencyCallable {
                module: "producer".into(),
                declaration: crate::libraries::KlibDeclarationSignature::Public(
                    KlibPublicIdSignature::classifier(crate::types::type_name(&format!(
                        "lib/Id.{name}"
                    ))),
                ),
            }),
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_compiled_function_parameters: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            target_scheme: None,
            companion_extension: false,
        })
    }

    fn external_property(
        &self,
        identity: ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        let (_, getter) = self.1.iter().find(|(raw, _)| *raw == identity.raw())?;
        Some(crate::libraries::ExternalPropertyRealization {
            name: "v".into(),
            getter: ExternalCallableId::from_raw(*getter),
            setter: None,
            declares_value_class_storage: false,
            compile_time_constant: None,
        })
    }
}

#[test]
fn the_snapshot_follows_the_declarations_signatures_not_the_numbers_a_provider_gave_them() {
    // Numbered in the order some program touched them: `b` first, `a` last.
    let provider = Declared(
        vec![(1, "b"), (2, "c"), (3, "a"), (4, "d")],
        vec![(9, 4), (8, 1)],
    );
    let ledger = SelectedExternalMembers::default();
    let mut calls = SelectionTable::<ExprId, ResolvedCall>::new(&ledger);
    for (expression, raw) in [(0, 1), (1, 2), (2, 3)] {
        calls.insert(ExprId(expression), ResolvedCall::Companion(member(raw)));
    }
    let mut reads = SelectionTable::<ExprId, ExprLowering>::new(&ledger);
    for (expression, property) in [(3, 9), (4, 8)] {
        reads.insert(
            ExprId(expression),
            ExprLowering::AssociatedPropertyRead {
                stable_declaration: None,
                external_identity: Some(ExternalPropertyId::from_raw(property)),
                mutable: false,
                singleton_dispatch: None,
                owner: crate::types::type_name("lib/Id"),
                name: "v".to_owned(),
                metadata_constant_read: false,
            },
        );
    }

    assert_eq!(
        ledger.snapshot(&provider),
        vec![
            SelectedExternal::Callable(ExternalCallableId::from_raw(3)),
            SelectedExternal::Callable(ExternalCallableId::from_raw(1)),
            SelectedExternal::Callable(ExternalCallableId::from_raw(2)),
            // Properties sit where their getters do: `b` (getter 1) before `d` (getter 4).
            SelectedExternal::Property(ExternalPropertyId::from_raw(8)),
            SelectedExternal::Property(ExternalPropertyId::from_raw(9)),
        ]
    );
}
