//! A source callable's `@OnlyInputTypes` type parameters as the call policy every provider exposes.

use super::*;

impl ModuleSymbols<'_> {
    /// The declaration's `@OnlyInputTypes` type parameters become the call policy a classpath
    /// callable carries from its metadata, so selection never asks where the callable came from.
    pub(super) fn with_declared_inference_policy(
        &self,
        mut function: FunctionInfo,
    ) -> FunctionInfo {
        function.call_sig.only_input_type_formals = self
            .syms
            .only_input_type_formals(function.stable_declaration)
            .to_vec();
        function
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::DiagSink;

    #[test]
    fn a_source_callable_exposes_the_type_parameters_it_wrote_only_input_types() {
        let mut diagnostics = DiagSink::new();
        let (_, symbols, _) = crate::frontend::analyze_source_standalone(
            r#"
            package kotlin.internal
            annotation class OnlyInputTypes

            fun <@OnlyInputTypes T, U> constrained(first: T, second: T, other: U) {}
            fun <T> plain(value: T) {}
            "#,
            &mut diagnostics,
        );
        let symbols = symbols.expect("production frontend must retain finalized symbols");
        let module = ModuleSymbols::new(&symbols);
        let policies = ["constrained", "plain"].map(|name| {
            let overloads = module.top_level_overloads(name);
            let [function] = overloads.as_slice() else {
                panic!("one overload of {name}");
            };
            let generic = function.generic_sig.as_ref().expect("generic callable");
            let constrained = function
                .call_sig
                .only_input_type_formals
                .iter()
                .map(|formal| {
                    generic
                        .formals
                        .iter()
                        .position(|declared| declared.as_str() == formal)
                        .expect("a policy formal is one of the callable's own formals")
                })
                .collect::<Vec<_>>();
            constrained
        });
        assert_eq!(policies, [vec![0], vec![]]);
    }
}
