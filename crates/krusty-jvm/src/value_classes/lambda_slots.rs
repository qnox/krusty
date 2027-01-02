//! The slots through which a lifted lambda's own parameters arrive. A generic `FunctionN.invoke`
//! or SAM slot carries a value class boxed; a typed lambda-class `invoke` takes its carrier.

use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::types::{Ty, TypeName};

/// The lifted functions no generic `invoke` slot reaches, whose own parameters therefore arrive as
/// carriers: `SuspendLambda` implementations and spliced callable reference adapters.
pub(super) fn carrier_implementations(ir: &IrFile, suspend_fids: &HashSet<u32>) -> HashSet<u32> {
    let mut implementations = suspend_lambda_classes(ir, suspend_fids);
    implementations.extend(spliced_reference_adapters(ir));
    implementations
}

/// The suspend lambdas that become `SuspendLambda` classes: each one a plain function value with a
/// class site, not SAM converted and not an argument an inline call's splice consumes. kotlinc
/// writes every suspend lambda so; the others are realized another way here, over the lifted
/// function, and keep the boxed slot that realization hands them.
fn suspend_lambda_classes(ir: &IrFile, suspend_fids: &HashSet<u32>) -> HashSet<u32> {
    suspend_fids
        .iter()
        .copied()
        .filter(|fid| {
            ir.lambda_own_params_from.contains_key(fid)
                && !ir.lambda_sam_signature.contains_key(fid)
                && crate::lambda_classes::site(ir, *fid).is_some()
        })
        .collect()
}

/// Where a lifted lambda's own parameters begin when they arrive through a generic `FunctionN` or
/// SAM slot, which carries a value class boxed. A [`carrier_implementations`] function has no such
/// slot. For a `SuspendLambda` class, kotlinc's typed `invoke-<hash>` takes each value class as its
/// carrier, the erased `FunctionN.invoke` bridge unboxing the box it receives, so its
/// implementation takes the carrier like any other function.
pub(super) fn boxed_lambda_own_params_from(
    own_params_from: &HashMap<u32, u32>,
    unboxed_implementations: &HashSet<u32>,
    fid: u32,
) -> Option<u32> {
    let own_from = own_params_from.get(&fid).copied()?;
    (!unboxed_implementations.contains(&fid)).then_some(own_from)
}

/// The adapters of the callable references the emitter only splices into an inline function. Such an
/// adapter is its own inline body, never an `invoke` implementation: like a lambda's retained
/// template it takes its parameters unboxed, and the splice unboxes the incoming box.
fn spliced_reference_adapters(ir: &IrFile) -> HashSet<u32> {
    let mut spliced = HashSet::default();
    let mut carried = HashSet::default();
    for (raw, expression) in ir.exprs.iter().enumerate() {
        let IrExpr::CallableReference(reference) = expression else {
            continue;
        };
        let inline_argument = ir
            .inline_callable_reference_arguments
            .contains(&(raw as ExprId));
        if inline_argument {
            spliced.insert(reference.adapter);
        } else {
            carried.insert(reference.adapter);
        }
    }
    spliced.retain(|adapter| !carried.contains(adapter));
    spliced
}

/// Whether a lifted lambda realizes the value class in one of its OWN slots BOXED.
///
/// A plain `FunctionN.invoke` slot is generic (`Object`), and a value class travelling through one is
/// boxed. A SAM conversion targets a DECLARED method instead, so the answer is whatever the interface
/// spells: a slot declared as the value class itself erases to the underlying (kotlinc's
/// `ResultHandler.onResult(Ljava/lang/Object;)` carries the *carrier*, not a `kotlin/Result` box),
/// while a slot declared as a type parameter is generic again and does box. `declared` is the SAM
/// method's declaration at that position; `None` means there is no SAM (or its arity doesn't line up
/// with the lambda's own parameters), which keeps the `FunctionN` reading.
pub(super) fn lambda_slot_is_boxed(declared: Option<&Ty>, value_class: TypeName) -> bool {
    declared.is_none_or(|t| t.non_null().obj_internal() != Some(value_class))
}

/// The SAM method's declared parameter types for a lifted lambda, aligned to the lambda's OWN
/// parameters (`own_from` is where those begin, after the captures). `None` unless the lambda was SAM
/// converted AND the two arities agree — an implicit receiver or context parameter in the lambda's
/// own slots has no counterpart in the interface declaration, and misaligned slots must not be read.
pub(super) fn lambda_sam_params(
    signatures: &HashMap<u32, (Vec<Ty>, Ty)>,
    fid: u32,
    own_from: u32,
    total_params: usize,
) -> Option<&[Ty]> {
    let (params, _) = signatures.get(&fid)?;
    (params.len() == total_params.saturating_sub(own_from as usize)).then_some(params.as_slice())
}

/// Collects pre-erasure per-function slot types for parameters and reachable local variables,
/// boxing lifted lambda own parameters that arrive through generic `FunctionN` or SAM slots and
/// keeping inline type-parameter variables boxed when required.
pub(super) fn collect_slot_types(
    ir: &IrFile,
    under: &super::Under,
    callable_under: &super::Under,
    carrier_lambdas: &HashSet<u32>,
) -> Vec<HashMap<u32, Ty>> {
    ir.functions
        .iter()
        .enumerate()
        .map(|(fid, f)| {
            let mut m: HashMap<u32, Ty> = HashMap::default();
            let base = u32::from(f.dispatch_receiver.is_some() && !f.is_static);
            let own_from = boxed_lambda_own_params_from(
                &ir.lambda_own_params_from,
                carrier_lambdas,
                fid as u32,
            );
            let sam_params = own_from.and_then(|s| {
                lambda_sam_params(&ir.lambda_sam_signature, fid as u32, s, f.params.len())
            });
            for (i, p) in f.params.iter().enumerate() {
                let boxed_own = own_from.is_some_and(|s| i as u32 >= s)
                    && !p.is_nullable()
                    && p.non_null().obj_internal().is_some_and(|fq| {
                        callable_under.contains_key(&fq)
                            && lambda_slot_is_boxed(
                                sam_params.and_then(|declared| {
                                    declared.get(i - own_from.unwrap_or(0) as usize)
                                }),
                                fq,
                            )
                    });
                let slot_ty = if boxed_own { Ty::nullable(*p) } else { *p };
                m.insert(base + i as u32, slot_ty);
            }
            if let Some(root) = f.body {
                let mut reach = HashSet::default();
                super::body_scopes::collect_reachable_scoped(&ir.exprs, root, &mut reach);
                for id in reach {
                    if let IrExpr::Variable {
                        index, ty, init, ..
                    } = &ir.exprs[id as usize]
                    {
                        // A captured local's slot holds its cell, never a value of its type.
                        if init.is_some_and(|init| ir.shared_cell_element(init).is_some()) {
                            continue;
                        }
                        let slot_ty = super::inline_body_slots::erased_type_parameter_slot_ty(
                            ir, id, *ty, under,
                        );
                        m.insert(*index, slot_ty);
                    }
                }
            }
            m
        })
        .collect()
}
