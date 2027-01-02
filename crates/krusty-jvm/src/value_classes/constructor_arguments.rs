//! Constructor parameter traversal after default-argument mapping.

use krusty::fx_hash::HashMap;
use std::borrow::Cow;

use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::types::{Ty, TypeName};

use super::constructor_default_stubs;

/// Each operand a construction passes, with the parameter type it crosses into.
///
/// A class this file declares names its primary constructor's parameters by its own field types. Any other construction
/// records its selected declaration's parameters, which decide whether a value class crosses as its
/// carrier or as its box: `Holder<T>(T)` called as `Holder(Money(7))` keeps `T`, so the argument is
/// boxed even though the node's specialized `ctor_params` say `Money`. A construction the backend
/// synthesized has no checked declaration and carries only its own `ctor_params`. Where it leaves
/// arguments out, the operands go to the constructor's default-argument entry.
pub(super) fn targets(
    ir: &IrFile,
    construction: ExprId,
    classes: &HashMap<TypeName, usize>,
    fields: &[Vec<Ty>],
) -> Vec<(ExprId, Ty)> {
    let IrExpr::New {
        internal,
        args,
        ctor_params,
        defaults,
        default_prefix_count,
        ..
    } = &ir.exprs[construction as usize]
    else {
        return Vec::new();
    };
    let target = ir.construction_targets.get(&construction);
    let declared = match classes.get(internal) {
        Some(&class)
            if !fields[class].is_empty() && target.is_none_or(|target| target.primary()) =>
        {
            &fields[class]
        }
        _ => match ir.construction_declared_params(construction) {
            Some(declared) => declared,
            None => ctor_params.as_deref().unwrap_or(&[]),
        },
    };
    // Prefix parameters are never defaultable; defaults index only the declaration-owned suffix.
    let prefix = *default_prefix_count as usize;
    let passed = match target {
        Some(target) if !defaults.is_empty() => {
            Cow::Owned(constructor_default_stubs::entry_parameters(
                ir,
                *internal,
                target.ordinal,
                prefix,
                declared,
            ))
        }
        _ => Cow::Borrowed(declared),
    };
    let supplied = passed.iter().enumerate().filter_map(|(parameter, &ty)| {
        (parameter < prefix || !defaults.contains(&u32::try_from(parameter - prefix).ok()?))
            .then_some(ty)
    });
    args.iter().copied().zip(supplied).collect()
}
