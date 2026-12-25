//! Installing the secondary constructors of a class private to its library.
//!
//! Each secondary constructor becomes a constructor of the installed class that delegates to the
//! constructor it names with the arguments its delegation passes, then runs a private function
//! holding its own statements, as a materialized class's secondary constructor does.

use super::super::same_library_class::{
    LocalBody, LocalMemberFields, LocalSecondaryBody, LocalSecondaryConstruction, LocalStoredField,
};
use super::super::same_library_secondary::PreparedLocalSecondary;
use super::*;
use crate::ir::{ClassId, CtorDelegateTarget, IrConstructorAccess, IrConstructorTarget, IrExpr};

/// What a class's secondary constructors read of the class they are installed in.
pub(super) struct SecondaryOwner<'a, 'b> {
    pub(super) class: ClassId,
    pub(super) arena: &'a KlibIrArena,
    pub(super) declaring: &'a KlibIrSymbol,
    pub(super) self_type: Ty,
    /// The class's primary constructor.
    pub(super) primary: &'b KlibIrSignature,
    pub(super) stored: &'b [LocalStoredField<'a>],
    pub(super) properties: &'b [(&'a KlibIrSymbol, &'a KlibIrSymbol)],
}

impl<'s> Linker<'_, 's> {
    /// Install `secondaries` as the secondary constructors of the class `owner`, in order, and
    /// queue the lowering of each one's delegation and statements.
    pub(super) fn install_local_secondaries(
        &mut self,
        ir: &mut IrFile,
        owner: &SecondaryOwner<'s, '_>,
        secondaries: Vec<PreparedLocalSecondary<'s>>,
    ) -> Result<Vec<LocalSecondaryConstruction>, KlibBodyDeclineReason> {
        let identity = self.active_identity.clone();
        let primary_params: Vec<Ty> = ir.classes[owner.class as usize]
            .ctor_args
            .iter()
            .map(|parameter| parameter.ty)
            .collect();
        let places = secondaries
            .iter()
            .map(|secondary| &secondary.function.base.symbol.signature)
            .collect::<Vec<_>>();
        let places_params = secondaries
            .iter()
            .map(|secondary| secondary.params.clone())
            .collect::<Vec<_>>();
        let mut installed = Vec::with_capacity(secondaries.len());
        for (index, secondary) in secondaries.into_iter().enumerate() {
            let (ordinal, target_params) = if secondary.target == owner.primary {
                (0, primary_params.clone())
            } else {
                let place = places
                    .iter()
                    .position(|signature| *signature == secondary.target)
                    .ok_or_else(|| {
                        KlibBodyDeclineReason::SignatureMismatch(
                            "a secondary constructor delegates to a constructor of another class"
                                .to_owned(),
                        )
                    })?;
                (place + 1, places_params[place].clone())
            };
            let function = declare_function(ir, &secondary.header);
            ir.set_method_visibility(function, crate::types::Visibility::Private);
            let method = u32::try_from(ir.classes[owner.class as usize].methods.len())
                .expect("a method index fits u32");
            ir.classes[owner.class as usize].methods.push(function);
            ir.note_class_method(owner.class, function);
            let receiver = ir.add_expr(IrExpr::GetValue(0));
            ir.set_logical_type(receiver, owner.self_type);
            let args = secondary
                .header
                .params()
                .iter()
                .enumerate()
                .map(|(position, ty)| {
                    let value = ir.add_expr(IrExpr::GetValue(
                        u32::try_from(position + 1).expect("a value index fits u32"),
                    ));
                    ir.set_logical_type(value, *ty);
                    Some(value)
                })
                .collect();
            let run = ir.add_expr(IrExpr::MethodCall {
                class: owner.class,
                index: method,
                receiver,
                args,
                type_arguments: Box::default(),
            });
            ir.set_logical_type(run, Ty::Unit);
            let delegate = CtorDelegateTarget::This {
                target_params,
                target: IrConstructorTarget {
                    ordinal: u32::try_from(ordinal).expect("a constructor ordinal fits u32"),
                    access: IrConstructorAccess::Unrestricted,
                },
                default_masks: Vec::new(),
            };
            ir.classes[owner.class as usize].secondary_ctors.push(
                super::class_construction::materialized_secondary(
                    false,
                    secondary.function,
                    &secondary.header,
                    delegate,
                    run,
                ),
            );
            installed.push(LocalSecondaryConstruction {
                constructor: secondary.function.base.symbol.signature.clone(),
                declaration: secondary.declaration.clone(),
                access: secondary.access,
            });
            let symbol = &secondary.function.base.symbol;
            self.pending.push_back(PendingBody {
                identity: identity.clone(),
                arena: owner.arena,
                symbol,
                statements: secondary.statements,
                header: secondary.header,
                function,
                initialization: None,
                value_member: None,
                local_body: Some(LocalBody::Delegation(LocalSecondaryBody {
                    member: LocalMemberFields {
                        class: owner.class,
                        declaring: owner.declaring,
                        receiver: owner.self_type,
                        fields: owner.stored.to_vec(),
                        properties: owner.properties.to_vec(),
                        outer: None,
                        enclosing: None,
                        value: false,
                    },
                    secondary: index,
                    arguments: secondary.arguments,
                })),
                static_initialization: None,
                constructor_instance: None,
                abstract_slot: false,
            });
        }
        Ok(installed)
    }
}
