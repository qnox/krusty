//! The member property a classifier inherits when it does not declare the property itself.
//!
//! Several supertypes that do not override one another can each declare it. kotlinc's fake
//! override takes the narrowest of their types, and is a `var` when one of those is.

use super::{resolution_subtype, SelectedMemberProperty, Ty};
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

    /// The declaration the fake override stands for: one with the narrowest type, and of those
    /// a `var`. Types that do not narrow one another are an inheritance conflict, which the
    /// declaration check reports; hierarchy order stands then.
    pub(super) fn into_selected(mut self) -> Option<SelectedMemberProperty> {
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
        let selected = narrowest
            .iter()
            .copied()
            .find(|&index| {
                let property = self.declarations[index].1.property.as_ref();
                property.is_some_and(|property| property.setter.is_some())
            })
            .or_else(|| narrowest.first().copied())
            .unwrap_or(0);
        Some(self.declarations.swap_remove(selected).1)
    }
}
