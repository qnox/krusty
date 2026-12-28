//! Backend-boundary realization of calls that leave arguments to their defaults, for targets that
//! have no default-argument calling convention of their own.
//!
//! `fun greet(name: String, greeting: String = "hi")` called as `greet("k")` is the same function
//! with the missing argument computed by the callee: a default may read an earlier parameter
//! (`fun f(a: Int, b: Int = a + 1)`), so it runs in the declaration's frame. Each declaration with
//! defaults gets one entry, an ordinary function of its file taking `[receiver?] + parameters`
//! and one `Int` mask word per 32 parameters ([`entries`]); each call that omits arguments calls it
//! with placeholders and constant masks ([`call_sites`]). A top-level entry is published to the
//! other files of the module under the identity of the declaration that provides its defaults.
//!
//! A constructor's entry is one more constructor of its class, taking the same frame and masks
//! after the class's compiler-supplied prefix and delegating `this(…)` to the constructor
//! ([`constructor_entries`]); constructions, delegations and enum constants that omit arguments
//! select it by its exact place among the class's constructors ([`constructor_calls`]).
//!
//! Common lowering has already selected every callee and mapped every argument; this pass only
//! changes how an omission is carried. A target runs it after its other common realizations, and
//! realizes the [`crate::ir::IrExpr::AbsentArgument`] placeholders and the
//! [`crate::ir::Callee::ModuleDefaultEntry`] identities it leaves. The JVM keeps kotlinc's `$default`
//! methods and does not run it.

mod call_sites;
mod constructor_calls;
mod constructor_entries;
mod entries;
mod masks;
#[cfg(test)]
mod tests;

pub use entries::{published_entry, published_identities, publishes_entry};
pub use masks::{entry_frame, mask_words, omission_masks};

use super::CheckedBackendCallables;
use crate::fx_hash::HashSet;
use crate::ir::{FunId, IrFile};

/// Build the default-argument entries of `ir`'s declarations and rewrite every emitted call that
/// leaves arguments out to call one. `callables` are the facts frozen for `ir` before this
/// lowering; each expression an entry copies from a default gets the facts of its original.
/// `exported` says which declarations a later module calls by their dependency export; each of
/// those publishes its entry too. `constructible` says which checked constructors another file
/// may build an instance through; each of those with defaults publishes its entry.
/// `exported_constructors` are the constructors a later module builds through their KLIB export;
/// each of those with defaults publishes its entry too.
pub fn realize(
    ir: &mut IrFile,
    callables: &mut CheckedBackendCallables,
    exported: impl Fn(FunId) -> bool,
    constructible: impl Fn(crate::fir::DeclarationId) -> bool,
    exported_constructors: &[super::ExportedConstructor],
) {
    let mut entries = entries::Entries::default();
    entries.publish(ir, exported);
    entries.publish_constructors(ir, constructible);
    entries.publish_exported_constructors(ir, exported_constructors);
    constructor_calls::rewrite_delegations(ir, &mut entries);
    entries.take_new_bodies();
    // Every emitted body, the entries' own included: a default may itself call with omissions.
    let mut pending = crate::ir::emitted_body_roots(ir);
    let mut seen = HashSet::default();
    while let Some(root) = pending.pop() {
        for expression in crate::ir::value_namespace_expressions(ir, root) {
            if seen.insert(expression) {
                call_sites::rewrite(ir, &mut entries, expression);
                constructor_calls::rewrite(ir, &mut entries, expression);
            }
        }
        pending.extend(entries.take_new_bodies());
    }
    callables.extend_to_clones(entries.clones());
}
