use super::{Checker, ImplicitReceiver};
use crate::symbol_resolver::{ClassifierCompanionInstance, SymbolResolver};
use crate::types::{Ty, TypeName};

/// Singleton instance selected by semantic resolution. Its classifier is the complete
/// language-level identity; the target backend chooses how to materialize the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingletonValue {
    pub classifier: TypeName,
    /// Classifier whose value facet selected this companion, or `None` when the object itself was
    /// selected. This is resolver-owned provenance; diagnostics never recover it from a name or
    /// query the selected classifier's owner again.
    pub companion_owner: Option<TypeName>,
}

/// Complete singleton value denoted by a classifier identity. A class with a companion denotes
/// that nested singleton; an object denotes itself. This records the Kotlin value receiver;
/// target storage (including a JVM static field) is chosen only after common lowering.
pub(super) fn classifier_singleton_value(
    resolver: &SymbolResolver<'_>,
    internal: TypeName,
) -> Option<SingletonValue> {
    let classifier = resolver.classifier(internal)?;
    if classifier.is_object() {
        return Some(SingletonValue {
            classifier: internal,
            companion_owner: None,
        });
    }
    let (_, companion) = classifier.companion_object.clone()?;
    Some(SingletonValue {
        classifier: companion,
        companion_owner: Some(internal),
    })
}

impl Checker<'_> {
    /// The class receiver is the instance method's `this`, not the object's `INSTANCE` field.
    ///
    /// An extension member is still that method: the extension receiver is current, and the
    /// object's own dispatch receiver stays `aload_0`. A class nested in the object does not own
    /// that label, so its use of the object keeps `INSTANCE`. A non-inline lambda in a property
    /// initializer is lowered in `<clinit>`, where kotlinc reads `INSTANCE` instead of capturing
    /// the method `this`; a lambda in an instance method still captures that `this`.
    pub(super) fn object_method_dispatch_this(&self, receiver: &ImplicitReceiver) -> bool {
        if self.in_property_initializer && self.property_initializer_lambda() {
            return false;
        }
        receiver.class_receiver
            && self
                .this_labels
                .iter()
                .rev()
                .find(|(_, _, class_label, _)| *class_label)
                .is_some_and(|(_, ty, _, _)| *ty == receiver.ty)
    }

    fn property_initializer_lambda(&self) -> bool {
        self.this_labels.iter().any(|(_, _, _, role)| {
            matches!(role, Some(super::ReceiverDeclarationRole::Lambda { .. }))
        })
    }

    /// Check a property initializer. Its non-inline lambdas read an enclosing object as `INSTANCE`.
    pub(super) fn with_property_initializer<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        let previous = self.in_property_initializer;
        self.in_property_initializer = true;
        let result = body(self);
        self.in_property_initializer = previous;
        result
    }
}

/// Preserve the exact runtime identity of a singleton selected from the implicit receiver tower.
/// A receiver of class `C` remains a scoped `C` instance even when `C` has a companion value.
pub(super) fn implicit_singleton_value(
    resolver: &SymbolResolver<'_>,
    ty: Ty,
    current: bool,
    static_singleton_this: Option<&SingletonValue>,
    static_companion_this: Option<&ClassifierCompanionInstance>,
) -> Option<SingletonValue> {
    // The nearest receiver normally has a real `this` slot. Constructor headers and delegation
    // arguments instead install an enclosing object or target companion before the dispatch
    // instance exists. Return that retained identity directly so lowering never reads the
    // half-built instance or repeats classifier lookup.
    if current {
        return static_this_singleton(ty, static_singleton_this, static_companion_this);
    }
    let classifier = ty.non_null().obj_internal()?;
    classifier_singleton_value(resolver, classifier)
        .filter(|singleton| singleton.classifier == classifier)
}

/// The retained singleton denoted by a constructor-header `this` that has no runtime slot.
fn static_this_singleton(
    ty: Ty,
    static_singleton_this: Option<&SingletonValue>,
    static_companion_this: Option<&ClassifierCompanionInstance>,
) -> Option<SingletonValue> {
    if let Some(instance) =
        static_singleton_this.filter(|instance| ty == Ty::obj_name(instance.classifier))
    {
        return Some(instance.clone());
    }
    static_companion_this
        .filter(|instance| ty == Ty::obj_name(instance.companion))
        .map(|instance| SingletonValue {
            classifier: instance.companion,
            companion_owner: None,
        })
}
