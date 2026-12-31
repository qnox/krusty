//! The member property a classifier inherits when it does not declare the property itself.
//!
//! Several supertypes that do not override one another can each declare it. kotlinc's fake
//! override takes the narrowest of their types and is a `var` when one of those is, while a call
//! keeps the accessor of the declaration it overrides first: the superclass's, else the first
//! written supertype's.

use super::{direct_supertypes, resolution_subtype, SelectedMemberProperty, Ty};
use crate::symbol_source::SymbolSource;

pub(super) struct InheritedProperties<'a> {
    source: &'a dyn SymbolSource,
    /// Each declaration with the applied supertype that declares it, in hierarchy order.
    declarations: Vec<(Ty, SelectedMemberProperty)>,
}

impl<'a> InheritedProperties<'a> {
    pub(super) fn new(source: &'a dyn SymbolSource) -> Self {
        Self {
            source,
            declarations: Vec::new(),
        }
    }

    /// Whether a declaration already found overrides what `supertype` declares.
    pub(super) fn overrides(&self, supertype: Ty) -> bool {
        self.declarations
            .iter()
            .any(|&(declarer, _)| resolution_subtype(self.source, declarer, supertype))
    }

    pub(super) fn add(&mut self, declarer: Ty, property: SelectedMemberProperty) {
        self.declarations.push((declarer, property));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.declarations.is_empty()
    }

    /// The fake override of `receiver`: the accessor a call invokes, read at the narrowest type.
    /// Types that do not narrow one another are an inheritance conflict, which the declaration
    /// check reports; the called declaration's type stands then.
    pub(super) fn into_selected(mut self, receiver: Ty) -> Option<SelectedMemberProperty> {
        if self.declarations.len() < 2 {
            return self.declarations.pop().map(|(_, property)| property);
        }
        let candidates = (0..self.declarations.len()).collect::<Vec<_>>();
        let narrowest = crate::assignable::most_specific_results(&candidates, |one, other| {
            resolution_subtype(
                self.source,
                self.declarations[one].1.ty,
                self.declarations[other].1.ty,
            )
        });
        let mutable = narrowest.iter().copied().find(|&index| {
            let property = self.declarations[index].1.property.as_ref();
            property.is_some_and(|property| property.setter.is_some())
        });
        let typed = mutable.or_else(|| narrowest.first().copied());
        let ty = typed.map(|index| self.declarations[index].1.ty);
        let setter = mutable.and_then(|index| {
            let property = self.declarations[index].1.property.as_ref()?;
            Some((
                property.setter.clone()?,
                property.setter_visibility,
                property.setter_declaration.or(property.stable_declaration),
            ))
        });
        let called = self.called_declaration(receiver).unwrap_or(0);
        let mut selected = self.declarations.swap_remove(called).1;
        if let Some(ty) = ty.filter(|&ty| ty != selected.ty) {
            selected.ty = ty;
            selected.inherited_ty = Some(ty);
            if let Some(property) = selected.property.as_mut() {
                property.ty = ty;
                // The accessor keeps the called declaration's result; the read casts it.
                property
                    .getter
                    .declared_ret
                    .get_or_insert(property.getter.ret);
                property.getter.ret = ty;
            }
        }
        if let Some(property) = selected.property.as_mut() {
            if let Some((setter, visibility, declaration)) =
                setter.filter(|_| property.setter.is_none())
            {
                property.setter = Some(setter);
                property.setter_declaration = declaration;
                property.setter_visibility = visibility;
            }
        }
        Some(selected)
    }

    /// The declaration a depth-first walk of the written supertypes reaches first, the
    /// superclass before the interfaces.
    fn called_declaration(&self, receiver: Ty) -> Option<usize> {
        let mut pending = vec![receiver];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop() {
            let classifier = current.kotlin_class_internal();
            if !seen.insert(current) {
                continue;
            }
            let declared = self
                .declarations
                .iter()
                .position(|(declarer, _)| declarer.kotlin_class_internal() == classifier);
            if declared.is_some() {
                return declared;
            }
            let mut supertypes = direct_supertypes(self.source, current);
            supertypes.sort_by_key(|supertype| {
                supertype
                    .kotlin_class_internal()
                    .and_then(|owner| self.source.classifier_for_hierarchy(owner))
                    .is_some_and(|owner| owner.is_interface())
            });
            pending.extend(supertypes.into_iter().rev());
        }
        None
    }
}
