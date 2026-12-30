//! Parser-time lexical type-parameter inventory for hoisted anonymous classifiers.
//!
//! Anonymous classifiers become file-arena declarations, so their compact headers must explicitly
//! carry the type parameters visible where the expression was written. Static nested classifiers
//! and companion objects form boundaries: they do not inherit a containing class's parameters.

use crate::token::TokenKind;

#[derive(Default)]
pub(super) struct LexicalTypeParameters {
    names: Vec<String>,
    classifier_shadows: Vec<(String, usize)>,
}

impl LexicalTypeParameters {
    pub(super) fn push(
        &mut self,
        names: &[String],
        _bounds: &[(String, crate::ast::TypeRef)],
    ) -> usize {
        let old_len = self.names.len();
        self.names.extend(names.iter().cloned());
        old_len
    }

    pub(super) fn pop(&mut self, old_len: usize) {
        self.names.truncate(old_len);
    }

    pub(super) fn names(&self) -> Vec<String> {
        let mut seen = crate::fx_hash::HashSet::default();
        let mut visible = self
            .names
            .iter()
            .enumerate()
            .rev()
            .filter(|(index, name)| {
                seen.insert(name.as_str())
                    && !self
                        .classifier_shadows
                        .iter()
                        .rev()
                        .find(|(classifier, _)| classifier == *name)
                        .is_some_and(|(_, parameter_count)| *parameter_count > *index)
            })
            .map(|(_, name)| name.clone())
            .collect::<Vec<_>>();
        visible.reverse();
        visible
    }

    pub(super) fn shadow_count(&self) -> usize {
        self.classifier_shadows.len()
    }

    pub(super) fn truncate_shadows(&mut self, count: usize) {
        self.classifier_shadows.truncate(count);
    }

    pub(super) fn shadow_with_classifier(&mut self, classifier: String) {
        self.classifier_shadows.push((classifier, self.names.len()));
    }
}

/// What a nested classifier's parse does with the type parameters written around it.
pub(super) enum EnclosingTypeParameters {
    /// An `inner class` has the containing instance, so its body names these.
    Inherited(Vec<String>),
    /// Every other nested classifier is a static boundary: the scope is set aside.
    Cut(LexicalTypeParameters),
}

/// The parser's view of the inventory: classifier and callable bodies push their own parameters,
/// and static classifier boundaries cut the enclosing scope and restore it afterwards.
impl super::Parser<'_> {
    pub(super) fn push_lexical_type_params(
        &mut self,
        params: &[String],
        bounds: &[(String, crate::ast::TypeRef)],
    ) -> usize {
        self.lexical_type_parameters.push(params, bounds)
    }

    pub(super) fn pop_lexical_type_params(&mut self, old_len: usize) {
        self.lexical_type_parameters.pop(old_len);
    }

    pub(super) fn current_lexical_type_params(&self) -> Vec<String> {
        self.lexical_type_parameters.names()
    }

    /// Enter the nested classifier declaration that starts at the current token.
    pub(super) fn enter_nested_classifier(&mut self, is_inner: bool) -> EnclosingTypeParameters {
        let is_inner_class = is_inner
            && (self.at(TokenKind::KwClass)
                || (self.at(TokenKind::Ident)
                    && self.keyword_text("data")
                    && self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|token| token.kind == TokenKind::KwClass)));
        if is_inner_class {
            EnclosingTypeParameters::Inherited(self.current_lexical_type_params())
        } else {
            EnclosingTypeParameters::Cut(self.cut_lexical_type_parameter_scope())
        }
    }

    /// Restore the enclosing scope, returning the parameters an `inner class` captured from it.
    pub(super) fn leave_nested_classifier(
        &mut self,
        enclosing: EnclosingTypeParameters,
    ) -> Option<Vec<String>> {
        match enclosing {
            EnclosingTypeParameters::Inherited(captures) => Some(captures),
            EnclosingTypeParameters::Cut(scope) => {
                self.restore_lexical_type_parameter_scope(scope);
                None
            }
        }
    }

    pub(super) fn cut_lexical_type_parameter_scope(&mut self) -> LexicalTypeParameters {
        std::mem::take(&mut self.lexical_type_parameters)
    }

    pub(super) fn restore_lexical_type_parameter_scope(&mut self, scope: LexicalTypeParameters) {
        debug_assert!(self.lexical_type_parameters.names().is_empty());
        self.lexical_type_parameters = scope;
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::Decl;
    use crate::diag::DiagSink;
    use crate::lexer::lex;

    use super::super::parse;

    #[test]
    fn anonymous_classifier_capture_respects_static_classifier_boundaries() {
        let source = r#"
            open class Base<X>
            class Outer<T> {
                companion object {
                    val companionValue = object : Base<Any>() {}
                }
                class Nested<U> {
                    val nestedValue = object : Base<U>() {}
                }
                inner class Inner<V> {
                    val innerValue = object : Base<T>() {}
                }
            }
        "#;
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert_eq!(
            diagnostics.diags.len(),
            0,
            "{}",
            diagnostics.render("capture.kt", source)
        );

        let mut captures = file
            .anonymous_object_classes
            .values()
            .map(|&declaration| match file.decl(declaration) {
                Decl::Class(class) => {
                    assert!(class.type_params.is_empty());
                    (class.span.lo, class.lexical_type_parameter_captures.clone())
                }
                Decl::Fun(_) | Decl::Property(_) => panic!("anonymous declaration is not a class"),
            })
            .collect::<Vec<_>>();
        captures.sort_by_key(|(start, _)| *start);
        assert_eq!(
            captures
                .into_iter()
                .map(|(_, parameters)| parameters)
                .collect::<Vec<_>>(),
            [
                Vec::<String>::new(),
                vec!["U".to_string()],
                vec!["T".to_string(), "V".to_string()]
            ]
        );
    }

    #[test]
    fn extension_property_type_parameters_scope_over_accessor_bodies() {
        let source = r#"
            interface Shape<X>
            val <T : Any> T.shape
                get() = object : Shape<T> {}
        "#;
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert_eq!(
            diagnostics.diags.len(),
            0,
            "{}",
            diagnostics.render("property-capture.kt", source)
        );

        let declaration = *file
            .anonymous_object_classes
            .values()
            .next()
            .expect("anonymous accessor object");
        let Decl::Class(class) = file.decl(declaration) else {
            panic!("anonymous declaration must be a class")
        };
        assert!(class.type_params.is_empty());
        assert_eq!(class.lexical_type_parameter_captures, ["T"]);
        assert_eq!(class.supertypes.len(), 1);
        assert_eq!(class.supertypes[0].targs.len(), 1);
        assert_eq!(class.supertypes[0].targs[0].name, "T");
    }

    #[test]
    fn interface_type_parameters_scope_over_default_method_bodies() {
        let source = r#"
            interface Shape<X>
            interface Adapter<T> {
                fun shape(): Shape<T> = object : Shape<T> {}
                class Nested<U> {
                    val nested = object : Shape<U> {}
                }
            }
        "#;
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert_eq!(
            diagnostics.diags.len(),
            0,
            "{}",
            diagnostics.render("interface-capture.kt", source)
        );

        let mut captures = file
            .anonymous_object_classes
            .values()
            .map(|&declaration| match file.decl(declaration) {
                Decl::Class(class) => {
                    (class.span.lo, class.lexical_type_parameter_captures.clone())
                }
                Decl::Fun(_) | Decl::Property(_) => panic!("anonymous declaration is not a class"),
            })
            .collect::<Vec<_>>();
        captures.sort_by_key(|(start, _)| *start);
        assert_eq!(
            captures
                .into_iter()
                .map(|(_, parameters)| parameters)
                .collect::<Vec<_>>(),
            [vec!["T".to_string()], vec!["U".to_string()]]
        );
    }
}
