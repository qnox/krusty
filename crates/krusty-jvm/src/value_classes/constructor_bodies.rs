//! The expression trees a class's constructors own, and the pre-erasure slot types each runs over.
//!
//! A constructor is not one function body: its `init` block, each secondary constructor's body,
//! delegation and defaults, the superclass constructor arguments, and the primary constructor's
//! default expressions (evaluated in the synthetic `$default` `<init>`) are separate roots. Each
//! runs over its constructor's parameters (slot 0 = `this`, parameters at 1..) plus the locals it
//! declares. A companion's initializer that the outer class's `<clinit>` runs is still that
//! companion's constructor code, now over no parameters at all. Their slot types are captured before expression erasure, since afterwards a local
//! `val tmp: Money` reads as its carrier and hides the box a generic slot needs.

use super::collect_reachable;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{CtorDelegateTarget, ExprId, IrEnumEntry, IrExpr, IrFile};
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::Ty;

pub(super) type SlotTypes = HashMap<u32, Ty>;

/// Slot types for code rooted at `roots` running over `params`.
pub(super) fn slot_map(
    ir: &IrFile,
    under: &super::Under,
    roots: impl IntoIterator<Item = ExprId>,
    params: &[Ty],
) -> SlotTypes {
    let mut slots: SlotTypes = params
        .iter()
        .enumerate()
        .map(|(index, ty)| (1 + index as u32, *ty))
        .collect();
    let mut reach = HashSet::default();
    for root in roots {
        collect_reachable(&ir.exprs, root, &mut reach);
    }
    for id in reach {
        if let IrExpr::Variable { index, ty, .. } = &ir.exprs[id as usize] {
            let slot_ty =
                super::inline_body_slots::erased_type_parameter_slot_ty(ir, id, *ty, under);
            slots.insert(*index, slot_ty);
        }
    }
    slots
}

/// Per class (parallel to `ir.classes`), the slot types of every constructor-owned root.
/// What an enum entry's arguments run over and cross into.
struct EnumEntryCall {
    /// Entries number their locals independently.
    slots: SlotTypes,
    /// The parameters the entry supplies, in argument order: an omitted one takes no argument.
    supplied: Vec<Ty>,
}

impl EnumEntryCall {
    fn capture(ir: &IrFile, under: &super::Under, entry: &IrEnumEntry) -> Self {
        let supplied = entry
            .constructor_parameter_types
            .iter()
            .enumerate()
            .filter(|(index, _)| !entry.default_parameters.contains(&(*index as u32)))
            .map(|(_, &parameter)| parameter)
            .collect();
        Self {
            slots: slot_map(ir, under, entry.args.iter().copied(), &[]),
            supplied,
        }
    }
}

pub(super) struct ConstructorSlots {
    init: Vec<Option<SlotTypes>>,
    secondary: Vec<Vec<SlotTypes>>,
    super_args: Vec<SlotTypes>,
    primary_defaults: Vec<Vec<(ExprId, SlotTypes)>>,
    /// The companion initializer each class's `<clinit>` runs, with the locals it declares.
    companion_initializer: Vec<Option<(ExprId, SlotTypes)>>,
    /// Per class, each enum entry's constructor call.
    enum_entries: Vec<Vec<EnumEntryCall>>,
}

impl ConstructorSlots {
    /// `primary` holds each class's primary constructor parameter types and `secondary` each
    /// secondary constructor's, both captured before erasure.
    pub(super) fn capture(
        ir: &IrFile,
        under: &super::Under,
        primary: &[Vec<Ty>],
        secondary: &[Vec<Vec<Ty>>],
    ) -> Self {
        let classes = ir.classes.iter().enumerate();
        Self {
            init: classes
                .clone()
                .map(|(class, declaration)| {
                    declaration
                        .init_body
                        .map(|root| slot_map(ir, under, [root], &primary[class]))
                })
                .collect(),
            secondary: classes
                .clone()
                .map(|(class, declaration)| {
                    declaration
                        .secondary_ctors
                        .iter()
                        .zip(&secondary[class])
                        .map(|(constructor, params)| {
                            let roots = constructor
                                .delegate_prelude
                                .iter()
                                .chain(&constructor.delegate_args)
                                .chain(constructor.defaults.iter().flatten())
                                .copied()
                                .chain(constructor.body);
                            slot_map(ir, under, roots, params)
                        })
                        .collect()
                })
                .collect(),
            enum_entries: classes
                .clone()
                .map(|(_, declaration)| {
                    declaration
                        .enum_entries
                        .iter()
                        .map(|entry| EnumEntryCall::capture(ir, under, entry))
                        .collect()
                })
                .collect(),
            super_args: classes
                .clone()
                .map(|(class, declaration)| {
                    let roots = declaration
                        .super_arg_prelude
                        .iter()
                        .chain(&declaration.super_args)
                        .copied();
                    slot_map(ir, under, roots, &primary[class])
                })
                .collect(),
            companion_initializer: classes
                .clone()
                .map(|(_, declaration)| {
                    ir.companion_clinit_body(declaration.fq_name)
                        .map(|root| (root, slot_map(ir, under, [root], &[])))
                })
                .collect(),
            primary_defaults: classes
                .map(|(class, declaration)| {
                    ir.class_ctor_defaults_name(declaration.fq_name)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|&root| (root, slot_map(ir, under, [root], &primary[class])))
                        .collect()
                })
                .collect(),
        }
    }

    /// Every constructor delegation's arguments with the parameters they are passed to and the
    /// slot types they run over: each class's superclass call, then each secondary constructor's
    /// `this(...)` or `super(...)`, then each enum entry's constructor call. The parameters are the selected declaration's, so a generic
    /// target's bare `T` still says the argument crosses as a box.
    pub(super) fn delegations<'a>(
        &'a self,
        ir: &'a IrFile,
    ) -> impl Iterator<Item = (&'a SlotTypes, &'a [ExprId], &'a [Ty])> {
        ir.classes
            .iter()
            .enumerate()
            .flat_map(move |(class, declaration)| {
                let primary = std::iter::once((
                    &self.super_args[class],
                    declaration.super_args.as_slice(),
                    declaration.super_ctor_params.as_slice(),
                ));
                let secondary = declaration
                    .secondary_ctors
                    .iter()
                    .zip(&self.secondary[class])
                    .filter_map(|(constructor, slots)| match &constructor.delegate {
                        CtorDelegateTarget::This { target_params, .. }
                        | CtorDelegateTarget::Super { target_params, .. } => Some((
                            slots,
                            constructor.delegate_args.as_slice(),
                            target_params.as_slice(),
                        )),
                        CtorDelegateTarget::ImplicitEnumBase => None,
                    });
                let entries = declaration
                    .enum_entries
                    .iter()
                    .zip(&self.enum_entries[class])
                    .map(|(entry, call)| {
                        (&call.slots, entry.args.as_slice(), call.supplied.as_slice())
                    });
                primary.chain(secondary).chain(entries)
            })
    }

    /// Every constructor-owned root of `class` with its slot types.
    pub(super) fn push_bodies(
        &self,
        ir: &IrFile,
        class: usize,
        out: &mut Vec<(ExprId, SlotTypes)>,
    ) {
        let declaration = &ir.classes[class];
        if let Some(root) = declaration.init_body {
            out.push((root, self.init[class].clone().unwrap_or_default()));
        }
        for (constructor, slots) in declaration
            .secondary_ctors
            .iter()
            .zip(&self.secondary[class])
        {
            let roots = constructor
                .body
                .into_iter()
                .chain(constructor.delegate_prelude.iter().copied())
                .chain(constructor.delegate_args.iter().copied())
                .chain(constructor.defaults.iter().flatten().copied());
            out.extend(roots.map(|root| (root, slots.clone())));
        }
        out.extend(self.primary_defaults[class].iter().cloned());
        out.extend(self.companion_initializer[class].iter().cloned());
        let super_roots = declaration
            .super_arg_prelude
            .iter()
            .chain(&declaration.super_args)
            .copied();
        out.extend(super_roots.map(|root| (root, self.super_args[class].clone())));
        for (entry, call) in declaration
            .enum_entries
            .iter()
            .zip(&self.enum_entries[class])
        {
            out.extend(entry.args.iter().map(|&root| (root, call.slots.clone())));
        }
    }
}

/// Realize the value-class carriers of every constructor delegation's selected parameters: the
/// superclass constructor's and each secondary constructor's `this(...)`/`super(...)` target.
/// These lists keep the checker-selected declaration shape until the argument boundary operations
/// have read it, so a value class passed where its delegation target declares the value class
/// itself is not mistaken for one passed to its own underlying type. Shared mutable-capture
/// positions are rewritten to their holder types by the following JVM pass from their separate
/// exact coordinate map.
pub(super) fn erase_delegation_targets(ir: &mut IrFile, under: &super::Under) {
    let mut passed_to_scalars = Vec::new();
    for class in &mut ir.classes {
        for parameter in &mut class.super_ctor_params {
            *parameter = super::erase(parameter, under);
        }
        collect_scalar_operands(
            &class.super_args,
            &class.super_ctor_params,
            &mut passed_to_scalars,
        );
        for constructor in &mut class.secondary_ctors {
            let (CtorDelegateTarget::This { target_params, .. }
            | CtorDelegateTarget::Super { target_params, .. }) = &mut constructor.delegate
            else {
                continue;
            };
            for parameter in target_params.iter_mut() {
                *parameter = super::erase(parameter, under);
            }
            collect_scalar_operands(
                &constructor.delegate_args,
                target_params,
                &mut passed_to_scalars,
            );
        }
        for entry in &mut class.enum_entries {
            for parameter in &mut entry.constructor_parameter_types {
                *parameter = super::erase(parameter, under);
            }
        }
    }
    // The stand-in for an omitted argument was typed as the value class, so it is `null`; where
    // the parameter is the class's scalar carrier it is that carrier's zero.
    for (argument, carrier) in passed_to_scalars {
        let expression = &mut ir.exprs[argument as usize];
        if matches!(expression, IrExpr::Const(krusty::ir::IrConst::Null)) {
            *expression = IrExpr::Const(krusty::ir::IrConst::zero_for_value_type(carrier));
        }
    }
}

fn collect_scalar_operands(arguments: &[ExprId], parameters: &[Ty], out: &mut Vec<(ExprId, Ty)>) {
    out.extend(
        arguments
            .iter()
            .zip(parameters)
            .filter(|(_, parameter)| ir_ty_to_jvm(parameter).is_jvm_scalar())
            .map(|(&argument, &parameter)| (argument, parameter)),
    );
}
