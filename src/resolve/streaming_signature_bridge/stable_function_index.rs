//! Reverse lookup from stable declarations to source callable signatures.

use crate::fx_hash::HashMap;
use std::cell::{Ref, RefCell};

use crate::fir::DeclarationId;
use crate::types::{Ty, TypeName};

use super::{ProductionSignatureSemantics, Signature, SymbolTable};

/// The receiver a member extension's signature carries: its generic receiver when the signature
/// is generic, else the declared receiver type.
pub(super) fn member_extension_receiver(function: &super::super::MemberExtFunSig) -> Ty {
    function
        .signature()
        .generic_sig
        .as_ref()
        .and_then(|generic| generic.receiver)
        .unwrap_or_else(|| function.receiver_ty())
}

/// Where in the symbol table a stable declaration's signature lives.
///
/// Positions rather than references let the index remain cached while the table is borrowed again
/// for the lookup itself.
#[derive(Clone)]
enum StableFunctionSite {
    Fun(String, usize),
    ExtFun(String, Ty, usize),
    Method(ClassifierSite, String, usize),
    MemberExt(ClassifierSite, String, usize),
}

/// A named class may expose two different signature inventories in a refined module.
#[derive(Clone, Copy)]
struct ClassifierSite {
    name: TypeName,
    declaration: Option<DeclarationId>,
}

impl ClassifierSite {
    fn signature(self, table: &SymbolTable) -> Option<&super::super::ClassSig> {
        match self.declaration {
            Some(declaration) => table.class_with_declaration(self.name, declaration),
            None => table.class_by_type_name(self.name),
        }
    }
}

#[derive(Default)]
pub(super) struct StableFunctionIndex {
    sites: RefCell<Option<HashMap<DeclarationId, StableFunctionSite>>>,
}

impl StableFunctionIndex {
    /// Build the reverse index once in the same order as the former linear scan.
    fn sites<'a>(
        &'a self,
        table: &SymbolTable,
    ) -> Ref<'a, HashMap<DeclarationId, StableFunctionSite>> {
        if self.sites.borrow().is_none() {
            let mut sites = HashMap::default();
            let mut record = |declaration, site| {
                sites.entry(declaration).or_insert(site);
            };
            for (name, signatures) in &table.funs {
                for (index, signature) in signatures.iter().enumerate() {
                    if let Some(declaration) = signature.stable_declaration {
                        record(declaration, StableFunctionSite::Fun(name.clone(), index));
                    }
                }
            }
            for (name, by_receiver) in &table.ext_funs {
                for (receiver, signatures) in by_receiver {
                    for (index, signature) in signatures.iter().enumerate() {
                        if let Some(declaration) = signature.stable_declaration {
                            record(
                                declaration,
                                StableFunctionSite::ExtFun(name.clone(), *receiver, index),
                            );
                        }
                    }
                }
            }
            for class in table.class_declarations() {
                let site = ClassifierSite {
                    name: class.internal,
                    declaration: class.stable_declaration,
                };
                for (name, signatures) in &class.methods {
                    for (index, signature) in signatures.iter().enumerate() {
                        if let Some(declaration) = signature.stable_declaration {
                            record(
                                declaration,
                                StableFunctionSite::Method(site, name.clone(), index),
                            );
                        }
                    }
                }
                for (name, functions) in &class.member_ext_funs {
                    for (index, function) in functions.iter().enumerate() {
                        if let Some(declaration) = function.signature().stable_declaration {
                            record(
                                declaration,
                                StableFunctionSite::MemberExt(site, name.clone(), index),
                            );
                        }
                    }
                }
            }
            *self.sites.borrow_mut() = Some(sites);
        }
        Ref::map(self.sites.borrow(), |sites| {
            sites.as_ref().expect("the index was just built")
        })
    }

    fn lookup<'a>(
        &self,
        table: &'a SymbolTable,
        declaration: DeclarationId,
    ) -> Option<(&'a Signature, Option<Ty>)> {
        let site = self.sites(table).get(&declaration).cloned()?;
        match site {
            StableFunctionSite::Fun(name, index) => {
                let signature = table.funs.get(&name)?.get(index)?;
                Some((signature, signature.source_receiver))
            }
            StableFunctionSite::ExtFun(name, receiver, index) => {
                let signature = table.ext_funs.get(&name)?.get(&receiver)?.get(index)?;
                Some((signature, signature.source_receiver))
            }
            StableFunctionSite::Method(class, name, index) => {
                let signature = class.signature(table)?.methods.get(&name)?.get(index)?;
                Some((signature, signature.source_receiver))
            }
            StableFunctionSite::MemberExt(class, name, index) => {
                let function = class
                    .signature(table)?
                    .member_ext_funs
                    .get(&name)?
                    .get(index)?;
                Some((
                    function.signature(),
                    Some(member_extension_receiver(function)),
                ))
            }
        }
    }
}

impl ProductionSignatureSemantics<'_> {
    pub(in crate::resolve) fn callable_signature(
        &self,
        declaration: DeclarationId,
    ) -> Option<&Signature> {
        // The index contains exactly the tables the former scan searched. Its insertion order keeps
        // the old first match, and an index miss is therefore conclusive.
        self.stable_functions
            .lookup(self.table, declaration)
            .map(|(signature, _)| signature)
    }
}
