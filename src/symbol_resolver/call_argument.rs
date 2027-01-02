use crate::integer_constant::IntegerConstant;
use crate::libraries::{GenericSig, SemanticPlatform};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

use super::{infer_generic_return_bindings_from_symbols, semantic_arg_assignable};

/// Whether a result-only generic call reaches `expected` only through an intersection that no
/// value can have, or only possibly (`<T : Number> make(): T` for a `Boolean`). Kotlin keeps such a
/// candidate applicable when it is alone and ranks it with the low-priority declarations.
pub(crate) fn result_infers_empty_intersection(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    expected: Ty,
) -> bool {
    let Some(formal) = generic_sig.ret.non_null().ty_param_name() else {
        return false;
    };
    !super::inferred_empty_intersections(
        source,
        generic_sig,
        &Default::default(),
        &[(formal.to_string(), expected.non_null())],
        &[],
        false,
    )
    .is_empty()
}

/// The other integer types a literal of the default signed or unsigned type can use.
pub(super) fn integer_literal_type_adapts_to(default: Ty, parameter: Ty) -> bool {
    matches!(
        (default, parameter),
        (Ty::Int, Ty::Byte | Ty::Short | Ty::Long) | (Ty::UInt, Ty::UByte | Ty::UShort | Ty::ULong)
    )
}

#[derive(Clone, Debug)]
pub(crate) enum CallArgKind {
    /// A fully inferred non-lambda expression type.
    Typed(Ty),
    /// A spread argument (`*xs`); its type is the array being spread.
    Spread(Ty),
    /// A lambda literal whose function shape may still contain `Ty::Error` probes.
    LambdaLiteral(Ty),
    /// A function value that carries a distinct callable view or can discard its result.
    FunctionValue {
        nominal: Ty,
        function: Ty,
        allows_unit_coercion: bool,
    },
    /// A generic nested call whose result awaits an enclosing expected parameter type.
    ExpectedTypeCallable {
        provisional: Ty,
        generic_sig: std::sync::Arc<GenericSig>,
        /// Whether `provisional` still mentions a formal the nested call's own inputs left
        /// unsolved. A type parameter lexically in scope at the call is the enclosing
        /// declaration's fixed type, not an open one.
        provisional_open: bool,
    },
    /// A safely folded integer constant and its ordinary runtime type.
    IntegerLiteral { ty: Ty, constant: IntegerConstant },
    /// A collection literal whose construction waits for the selected parameter. `provisional` is
    /// its expectation-free reading (`List<T>`); `factory_classifiers` are the classifiers among
    /// the candidates' parameters that supply a literal construction (a standard factory or an
    /// `operator fun of`). Arrays always supply one. The list is empty until the literal is
    /// postponed against a call's candidates.
    CollectionLiteral {
        provisional: Ty,
        factory_classifiers: std::sync::Arc<[TypeName]>,
    },
    /// A legal declaration-default slot produced by the shared argument mapper.
    OmittedDefault,
}

impl CallArgKind {
    /// The result of a selected library call whose result formals neither an input, an explicit
    /// type argument nor an expected type constrains (`emptySequence()` before the enclosing call
    /// has one parameter for it). kotlinc keeps such a formal a variable of the enclosing call's
    /// system, so the result keeps it, as a source callable's result does, and the enclosing
    /// selection sees an open nested result instead of the formal's upper bound.
    pub(crate) fn open_producer_result(
        signature: Option<&crate::libraries::GenericSig>,
        type_arguments: &[Ty],
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let signature = signature?;
        if expected.is_some() || !type_arguments.is_empty() {
            return None;
        }
        let result_formals = signature
            .formals
            .iter()
            .filter(|formal| {
                crate::types::ty_mentions_param(signature.ret, std::slice::from_ref(*formal))
            })
            .collect::<Vec<_>>();
        (!result_formals.is_empty()
            && !result_formals
                .iter()
                .any(|formal| formal_is_input_constrained(signature, formal)))
        .then_some(signature.ret)
    }

    /// This argument with every type it carries rewritten by `map`.
    pub(crate) fn map_types(self, map: impl Fn(Ty) -> Ty) -> Self {
        match self {
            Self::Typed(ty) => Self::Typed(map(ty)),
            Self::Spread(ty) => Self::Spread(map(ty)),
            Self::LambdaLiteral(ty) => Self::LambdaLiteral(map(ty)),
            Self::FunctionValue {
                nominal,
                function,
                allows_unit_coercion,
            } => Self::FunctionValue {
                nominal: map(nominal),
                function: map(function),
                allows_unit_coercion,
            },
            Self::ExpectedTypeCallable {
                provisional,
                generic_sig,
                provisional_open,
            } => Self::ExpectedTypeCallable {
                provisional: map(provisional),
                generic_sig,
                provisional_open,
            },
            Self::IntegerLiteral { ty, constant } => Self::IntegerLiteral {
                ty: map(ty),
                constant,
            },
            Self::CollectionLiteral {
                provisional,
                factory_classifiers,
            } => Self::CollectionLiteral {
                provisional: map(provisional),
                factory_classifiers,
            },
            Self::OmittedDefault => Self::OmittedDefault,
        }
    }

    #[cfg(test)]
    pub(crate) fn integer_literal(ty: Ty, value: i32) -> Self {
        let constant = if ty.is_unsigned() {
            u64::try_from(value)
                .map(IntegerConstant::Unsigned)
                .unwrap_or(IntegerConstant::Signed(value))
        } else {
            IntegerConstant::Signed(value)
        };
        Self::integer_constant(ty, constant)
    }

    pub(crate) fn integer_constant(ty: Ty, constant: IntegerConstant) -> Self {
        Self::IntegerLiteral { ty, constant }
    }

    /// A nested call whose `provisional` result names variables its own inputs left open, which
    /// is why it carries the template `generic_sig` for the enclosing expected type to solve.
    pub(crate) fn open_nested_result(provisional: Ty, generic_sig: GenericSig) -> Self {
        Self::ExpectedTypeCallable {
            provisional,
            generic_sig: std::sync::Arc::new(generic_sig),
            provisional_open: true,
        }
    }

    pub(crate) fn ty(&self) -> Ty {
        match self {
            Self::Typed(ty)
            | Self::Spread(ty)
            | Self::LambdaLiteral(ty)
            | Self::IntegerLiteral { ty, .. } => *ty,
            Self::FunctionValue { nominal, .. } => *nominal,
            Self::ExpectedTypeCallable { provisional, .. }
            | Self::CollectionLiteral { provisional, .. } => *provisional,
            // This probe never becomes an expression type. Applicability recognizes the explicit
            // variant and generic inference skips it.
            Self::OmittedDefault => Ty::Error,
        }
    }

    pub(crate) fn function_type(&self) -> Option<Ty> {
        match self {
            Self::FunctionValue { function, .. } => Some(*function),
            kind => kind.ty().is_fun().then(|| kind.ty()),
        }
    }

    /// [`Self::function_type`], or a function type a plain value implements, the one taking
    /// `arity` parameters when it implements several. A checked body states that type on the
    /// argument ([`Self::FunctionValue`]); a signature being inferred passes the value as typed.
    pub(super) fn implemented_function_type(
        &self,
        source: &dyn SymbolSource,
        arity: usize,
    ) -> Option<Ty> {
        self.function_type().or_else(|| {
            let Self::Typed(ty) = self else {
                return None;
            };
            let functions = super::value_callable_signatures(
                &|ty| super::classifier_callable_signatures(source, ty),
                &|_| Vec::new(),
                ty.non_null(),
            );
            functions
                .iter()
                .find(|function| function.fun_arity().map(usize::from) == Some(arity))
                .or_else(|| functions.first())
                .map(|&function| ty.rewrap_nullability(function))
        })
    }

    pub(super) fn allows_sam_unit_coercion(&self) -> bool {
        matches!(
            self,
            Self::LambdaLiteral(_)
                | Self::FunctionValue {
                    allows_unit_coercion: true,
                    ..
                }
        )
    }

    /// When this argument is a typed lambda literal passed to a function-typed or `FunctionN`
    /// parameter, decide applicability solely by value-parameter arity and parameter/return
    /// compatibility rather than falling through to raw total-arity or function-value
    /// assignability.
    pub(super) fn lambda_literal_fits_function(
        &self,
        src: &dyn SymbolSource,
        parameter: Ty,
    ) -> Option<bool> {
        if !self.is_lambda_literal() || self.ty() == Ty::Error {
            return None;
        }
        let function = if parameter.non_null().is_fun() {
            parameter
        } else {
            super::declared_function_type(src, parameter)?
        };
        Some(super::overload_selection::fun_arg_matches(
            src,
            &function,
            &self.ty(),
            true,
        ))
    }

    /// Whether this argument can be passed to a parameter of type `parameter` when overload
    /// applicability is decided: an omitted default always, an unchecked lambda literal when the
    /// parameter can host a function value, a function-shaped argument by SAM conversion, and
    /// otherwise the argument's type for that parameter (an integer literal adapts) by
    /// assignability. A nested generic call also fits a parameter that can complete its result:
    /// `consume(produce())` takes `T` of `fun <T> produce(): T` from `consume`'s parameter.
    pub(crate) fn fits_parameter(
        &self,
        lib: &dyn SemanticPlatform,
        src: &dyn SymbolSource,
        parameter: Ty,
    ) -> bool {
        if self.is_omitted_default() || self.constructible_as(parameter) {
            return true;
        }
        if self.is_lambda_literal() && self.ty() == Ty::Error {
            return super::untyped_lambda_pertinent(lib, src, parameter);
        }
        if let Some(fits) = self.lambda_literal_fits_function(src, parameter) {
            return fits;
        }
        let sam = super::sam_arg_matches(src, parameter, self);
        sam || super::arg_fits_source(lib, src, &parameter, &self.type_for(parameter))
            || self.binds_result_to(src, parameter)
    }

    pub(crate) fn type_for(&self, parameter: Ty) -> Ty {
        if self.is_omitted_default() {
            return parameter;
        }
        let concrete = parameter.non_null();
        if self.adapts_integer_literal_to(concrete) {
            return concrete;
        }
        if let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = parameter.non_null().kind() {
            if self.adapts_integer_literal_to(bound) {
                return bound;
            }
        }
        if parameter.non_null().is_fun() {
            self.function_type().unwrap_or_else(|| self.ty())
        } else {
            self.ty()
        }
    }

    /// Semantic input `(parameter, actual)` contributed by this argument to generic call
    /// inference.
    ///
    /// A callable reference has a nominal reflection type for ordinary assignability, but an
    /// unimplemented functional-interface parameter is constrained against the SAM method's
    /// function shape and the argument's exact function shape. Keeping that decision in one place
    /// ensures top-level, member, and constructor callers agree on both the argument input type
    /// and the projected parameter shape.
    pub(crate) fn inference_pair(&self, source: &dyn SymbolSource, parameter: Ty) -> (Ty, Ty) {
        if let Some(sam) = super::semantic_sam_signature(source, parameter) {
            // A solved application is the exact interface: `Worker<TokenA>` does not instantiate
            // `Worker<TokenB>`. An unsolved `Worker<T>` has no application yet, so any
            // instantiation of that classifier is this value's constraint rather than its
            // function supertype.
            let nominal = self.ty();
            let already = if parameter.mentions_ty_param() {
                self.nominal_implements_classifier(source, sam.internal)
            } else {
                !matches!(
                    nominal.non_null().kind(),
                    TyKind::Error | TyKind::Pending | TyKind::Fun(_)
                ) && !nominal.mentions_pending()
                    && semantic_arg_assignable(source, &parameter, &nominal)
            };
            if already {
                return (parameter, nominal);
            }
            if let Some(function) = self.implemented_function_type(source, sam.params.len()) {
                return (sam.function_shape(), function);
            }
            return (parameter, self.type_for(parameter));
        }
        (parameter, self.type_for(parameter))
    }

    /// Semantic input contributed by this argument to generic call inference.
    pub(crate) fn inference_type(&self, source: &dyn SymbolSource, parameter: Ty) -> Ty {
        self.inference_pair(source, parameter).1
    }

    /// Whether this argument's nominal type is the fun interface `target`, or a subtype of it.
    fn nominal_implements_classifier(&self, source: &dyn SymbolSource, target: TypeName) -> bool {
        let start = self.ty().non_null();
        if matches!(
            start.kind(),
            TyKind::Error | TyKind::Pending | TyKind::Fun(_)
        ) || start.mentions_pending()
        {
            return false;
        }
        let mut pending = vec![start];
        let mut seen = Vec::new();
        while let Some(ty) = pending.pop() {
            let ty = ty.non_null();
            if seen.contains(&ty) {
                continue;
            }
            seen.push(ty);
            if let TyKind::Obj(name, _) = ty.kind() {
                if name == target {
                    return true;
                }
            }
            pending.extend(super::direct_supertypes(source, ty));
        }
        false
    }

    pub(crate) fn is_spread(&self) -> bool {
        matches!(self, Self::Spread(_))
    }

    /// Narrow a whole candidate family for a call with these arguments. `*array` can only be
    /// applied in a vararg position, so beside a `vararg` declaration a spread call admits no
    /// other. A family without one is kept whole, for the caller to report the spread.
    pub(crate) fn retain_spread_candidates<T>(
        args: &[Self],
        candidates: &mut Vec<T>,
        vararg: impl Fn(&T) -> bool,
    ) {
        if args.iter().any(Self::is_spread) && candidates.iter().any(&vararg) {
            candidates.retain(vararg);
        }
    }

    pub(crate) fn is_lambda_literal(&self) -> bool {
        matches!(self, Self::LambdaLiteral(_))
    }

    /// This argument with `instantiate` applied to a lambda literal's inputs. A lambda takes the
    /// inputs it does not write from the parameter, so they name the callee's own formals; once
    /// inference binds those formals, the parameter's inputs and the lambda's must agree again.
    pub(crate) fn with_lambda_inputs_instantiated(&self, instantiate: impl Fn(Ty) -> Ty) -> Self {
        let Self::LambdaLiteral(ty) = self else {
            return self.clone();
        };
        let TyKind::Fun(signature) = ty.kind() else {
            return self.clone();
        };
        let inputs = signature
            .params
            .iter()
            .map(|input| instantiate(*input))
            .collect();
        Self::LambdaLiteral(signature.with_components(inputs, signature.ret))
    }

    /// This argument as overload applicability sees it before any lambda body is analyzed: a
    /// checked lambda literal keeps its inputs, and its result becomes an open probe.
    pub(crate) fn with_postponed_lambda_result(&self) -> Self {
        let Self::LambdaLiteral(ty) = self else {
            return self.clone();
        };
        let TyKind::Fun(signature) = ty.kind() else {
            return self.clone();
        };
        Self::LambdaLiteral(signature.with_components(signature.params.clone(), Ty::Error))
    }

    pub(crate) fn is_integer_literal(&self) -> bool {
        matches!(self, Self::IntegerLiteral { .. })
    }

    pub(crate) fn is_expected_type_callable(&self) -> bool {
        matches!(self, Self::ExpectedTypeCallable { .. })
    }

    pub(crate) fn is_omitted_default(&self) -> bool {
        matches!(self, Self::OmittedDefault)
    }

    /// Whether a collection literal can be built for `parameter`. Its provisional `List<T>` is
    /// not applicability evidence against a parameter that supplies its own construction, just
    /// as an unchecked lambda's placeholder shape is not.
    pub(crate) fn constructible_as(&self, parameter: Ty) -> bool {
        let Self::CollectionLiteral {
            factory_classifiers,
            ..
        } = self
        else {
            return false;
        };
        let parameter = parameter.non_null();
        parameter.array_elem().is_some()
            || parameter
                .kotlin_class_internal()
                .is_some_and(|classifier| factory_classifiers.contains(&classifier))
    }

    /// [`result_infers_empty_intersection`] for this argument passed to `parameter`.
    pub(super) fn infers_empty_intersection_at(
        &self,
        src: &dyn SymbolSource,
        parameter: Ty,
    ) -> bool {
        let Self::ExpectedTypeCallable { generic_sig, .. } = self else {
            return false;
        };
        !self.result_is_input_constrained()
            && result_infers_empty_intersection(src, generic_sig, parameter)
    }

    /// Whether a nested generic call's RESULT is fixed by its own inputs — a formal in its return
    /// type that its receiver or a parameter also mentions — rather than only by what an enclosing
    /// expectation supplies.
    ///
    /// `xs.map { B(it) }` qualifies: `R` appears in the transform parameter, so the provisional
    /// `List<B>` is real evidence about the argument and not a placeholder. `ArrayList()` and
    /// `emptySet()` do not: their result variables have no input to come from, so their provisional
    /// reads as the declared bound (`ArrayList<Any>`) or stays free (`Set<T>`), and treating either
    /// as evidence discards the element type the expectation would have supplied.
    pub(crate) fn result_is_input_constrained(&self) -> bool {
        let Self::ExpectedTypeCallable {
            generic_sig,
            provisional_open,
            ..
        } = self
        else {
            return false;
        };
        nested_result_is_input_constrained(*provisional_open, generic_sig)
    }

    /// Whether this argument has a final semantic type that may constrain a call's declaration
    /// variables. An unresolved lambda is shaped by the candidate first; a rechecked/materialized
    /// lambda participates like every other typed expression.
    ///
    pub(crate) fn contributes_type_to_inference(&self) -> bool {
        if self.is_omitted_default() {
            return false;
        }
        // `listOf(value)` and `xs.map { B(it) }` already fixed their result. That result is a
        // constraint on the enclosing call. `emptySet()` and `ArrayList()` did not: only the
        // enclosing expectation may finish them.
        if self.is_expected_type_callable() {
            return self.result_is_input_constrained();
        }
        !self.is_lambda_literal() || (!self.ty().mentions_error() && !self.ty().mentions_pending())
    }

    /// A value argument whose type is known before the enclosing candidate is chosen.
    ///
    /// An unresolved lambda is still shaped by the parameter, while a materialized lambda is
    /// ordinary evidence. A nested call contributes only when its own inputs fixed the result; a
    /// result-only producer stays postponed.
    pub(crate) fn supplies_fixed_argument_type(&self) -> bool {
        self.contributes_type_to_inference()
    }

    pub(crate) fn adapts_integer_literal_to(&self, parameter: Ty) -> bool {
        let Self::IntegerLiteral { ty, constant } = self else {
            return false;
        };
        // A nullable parameter hosts the literal too: `Short?` takes `1`, `UShort?` takes `1u`.
        let parameter = parameter.non_null();
        integer_literal_type_adapts_to(*ty, parameter) && constant.fits(parameter)
    }

    pub(crate) fn adapts_signed_integer_literal_to_unsigned(&self, parameter: Ty) -> bool {
        matches!(self, Self::IntegerLiteral { ty: Ty::Int, .. })
            && matches!(
                parameter.non_null(),
                Ty::UByte | Ty::UShort | Ty::UInt | Ty::ULong
            )
    }

    pub(super) fn binds_result_to(&self, src: &dyn SymbolSource, parameter: Ty) -> bool {
        let Self::ExpectedTypeCallable {
            provisional,
            generic_sig,
            provisional_open,
        } = self
        else {
            return false;
        };
        // An input-constrained result (`id(x)`, `listOf(value)`) carries lower bounds from the
        // nested call's own arguments, read back from its provisional type. The parameter may
        // widen such a binding (`mutableListOf(1)` as `MutableList<Number>`) but never narrow it:
        // `id(x)` with `x: String?` cannot become a `String`, so that candidate is inapplicable.
        let admits = |actual: Ty, bound: Ty| {
            actual == bound || semantic_arg_assignable(src, &bound, &actual)
        };
        // The same expected-result relation used when checking the selected argument owns
        // applied supertypes and provider-declared platform collection faces during selection.
        infer_generic_return_bindings_from_symbols(src, generic_sig, parameter, admits).is_some_and(
            |bindings| {
                expected_result_keeps_call_evidence(
                    ProvisionalResult {
                        ty: *provisional,
                        open: *provisional_open,
                    },
                    generic_sig,
                    parameter,
                    &bindings,
                    admits,
                )
            },
        )
    }

    /// Whether expected-result inference is the only possible source of the nested call's result
    /// variables. A result-only producer such as `emptyList<T>()` qualifies; `listOf(value)` and
    /// `map(transform)` do not, because rebinding their input-constrained result would discard real
    /// argument evidence during enclosing overload selection.
    pub(super) fn binds_unconstrained_result_to(
        &self,
        src: &dyn SymbolSource,
        parameter: Ty,
    ) -> bool {
        if !self.is_expected_type_callable() {
            return false;
        }
        !self.result_is_input_constrained() && self.binds_result_to(src, parameter)
    }

    /// Whether a constructor parameter may complete this nested call without replacing a
    /// concrete result established by the nested call's own inputs.
    ///
    /// A concrete expectation cannot rebind `listOf(1, 2)` from `List<Int>` to
    /// `Collection<String>`. A still-symbolic parameter such as `List<P>` may finish the
    /// result. Result-only producers remain freely contextual.
    pub(crate) fn may_bind_result_during_overload_selection(&self, parameter: Ty) -> bool {
        !self.result_is_input_constrained() || parameter.mentions_ty_param()
    }
}

/// Whether a nested generic call's RESULT is fixed by its own inputs (a formal in its return type
/// that its receiver or a parameter also mentions) rather than only by what an enclosing
/// expectation supplies. `provisional` is the call's type checked without an expectation.
///
/// `xs.map { B(it) }` qualifies: `R` appears in the transform parameter, so the provisional
/// `List<B>` is real evidence about the argument and not a placeholder. `ArrayList()` and
/// `emptySet()` do not: their result variables have no input to come from, so their provisional
/// reads as the declared bound (`ArrayList<Any>`) or stays free (`Set<T>`), and treating either
/// as evidence discards the element type the expectation would have supplied.
pub(crate) fn nested_result_is_input_constrained(
    provisional_open: bool,
    generic_sig: &GenericSig,
) -> bool {
    // A provisional that still mentions an open formal is not determined: `"OK" to
    // emptySet()` reads as `Pair<String, B>` because its own argument supplied nothing for
    // `B`. Only the enclosing expectation can finish it, so it is not evidence about this
    // call — which is what letting it through regressed. `Box(listOf(r))` with `r: R` of the
    // enclosing `fun <R>` is determined: `R` is that declaration's own type.
    if provisional_open {
        return false;
    }
    generic_sig
        .formals
        .iter()
        .filter(|formal| {
            crate::types::ty_mentions_param(generic_sig.ret, std::slice::from_ref(*formal))
        })
        .any(|formal| formal_is_input_constrained(generic_sig, formal))
}

fn formal_is_input_constrained(
    generic_sig: &GenericSig,
    formal: &crate::types::TyParamName,
) -> bool {
    reached_through_bounds(generic_sig, formal, |reached| {
        let mentions = |ty: Ty| crate::types::ty_mentions_param(ty, std::slice::from_ref(reached));
        generic_sig.receiver.is_some_and(mentions)
            || generic_sig.params.iter().copied().any(mentions)
    })
}

/// Whether the inputs reach `formal`: one of them names it, which `directly` answers, or it is
/// named by a declared bound of a formal they reach. `R` of `<T : (A) -> R, R, A> (T, A)` is read
/// from the function `T` is bound to.
pub(crate) fn reached_through_bounds(
    generic_sig: &GenericSig,
    formal: &crate::types::TyParamName,
    directly: impl Fn(&crate::types::TyParamName) -> bool,
) -> bool {
    let mut reached = generic_sig
        .formals
        .iter()
        .map(&directly)
        .collect::<Vec<_>>();
    let mut pending = (0..reached.len())
        .filter(|&index| reached[index])
        .collect::<Vec<_>>();
    while let Some(index) = pending.pop() {
        for &bound in generic_sig.formal_bounds.get(index).into_iter().flatten() {
            for (other, declared) in generic_sig.formals.iter().enumerate() {
                if !reached[other]
                    && crate::types::ty_mentions_param(bound, std::slice::from_ref(declared))
                {
                    reached[other] = true;
                    pending.push(other);
                }
            }
        }
    }
    generic_sig
        .formals
        .iter()
        .zip(reached)
        .any(|(declared, reached)| reached && declared == formal)
}

/// A nested call's expectation-free result type, and whether it still mentions an open formal.
#[derive(Clone, Copy)]
pub(crate) struct ProvisionalResult {
    pub(crate) ty: Ty,
    pub(crate) open: bool,
}

/// Whether binding a nested call's result to an enclosing expectation keeps the type evidence the
/// call itself established.
///
/// A declared nullable result (`fun <R> f(c: Column<R>): Column<R>?`) stays nullable under every
/// binding, so a non-null expectation cannot accept it. An input-constrained result carries lower
/// bounds its own arguments put on its result formals, read back from the call's expectation-free
/// `provisional` type. The expectation may widen such a binding (`mutableListOf(1)` as
/// `MutableList<Number>`) but never narrow it: `id(x)` with `x: String?` cannot become a `String`,
/// and `value.let { f(it) }` whose lambda returns `T` cannot become an `R`. A lower bound that is
/// only its formal's declared bound is a placeholder, not evidence: the call's own inputs were
/// contextual (`forward(produce())`), so only its nullability is read back.
pub(crate) fn expected_result_keeps_call_evidence(
    provisional: ProvisionalResult,
    generic_sig: &GenericSig,
    expected: Ty,
    expected_bindings: &super::GSigBinds,
    is_subtype: impl Fn(Ty, Ty) -> bool,
) -> bool {
    let admits_null = |ty: Ty| ty.admits_null() || ty.upper_bound_admits_null();
    if generic_sig.ret.is_nullable() && !expected.admits_null() {
        return false;
    }
    if !nested_result_is_input_constrained(provisional.open, generic_sig) {
        return true;
    }
    let mut input_bindings = super::GSigBinds::default();
    super::unify_inferred_ty(generic_sig.ret, provisional.ty, &mut input_bindings);
    input_bindings.iter().all(|(formal, input)| {
        if !formal_is_input_constrained(generic_sig, formal) {
            return true;
        }
        let Some(&expected) = expected_bindings.get(formal) else {
            return true;
        };
        if input.admits_null() && !admits_null(expected) {
            return false;
        }
        formal_bound_placeholder(generic_sig, formal, *input)
            || *input == Ty::Error
            || input.mentions_pending()
            || is_subtype(*input, expected)
    })
}

/// Whether `input` is only `formal`'s declared upper bound, which a provisional result reads when
/// nothing but the enclosing expectation constrains that formal.
fn formal_bound_placeholder(
    generic_sig: &GenericSig,
    formal: &crate::types::TyParamName,
    input: Ty,
) -> bool {
    let bounds = generic_sig
        .formals
        .iter()
        .position(|declared| declared == formal)
        .and_then(|index| generic_sig.formal_bounds.get(index))
        .filter(|bounds| !bounds.is_empty());
    match bounds {
        Some(bounds) => bounds
            .iter()
            .any(|bound| bound.non_null() == input.non_null()),
        None => input.non_null().is_semantic_top(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_literal_is_constructible_as_an_array_or_a_factory_classifier_only() {
        let literal = CallArgKind::CollectionLiteral {
            provisional: Ty::obj("kotlin/collections/List"),
            factory_classifiers: vec![crate::types::type_name("Bag")].into(),
        };
        assert!(literal.constructible_as(Ty::obj("kotlin/IntArray")));
        assert!(literal.constructible_as(Ty::nullable(Ty::obj("Bag"))));
        assert!(!literal.constructible_as(Ty::obj("Box")));
        assert!(!literal.constructible_as(Ty::String));
        assert!(!CallArgKind::Typed(Ty::obj("kotlin/collections/List"))
            .constructible_as(Ty::obj("kotlin/IntArray")));
    }

    fn expected_type_call(provisional: Ty, params: Vec<Ty>) -> CallArgKind {
        let formal = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        CallArgKind::ExpectedTypeCallable {
            provisional,
            provisional_open: provisional.mentions_ty_param(),
            generic_sig: std::sync::Arc::new(GenericSig {
                formals: vec![crate::types::TyParamName::new("T")],
                formal_bounds: vec![Vec::new()],
                receiver: None,
                params,
                ret: Ty::obj_args("fixture/Box", &[formal]),
                return_policy: Default::default(),
            }),
        }
    }

    #[test]
    fn integer_literal_uses_concrete_contextual_parameter_type() {
        let literal = CallArgKind::integer_literal(Ty::Int, 1);
        assert_eq!(literal.type_for(Ty::Byte), Ty::Byte);
        assert_eq!(literal.type_for(Ty::nullable(Ty::Short)), Ty::Short);
    }

    #[test]
    fn out_of_range_integer_literal_keeps_ordinary_type() {
        let literal = CallArgKind::integer_literal(Ty::Int, 256);
        assert_eq!(literal.type_for(Ty::Byte), Ty::Int);
    }

    #[test]
    fn input_constrained_result_carries_a_recorded_provisional_shape() {
        let formal = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let call = expected_type_call(Ty::obj_args("fixture/Box", &[Ty::Int]), vec![formal]);

        assert!(call.result_is_input_constrained());
    }

    #[test]
    fn result_only_producer_has_no_recorded_provisional_shape() {
        let call = expected_type_call(
            Ty::obj_args("fixture/Box", &[Ty::ty_param("T", Ty::obj("kotlin/Any"))]),
            Vec::new(),
        );

        assert!(!call.result_is_input_constrained());
    }

    #[test]
    fn a_nested_producer_binds_through_the_provider_platform_collection_face() {
        let (Some(stdlib), Some(jdk)) = (
            crate::toolchain::stdlib_jar(),
            crate::toolchain::jdk_modules(),
        ) else {
            return;
        };
        let source = crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
            crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
        ))
        .expect("JVM provider initialization");
        let formal = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let signature = GenericSig {
            formals: vec!["T".into()],
            formal_bounds: vec![vec![]],
            receiver: None,
            params: vec![],
            ret: Ty::obj_args("kotlin/collections/List", &[formal]),
            return_policy: Default::default(),
        };
        let producer = CallArgKind::ExpectedTypeCallable {
            provisional: signature.ret,
            provisional_open: true,
            generic_sig: std::sync::Arc::new(signature.clone()),
        };
        let mutable = Ty::obj_args(
            "kotlin/collections/MutableCollection",
            &[Ty::out_projection(Ty::String)],
        );
        let platform = Ty::platform_nullable(mutable);
        assert!(producer.binds_result_to(&source, platform));
        assert!(!producer.binds_result_to(&source, mutable));
        assert!(!producer.binds_result_to(&source, Ty::Int));

        // A platform parameter cannot discard nullability established by the nested call's
        // inputs. Retain that evidence against the original result declaration after projecting
        // the result's generic superclass during inference.
        let constrained = CallArgKind::ExpectedTypeCallable {
            provisional: Ty::obj_args("kotlin/collections/List", &[Ty::nullable(Ty::String)]),
            provisional_open: false,
            generic_sig: std::sync::Arc::new(GenericSig {
                params: vec![formal],
                ..signature
            }),
        };
        assert!(!constrained.binds_result_to(&source, platform));
        assert!(constrained.binds_result_to(
            &source,
            Ty::platform_nullable(Ty::obj_args(
                "kotlin/collections/MutableCollection",
                &[Ty::out_projection(Ty::nullable(Ty::String))],
            )),
        ));
    }

    #[test]
    fn only_a_materialized_lambda_supplies_a_fixed_argument_type() {
        assert!(!CallArgKind::LambdaLiteral(Ty::Error).supplies_fixed_argument_type());
        assert!(
            CallArgKind::LambdaLiteral(Ty::fun(Vec::new(), Ty::Int)).supplies_fixed_argument_type()
        );
    }

    #[test]
    fn inference_pair_projects_unimplemented_sam_arguments_to_their_function_shapes() {
        use crate::libraries::{Callables, LibraryMember, LibraryType, ResolvedSymbols, TypeKind};
        use crate::symbol_source::SymbolNamespace;
        use crate::types::{type_name, TypeParameters};

        struct SamSource;

        impl SymbolSource for SamSource {
            fn symbols(
                &self,
                namespace: SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<ResolvedSymbols> {
                let any = Ty::nullable(Ty::obj("kotlin/Any"));
                let identity = namespace.existing_classifier(name);
                let classifier = identity.and_then(|identity| {
                    if identity == type_name("fixture/SamBox") {
                        let t = Ty::ty_param("T", any);
                        let mut sam = LibraryType::declaration_header();
                        sam.kind = TypeKind::Interface;
                        sam.sam_eligible = true;
                        sam.type_parameters =
                            TypeParameters::invariant(vec!["T".to_string()], vec![vec![any]]);
                        sam.own_type_parameter_count = sam.type_params().len();
                        let mut invoke = LibraryMember::new(
                            "convert".into(),
                            vec![Ty::String],
                            t,
                            "(Ljava/lang/String;)Ljava/lang/Object;".into(),
                        );
                        invoke.set_is_abstract(true);
                        sam.members.push(invoke);
                        return Some(std::sync::Arc::new(sam));
                    }
                    if identity == type_name("fixture/ImplementingSam") {
                        let mut impl_type = LibraryType::declaration_header();
                        impl_type.supertypes = vec![type_name("fixture/SamBox")].into();
                        impl_type.supertype_templates =
                            vec![Ty::obj_args("fixture/SamBox", &[Ty::Int])];
                        return Some(std::sync::Arc::new(impl_type));
                    }
                    None
                });
                use crate::libraries::ClassifierDeclaration;
                std::sync::Arc::new(ResolvedSymbols {
                    companion_extensions: Callables::None,
                    builtin_classifier: false,
                    classifier_name: classifier.as_ref().and(identity),
                    classifier_declaration: classifier
                        .as_ref()
                        .and(identity)
                        .map(ClassifierDeclaration::Ordinary),
                    classifier,
                    callables: Callables::None,
                    importable_declaration: false,
                })
            }
        }

        let source = SamSource;
        let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let unsolved_sam = Ty::obj_args("fixture/SamBox", &[t]);
        let solved_sam = Ty::obj_args("fixture/SamBox", &[Ty::String]);
        let implementing_sam = Ty::obj("fixture/ImplementingSam");
        let fun_ty = Ty::fun(vec![Ty::String], Ty::Int);
        let fun_arg = CallArgKind::FunctionValue {
            nominal: Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::String, Ty::Int]),
            function: fun_ty,
            allows_unit_coercion: true,
        };
        let impl_arg = CallArgKind::FunctionValue {
            nominal: implementing_sam,
            function: fun_ty,
            allows_unit_coercion: false,
        };

        assert_eq!(
            fun_arg.inference_pair(&source, unsolved_sam),
            (Ty::fun(vec![Ty::String], t), fun_ty)
        );
        assert_eq!(
            impl_arg.inference_pair(&source, unsolved_sam),
            (unsolved_sam, implementing_sam)
        );
        assert_eq!(
            impl_arg.inference_pair(&source, solved_sam),
            (Ty::fun(vec![Ty::String], Ty::String), fun_ty)
        );
        let plain_fun_param = Ty::fun(vec![Ty::String], t);
        assert_eq!(
            fun_arg.inference_pair(&source, plain_fun_param),
            (plain_fun_param, fun_ty)
        );
    }
}
