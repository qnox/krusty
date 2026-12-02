//! Value references in the lexical executable graph, including nested closure bodies.

use super::*;
use crate::fx_hash::HashSet;

impl KlibIrArena {
    /// Value symbols mentioned by a body and its reachable nested closure declarations, in
    /// traversal order. These are references, not a capture decision: the consumer joins them
    /// against its enclosing declaration's value environment by exact serialized identity.
    pub(crate) fn lexical_value_symbols<'a>(
        &'a self,
        function: &'a KlibIrFunction,
    ) -> Vec<&'a KlibIrSymbol> {
        let mut pending = Vec::new();
        let mut functions = HashSet::default();
        self.push_lexical_body(function, &mut functions, &mut pending);
        self.lexical_values_from(pending, functions)
    }

    /// The value symbols a field initializer mentions, as [`Self::lexical_value_symbols`] does
    /// for a body.
    pub(crate) fn lexical_value_symbols_of_expression(
        &self,
        initializer: KlibIrExprId,
    ) -> Vec<&KlibIrSymbol> {
        self.lexical_values_from(vec![initializer], HashSet::default())
    }

    fn lexical_values_from(
        &self,
        pending: Vec<KlibIrExprId>,
        functions: HashSet<KlibIrSymbol>,
    ) -> Vec<&KlibIrSymbol> {
        self.lexical_reads_from(pending, functions).0
    }

    /// The constructors a body calls, including those of the lambdas and nested bodies it holds.
    pub(crate) fn lexical_constructor_symbols<'a>(
        &'a self,
        function: &'a KlibIrFunction,
    ) -> Vec<&'a KlibIrSymbol> {
        let mut pending = Vec::new();
        let mut functions = HashSet::default();
        self.push_lexical_body(function, &mut functions, &mut pending);
        self.lexical_reads_from(pending, functions).1
    }

    /// The value symbols a body reads and the constructor symbols it calls.
    fn lexical_reads_from(
        &self,
        mut pending: Vec<KlibIrExprId>,
        mut functions: HashSet<KlibIrSymbol>,
    ) -> (Vec<&KlibIrSymbol>, Vec<&KlibIrSymbol>) {
        let mut constructors = Vec::new();
        let mut expressions = HashSet::default();
        let mut values = Vec::new();
        while let Some(id) = pending.pop() {
            if !expressions.insert(id) {
                continue;
            }
            let expression = self.expr(id);
            let start = pending.len();
            push_child_expressions(self, &expression.kind, &mut pending);
            pending[start..].reverse();
            match &expression.kind {
                KlibIrExprKind::GetValue { symbol, .. }
                | KlibIrExprKind::SetValue { symbol, .. } => values.push(symbol),
                KlibIrExprKind::ConstructorCall { access, .. } => constructors.push(&access.symbol),
                KlibIrExprKind::FunctionExpression { function, .. }
                | KlibIrExprKind::RichFunctionReference {
                    invoke: function, ..
                } => {
                    self.push_lexical_body(self.function(*function), &mut functions, &mut pending);
                }
                _ => {}
            }
        }
        (values, constructors)
    }

    fn push_lexical_body(
        &self,
        function: &KlibIrFunction,
        functions: &mut HashSet<KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        if !functions.insert(function.base.symbol.clone()) {
            return;
        }
        if let Some(KlibIrBody::Block(statements)) = &function.body {
            let start = pending.len();
            push_statement_expressions(self, statements, pending);
            pending[start..].reverse();
        }
    }
}
