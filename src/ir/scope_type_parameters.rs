//! The type parameters a lambda's body may name from the declarations it is written in.
//!
//! A lambda is a local declaration: its body sees every type parameter of the functions and
//! classes around it, as a local class does. A target that realizes the lambda as a class with
//! fields of its own (a suspend lambda's continuation frame) declares those parameters on that
//! class. The scopes are read from recorded provenance only: the class that owns a method, the
//! enclosure of the lambda node that declares a function, each enclosing function's generic
//! signature, and each enclosing class's signature and enclosure.

use super::{ExprId, FunId, IrEnclosure, IrExpr, IrFile, IrTypeParameter};
use crate::fx_hash::HashSet;

impl IrFile {
    /// The type parameters of the declarations `function` is written in, innermost first. Empty
    /// for a function declared at the top level of its file.
    pub fn lambda_scope_type_parameters(&self, function: FunId) -> Vec<IrTypeParameter> {
        let inline_bodies = self.lambda_inline_body_nodes();
        let mut parameters = Vec::new();
        let mut current = self.written_scope(function, &inline_bodies);
        // Each step leaves a function or a class for the scope that declares it, so a walk longer
        // than every function and class is a cycle in the recorded provenance.
        for _ in 0..=self.functions.len() + self.classes.len() {
            let Some(scope) = current else {
                break;
            };
            current = match scope {
                IrEnclosure::Function(function) | IrEnclosure::Lambda(function) => {
                    if let Some(signature) = self.signatures.get(&function) {
                        parameters.extend(signature.type_params.iter().cloned());
                    }
                    if let Some(lambda) = self.recorded_lambda_type_parameters(function) {
                        parameters.extend(lambda.iter().cloned());
                    }
                    self.written_scope(function, &inline_bodies)
                }
                IrEnclosure::Constructor { class, .. }
                | IrEnclosure::ClassInitializer(class)
                | IrEnclosure::Classifier(class) => {
                    let declaration = &self.classes[class as usize];
                    if let Some(signature) = self.class_signature_name(declaration.fq_name) {
                        parameters.extend(signature.type_params.iter().cloned());
                    }
                    declaration.enclosure
                }
                IrEnclosure::PropertyAccessor { .. } | IrEnclosure::File => None,
            };
        }
        parameters
    }

    /// The scope `function` is written in: the class whose method it is, or the scope of the one
    /// lambda node that declares it. Inline expansions that create the same implementation again
    /// copy that declaration; they are not where it is written.
    fn written_scope(
        &self,
        function: FunId,
        inline_bodies: &HashSet<ExprId>,
    ) -> Option<IrEnclosure> {
        if let Some(class) = self
            .classes
            .iter()
            .position(|class| class.methods.contains(&function))
        {
            return Some(IrEnclosure::Classifier(class as super::ClassId));
        }
        let mut nodes = self
            .exprs
            .iter()
            .enumerate()
            .filter_map(|(node, expression)| {
                matches!(expression, IrExpr::Lambda { impl_fn, .. } if *impl_fn == function)
                    .then_some(node as ExprId)
            })
            .filter(|node| !inline_bodies.contains(node) && !self.is_inline_copy(*node));
        let node = nodes.next()?;
        if nodes.next().is_some() {
            return None;
        }
        self.callable_reference_enclosures.get(&node).copied()
    }
}
