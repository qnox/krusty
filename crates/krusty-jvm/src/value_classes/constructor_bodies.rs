//! The expression trees a class's constructors own, and the pre-erasure slot types each runs over.
//!
//! A constructor is not one function body: its `init` block, each secondary constructor's body,
//! delegation and defaults, the superclass constructor arguments, and the primary constructor's
//! default expressions (evaluated in the synthetic `$default` `<init>`) are separate roots. Each
//! runs over its constructor's parameters (slot 0 = `this`, parameters at 1..) plus the locals it
//! declares. A companion's initializer that the outer class's `<clinit>` runs is still that
//! companion's constructor code, now over no parameters at all. Their slot types are captured before expression erasure, since afterwards a local
//! `val tmp: Money` reads as its carrier and hides the box a generic slot needs.

use super::{collect_reachable, constructor_default_stubs};
use std::borrow::Cow;

use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{CtorDelegateTarget, ExprId, IrExpr, IrFile};
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::{Ty, TypeName};

pub(super) type SlotTypes = HashMap<u32, Ty>;

/// Slot types for code rooted at `roots` running over `params`.
pub(super) fn slot_map(
    exprs: &[IrExpr],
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
        collect_reachable(exprs, root, &mut reach);
    }
    for id in reach {
        if let IrExpr::Variable { index, ty, .. } = &exprs[id as usize] {
            slots.insert(*index, *ty);
        }
    }
    slots
}

/// Per class (parallel to `ir.classes`), the slot types of every constructor-owned root.
pub(super) struct ConstructorSlots {
    init: Vec<Option<SlotTypes>>,
    secondary: Vec<Vec<SlotTypes>>,
    super_args: Vec<SlotTypes>,
    primary_defaults: Vec<Vec<(ExprId, SlotTypes)>>,
    /// Each secondary constructor default, over the parameters its entry takes.
    secondary_defaults: Vec<Vec<(ExprId, SlotTypes)>>,
    /// The companion initializer each class's `<clinit>` runs, with the locals it declares.
    companion_initializer: Vec<Option<(ExprId, SlotTypes)>>,
    /// The slot types of an operand that reads no local, as an enum entry's argument is.
    no_slots: SlotTypes,
}

impl ConstructorSlots {
    /// `primary` holds each class's primary constructor parameter types and `secondary` each
    /// secondary constructor's, both captured before erasure.
    pub(super) fn capture(ir: &IrFile, primary: &[Vec<Ty>], secondary: &[Vec<Vec<Ty>>]) -> Self {
        let exprs = &ir.exprs;
        let classes = ir.classes.iter().enumerate();
        Self {
            no_slots: SlotTypes::default(),
            init: classes
                .clone()
                .map(|(class, declaration)| {
                    declaration
                        .init_body
                        .map(|root| slot_map(exprs, [root], &primary[class]))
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
                                .copied()
                                .chain(constructor.body);
                            slot_map(exprs, roots, params)
                        })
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
                    slot_map(exprs, roots, &primary[class])
                })
                .collect(),
            companion_initializer: classes
                .clone()
                .map(|(_, declaration)| {
                    ir.companion_clinit_body(declaration.fq_name)
                        .map(|root| (root, slot_map(exprs, [root], &[])))
                })
                .collect(),
            secondary_defaults: classes
                .clone()
                .map(|(class, declaration)| {
                    (1..)
                        .zip(declaration.secondary_ctors.iter().zip(&secondary[class]))
                        .flat_map(|(ordinal, (constructor, params))| {
                            let entry = constructor_default_stubs::entry_parameters(
                                ir,
                                declaration.fq_name,
                                ordinal,
                                constructor.prefix_params.len(),
                                params,
                            );
                            constructor
                                .defaults
                                .iter()
                                .flatten()
                                .map(move |&root| (root, slot_map(exprs, [root], &entry)))
                        })
                        .collect()
                })
                .collect(),
            primary_defaults: classes
                .map(|(class, declaration)| {
                    let entry = constructor_default_stubs::entry_parameters(
                        ir,
                        declaration.fq_name,
                        0,
                        declaration.constructor_prefix_count as usize,
                        &primary[class],
                    );
                    ir.class_ctor_defaults_name(declaration.fq_name)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|&root| (root, slot_map(exprs, [root], &entry)))
                        .collect()
                })
                .collect(),
        }
    }

    /// Every constructor-owned operand passed to a parameter, with the parameters and the slot
    /// types it runs over: each class's superclass call, each secondary constructor's `this(...)`
    /// or `super(...)`, and each default stored into a boxed parameter of a default-argument entry.
    /// The parameters are the selected declaration's, so a generic target's bare `T` still says the
    /// argument crosses as a box; a delegation that leaves arguments out passes them to the
    /// target's entry.
    pub(super) fn delegations<'a>(
        &'a self,
        ir: &'a IrFile,
    ) -> impl Iterator<Item = (&'a SlotTypes, &'a [ExprId], Cow<'a, [Ty]>)> {
        ir.classes
            .iter()
            .enumerate()
            .flat_map(move |(class, declaration)| {
                let target_parameters = move |owner: TypeName, ordinal: u32, params: &'a [Ty]| {
                    Cow::Owned(constructor_default_stubs::entry_parameters(
                        ir,
                        owner,
                        ordinal,
                        constructor_default_stubs::prefix_count(ir, owner, ordinal),
                        params,
                    ))
                };
                let primary = std::iter::once((
                    &self.super_args[class],
                    declaration.super_args.as_slice(),
                    if ir
                        .super_constructor_default_arguments
                        .contains_key(&declaration.fq_name)
                    {
                        target_parameters(
                            declaration.superclass,
                            declaration.super_ctor.ordinal,
                            &declaration.super_ctor_params,
                        )
                    } else {
                        Cow::Borrowed(declaration.super_ctor_params.as_slice())
                    },
                ));
                let secondary = declaration
                    .secondary_ctors
                    .iter()
                    .zip(&self.secondary[class])
                    .filter_map(move |(constructor, slots)| {
                        let (owner, target, params) = match &constructor.delegate {
                            CtorDelegateTarget::This {
                                target,
                                target_params,
                                ..
                            } => (declaration.fq_name, target, target_params),
                            CtorDelegateTarget::Super {
                                owner,
                                target,
                                target_params,
                                ..
                            } => (*owner, target, target_params),
                            CtorDelegateTarget::ImplicitEnumBase => return None,
                        };
                        let params = if constructor.default_parameters.is_empty() {
                            Cow::Borrowed(params.as_slice())
                        } else {
                            target_parameters(owner, target.ordinal, params)
                        };
                        Some((slots, constructor.delegate_args.as_slice(), params))
                    });
                let primary_defaults = (0..)
                    .zip(
                        ir.class_ctor_defaults_name(declaration.fq_name)
                            .into_iter()
                            .flatten(),
                    )
                    .filter_map(|(index, default)| Some((index, default.as_ref()?)))
                    .zip(&self.primary_defaults[class])
                    .filter_map(move |((index, root), (_, slots)): ((usize, &ExprId), _)| {
                        let position =
                            index.checked_sub(declaration.constructor_prefix_count as usize)?;
                        let boxed = constructor_default_stubs::boxed_parameter(
                            ir,
                            declaration.fq_name,
                            0,
                            position,
                        )?;
                        let parameter = Cow::Owned(vec![Ty::nullable(boxed)]);
                        Some((slots, std::slice::from_ref(root), parameter))
                    });
                let secondary_defaults = (1..)
                    .zip(&declaration.secondary_ctors)
                    .flat_map(|(ordinal, constructor)| {
                        (0..)
                            .zip(&constructor.defaults)
                            .filter_map(|(position, default)| Some((position, default.as_ref()?)))
                            .map(move |(position, root)| (ordinal, position, root))
                    })
                    .zip(&self.secondary_defaults[class])
                    .filter_map(move |((ordinal, position, root), (_, slots))| {
                        let boxed = constructor_default_stubs::boxed_parameter(
                            ir,
                            declaration.fq_name,
                            ordinal,
                            position,
                        )?;
                        let parameter = Cow::Owned(vec![Ty::nullable(boxed)]);
                        Some((slots, std::slice::from_ref(root), parameter))
                    });
                let entries = declaration
                    .enum_entries
                    .iter()
                    .filter(|entry| !entry.default_parameters.is_empty())
                    .map(move |entry| {
                        let mut parameters = constructor_default_stubs::entry_parameters(
                            ir,
                            declaration.fq_name,
                            entry.constructor.ordinal,
                            0,
                            &entry.constructor_parameter_types,
                        );
                        let mut position = 0;
                        parameters.retain(|_| {
                            position += 1;
                            !entry.default_parameters.contains(&(position - 1))
                        });
                        (
                            &self.no_slots,
                            entry.args.as_slice(),
                            Cow::Owned(parameters),
                        )
                    });
                primary
                    .chain(secondary)
                    .chain(entries)
                    .chain(primary_defaults)
                    .chain(secondary_defaults)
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
        out.extend(self.secondary_defaults[class].iter().cloned());
        out.extend(self.companion_initializer[class].iter().cloned());
        let super_roots = declaration
            .super_arg_prelude
            .iter()
            .chain(&declaration.super_args)
            .copied();
        out.extend(super_roots.map(|root| (root, self.super_args[class].clone())));
    }
}

/// Realize the value-class carriers of every constructor delegation's selected parameters: the
/// superclass constructor's and each secondary constructor's `this(...)`/`super(...)` target.
/// These lists keep the checker-selected declaration shape until the argument boundary operations
/// have read it, so a value class passed where its delegation target declares the value class
/// itself is not mistaken for one passed to its own underlying type. Shared mutable-capture
/// positions are rewritten to their holder types by the following JVM pass from their separate
/// exact coordinate map.
pub(super) fn erase_delegation_targets(
    ir: &mut IrFile,
    under: &super::Under,
    callable_under: &super::Under,
) {
    super::hidden_constructors::record_delegations(ir, callable_under);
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
