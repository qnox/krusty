//! Parser-recorded spelling facts for unescaped underscore-only names (`_`, `__`, …).
//!
//! A declaration, type parameter or resolved expression reference written purely with underscores
//! and without back-ticks is reserved in Kotlin, whereas an unescaped `_` in a local, lambda,
//! setter, `catch`, `for` or destructuring position is an unused binding. The parser records these
//! spelling facts once; the frontend and resolver decide which occurrences violate Kotlin rules.

use super::ExprId;
use crate::diag::Span;
use crate::fx_hash::{HashMap, HashSet};

#[derive(Default, Clone)]
pub(crate) struct UnescapedUnderscoreNames {
    references: HashSet<u32>,
    declarations: HashSet<u32>,
    type_parameters: Vec<Span>,
}

impl UnescapedUnderscoreNames {
    /// Record `ExprId.0` of an expression name reference written with underscores only and no
    /// back-ticks.
    pub(crate) fn record_reference(&mut self, expression: ExprId) {
        self.references.insert(expression.0);
    }

    /// Whether `expression` was written with underscores only and no back-ticks.
    pub(crate) fn contains_reference(&self, expression: ExprId) -> bool {
        self.references.contains(&expression.0)
    }

    /// Record the starting byte offset of a declaration name written with underscores only and no
    /// back-ticks.
    pub(crate) fn record_declaration(&mut self, name_start: u32) {
        self.declarations.insert(name_start);
    }

    /// Whether a declaration name starting at `name_start` was written with underscores only and no
    /// back-ticks.
    pub(crate) fn contains_declaration(&self, name_start: u32) -> bool {
        self.declarations.contains(&name_start)
    }

    /// Record the source span of a type parameter written with underscores only and no back-ticks.
    pub(crate) fn record_type_parameter(&mut self, span: Span) {
        self.type_parameters.push(span);
    }

    /// Source spans of type parameters written with underscores only and no back-ticks.
    pub(crate) fn type_parameters(&self) -> &[Span] {
        &self.type_parameters
    }

    /// Remap retained expression ids after AST arena compaction and drop discarded entries.
    pub(crate) fn remap_references(&mut self, expressions: &HashMap<ExprId, ExprId>) {
        self.references = std::mem::take(&mut self.references)
            .into_iter()
            .filter_map(|expression| expressions.get(&ExprId(expression)).map(|new| new.0))
            .collect();
    }

    /// Clear all recorded spelling facts when body arenas are released.
    pub(crate) fn clear(&mut self) {
        self.references.clear();
        self.declarations.clear();
        self.type_parameters.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_remaps_and_clears_underscore_facts() {
        let mut names = UnescapedUnderscoreNames::default();
        names.record_reference(ExprId(3));
        names.record_reference(ExprId(7));
        names.record_declaration(42);
        names.record_type_parameter(Span { lo: 10, hi: 11 });

        assert!(names.contains_reference(ExprId(3)));
        assert!(names.contains_reference(ExprId(7)));
        assert!(names.contains_declaration(42));
        assert!(!names.contains_declaration(99));
        assert_eq!(names.type_parameters(), &[Span { lo: 10, hi: 11 }]);

        let mut remap = HashMap::default();
        remap.insert(ExprId(7), ExprId(1));
        names.remap_references(&remap);
        assert!(!names.contains_reference(ExprId(3)));
        assert!(names.contains_reference(ExprId(1)));
        assert!(!names.contains_reference(ExprId(7)));

        names.clear();
        assert!(!names.contains_reference(ExprId(1)));
        assert!(!names.contains_declaration(42));
        assert!(names.type_parameters().is_empty());
    }
}
