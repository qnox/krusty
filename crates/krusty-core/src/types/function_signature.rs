//! A function type's signature and the function types rebuilt from one.

use super::{intern_fnsig, FnAnnotationSite, FnSig, Ty, TyKind, TypeName};

impl Ty {
    /// This function type, of the function type `kind`: a plugin-registered one, or `None` for
    /// Kotlin's own. Any other type unchanged.
    ///
    /// A function type rebuilt from another's signature takes that signature's kind through here.
    pub fn with_function_kind(self, kind: Option<TypeName>) -> Ty {
        match self.kind() {
            TyKind::Fun(signature) => Ty::intern(TyKind::Fun(intern_fnsig(FnSig {
                kind,
                ..signature.clone()
            }))),
            _ => self,
        }
    }
}

impl FnSig {
    /// The function type with these components and this signature's shape and annotations.
    ///
    /// Annotations are positional, so they are kept only while the parameter count is unchanged;
    /// a reshaped signature has no defined position for them.
    pub fn with_components(&self, params: Vec<Ty>, ret: Ty) -> Ty {
        let annotations = if params.len() == self.params.len() {
            self.annotations.clone()
        } else {
            Vec::new()
        };
        Ty::intern(TyKind::Fun(intern_fnsig(FnSig {
            context_count: self.context_count.min(params.len()),
            params,
            ret,
            has_receiver: self.has_receiver,
            suspend: self.suspend,
            annotations,
            kind: self.kind,
        })))
    }

    /// The parameters a lambda arrow declares: no context receivers, no receiver.
    pub fn value_arity(&self) -> usize {
        self.params.len()
            - self.context_count.min(self.params.len())
            - usize::from(self.has_receiver)
    }

    /// The context receiver types, the receiver, and the value parameters.
    pub fn split(&self) -> (Vec<Ty>, Option<Ty>, Vec<Ty>) {
        let contexts = self.context_count.min(self.params.len());
        let value_start = if self.has_receiver {
            (contexts + 1).min(self.params.len())
        } else {
            contexts
        };
        (
            self.params[..contexts].to_vec(),
            self.has_receiver
                .then(|| self.params.get(contexts).copied())
                .flatten(),
            self.params[value_start..].to_vec(),
        )
    }

    /// The annotations applying to the parameter at `index`.
    pub fn parameter_annotations(&self, index: usize) -> impl Iterator<Item = TypeName> + '_ {
        self.annotations
            .iter()
            .filter(move |written| written.site == FnAnnotationSite::Parameter(index as u32))
            .map(|written| written.annotation)
    }

    /// The annotations written on the whole function type.
    pub fn type_annotations(&self) -> impl Iterator<Item = TypeName> + '_ {
        self.annotations
            .iter()
            .filter(|written| written.site == FnAnnotationSite::Type)
            .map(|written| written.annotation)
    }

    /// Whether this signature carries the NOT-DETERMINED marker in its return or parameters.
    pub fn mentions_pending(&self) -> bool {
        self.ret.mentions_pending()
            || self
                .params
                .iter()
                .any(|parameter| parameter.mentions_pending())
    }

    /// The type of an extension function value of this signature bound to its receiver: the same
    /// parameters without the receiver.
    pub fn bound_to_receiver(&self) -> Ty {
        let mut params = self.params.clone();
        params.remove(self.context_count);
        Ty::fun_with_shape(params, self.ret, self.context_count, false, self.suspend)
            .with_function_kind(self.kind)
    }
}
