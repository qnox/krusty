//! The lexical values and delegates a nested body can read from its enclosing bodies.
//!
//! Every visible binding of a name is kept, nearest first, with how many bodies out it lives, so
//! plain locals and delegated locals shadow each other in true lexical order. A nearer binding
//! shadows a farther one for an ordinary read, while a selection the checker made by shadow depth
//! (a context value, or a capture of a shadowed binding) still reaches the farther one at its
//! recorded coordinate.

use crate::fx_hash::HashMap;

use super::super::{ClassCaptureBinding, LocalBinding, LocalDelegateBinding};

/// Nearest visible lexical storage binding resolved in true enclosing-scope order.
#[derive(Clone)]
pub(super) enum LexicalBinding {
    Local(LocalBinding),
    LocalDelegate(Box<LocalDelegateBinding>),
    OuterValue {
        enclosing_depth: u32,
        binding: LocalBinding,
    },
    OuterDelegate {
        enclosing_depth: u32,
        binding: Box<LocalDelegateBinding>,
    },
    ClassValue(ClassCaptureBinding),
    ClassDelegate(Box<LocalDelegateBinding>),
}

impl super::BodyFirChecker<'_> {
    /// Record that the read `expression` captures an enclosing body's value.
    pub(super) fn capture_outer_read(
        &mut self,
        expression: crate::ast::ExprId,
        enclosing_depth: u32,
        binding: LocalBinding,
        name: &str,
    ) -> Result<(), super::BodyCheckFailure> {
        let origin = self.expression_origin(expression)?;
        let use_site = self.file.expr_span(expression);
        self.record_outer_capture(origin, enclosing_depth, binding, false, use_site, name);
        Ok(())
    }

    /// Record that the assignment `statement` captures an enclosing body's value, shared as a cell.
    pub(super) fn capture_outer_write(
        &mut self,
        statement: crate::ast::StmtId,
        origin: crate::fir::OriginId,
        enclosing_depth: u32,
        binding: LocalBinding,
        name: &str,
    ) {
        let use_site = self.file.stmt_spans.get(statement.0 as usize).copied();
        self.record_outer_capture(origin, enclosing_depth, binding, true, use_site, name);
    }

    fn record_outer_capture(
        &mut self,
        origin: crate::fir::OriginId,
        enclosing_depth: u32,
        binding: LocalBinding,
        shared_cell: bool,
        use_site: Option<crate::diag::Span>,
        name: &str,
    ) {
        if let Some(span) = use_site {
            self.body.add_capture_use(span, name);
        }
        self.body.add_capture(crate::fir::FirCapture {
            origin,
            enclosing_depth,
            source: crate::fir::FirCaptureSource::Value(binding.value),
            ty: binding.ty,
            shared_cell,
        });
    }

    /// Resolve `name` across local blocks (values and delegates), enclosing callable bodies, and
    /// enclosing local-class captures in lexical shadowing order.
    pub(super) fn lexical_binding(&self, name: &str) -> Option<LexicalBinding> {
        debug_assert_eq!(self.scopes.len(), self.delegate_scopes.len());
        for (values, delegates) in self.scopes.iter().zip(self.delegate_scopes.iter()).rev() {
            if let Some(delegate) = delegates.get(name) {
                return Some(LexicalBinding::LocalDelegate(Box::new(delegate.clone())));
            }
            if let Some(binding) = values.get(name).copied() {
                return Some(LexicalBinding::Local(binding));
            }
        }
        if let Some((depth, entry)) = self.outer_values.get(name) {
            return Some(match entry {
                OuterBinding::Delegate(delegate) => LexicalBinding::OuterDelegate {
                    enclosing_depth: *depth,
                    binding: delegate.clone(),
                },
                OuterBinding::Value(binding) => LexicalBinding::OuterValue {
                    enclosing_depth: *depth,
                    binding: *binding,
                },
            });
        }
        if let Some(delegate) = self.class_delegates.get(name) {
            return Some(LexicalBinding::ClassDelegate(Box::new(delegate.clone())));
        }
        self.class_values
            .get(name)
            .copied()
            .map(LexicalBinding::ClassValue)
    }
}

#[derive(Clone)]
pub(super) enum OuterBinding {
    Value(LocalBinding),
    Delegate(Box<LocalDelegateBinding>),
}

impl OuterBinding {
    pub(super) fn storage_local(&self) -> Option<LocalBinding> {
        match self {
            OuterBinding::Value(binding) => Some(*binding),
            OuterBinding::Delegate(delegate) => delegate.storage.local(),
        }
    }
}

#[derive(Default)]
pub(super) struct OuterValues {
    by_name: HashMap<String, Vec<(u32, OuterBinding)>>,
}

impl OuterValues {
    /// The nearest enclosing binding of `name`, with its enclosing depth.
    pub(super) fn get(&self, name: &str) -> Option<&(u32, OuterBinding)> {
        self.by_name.get(name)?.first()
    }

    /// Every enclosing entry of `name`, nearest first, in unified plain-and-delegate lexical order.
    pub(super) fn shadowed_entries<'s>(
        &'s self,
        name: &str,
    ) -> impl Iterator<Item = &'s (u32, OuterBinding)> + 's {
        self.by_name.get(name).into_iter().flatten()
    }

    /// Every enclosing value binding of `name` (plain values and delegate storages), nearest first.
    pub(super) fn shadowed_values<'s>(
        &'s self,
        name: &str,
    ) -> impl Iterator<Item = (u32, LocalBinding)> + 's {
        self.shadowed_entries(name)
            .filter_map(|(depth, entry)| entry.storage_local().map(|binding| (*depth, binding)))
    }

    /// Every enclosing plain (non-delegated) binding of `name`, nearest first.
    pub(super) fn shadowed_plain_values<'s>(
        &'s self,
        name: &str,
    ) -> impl Iterator<Item = (u32, LocalBinding)> + 's {
        self.shadowed_entries(name)
            .filter_map(|(depth, entry)| match entry {
                OuterBinding::Value(binding) => Some((*depth, *binding)),
                OuterBinding::Delegate(_) => None,
            })
    }

    /// Every enclosing delegated binding of `name`, nearest first.
    pub(super) fn shadowed_delegates<'s>(
        &'s self,
        name: &str,
    ) -> impl Iterator<Item = (u32, LocalDelegateBinding)> + 's {
        self.shadowed_entries(name)
            .filter_map(|(depth, entry)| match entry {
                OuterBinding::Delegate(delegate) => Some((*depth, (**delegate).clone())),
                OuterBinding::Value(_) => None,
            })
    }

    /// Every storage binding of every name (plain values and delegate storages).
    pub(super) fn values(&self) -> impl Iterator<Item = (u32, LocalBinding)> + '_ {
        self.by_name
            .values()
            .flatten()
            .filter_map(|(depth, entry)| entry.storage_local().map(|binding| (*depth, binding)))
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &String> {
        self.by_name.keys()
    }

    /// The values and delegates a body nested in this one sees: these, one body farther out,
    /// behind the enclosing body's own `scopes` and `delegate_scopes` (outermost first).
    pub(super) fn nested(
        &self,
        scopes: &[HashMap<String, LocalBinding>],
        delegate_scopes: &[HashMap<String, LocalDelegateBinding>],
    ) -> Self {
        debug_assert_eq!(scopes.len(), delegate_scopes.len());
        let mut by_name = self
            .by_name
            .iter()
            .map(|(name, bindings)| {
                let bindings = bindings
                    .iter()
                    .map(|(depth, binding)| {
                        (
                            depth.checked_add(1).expect("too many nested bodies"),
                            binding.clone(),
                        )
                    })
                    .collect::<Vec<_>>();
                (name.clone(), bindings)
            })
            .collect::<HashMap<_, _>>();
        for (values, delegates) in scopes.iter().zip(delegate_scopes.iter()) {
            for (name, binding) in values {
                by_name
                    .entry(name.clone())
                    .or_default()
                    .insert(0, (0, OuterBinding::Value(*binding)));
            }
            for (name, delegate) in delegates {
                by_name
                    .entry(name.clone())
                    .or_default()
                    .insert(0, (0, OuterBinding::Delegate(Box::new(delegate.clone()))));
            }
        }
        Self { by_name }
    }
}
