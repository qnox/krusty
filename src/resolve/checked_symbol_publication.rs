//! What a Pass-1 check found for the module's symbols: the types it settled for declarations
//! the signature graph left open, written into the symbol table once the check is over.
//!
//! A check that owns the symbol table publishes when it ends. A check that only reads it, so
//! that the checks of several sources can run side by side, leaves what it found on its
//! [`TypeInfo`]; the module publishes each source's in source order.

use super::*;

/// The facts of one checked source that are not part of its [`TypeInfo`].
pub(crate) struct CheckedSymbolPublication {
    pub(super) super_ctor_params: HashMap<TypeName, Vec<Ty>>,
    pub(super) inferred_fun_rets: HashMap<(u32, u32), Ty>,
    pub(super) inferred_ext_fun_rets: HashMap<(u32, u32, String), Ty>,
    pub(super) inferred_method_rets: HashMap<(TypeName, String, Vec<Ty>), Ty>,
    pub(super) inferred_member_ext_fun_rets: HashMap<(TypeName, String, Ty, Vec<Ty>), Ty>,
    pub(super) resolved_body_local_supertypes: HashMap<TypeName, Box<[Ty]>>,
}

/// The source a check ran on, for publishing what it found.
pub(crate) struct CheckedSource<'a> {
    pub(crate) file: &'a File,
    pub(crate) file_index: u32,
    pub(crate) active_declarations: Option<&'a crate::fir::ActiveSourceDeclarations>,
    pub(crate) resolved_index: Option<&'a crate::fir::ResolvedModuleIndex>,
}

impl CheckedSymbolPublication {
    pub(super) fn publish(
        self,
        source: &CheckedSource<'_>,
        info: &TypeInfo,
        syms: &mut SymbolTable,
    ) {
        let CheckedSource {
            file,
            file_index,
            active_declarations,
            resolved_index,
        } = *source;
        publish_checked_primary_constructor_types(
            file,
            file_index,
            syms,
            &info.resolved_declaration_types,
            active_declarations,
            resolved_index,
        );
        for (internal, params) in self.super_ctor_params {
            if let Some(cs) = syms.class_by_type_name_mut(internal) {
                cs.super_ctor_params = params;
            }
        }
        for ((file, decl), ret) in self.inferred_fun_rets {
            if let Some(sig) = syms.funs.values_mut().find_map(|sigs| {
                sigs.iter_mut()
                    .find(|s| s.source_file == Some(file) && s.source_decl == Some(DeclId(decl)))
            }) {
                sig.set_inferred_return(ret);
            }
        }
        for ((file, decl, name), ret) in self.inferred_ext_fun_rets {
            if let Some(sig) = syms.ext_funs.get_mut(&name).and_then(|families| {
                families.values_mut().find_map(|overloads| {
                    overloads.iter_mut().find(|signature| {
                        signature.source_file == Some(file)
                            && signature.source_decl == Some(DeclId(decl))
                    })
                })
            }) {
                sig.set_inferred_return(ret);
            }
        }
        for (&declaration, &ret) in &info.checked_declaration_results {
            if let Some(signature) = syms.funs.values_mut().find_map(|overloads| {
                overloads
                    .iter_mut()
                    .find(|signature| signature.stable_declaration == Some(declaration))
            }) {
                signature.set_inferred_return(ret);
                continue;
            }
            if let Some(signature) = syms
                .ext_funs
                .values_mut()
                .flat_map(HashMap::values_mut)
                .find_map(|overloads| {
                    overloads
                        .iter_mut()
                        .find(|signature| signature.stable_declaration == Some(declaration))
                })
            {
                signature.set_inferred_return(ret);
                continue;
            }
            if let Some(signature) = syms
                .classes
                .values_mut()
                .flat_map(|class| class.methods.values_mut())
                .flat_map(|overloads| overloads.iter_mut())
                .find(|signature| signature.stable_declaration == Some(declaration))
            {
                signature.set_inferred_return(ret);
                continue;
            }
            if let Some(signature) = syms
                .classes
                .values_mut()
                .flat_map(|class| class.member_ext_funs.values_mut())
                .flat_map(|overloads| overloads.iter_mut())
                .find(|signature| signature.signature.stable_declaration == Some(declaration))
            {
                signature.signature.set_inferred_return(ret);
            }
        }
        for ((internal, name, params), ret) in self.inferred_method_rets {
            if let Some(sig) = syms
                .class_by_type_name_mut(internal)
                .and_then(|c| c.methods.get_mut(&name))
                .and_then(|ov| ov.iter_mut().find(|s| s.params == params))
            {
                sig.set_inferred_return(ret);
            }
        }
        for ((internal, name, receiver, params), ret) in self.inferred_member_ext_fun_rets {
            if let Some(signature) = syms
                .class_by_type_name_mut(internal)
                .and_then(|class| class.member_ext_funs.get_mut(&name))
                .and_then(|overloads| {
                    overloads.iter_mut().find(|signature| {
                        signature.receiver_ty == receiver && signature.signature.params == params
                    })
                })
            {
                signature.signature.set_inferred_return(ret);
            }
        }
        for (internal, supertypes) in self.resolved_body_local_supertypes {
            if let Some(class) = syms.class_by_type_name_mut(internal) {
                let mut interfaces_seen = 0;
                for supertype in supertypes.iter().copied() {
                    let Some(super_internal) = supertype.kotlin_class_internal() else {
                        continue;
                    };
                    if let Some(ordinal) = class
                        .interfaces
                        .iter()
                        .position(|interface| interface == super_internal)
                    {
                        interfaces_seen += 1;
                        if class.interface_type_args.len() <= ordinal {
                            class.interface_type_args.resize(ordinal + 1, Vec::new());
                        }
                        class.interface_type_args[ordinal] = supertype.type_args().to_vec();
                    } else {
                        class.super_internal = Some(super_internal);
                        class.interfaces_before_superclass = interfaces_seen;
                        class.super_type_args = supertype.type_args().to_vec();
                    }
                }
            }
        }
        let checked_interface_arguments = info
            .checked_local_supertypes
            .iter()
            .filter_map(|(&declaration, supertypes)| {
                let class = syms.class_by_stable_declaration(declaration)?;
                let arguments = class
                    .interfaces
                    .iter()
                    .enumerate()
                    .map(|(ordinal, interface)| {
                        supertypes
                            .iter()
                            .find(|supertype| supertype.kotlin_class_internal() == Some(interface))
                            .map(|supertype| supertype.type_args().to_vec())
                            .unwrap_or_else(|| {
                                class
                                    .interface_type_args
                                    .get(ordinal)
                                    .cloned()
                                    .unwrap_or_default()
                            })
                    })
                    .collect::<Vec<_>>();
                Some((class.internal, arguments))
            })
            .collect::<Vec<_>>();
        for (internal, arguments) in checked_interface_arguments {
            if let Some(class) = syms.class_by_type_name_mut(internal) {
                class.interface_type_args = arguments;
            }
        }
    }
}

impl TypeInfo {
    /// Publish what a read-only check of `source` left unpublished, and end the module mutation
    /// as a check that owns the symbol table does. A check that already published leaves nothing.
    pub(crate) fn publish_checked_symbols(
        &mut self,
        source: &CheckedSource<'_>,
        syms: &mut SymbolTable,
    ) {
        if let Some(publication) = self.unpublished_symbols.take() {
            publication.publish(source, self, syms);
        }
        syms.finish_module_mutation();
    }
}
