//! Recognition of a call that reads a value class's underlying property.

use krusty::fir::ResolvedPropertyOverrideTarget;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{IrExpr, IrFile, IrVirtualTarget};
use krusty::jvm::names::property_getter_name;
use krusty::types::TypeName;

/// Function identities for value classes' stored sole-field getters. A user operator/member may
/// also be named `get...`, so we check both the getter spelling and an actual field read.
pub(super) fn sole_getter_fids(ir: &IrFile, getter: &[Option<String>]) -> HashSet<u32> {
    let mut fids = HashSet::default();
    for (class_index, class) in ir.classes.iter().enumerate() {
        if !class.is_value {
            continue;
        }
        for &fid in &class.methods {
            let function = &ir.functions[fid as usize];
            let reads_underlying_field = function.body.is_some_and(|body| {
                let mut reachable = HashSet::default();
                super::collect_reachable_scoped(&ir.exprs, body, &mut reachable);
                reachable
                    .into_iter()
                    .any(|expression| match &ir.exprs[expression as usize] {
                        IrExpr::GetField { class, index, .. } => {
                            *class as usize == class_index && *index == 0
                        }
                        IrExpr::PropertyRead { owner, name, .. } => {
                            *owner == ir.classes[class_index].fq_name
                                && ir.classes[class_index]
                                    .fields
                                    .first()
                                    .is_some_and(|field| field.name == *name)
                        }
                        _ => false,
                    })
            });
            if getter[class_index].as_ref().is_some_and(|name| {
                function.name == *name && function.params.is_empty() && reads_underlying_field
            }) {
                fids.insert(fid);
            }
        }
    }
    fids
}

/// The getters that read each value class's underlying property, which is the carrier itself
/// rather than a member of the boxed class: the plain getter spelling, or the property the
/// class's declaration or its provider normalized as the class's storage. A getter typed as
/// another value class is mangled with a hash, and an ordinary function or a context-parameter
/// getter mangles to the same prefix, so identity decides.
pub(super) struct UnderlyingGetters<'a> {
    plain: HashMap<TypeName, String>,
    storage: &'a HashSet<ResolvedPropertyOverrideTarget>,
}

impl<'a> UnderlyingGetters<'a> {
    pub(super) fn new(
        ir: &IrFile,
        external: &HashMap<TypeName, String>,
        storage: &'a HashSet<ResolvedPropertyOverrideTarget>,
    ) -> Self {
        let mut plain: HashMap<TypeName, String> = ir
            .classes
            .iter()
            .filter(|class| class.is_value)
            .filter_map(|class| {
                class
                    .fields
                    .first()
                    .map(|field| (class.fq_name, property_getter_name(&field.name)))
            })
            .collect();
        plain.extend(
            external
                .iter()
                .map(|(owner, property)| (*owner, property_getter_name(property))),
        );
        Self { plain, storage }
    }

    /// Whether the virtual call `owner.name` selected by `target` reads the underlying property.
    pub(super) fn reads(
        &self,
        owner: &TypeName,
        name: &str,
        target: Option<IrVirtualTarget>,
    ) -> bool {
        self.plain.get(owner).is_some_and(|getter| getter == name)
            || (self.plain.contains_key(owner)
                && matches!(
                    target,
                    Some(IrVirtualTarget::PropertyGetter(property))
                        if self.storage.contains(&property)
                ))
    }
}
