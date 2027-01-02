//! The parameters a constructor's default-argument entry takes boxed.
//!
//! kotlinc's entry `<init>(…, int mask, DefaultConstructorMarker)` takes a defaulted parameter of a
//! value class over a nullable type as the box, and unboxes it for the constructor itself. The
//! choice follows from the declaration alone, so every file that reaches the entry makes it: from
//! the class where this file declares it, and from the module's constructor record otherwise.

use krusty::ir::{IrClass, IrFile};
use krusty::types::{Ty, TypeName};

use super::{default_calls, Under};

/// Record the boxed parameters of every constructor entry this file emits or calls, while the
/// declared parameter types still name their value classes.
pub(super) fn record(ir: &mut IrFile, under: &Under) {
    let boxed = |parameters: &[Ty], defaulted: &[usize]| -> Vec<(usize, Ty)> {
        defaulted
            .iter()
            .filter_map(|&position| {
                let parameter = *parameters.get(position)?;
                let boxed =
                    default_calls::source_parameter_box(under, parameter, position, None, None)?;
                Some((position, boxed))
            })
            .collect()
    };
    let mut recorded = Vec::new();
    for class in ir.classes.iter().filter(|class| !class.is_value) {
        let (parameters, defaulted) = primary(ir, class);
        recorded.push(((class.fq_name, 0), boxed(&parameters, &defaulted)));
        for (ordinal, constructor) in (1..).zip(&class.secondary_ctors) {
            let defaulted = positions(&constructor.defaults);
            recorded.push((
                (class.fq_name, ordinal),
                boxed(&constructor.params, &defaulted),
            ));
        }
    }
    for constructor in ir.module_constructions.records.values() {
        if ir.class_id_by_name(constructor.owner).is_none()
            && !under.contains_key(&constructor.owner)
        {
            recorded.push((
                (constructor.owner, constructor.ordinal),
                boxed(&constructor.parameters, &constructor.default_parameters),
            ));
        }
    }
    ir.module_constructions.stub_boxed_params = recorded
        .into_iter()
        .filter(|(_, parameters)| !parameters.is_empty())
        .collect();
}

fn positions<T>(defaults: &[Option<T>]) -> Vec<usize> {
    defaults
        .iter()
        .enumerate()
        .filter_map(|(position, default)| default.as_ref().map(|_| position))
        .collect()
}

/// The primary constructor's declared parameters, without its compiler-supplied prefix, and which
/// of them declare a default.
fn primary(ir: &IrFile, class: &IrClass) -> (Vec<Ty>, Vec<usize>) {
    let prefix = class.constructor_prefix_count as usize;
    let parameters = class
        .ctor_args
        .iter()
        .skip(prefix)
        .map(|argument| argument.ty)
        .collect();
    let defaulted = ir
        .class_ctor_defaults_name(class.fq_name)
        .map(|defaults| positions(defaults.get(prefix..).unwrap_or_default()))
        .unwrap_or_default();
    (parameters, defaulted)
}

/// The box the entry of `(class, ordinal)` takes at the declared `position`, if it takes one.
pub(crate) fn boxed_parameter(
    ir: &IrFile,
    class: TypeName,
    ordinal: u32,
    position: usize,
) -> Option<Ty> {
    ir.module_constructions
        .stub_boxed_params
        .get(&(class, ordinal))?
        .iter()
        .find_map(|&(parameter, ty)| (parameter == position).then_some(ty))
}

/// How many compiler-supplied parameters lead the declared ones of `(class, ordinal)`.
pub(crate) fn prefix_count(ir: &IrFile, class: TypeName, ordinal: u32) -> usize {
    if let Some(id) = ir.class_id_by_name(class) {
        let declaration = &ir.classes[id as usize];
        return match ordinal.checked_sub(1) {
            Some(secondary) => declaration
                .secondary_ctors
                .get(secondary as usize)
                .map_or(0, |constructor| constructor.prefix_params.len()),
            None => declaration.constructor_prefix_count as usize,
        };
    }
    usize::from(
        ir.module_constructions
            .records
            .values()
            .any(|constructor| constructor.owner == class && constructor.outer.is_some()),
    )
}

/// `parameters` of `(class, ordinal)` as a call into its default-argument entry passes them, its
/// `prefix` leading: a boxed one is the nullable value class, which crosses as the box.
pub(super) fn entry_parameters(
    ir: &IrFile,
    class: TypeName,
    ordinal: u32,
    prefix: usize,
    parameters: &[Ty],
) -> Vec<Ty> {
    parameters
        .iter()
        .enumerate()
        .map(|(index, &parameter)| {
            index
                .checked_sub(prefix)
                .and_then(|position| boxed_parameter(ir, class, ordinal, position))
                .map_or(parameter, Ty::nullable)
        })
        .collect()
}
