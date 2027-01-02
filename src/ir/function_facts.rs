//! The declaration facts every common-IR function carries (`docs/PHASE_FACTS.md`, rule 3).
//!
//! They live in one value per function, in a column parallel to [`IrFile::functions`], so a pass
//! that copies a function copies its whole set of facts instead of naming a table for each. A
//! column rather than a field of [`IrFunction`](super::IrFunction) keeps every site that builds a
//! function unchanged (`docs/PHASE_FACTS.md`, step 5). A function without a fact has none.

use super::{ExprId, FnParamInfo, FunId, IrFile};
use crate::contracts::ResolvedContract;
use crate::spelling::DeclaredSpellings;

/// One deprecated overload an inline function's `@IntroducedAt` parameters publish, with the body
/// kotlinc's inliner leaves in it: the function's own body expanded over the parameters the
/// overload keeps and the declared defaults of the ones it omits.
#[derive(Clone, Debug)]
pub struct IrVersionWrapper {
    /// The parameters the overload keeps, as indices into the function's physical parameters. Each
    /// is read as the value of its own index in `body`.
    pub kept: Vec<usize>,
    /// The expansion of the function over the overload's parameters, ending in the function's
    /// result.
    pub body: ExprId,
}

#[derive(Clone, Debug, Default)]
pub struct FunctionFacts {
    /// Source parameter names and, when present, default-value expressions.
    pub params: Option<FnParamInfo>,
    /// How SOURCE spelled a member's declared types — see [`crate::spelling`].
    ///
    /// Class `@Metadata` is built from the IR alone (no AST, no `FrontendSymbols`), so a declared
    /// type's `typealias` spelling reaches it the same way a parameter's declared `?` does, filled
    /// at lowering where the AST member is still in hand. Only members that actually spell an alias
    /// have one.
    pub declared_spellings: Option<DeclaredSpellings>,
    /// Exact source declaration name of a checked function realization. Common lowering publishes
    /// it while the stable declaration identity is live; a backend may then replace
    /// [`IrFunction::name`](super::IrFunction::name) with a physical spelling such as JVM
    /// `@JvmName` or a value-class mangle. Metadata, reflection, and receiver-name projection
    /// consume this semantic name and never recover it from the realized function spelling.
    pub source_name: Option<String>,
    /// The declared `@CheckReturnValue`-style status of the function's result.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
    /// Whether the function's debug representation retains receiver/parameter bindings even when
    /// the body deliberately has no executable source line. Generated declarations use this
    /// explicit source/debug contract instead of inventing a line merely to retain their binding
    /// names.
    pub debug_locals: bool,
    /// The SOURCE BYTE OFFSET of the declaration a class member realizes (a property's accessors
    /// carry the property's offset). kotlinc emits class members in DECLARATION order,
    /// interleaving property accessors among functions; lowering groups them by kind, so the JVM
    /// emitter re-sorts its emission (only) by this key. A method without one (a data-class
    /// synthetic, an appended lambda impl, an access bridge) keeps its position after the
    /// declared members. Resolution-facing indexes never see the sorted order.
    pub source_order: Option<u32>,
    /// The span of a member function's signature, starting at its `fun` keyword, which a plugin
    /// locates the declaration by. A package function's is on its [`IrPackageFunction`](super::IrPackageFunction).
    pub signature_span: Option<crate::diag::Span>,
    /// Each value parameter's whole source range of a member function, in declaration order.
    pub parameter_spans: Option<Box<[crate::diag::Span]>>,
    /// The position this `suspend` function's continuation class takes in the generated-class
    /// sequence its enclosing scope numbers, 1-based in declaration order.
    ///
    /// That sequence is shared with the anonymous objects those bodies declare, and the pass that
    /// names them is the only one that can say which positions it left free. This is that answer,
    /// carried as provenance; the JVM backend is where it becomes a class name. A suspend function
    /// without one has no source declaration behind it.
    pub continuation_ordinal: Option<u32>,
    /// The declared `contract { … }` of a member function, a Kotlin declaration fact the class's
    /// metadata records. A package function carries its own on [`IrPackageFunction`](super::IrPackageFunction).
    pub contract: Option<ResolvedContract>,
    /// The parameter positions of a specialized copy whose declared type was a type variable that
    /// the copy's type arguments now replace (`value: T` with `T := Int`). The replaced type stays
    /// the Kotlin one; a target whose signature spells a type variable's instantiation by its
    /// reference form reads this to know the position was generic.
    pub type_variable_parameters: Option<Vec<usize>>,
    /// The overloads of an inline function whose `@IntroducedAt` parameters version it, newest
    /// first, that expand its body. A copy of the function does not inherit them: they are
    /// published for the declaration once.
    pub version_wrappers: Vec<IrVersionWrapper>,
    /// Whether this lambda implementation's lambda is an argument the call's selected declaration
    /// inlines (a parameter that is not `noinline`), kept as an operand instead of converted to a
    /// function value. A lambda a call receives as a value keeps this unset.
    pub inlined_by_callee: bool,
    /// The scope this lambda implementation's literal is written in: what a declaration inside the
    /// lambda's body, which names the lambda's function or [`IrEnclosure::Lambda`], is nested in.
    /// Every lambda has one except a literal with no enclosing scope.
    pub written_in: Option<super::IrEnclosure>,
    /// Whether this static function stands for a member of a class the target realizes: it takes
    /// the member's dispatch receiver as its first parameter, so a call of the member reaches it
    /// with the receiver ahead of the arguments.
    pub forwards_receiver: bool,
    /// How the body uses each parameter, from `IrFile::compute_function_flows`. `None` reads as
    /// unknown: a consumer then assumes every parameter escapes and is written. A copy of the function
    /// does not inherit it: the copy's body may differ, so the pass runs again over it.
    pub flow: Option<super::FunctionFlow>,
}

impl FunctionFacts {
    /// Take over every fact `source` states, keeping this function's own for those it does not.
    /// A function copied from another carries the copy's declaration facts.
    pub(crate) fn inherit_from(&mut self, source: &FunctionFacts) {
        macro_rules! inherit {
            ($($field:ident),*) => {
                $(if let Some(value) = &source.$field {
                    self.$field = Some(value.clone());
                })*
            };
        }
        inherit!(
            params,
            declared_spellings,
            source_name,
            return_value_status,
            source_order,
            signature_span,
            parameter_spans,
            continuation_ordinal,
            contract,
            type_variable_parameters,
            written_in
        );
        self.debug_locals |= source.debug_locals;
        self.inlined_by_callee |= source.inlined_by_callee;
        self.forwards_receiver |= source.forwards_receiver;
    }
}

/// The facts of every function, by [`FunId`].
#[derive(Clone, Debug, Default)]
pub struct FunctionFactColumn {
    functions: Vec<FunctionFacts>,
    /// What a function without a recorded fact reads as.
    none: FunctionFacts,
}

impl FunctionFactColumn {
    pub fn get(&self, function: FunId) -> &FunctionFacts {
        self.functions.get(function as usize).unwrap_or(&self.none)
    }

    pub fn get_mut(&mut self, function: FunId) -> &mut FunctionFacts {
        let index = function as usize;
        if self.functions.len() <= index {
            self.functions
                .resize_with(index + 1, FunctionFacts::default);
        }
        &mut self.functions[index]
    }

    /// The default-value expressions registered for `function`'s parameters.
    pub fn param_defaults(&self, function: FunId) -> Option<&Vec<Option<ExprId>>> {
        self.get(function).params.as_ref()?.defaults.as_ref()
    }

    /// Whether no function has a recorded fact.
    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// Every function with its facts, in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = (FunId, &FunctionFacts)> {
        self.functions
            .iter()
            .enumerate()
            .map(|(function, facts)| (function as FunId, facts))
    }

    /// Every function's facts, to change them.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut FunctionFacts> {
        self.functions.iter_mut()
    }

    /// Drop the facts of every function from `first` on.
    pub fn truncate(&mut self, first: FunId) {
        self.functions.truncate(first as usize);
    }
}

impl IrFile {
    /// The declaration facts of function `function`.
    pub fn facts(&self, function: FunId) -> &FunctionFacts {
        self.function_facts.get(function)
    }

    pub fn facts_mut(&mut self, function: FunId) -> &mut FunctionFacts {
        self.function_facts.get_mut(function)
    }

    pub fn param_defaults(&self, fid: u32) -> Option<&Vec<Option<ExprId>>> {
        self.function_facts.param_defaults(fid)
    }

    pub fn has_param_defaults(&self, fid: u32) -> bool {
        self.param_defaults(fid).is_some()
    }

    /// Whether `fid`'s registered defaults are STUB-ONLY (see [`FnParamInfo::stub_only`]): call-site
    /// routing that would evaluate or delegate to them outside the `$default` stub must decline.
    pub fn param_defaults_stub_only(&self, fid: u32) -> bool {
        self.facts(fid)
            .params
            .as_ref()
            .is_some_and(|info| info.stub_only)
    }

    /// Every function with its exact source declaration name, in declaration order.
    pub fn source_named_functions(&self) -> impl Iterator<Item = (FunId, &String)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.source_name.as_ref()?)))
    }

    /// Every function whose declared types spell a `typealias`, in declaration order.
    pub fn declared_spelling_functions(&self) -> impl Iterator<Item = (FunId, &DeclaredSpellings)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.declared_spellings.as_ref()?)))
    }

    /// Give `target` the facts `source` states.
    /// The scope the literal `function` implements is written in.
    pub fn lambda_written_in(&self, function: FunId) -> Option<super::IrEnclosure> {
        self.function_facts.get(function).written_in
    }

    pub(crate) fn inherit_function_facts(&mut self, source: FunId, target: FunId) {
        let facts = self.function_facts.get(source).clone();
        self.function_facts.get_mut(target).inherit_from(&facts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_without_a_fact_reads_as_none_and_a_copy_keeps_its_own() {
        let mut column = FunctionFactColumn::default();
        assert!(column.get(7).source_name.is_none());
        column.get_mut(2).source_name = Some("declared".to_string());
        column.get_mut(2).source_order = Some(40);
        column.get_mut(2).debug_locals = true;
        column.get_mut(2).inlined_by_callee = true;
        column.get_mut(5).source_name = Some("own".to_string());
        let source = column.get(2).clone();
        column.get_mut(5).inherit_from(&source);
        let copy = column.get(5);
        assert_eq!(copy.source_name.as_deref(), Some("declared"));
        assert_eq!(copy.source_order, Some(40));
        assert!(copy.debug_locals);
        assert!(copy.inlined_by_callee);
        let mut kept = FunctionFacts {
            contract: None,
            source_name: Some("own".to_string()),
            ..FunctionFacts::default()
        };
        kept.inherit_from(&FunctionFacts::default());
        assert_eq!(kept.source_name.as_deref(), Some("own"));
        column.truncate(3);
        assert!(column.get(5).source_name.is_none());
        assert_eq!(column.get(2).source_name.as_deref(), Some("declared"));
    }
}
