//! Function type kinds on dependency declarations.
//!
//! A provider's records keep each function type's annotations and are shared between compilations,
//! so the kinds one compilation's plugins register are applied to its own view of them.

use super::{
    Callables, ClassifierFacet, FunctionInfo, GenericSig, LibraryCallable, LibraryMember,
    LibraryType, PropertyInfo, ResolvedSymbols,
};
use crate::fx_hash::HashMap;
use crate::symbol_source::{ProviderMemos, SymbolNamespace};
use crate::types::FunctionTypeKinds;
use crate::types::{Ty, TypeName};
use crate::worker_cells::SharedCell;
use std::sync::{Arc, OnceLock};

/// Applying a compilation's kinds to the declarations a provider publishes.
trait ApplyKinds {
    fn apply_to_symbols(&self, symbols: &mut ResolvedSymbols);
    fn apply_to_classifier(&self, classifier: &mut LibraryType);
    fn apply_to_callables(&self, callables: &mut Callables);
    fn apply_to_function(&self, function: &mut FunctionInfo);
    fn apply_to_property(&self, property: &mut PropertyInfo);
    fn apply_to_callable(&self, callable: &mut LibraryCallable);
    fn apply_to_member(&self, member: &mut LibraryMember);
    fn apply_to_signature(&self, signature: Option<&mut GenericSig>);
    fn apply_option(&self, ty: &mut Option<Ty>);
    fn apply_all(&self, types: &mut [Ty]);
}

impl ApplyKinds for FunctionTypeKinds {
    /// Give every function type a namespace record declares its kind.
    fn apply_to_symbols(&self, symbols: &mut ResolvedSymbols) {
        if self.is_empty() {
            return;
        }
        if let Some(classifier) = &mut symbols.classifier {
            self.apply_to_classifier(Arc::make_mut(classifier));
        }
        self.apply_to_callables(&mut symbols.callables);
        self.apply_to_callables(&mut symbols.companion_extensions);
    }

    /// Give every function type a classifier declares its kind.
    fn apply_to_classifier(&self, classifier: &mut LibraryType) {
        if self.is_empty() {
            return;
        }
        self.apply_all(&mut classifier.supertype_templates);
        self.apply_all(&mut classifier.callable_signatures);
        self.apply_option(&mut classifier.callable_signature);
        for member in classifier
            .constructors
            .iter_mut()
            .chain(&mut classifier.hidden_constructors)
            .chain(&mut classifier.members)
            .chain(&mut classifier.companion)
        {
            self.apply_to_member(member);
        }
        for callables in classifier.declared_callables.values_mut() {
            self.apply_to_callables(callables);
        }
    }

    fn apply_to_callables(&self, callables: &mut Callables) {
        let (mut functions, mut properties) = std::mem::take(callables).into_parts();
        for function in &mut functions.overloads {
            self.apply_to_function(function);
        }
        for property in &mut properties.overloads {
            self.apply_to_property(property);
        }
        *callables = Callables::from_parts(functions, properties);
    }

    fn apply_to_function(&self, function: &mut FunctionInfo) {
        self.apply_option(&mut function.receiver);
        self.apply_option(&mut function.ret.class);
        self.apply_to_callable(&mut function.callable);
        self.apply_to_signature(function.generic_sig.as_mut());
    }

    fn apply_to_property(&self, property: &mut PropertyInfo) {
        self.apply_option(&mut property.receiver);
        property.ty = self.apply_within(property.ty);
        self.apply_to_callable(&mut property.getter);
        if let Some(setter) = &mut property.setter {
            self.apply_to_callable(setter);
        }
    }

    fn apply_to_callable(&self, callable: &mut LibraryCallable) {
        self.apply_all(&mut callable.params);
        callable.ret = self.apply_within(callable.ret);
        self.apply_option(&mut callable.vararg_elem);
        self.apply_option(&mut callable.source_receiver);
        if let Some(declared) = &mut callable.declared_params {
            self.apply_all(declared);
        }
    }

    fn apply_to_member(&self, member: &mut LibraryMember) {
        self.apply_all(&mut member.params);
        member.ret = self.apply_within(member.ret);
        self.apply_option(&mut member.declared_ret);
        self.apply_option(&mut member.equality_bound);
        self.apply_all(&mut member.overridden_results);
        if let Some(declared) = &mut member.declared_params {
            self.apply_all(declared);
        }
        self.apply_to_signature(member.generic_sig.as_mut());
    }

    fn apply_to_signature(&self, signature: Option<&mut GenericSig>) {
        let Some(signature) = signature else {
            return;
        };
        self.apply_option(&mut signature.receiver);
        self.apply_all(&mut signature.params);
        signature.ret = self.apply_within(signature.ret);
        for bounds in &mut signature.formal_bounds {
            self.apply_all(bounds);
        }
    }

    fn apply_option(&self, ty: &mut Option<Ty>) {
        if let Some(ty) = ty {
            *ty = self.apply_within(*ty);
        }
    }

    fn apply_all(&self, types: &mut [Ty]) {
        for ty in types {
            *ty = self.apply_within(*ty);
        }
    }
}

/// One provider's view of its records under the compilation's function type kinds. Without kinds
/// the records themselves are the view.
#[derive(Default)]
pub(crate) struct FunctionKindView {
    kinds: OnceLock<FunctionTypeKinds>,
    symbols: SharedCell<HashMap<(SymbolNamespace, String), Arc<ResolvedSymbols>>>,
    facets: SharedCell<HashMap<(SymbolNamespace, String), Arc<ClassifierFacet>>>,
    classifiers: SharedCell<HashMap<TypeName, Arc<LibraryType>>>,
    memos: ProviderMemos,
}

impl FunctionKindView {
    /// Take the compilation's kinds. They are decided once, before any declared type is read.
    pub(crate) fn set_kinds(&self, kinds: &FunctionTypeKinds) {
        if !kinds.is_empty() {
            let _ = self.kinds.set(kinds.clone());
        }
    }

    /// The memos for what this view publishes. They hold declarations as published, so a view with
    /// kinds cannot use the `shared` ones of a provider whose memos outlive its compilation.
    pub(crate) fn memos<'a>(&'a self, shared: &'a ProviderMemos) -> &'a ProviderMemos {
        if self.kinds.get().is_some() {
            &self.memos
        } else {
            shared
        }
    }

    pub(crate) fn symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
        record: impl FnOnce() -> Arc<ResolvedSymbols>,
    ) -> Arc<ResolvedSymbols> {
        let Some(kinds) = self.kinds.get() else {
            return record();
        };
        let key = (namespace, name.to_string());
        let seen = self.symbols.borrow_mut().get(&key).cloned();
        if let Some(seen) = seen {
            return seen;
        }
        let mut symbols = (*record()).clone();
        kinds.apply_to_symbols(&mut symbols);
        let symbols = Arc::new(symbols);
        self.symbols.borrow_mut().insert(key, symbols.clone());
        symbols
    }

    /// The classifier half of a namespace record.
    pub(crate) fn facet(
        &self,
        namespace: SymbolNamespace,
        name: &str,
        record: impl FnOnce() -> Arc<ClassifierFacet>,
    ) -> Arc<ClassifierFacet> {
        let Some(kinds) = self.kinds.get() else {
            return record();
        };
        let key = (namespace, name.to_string());
        let seen = self.facets.borrow_mut().get(&key).cloned();
        if let Some(seen) = seen {
            return seen;
        }
        let mut facet = (*record()).clone();
        if let Some(classifier) = &mut facet.classifier {
            kinds.apply_to_classifier(Arc::make_mut(classifier));
        }
        let facet = Arc::new(facet);
        self.facets.borrow_mut().insert(key, facet.clone());
        facet
    }

    pub(crate) fn classifier(
        &self,
        internal: TypeName,
        record: impl FnOnce() -> Option<Arc<LibraryType>>,
    ) -> Option<Arc<LibraryType>> {
        let Some(kinds) = self.kinds.get() else {
            return record();
        };
        let seen = self.classifiers.borrow_mut().get(&internal).cloned();
        if let Some(seen) = seen {
            return Some(seen);
        }
        let mut classifier = (*record()?).clone();
        kinds.apply_to_classifier(&mut classifier);
        let classifier = Arc::new(classifier);
        self.classifiers
            .borrow_mut()
            .insert(internal, classifier.clone());
        Some(classifier)
    }
}
