//! References in the lexical executable graph, including closure and local-class bodies.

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
        self.lexical_references_in_body(function).0
    }

    /// The value symbols reachable from an initializer, and the callees it calls or constructs.
    pub(crate) fn lexical_references_in_expression(
        &self,
        initializer: KlibIrExprId,
    ) -> (Vec<&KlibIrSymbol>, Vec<&KlibIrSymbol>) {
        self.lexical_reads_from(vec![initializer], HashSet::default(), None)
    }

    /// The value symbols reachable through a function and its nested closures, and the callees
    /// they call or construct: a local function or class they reach captures in turn what its
    /// declaration captures.
    pub(crate) fn lexical_references_in_body<'a>(
        &'a self,
        function: &'a KlibIrFunction,
    ) -> (Vec<&'a KlibIrSymbol>, Vec<&'a KlibIrSymbol>) {
        self.lexical_references_with_return_value(function, None)
    }

    /// The lexical references after a checked lowering maps a return target to the implicit
    /// value it returns. A nested closure referring to that target reads the value in turn.
    pub(crate) fn lexical_references_with_return_value<'a>(
        &'a self,
        function: &'a KlibIrFunction,
        return_value: Option<(&KlibIrSymbol, &'a KlibIrSymbol)>,
    ) -> (Vec<&'a KlibIrSymbol>, Vec<&'a KlibIrSymbol>) {
        let mut pending = Vec::new();
        let mut declarations = HashSet::default();
        self.push_lexical_body(function, &mut declarations, &mut pending);
        pending.reverse();
        self.lexical_reads_from(pending, declarations, return_value)
    }

    /// The value symbols reachable through a block of statements (an `init` block) and its nested
    /// closures, and the callees they call or construct.
    pub(crate) fn lexical_references_in_statements<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
    ) -> (Vec<&'a KlibIrSymbol>, Vec<&'a KlibIrSymbol>) {
        let mut pending = Vec::new();
        let mut declarations = HashSet::default();
        self.push_lexical_statements(statements, &mut declarations, &mut pending);
        pending.reverse();
        self.lexical_reads_from(pending, declarations, None)
    }

    /// The value symbols a body reads and the function and constructor symbols it calls.
    fn lexical_reads_from<'a>(
        &'a self,
        mut pending: Vec<KlibIrExprId>,
        mut declarations: HashSet<KlibIrSymbol>,
        return_value: Option<(&KlibIrSymbol, &'a KlibIrSymbol)>,
    ) -> (Vec<&'a KlibIrSymbol>, Vec<&'a KlibIrSymbol>) {
        let mut callees = Vec::new();
        let mut expressions = HashSet::default();
        let mut values = Vec::new();
        while let Some(id) = pending.pop() {
            if !expressions.insert(id) {
                continue;
            }
            let expression = self.expr(id);
            let start = pending.len();
            match &expression.kind {
                KlibIrExprKind::Block { statements, .. }
                | KlibIrExprKind::Composite { statements, .. }
                | KlibIrExprKind::ReturnableBlock { statements, .. }
                | KlibIrExprKind::InlinedFunctionBlock { statements, .. } => {
                    self.push_lexical_statements(statements, &mut declarations, &mut pending);
                }
                kind => push_child_expressions(self, kind, &mut pending),
            }
            match &expression.kind {
                KlibIrExprKind::GetValue { symbol, .. }
                | KlibIrExprKind::SetValue { symbol, .. } => values.push(symbol),
                KlibIrExprKind::Return { target, .. } => {
                    if let Some((_, value)) =
                        return_value.filter(|(returned, _)| *returned == target)
                    {
                        values.push(value);
                    }
                }
                KlibIrExprKind::ConstructorCall { access, .. }
                | KlibIrExprKind::Call { access, .. } => callees.push(&access.symbol),
                KlibIrExprKind::FunctionExpression { function, .. }
                | KlibIrExprKind::RichFunctionReference {
                    invoke: function, ..
                } => {
                    let operands_end = pending.len();
                    self.push_lexical_body(
                        self.function(*function),
                        &mut declarations,
                        &mut pending,
                    );
                    let body_len = pending.len() - operands_end;
                    pending[start..].rotate_right(body_len);
                }
                _ => {}
            }
            pending[start..].reverse();
        }
        (values, callees)
    }

    fn push_lexical_body(
        &self,
        function: &KlibIrFunction,
        declarations: &mut HashSet<KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        if !declarations.insert(function.base.symbol.clone()) {
            return;
        }
        if let Some(KlibIrBody::Block(statements)) = &function.body {
            self.push_lexical_statements(statements, declarations, pending);
        }
    }

    fn push_lexical_statements(
        &self,
        statements: &[KlibIrStatement],
        declarations: &mut HashSet<KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        for statement in statements {
            match statement {
                KlibIrStatement::Class(class) => {
                    self.push_lexical_class(self.class(*class), declarations, pending);
                }
                // A nested local function reads its values from the frame declaring it, which
                // captures them in turn.
                KlibIrStatement::Function(function) => {
                    self.push_lexical_body(self.function(*function), declarations, pending);
                }
                statement => {
                    push_statement_expressions(self, std::slice::from_ref(statement), pending)
                }
            }
        }
    }

    fn push_lexical_class(
        &self,
        class: &KlibIrClass,
        declarations: &mut HashSet<KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        if !declarations.insert(class.base.symbol.clone()) {
            return;
        }
        for member in &class.members {
            match member {
                KlibIrMember::Function(function) => {
                    self.push_lexical_body(self.function(*function), declarations, pending);
                }
                KlibIrMember::Property(property) => {
                    pending.extend(
                        property
                            .backing_field
                            .as_ref()
                            .and_then(|field| field.initializer),
                    );
                    for accessor in property.getter.iter().chain(&property.setter) {
                        self.push_lexical_body(self.function(*accessor), declarations, pending);
                    }
                }
                KlibIrMember::Field(field) => pending.extend(field.initializer),
                KlibIrMember::Class(class) => {
                    self.push_lexical_class(self.class(*class), declarations, pending);
                }
                KlibIrMember::AnonymousInitializer { statements, .. } => {
                    self.push_lexical_statements(statements, declarations, pending);
                }
                KlibIrMember::EnumEntry(entry) => {
                    pending.extend(entry.initializer);
                    if let Some(class) = entry.class {
                        self.push_lexical_class(self.class(class), declarations, pending);
                    }
                }
                KlibIrMember::TypeAlias(_) => {}
            }
        }
    }
}

impl KlibIrArena {
    /// The value symbols `statements`, their nested closures, local functions and local classes
    /// assign. A `var` outside this set keeps the value it was declared with.
    pub(crate) fn assigned_value_symbols<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
    ) -> HashSet<&'a KlibIrSymbol> {
        let mut assigned = HashSet::default();
        let mut declarations = HashSet::default();
        let mut pending = Vec::new();
        let mut seen = HashSet::default();
        self.push_lexical_statements(statements, &mut declarations, &mut pending);
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            match &self.expr(id).kind {
                KlibIrExprKind::Block { statements, .. }
                | KlibIrExprKind::Composite { statements, .. }
                | KlibIrExprKind::ReturnableBlock { statements, .. }
                | KlibIrExprKind::InlinedFunctionBlock { statements, .. } => {
                    self.push_lexical_statements(statements, &mut declarations, &mut pending);
                }
                kind => {
                    if let KlibIrExprKind::SetValue { symbol, .. } = kind {
                        assigned.insert(symbol);
                    }
                    if let KlibIrExprKind::FunctionExpression { function, .. }
                    | KlibIrExprKind::RichFunctionReference {
                        invoke: function, ..
                    } = kind
                    {
                        self.push_lexical_body(
                            self.function(*function),
                            &mut declarations,
                            &mut pending,
                        );
                    }
                    push_child_expressions(self, kind, &mut pending);
                }
            }
        }
        assigned
    }
}

impl KlibIrArena {
    /// Value symbols mentioned by nested declarations, and writes evaluated in this frame.
    /// A serialized symbol names one declaration, independently of its source spelling.
    pub(crate) fn lexical_frame_value_uses<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
    ) -> (HashSet<&'a KlibIrSymbol>, HashSet<&'a KlibIrSymbol>) {
        let mut nested = HashSet::default();
        let mut writes = HashSet::default();
        let mut pending = Vec::new();
        self.push_frame_statements(statements, &mut nested, &mut pending);
        while let Some(id) = pending.pop() {
            match &self.expr(id).kind {
                KlibIrExprKind::Block { statements, .. }
                | KlibIrExprKind::Composite { statements, .. }
                | KlibIrExprKind::ReturnableBlock { statements, .. }
                | KlibIrExprKind::InlinedFunctionBlock { statements, .. } => {
                    self.push_frame_statements(statements, &mut nested, &mut pending);
                }
                KlibIrExprKind::FunctionExpression { function, .. }
                | KlibIrExprKind::RichFunctionReference {
                    invoke: function, ..
                } => {
                    nested.extend(self.lexical_value_symbols(self.function(*function)));
                    push_child_expressions(self, &self.expr(id).kind, &mut pending);
                }
                KlibIrExprKind::SetValue { symbol, value, .. } => {
                    writes.insert(symbol);
                    pending.push(*value);
                }
                kind => push_child_expressions(self, kind, &mut pending),
            }
        }
        (nested, writes)
    }

    /// Push the expressions `statements` evaluate in their own frame, and add the values their
    /// local functions and classes mention to `nested`.
    fn push_frame_statements<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
        nested: &mut HashSet<&'a KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        for statement in statements {
            match statement {
                KlibIrStatement::Function(function) => {
                    nested.extend(self.lexical_value_symbols(self.function(*function)));
                }
                KlibIrStatement::Class(class) => {
                    let mut declarations = HashSet::default();
                    let mut bodies = Vec::new();
                    self.push_lexical_class(self.class(*class), &mut declarations, &mut bodies);
                    nested.extend(self.lexical_reads_from(bodies, declarations, None).0);
                }
                statement => {
                    push_statement_expressions(self, std::slice::from_ref(statement), pending)
                }
            }
        }
    }
}
