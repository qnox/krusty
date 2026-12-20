//! Overload-conflict checks for same-scope local functions.
//!
//! Local functions share the uniform Kotlin overload-identity model
//! ([`TopLevelFunctionConflictKey`]) per lexical scope frame, without exempting
//! `@Deprecated(level = DeprecationLevel.HIDDEN)`.

use super::conflicting_overload_displays::ConflictDisplayBudget;
use super::signature_collection::TopLevelFunctionConflictKey;
use super::source_signature_display::source_function_display;
use super::*;

struct LocalOverloadEntry {
    key: TopLevelFunctionConflictKey,
    ret: Ty,
}

/// Recorded local-function overload identities and reported conflict sites for one `Checker`.
pub(super) struct LocalOverloadClashes {
    entries: HashMap<StmtId, LocalOverloadEntry>,
    reported: crate::fx_hash::HashSet<StmtId>,
    budget: ConflictDisplayBudget,
}

impl Default for LocalOverloadClashes {
    fn default() -> Self {
        Self {
            entries: HashMap::default(),
            reported: crate::fx_hash::HashSet::default(),
            budget: ConflictDisplayBudget::new(0),
        }
    }
}

impl Checker<'_> {
    /// Declare a local function in the CURRENT scope, appending to its overload set and
    /// reporting `CONFLICTING_OVERLOADS` when another local function in the same scope shares
    /// its Kotlin overload identity.
    pub(super) fn register_local_fun(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        stmt_id: StmtId,
        sig: Signature,
    ) {
        let mut entries = scope
            .own_binding(name, Ns::Function)
            .map(|binding| binding.funs().to_vec())
            .unwrap_or_default();
        self.record_and_report_local_overload_clash(name, stmt_id, &sig, &entries);
        entries.push(LexicalCallable {
            origin: LexicalCallableOrigin::Local(stmt_id),
            signature: sig,
        });
        scope.rebind(name, Ns::Function, ScopeBinding::Funs(entries));
    }

    fn record_and_report_local_overload_clash(
        &mut self,
        name: &str,
        stmt_id: StmtId,
        sig: &Signature,
        existing_entries: &[LexicalCallable],
    ) {
        let Stmt::LocalFun(declaration) = self.file.stmt(stmt_id) else {
            return;
        };
        let Some(key) = TopLevelFunctionConflictKey::from_signature(
            sig,
            name.to_string(),
            declaration.type_params.len(),
        ) else {
            return;
        };
        let semantic_ret = sig.generic_sig.as_ref().map_or(sig.ret, |g| g.ret);
        self.local_overload_clashes.entries.insert(
            stmt_id,
            LocalOverloadEntry {
                key: key.clone(),
                ret: semantic_ret,
            },
        );
        let mut group: Vec<(StmtId, &FunDecl, Ty)> = existing_entries
            .iter()
            .filter_map(|entry| match entry.origin {
                LexicalCallableOrigin::Local(sibling_id) if sibling_id != stmt_id => {
                    let recorded = self.local_overload_clashes.entries.get(&sibling_id)?;
                    if recorded.key != key {
                        return None;
                    }
                    let Stmt::LocalFun(sibling_decl) = self.file.stmt(sibling_id) else {
                        return None;
                    };
                    Some((sibling_id, sibling_decl, recorded.ret))
                }
                _ => None,
            })
            .collect();
        if group.is_empty() {
            return;
        }
        group.push((stmt_id, declaration, semantic_ret));
        let rendered: Vec<(StmtId, Span, String)> = group
            .into_iter()
            .map(|(id, decl, ret)| {
                (
                    id,
                    decl.signature_span,
                    source_function_display(self.file, decl, ret),
                )
            })
            .collect();
        for (index, &(target_id, span, _)) in rendered.iter().enumerate() {
            if !self.local_overload_clashes.reported.insert(target_id) {
                continue;
            }
            let others = rendered
                .iter()
                .enumerate()
                .filter(|(other_index, _)| *other_index != index)
                .map(|(_, (_, _, display))| display.as_str());
            let mut taken = self.local_overload_clashes.budget.take(others);
            taken.sort_unstable();
            self.diags.report_error(
                span,
                crate::diagnostic_wording::conflicting_overloads(taken),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::{names, DiagnosticName};

    fn analyze_local_diagnostics(src: &str) -> Vec<(Option<DiagnosticName>, String, String)> {
        let mut diagnostics = DiagSink::new();
        let _ = crate::frontend::analyze_source_standalone(src, &mut diagnostics);
        diagnostics
            .diags
            .into_iter()
            .map(|d| {
                let slice = src
                    .get(d.span.lo as usize..d.span.hi as usize)
                    .unwrap_or("")
                    .to_string();
                (d.name, d.msg, slice)
            })
            .collect()
    }

    #[test]
    fn duplicate_same_scope_local_functions_report_conflicting_overloads() {
        let src = r#"
fun outer() {
    fun dup() {}
    fun dup() {}
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun dup(): Unit".to_string(),
                    "fun dup()".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun dup(): Unit".to_string(),
                    "fun dup()".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn extension_receiver_duplicates_conflict_but_extension_vs_value_parameter_do_not() {
        let src = r#"
fun outer() {
    fun Any.extOnly() {}
    fun Any.extOnly() {}

    fun Any.splitShape() {}
    fun splitShape(x: Any) = x
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun Any.extOnly(): Unit".to_string(),
                    "fun Any.extOnly()".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun Any.extOnly(): Unit".to_string(),
                    "fun Any.extOnly()".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn local_functions_differing_only_in_return_type_conflict() {
        let src = r#"
fun outer() {
    fun same(): Int = 0
    fun same(): String = ""
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun same(): String".to_string(),
                    "fun same(): Int".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun same(): Int".to_string(),
                    "fun same(): String".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn deprecated_hidden_does_not_exempt_local_overload_conflict() {
        let src = r#"
package kotlin

enum class DeprecationLevel {
    WARNING,
    ERROR,
    HIDDEN,
}

annotation class Deprecated(
    val message: String,
    val level: DeprecationLevel = DeprecationLevel.WARNING,
)

fun outer() {
    fun hiddenDup() {}
    @Deprecated("old", level = DeprecationLevel.HIDDEN)
    fun hiddenDup() {}
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun hiddenDup(): Unit".to_string(),
                    "fun hiddenDup()".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun hiddenDup(): Unit".to_string(),
                    "fun hiddenDup()".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn nested_inner_scope_local_function_shadows_without_conflict() {
        let src = r#"
fun outer() {
    fun shadowed(): Int = 1
    fun inner(): Int {
        fun shadowed(): Int = 2
        return shadowed()
    }
    inner()
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    }

    #[test]
    fn alpha_equivalent_generic_local_functions_conflict_while_arity_differs() {
        let src = r#"
fun outer() {
    fun <T> gen(x: T) {}
    fun <U> gen(x: U) {}
    fun diffArity() {}
    fun <T> diffArity() {}
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun <U> gen(x: U): Unit".to_string(),
                    "fun <T> gen(x: T)".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\nfun <T> gen(x: T): Unit".to_string(),
                    "fun <U> gen(x: U)".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn context_parameter_and_value_and_extension_overloads_do_not_conflict() {
        let src = r#"
class A
fun outer() {
    context(a: A) fun f(): Int = 1
    fun f(a: A): Int = 2
    fun A.f(): Int = 3
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(diags, Vec::new());
    }

    #[test]
    fn context_parameter_and_zero_arg_local_overloads_do_not_conflict() {
        let src = r#"
class A
fun outer() {
    context(a: A) fun f(): Int = 1
    fun f(): Int = 2
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(diags, Vec::new());
    }

    #[test]
    fn reordered_local_context_parameters_report_conflicting_overloads() {
        let src = r#"
class A
class B
fun outer() {
    context(a: A, b: B) fun f(): Int = 1
    context(b: B, a: A) fun f(): Int = 2
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\ncontext(b: B, a: A) fun f(): Int".to_string(),
                    "fun f(): Int".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\ncontext(a: A, b: B) fun f(): Int".to_string(),
                    "fun f(): Int".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn duplicate_type_local_context_parameters_report_conflicting_overloads() {
        let src = r#"
class A
fun outer() {
    context(a: A, a2: A) fun f(): Int = 1
    context(a: A) fun f(): Int = 2
}
"#;
        let diags = analyze_local_diagnostics(src);
        assert_eq!(
            diags,
            vec![
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\ncontext(a: A) fun f(): Int".to_string(),
                    "fun f(): Int".to_string(),
                ),
                (
                    Some(names::CONFLICTING_OVERLOADS),
                    "Conflicting overloads:\ncontext(a: A, a2: A) fun f(): Int".to_string(),
                    "fun f(): Int".to_string(),
                ),
            ]
        );
    }
}
