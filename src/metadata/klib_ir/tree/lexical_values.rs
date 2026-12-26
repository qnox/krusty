//! References in the lexical executable graph, including closure and local-class bodies.

use super::*;
use crate::fx_hash::HashSet;

/// The value symbols a lexical body mentions, the callees it reaches, and the value symbols it
/// assigns.
type LexicalAccesses<'a> = (
    Vec<&'a KlibIrSymbol>,
    Vec<&'a KlibIrSymbol>,
    Vec<&'a KlibIrSymbol>,
);

/// What a frame's statements say about the values their nested declarations use.
pub(crate) struct FrameValueUses<'a> {
    /// The values closures, local functions and local classes nested in the frame mention.
    pub(crate) nested: HashSet<&'a KlibIrSymbol>,
    /// The values the frame itself assigns.
    pub(crate) writes: HashSet<&'a KlibIrSymbol>,
    /// The values the nested declarations assign.
    pub(crate) nested_writes: HashSet<&'a KlibIrSymbol>,
    /// The assignments the frame itself evaluates, by the value they assign.
    pub(crate) stores: crate::fx_hash::HashMap<&'a KlibIrSymbol, Vec<KlibIrExprId>>,
}

impl KlibIrArena {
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
        pending: Vec<KlibIrExprId>,
        declarations: HashSet<KlibIrSymbol>,
        return_value: Option<(&KlibIrSymbol, &'a KlibIrSymbol)>,
    ) -> (Vec<&'a KlibIrSymbol>, Vec<&'a KlibIrSymbol>) {
        let (values, callees, _) = self.lexical_accesses_from(pending, declarations, return_value);
        (values, callees)
    }

    /// [`Self::lexical_reads_from`], with the value symbols the body assigns kept apart.
    fn lexical_accesses_from<'a>(
        &'a self,
        mut pending: Vec<KlibIrExprId>,
        mut declarations: HashSet<KlibIrSymbol>,
        return_value: Option<(&KlibIrSymbol, &'a KlibIrSymbol)>,
    ) -> LexicalAccesses<'a> {
        let mut callees = Vec::new();
        let mut writes = Vec::new();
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
                KlibIrExprKind::GetValue { symbol, .. } => values.push(symbol),
                KlibIrExprKind::SetValue { symbol, .. } => {
                    values.push(symbol);
                    writes.push(symbol);
                }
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
        (values, callees, writes)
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
    /// Value symbols mentioned by nested declarations, writes evaluated in this frame, and value
    /// symbols nested declarations assign.
    /// A serialized symbol names one declaration, independently of its source spelling.
    pub(crate) fn lexical_frame_value_uses<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
    ) -> FrameValueUses<'a> {
        let mut nested = HashSet::default();
        let mut nested_writes = HashSet::default();
        let mut writes = HashSet::default();
        let mut stores: crate::fx_hash::HashMap<&KlibIrSymbol, Vec<KlibIrExprId>> =
            crate::fx_hash::HashMap::default();
        let mut pending = Vec::new();
        self.push_frame_statements(statements, &mut nested, &mut nested_writes, &mut pending);
        while let Some(id) = pending.pop() {
            match &self.expr(id).kind {
                KlibIrExprKind::Block { statements, .. }
                | KlibIrExprKind::Composite { statements, .. }
                | KlibIrExprKind::ReturnableBlock { statements, .. }
                | KlibIrExprKind::InlinedFunctionBlock { statements, .. } => {
                    self.push_frame_statements(
                        statements,
                        &mut nested,
                        &mut nested_writes,
                        &mut pending,
                    );
                }
                KlibIrExprKind::FunctionExpression { function, .. }
                | KlibIrExprKind::RichFunctionReference {
                    invoke: function, ..
                } => {
                    self.extend_nested(self.function(*function), &mut nested, &mut nested_writes);
                    push_child_expressions(self, &self.expr(id).kind, &mut pending);
                }
                KlibIrExprKind::SetValue { symbol, value, .. } => {
                    writes.insert(symbol);
                    stores.entry(symbol).or_default().push(id);
                    pending.push(*value);
                }
                kind => push_child_expressions(self, kind, &mut pending),
            }
        }
        FrameValueUses {
            nested,
            writes,
            nested_writes,
            stores,
        }
    }

    /// Add the values `function` and the closures nested in it mention to `nested`, and the ones
    /// they assign to `nested_writes`.
    fn extend_nested<'a>(
        &'a self,
        function: &'a KlibIrFunction,
        nested: &mut HashSet<&'a KlibIrSymbol>,
        nested_writes: &mut HashSet<&'a KlibIrSymbol>,
    ) {
        let mut pending = Vec::new();
        let mut declarations = HashSet::default();
        self.push_lexical_body(function, &mut declarations, &mut pending);
        pending.reverse();
        let (values, _, writes) = self.lexical_accesses_from(pending, declarations, None);
        nested.extend(values);
        nested_writes.extend(writes);
    }

    /// Push the expressions `statements` evaluate in their own frame, and add the values their
    /// local functions and classes mention to `nested`.
    fn push_frame_statements<'a>(
        &'a self,
        statements: &'a [KlibIrStatement],
        nested: &mut HashSet<&'a KlibIrSymbol>,
        nested_writes: &mut HashSet<&'a KlibIrSymbol>,
        pending: &mut Vec<KlibIrExprId>,
    ) {
        for statement in statements {
            match statement {
                KlibIrStatement::Function(function) => {
                    self.extend_nested(self.function(*function), nested, nested_writes);
                }
                KlibIrStatement::Class(class) => {
                    let mut declarations = HashSet::default();
                    let mut bodies = Vec::new();
                    self.push_lexical_class(self.class(*class), &mut declarations, &mut bodies);
                    let (values, _, writes) =
                        self.lexical_accesses_from(bodies, declarations, None);
                    nested.extend(values);
                    nested_writes.extend(writes);
                }
                statement => {
                    push_statement_expressions(self, std::slice::from_ref(statement), pending)
                }
            }
        }
    }
}
