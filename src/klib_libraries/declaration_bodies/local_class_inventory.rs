//! The inventory of an emitted body, grown with every local class and local object its seeds
//! reach.

use super::*;

impl KlibDeclarationBodies {
    /// The inventory of `seeds` with every local class they construct, or local object whose
    /// value they read, materialized with every member and its superclass delegation, in the
    /// arena that serializes that class.
    pub(super) fn inventory_with_local_classes<'a>(
        &'a self,
        module: &str,
        trees: &'a KlibIrModuleTrees,
        seeds: LocalClassSeeds<'a>,
        forms: crate::metadata::klib_ir::tree::EmittedCallForms,
    ) -> EmittedBodyInventory<'a> {
        let LocalClassSeeds {
            mut symbols,
            mut objects,
            mut sams,
            mut entries,
            mut supers,
        } = seeds;
        let mut classifiers = Vec::new();
        // Its object value is the unit's own, so it leaves the read objects.
        let mut classes = crate::fx_hash::HashSet::default();
        let mut read_objects = Vec::new();
        let mut inherited_defaults = Vec::new();
        let mut inherited_class_bodies = Vec::new();
        let mut superclass_delegations = Vec::new();
        let mut local_class_overridden = Vec::new();
        let (mut next_symbol, mut next_object) = (0, 0);
        loop {
            let local = if let Some(symbol) = symbols.get(next_symbol).copied() {
                next_symbol += 1;
                constructed_local_class(trees, symbol)
            } else if let Some(symbol) = objects.get(next_object).copied() {
                next_object += 1;
                let local = read_local_object(trees, symbol);
                if local.is_none() {
                    read_objects.push(symbol);
                }
                local
            } else {
                break;
            };
            let Some((class_arena, class)) = local else {
                continue;
            };
            if classes.insert(&class.base.symbol) {
                classifiers.extend(
                    public_supertypes(class_arena, class).filter_map(|signature| {
                        class_identity(&KlibIrSignature::Public(signature.clone()))
                    }),
                );
                // A class whose supertypes do not resolve declines where it is materialized.
                if let Ok(inherited) = self.inherited_implementations(module, class_arena, class) {
                    for (body, implemented) in inherited {
                        if self.is_interface_default(&body) {
                            inherited_defaults.push((body, implemented));
                        } else if self.is_class_member(&body) {
                            // A member a superclass declares is emitted with the class that
                            // inherits it, though no walked body calls it, as the interface
                            // declarations it implements dispatch to it.
                            inherited_class_bodies.push(body);
                        }
                    }
                }
                local_class_overridden.extend(
                    class
                        .members
                        .iter()
                        .filter_map(|member| match member {
                            KlibIrMember::Function(function) => {
                                Some(&class_arena.function(*function).overridden)
                            }
                            _ => None,
                        })
                        .flatten(),
                );
                let mut roots = class_arena.class_materialization_roots(class);
                let delegations = class_arena.class_superclass_delegations(class);
                delegations.iter().for_each(|delegation| {
                    if let Some((_, access)) = class_arena.delegation(*delegation) {
                        superclass_delegations.push(&access.symbol);
                    }
                });
                roots.extend(delegations);
                symbols.extend(class_arena.emitted_callable_symbols_from(roots.clone(), forms));
                objects.extend(class_arena.emitted_object_symbols_from(roots.clone(), forms));
                sams.extend(class_arena.emitted_sam_classifiers_from(roots.clone(), forms));
                entries.extend(class_arena.emitted_enum_entry_symbols_from(roots.clone(), forms));
                supers.extend(class_arena.emitted_super_call_symbols_from(roots, forms));
            }
        }
        EmittedBodyInventory {
            callables: symbols,
            objects: read_objects,
            enum_entries: entries,
            public_hierarchy_roots: classifiers,
            sam_declarations: sams,
            super_callables: supers,
            superclass_delegations,
            inherited_defaults,
            inherited_class_bodies,
            local_class_overridden,
        }
    }
}
