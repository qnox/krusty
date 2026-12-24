//! The bodies a dependency body unit has declared and still lowers: what each one runs, and the
//! lowering of one such body in the unit's linker.

use super::super::body_lowering::{
    lower_parameter_defaults, publish_parameter_defaults, BodyLowering, CallLinker,
    DefaultMemberFields, LoweredFunction, StaticField,
};
use super::super::decline::{KlibBodyDecline, KlibBodyDeclineReason};
use super::super::function_lowering::FunctionHeader;
use super::super::ir_builtins::IrBuiltinOperators;
use super::{Linker, MemberClass};
use crate::ir::{FunId, IrFile};
use crate::libraries::KlibDependencyCallable;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrStatement};
use crate::metadata::klib_ir::KlibIrSymbol;

/// A declared function whose body is still to be lowered.
pub(super) struct PendingBody<'a> {
    pub(super) identity: KlibDependencyCallable,
    pub(super) arena: &'a KlibIrArena,
    pub(super) symbol: &'a KlibIrSymbol,
    pub(super) statements: &'a [KlibIrStatement],
    pub(super) header: FunctionHeader,
    pub(super) function: FunId,
    pub(super) initialization: Option<(crate::ir::ClassId, PendingInitialization<'a>)>,
    pub(super) value_member: Option<MemberClass<'a>>,
    pub(super) local_body: Option<super::super::same_library_class::LocalBody<'a>>,
    /// The static a top-level property's initialization stores, and its serialized initializer.
    pub(super) static_initialization:
        Option<(StaticField, crate::metadata::klib_ir::tree::KlibIrExprId)>,
    /// The class's `this` symbol for an allocating constructor template, which builds and
    /// returns the instance.
    pub(super) constructor_instance: Option<&'a KlibIrSymbol>,
    /// A member of which only the parameter defaults lower, for the default-argument entry that
    /// fills them: an abstract member's dispatch slot, which has no body, or a value class's
    /// primary entry, whose body is the box construction its allocating entry already carries.
    pub(super) abstract_slot: bool,
}

/// What a materialized constructor's private initialization function runs.
pub(super) enum PendingInitialization<'a> {
    /// The admitted initialization of the class's own fields and initializers.
    Class(Box<super::super::class_initialization::ClassInitialization<'a, 'a>>),
    /// A secondary constructor's statements after its delegation to another constructor of the
    /// class, whose arguments the class's secondary constructor `secondary` passes.
    OwnDelegation {
        secondary: usize,
        arguments: Vec<Option<crate::metadata::klib_ir::tree::KlibIrExprId>>,
    },
    /// The arguments of each constant of a materialized enum class, in declaration order, which
    /// lower to the constants' own rather than to the function's body.
    EnumEntries(Vec<super::super::enum_classes::EnumEntryInitialization>),
}

impl<'s> MemberClass<'s> {
    /// Attach the same class storage to a member body and each of its default arguments.
    pub(in super::super) fn with_member_fields<'a>(
        &self,
        lowering: BodyLowering<'a>,
    ) -> BodyLowering<'a>
    where
        's: 'a,
    {
        self.with_receiver_fields(lowering, None)
    }

    fn with_receiver_fields<'a>(
        &self,
        lowering: BodyLowering<'a>,
        receiver: Option<crate::types::Ty>,
    ) -> BodyLowering<'a>
    where
        's: 'a,
    {
        lowering
            .reading_through(
                self.class,
                self.declaring,
                &self.fields,
                self.properties.clone(),
                self.contract.is_value,
                receiver,
            )
            .reading_outer_instance(self.class, self.outer)
            .designating_within(self.enclosing.clone())
    }
}

/// Lower one pending body into the function the unit declared for it.
pub(super) fn lower_pending_body<'a>(
    body: PendingBody<'a>,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut Linker<'_, 'a>,
) -> Result<(), KlibBodyDecline> {
    linker.active_module.clone_from(&body.identity.module);
    linker.active_identity.clone_from(&body.identity);
    linker.active_value_class.clone_from(&body.value_member);
    if let Some(member) = &body.value_member {
        linker.record_member_class(member);
    }
    let function = LoweredFunction {
        symbol: body.symbol,
        function: body.function,
    };
    let name = ir.functions[body.function as usize].name.clone();
    let declined = |reason| match reason {
        KlibBodyDeclineReason::CalleeDeclined(decline) => *decline,
        reason => KlibBodyDecline::new(body.identity.declaration.clone(), reason).named(&name),
    };
    if linker
        .lower_enum_entry_arguments(ir, builtins, &body)
        .map_err(declined)?
    {
        return Ok(());
    }
    // The secondary constructor a class initialization materialized, which carries its
    // own defaults.
    let initialized_secondary = linker
        .constructors
        .get(&body.identity)
        .and_then(|constructor| constructor.secondary);
    if body.abstract_slot {
        return publish_parameter_defaults(
            body.arena,
            function,
            &body.header,
            builtins,
            ir,
            linker,
            None,
        )
        .map_err(declined);
    }
    let lowering = BodyLowering::new(body.arena, function, &body.header, builtins, ir, linker)
        .map_err(declined)?;
    let lowered = if let Some((field, initializer)) = body.static_initialization {
        lowering.initialize_static(field, initializer)
    } else if let Some(this) = body.constructor_instance {
        lowering
            .constructor_template_body(this, body.statements, |lowering, instance| {
                if let Some(member) = &body.value_member {
                    member.with_receiver_fields(lowering, Some(instance))
                } else {
                    lowering
                }
            })
            .and_then(|lowered| {
                publish_parameter_defaults(
                    body.arena,
                    function,
                    &body.header,
                    builtins,
                    ir,
                    linker,
                    None,
                )
                .map(|()| lowered)
            })
    } else if let Some(local) = &body.local_body {
        use super::super::same_library_class::LocalBody;
        match local {
            LocalBody::Initialize(plan) => lowering.initialize_local(plan).and_then(|lowered| {
                // The constructor of a class private to its library file is lowered with the
                // class, so its default-argument entry reads the defaults beside the class as a
                // materialized class's does.
                publish_constructor_defaults(
                    body.arena,
                    function,
                    &body.header,
                    builtins,
                    ir,
                    linker,
                    (plan.class, None),
                )
                .map(|()| lowered)
            }),
            LocalBody::Delegation(secondary) => lowering
                .reading_local_fields(&secondary.member)
                .delegate_local(secondary, body.statements)
                .and_then(|lowered| {
                    publish_constructor_defaults(
                        body.arena,
                        function,
                        &body.header,
                        builtins,
                        ir,
                        linker,
                        (secondary.member.class, Some(secondary.secondary)),
                    )
                    .map(|()| lowered)
                }),
            LocalBody::Member(member) => lowering
                .reading_local_fields(member)
                .body(body.statements)
                .and_then(|lowered| {
                    publish_parameter_defaults(
                        body.arena,
                        function,
                        &body.header,
                        builtins,
                        ir,
                        linker,
                        local.member_fields().map(DefaultMemberFields::Local),
                    )
                    .map(|()| lowered)
                }),
        }
    } else {
        match (&body.initialization, &body.value_member) {
            (Some((class, PendingInitialization::Class(plan))), _) => {
                lowering.initialize_class(*class, plan).and_then(|lowered| {
                    publish_constructor_defaults(
                        body.arena,
                        function,
                        &body.header,
                        builtins,
                        ir,
                        linker,
                        (*class, initialized_secondary),
                    )
                    .map(|()| lowered)
                })
            }
            (
                Some((
                    class,
                    PendingInitialization::OwnDelegation {
                        secondary,
                        arguments,
                    },
                )),
                Some(member),
            ) => lowering
                .delegate_within_class(*class, *secondary, member, arguments, body.statements)
                .and_then(|lowered| {
                    publish_constructor_defaults(
                        body.arena,
                        function,
                        &body.header,
                        builtins,
                        ir,
                        linker,
                        (*class, Some(*secondary)),
                    )
                    .map(|()| lowered)
                }),
            (Some((_, PendingInitialization::OwnDelegation { .. })), None) => {
                Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a delegation within the class has no materialized class".to_owned(),
                ))
            }
            (Some((_, PendingInitialization::EnumEntries(_))), _) => {
                unreachable!("an enum's entry frame is lowered before any function body")
            }
            (None, value_member) => match value_member {
                Some(member) => member.with_member_fields(lowering).body(body.statements),
                None => lowering.body(body.statements),
            }
            .and_then(|lowered| {
                publish_parameter_defaults(
                    body.arena,
                    function,
                    &body.header,
                    builtins,
                    ir,
                    linker,
                    value_member.as_ref().map(DefaultMemberFields::Materialized),
                )
                .map(|()| lowered)
            }),
        }
    }
    .map_err(declined)?;
    ir.functions[body.function as usize].body = Some(lowered);
    Ok(())
}

/// Publish a materialized constructor's parameter defaults, lowered in its initializer's frame,
/// where the constructor's default-argument entry reads them: the instance is value 0 and the
/// parameters follow it, as they do in the constructor's own frame. A primary constructor's
/// defaults are recorded beside its class, a secondary constructor's on its declaration.
fn publish_constructor_defaults(
    arena: &KlibIrArena,
    initializer: LoweredFunction<'_>,
    header: &FunctionHeader,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut dyn CallLinker,
    (class, secondary): (crate::ir::ClassId, Option<usize>),
) -> Result<(), KlibBodyDeclineReason> {
    let Some(defaults) =
        lower_parameter_defaults(arena, initializer, header, builtins, ir, linker)?
    else {
        return Ok(());
    };
    match secondary {
        Some(ordinal) => ir.classes[class as usize].secondary_ctors[ordinal].defaults = defaults,
        None => {
            let classifier = ir.classes[class as usize].fq_name_id();
            ir.insert_class_ctor_defaults_name(classifier, defaults);
        }
    }
    Ok(())
}
