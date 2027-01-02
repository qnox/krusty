//! Provider-boundary realization of normalized Kotlin package declarations.
//!
//! These operations are supplied by the compiler on every target. Providers may discover the
//! declarations in different artifacts, but attach a realization only after normalizing the full
//! source signature below. Package/name dispatch alone is deliberately insufficient: an overload
//! with a different receiver, parameter list, result, or declaration modifier remains ordinary.

use crate::libraries::builtin_declaration::{
    BuiltinFunctionDeclaration, BuiltinPropertyDeclaration,
};
use crate::libraries::StdlibKlibIntrinsic;
use crate::libraries::{
    kotlin_array_factory_kind, CompilerIntrinsic, FnKind, FunctionInfo, PropKind, PropertyInfo,
};
use crate::types::{ArrayFactoryKind, Ty, TyKind, TypeName};

/// Attach every compiler-owned realization fact for one normalized top-level declaration.
/// Providers call this only after constructing the complete semantic signature; consumers never
/// rediscover either fact from a package, facade, or member spelling.
pub(crate) fn attach_function_realization(
    package: TypeName,
    name: &str,
    function: &mut FunctionInfo,
) {
    if let Some(intrinsic) = normalized_function_realization(package, name, function) {
        function.callable.compiler_intrinsic = Some(intrinsic);
    }
    function.callable.semantic_role = normalized_function_semantic_role(package, name, function);
}

/// Attach package operations to a dependency declaration, admitting stdlib-only roles only when
/// the provider has authenticated the containing library as its platform stdlib. Other normalized
/// builtin operations retain their existing exact-signature rules.
pub(crate) fn attach_dependency_function_realization(
    package: TypeName,
    name: &str,
    compiler_builtin_owner: bool,
    function: &mut FunctionInfo,
    array_list_classifier: Option<TypeName>,
) {
    function.callable.compiler_intrinsic = normalized_function_realization_with_stdlib_owner(
        package,
        name,
        function,
        compiler_builtin_owner,
        array_list_classifier,
    );
    if compiler_builtin_owner {
        if let Some(operation) = StdlibKlibIntrinsic::of_declaration(package, name, function) {
            function.callable.compiler_intrinsic = Some(operation.compiler_intrinsic());
        }
    }
    let semantic_role = normalized_function_semantic_role(package, name, function);
    function.callable.semantic_role = match semantic_role {
        Some(
            crate::types::SemanticCallRole::KotlinCharSequenceIterator
            | crate::types::SemanticCallRole::KotlinIteratorIdentity
            | crate::types::SemanticCallRole::IntrinsicConstNumeric(_)
            | crate::types::SemanticCallRole::IntrinsicConstString(_)
            | crate::types::SemanticCallRole::KotlinSuspendCoroutine,
        ) if !compiler_builtin_owner => None,
        role => role,
    };
}

pub(crate) fn function_semantic_role(
    facts: &BuiltinFunctionDeclaration<'_>,
) -> Option<crate::types::SemanticCallRole> {
    use crate::types::SemanticCallRole;

    if facts.package.matches("kotlin/text")
        && facts.name == "iterator"
        && facts.kind == FnKind::Extension
        && facts.receiver == Some(Ty::obj_name(crate::types::wk::char_sequence()))
        && facts.params.is_empty()
        && facts.ret == Ty::obj("kotlin/collections/CharIterator")
        && facts.context_count == 0
        && facts.type_parameter_count == 0
        && facts.vararg.is_none()
        && !facts.is_suspend
        && facts.is_operator
        && !facts.is_infix
    {
        return Some(SemanticCallRole::KotlinCharSequenceIterator);
    }
    if iterator_identity(facts) {
        return Some(SemanticCallRole::KotlinIteratorIdentity);
    }
    if suspend_coroutine(facts) {
        return Some(SemanticCallRole::KotlinSuspendCoroutine);
    }
    None
}

/// `operator fun <T> Iterator<T>.iterator(): Iterator<T>`, the `kotlin.collections` extension
/// that returns its receiver.
fn iterator_identity(facts: &BuiltinFunctionDeclaration<'_>) -> bool {
    let Some(receiver) = facts.receiver else {
        return false;
    };
    facts.package.matches("kotlin/collections")
        && facts.name == "iterator"
        && facts.kind == FnKind::Extension
        && facts.params.is_empty()
        && facts.context_count == 0
        && facts.type_parameter_count == 1
        && facts.vararg.is_none()
        && !facts.is_suspend
        && facts.is_operator
        && !facts.is_infix
        && receiver.type_args().len() == 1
        && receiver.type_args()[0].is_ty_param()
        && receiver
            .obj_parts()
            .is_some_and(|(class, _)| class == crate::types::wk::iterator())
        && facts.ret == receiver
}

fn plain(facts: &BuiltinFunctionDeclaration<'_>, kind: FnKind) -> bool {
    facts.kind == kind
        && facts.context_count == 0
        && !facts.is_suspend
        && !facts.is_infix
        && facts.params.iter().all(|ty| *ty != Ty::Error)
        && facts.ret != Ty::Error
}

fn function_shape(ty: Ty, arity: usize, suspend: bool) -> bool {
    matches!(ty.non_null().kind(), TyKind::Fun(signature)
        if signature.params.len() == arity
            && signature.context_count == 0
            && !signature.has_receiver
            && signature.suspend == suspend)
}

/// `suspend inline fun <T> suspendCoroutine(crossinline block: (Continuation<T>) -> Unit): T`,
/// the top-level declaration of `kotlin.coroutines`.
fn suspend_coroutine(facts: &BuiltinFunctionDeclaration<'_>) -> bool {
    facts.package.matches("kotlin/coroutines")
        && facts.name == "suspendCoroutine"
        && facts.kind == FnKind::TopLevel
        && facts.receiver.is_none()
        && facts.context_count == 0
        && facts.type_parameter_count == 1
        && facts.vararg.is_none()
        && facts.is_suspend
        && !facts.is_operator
        && !facts.is_infix
        && matches!(facts.params, [block]
            if function_shape(*block, 1, false)
                && block.fun_ret() == Some(Ty::Unit)
                && block
                    .fun_params()
                    .and_then(|params| params.first().copied())
                    .and_then(continuation_argument)
                    == Some(facts.ret))
}

fn continuation_argument(ty: Ty) -> Option<Ty> {
    let ty = ty.non_null();
    let internal = ty.obj_internal()?;
    if !internal.matches("kotlin/coroutines/Continuation") {
        return None;
    }
    let [argument] = ty.type_args() else {
        return None;
    };
    Some(*argument)
}

fn package_receiver(receiver: Ty, packages: &[&str]) -> bool {
    receiver
        .non_null()
        .obj_internal()
        .is_some_and(|name| packages.iter().any(|package| name.matches(package)))
}

fn array_factory(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if !facts.package.matches("kotlin")
        || !plain(facts, FnKind::TopLevel)
        || facts.receiver.is_some()
        || facts.is_operator
    {
        return None;
    }
    let kind = kotlin_array_factory_kind(facts.name)?;
    let valid = match kind {
        ArrayFactoryKind::PrimitiveVararg(element) => {
            facts.type_parameter_count == 0
                && facts.params == [Ty::array(element)]
                && facts.vararg == Some(0)
                && facts.ret == Ty::array(element)
        }
        ArrayFactoryKind::PrimitiveSize(element) => {
            let parameters_match = match facts.params {
                [Ty::Int] => true,
                [Ty::Int, initializer] => {
                    function_shape(*initializer, 1, false) && initializer.fun_ret() == Some(element)
                }
                _ => false,
            };
            facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && facts.ret == Ty::array(element)
                && parameters_match
        }
        ArrayFactoryKind::ReferenceVararg => {
            let [elements] = facts.params else {
                return None;
            };
            let Some(TyKind::OutProjection(element)) = elements.array_elem().map(Ty::kind) else {
                return None;
            };
            facts.type_parameter_count == 1
                && facts.vararg == Some(0)
                && elements.is_reference_array()
                && facts.ret.is_reference_array()
                && facts.ret.array_elem() == Some(element)
        }
        ArrayFactoryKind::ReferenceSize => {
            let [Ty::Int, initializer] = facts.params else {
                return None;
            };
            facts.type_parameter_count == 1
                && facts.vararg.is_none()
                && facts.ret.is_reference_array()
                && function_shape(*initializer, 1, false)
                && initializer.fun_ret() == facts.ret.array_elem()
        }
        ArrayFactoryKind::EmptyReference => {
            facts.type_parameter_count == 1
                && facts.params.is_empty()
                && facts.vararg.is_none()
                && facts.ret.is_reference_array()
        }
        ArrayFactoryKind::NullableReference => {
            facts.type_parameter_count == 1
                && facts.params == [Ty::Int]
                && facts.vararg.is_none()
                && facts.ret.is_reference_array()
                && facts.ret.array_elem().is_some_and(Ty::is_nullable)
        }
    };
    valid.then_some(CompilerIntrinsic::ArrayFactory(kind))
}

fn kotlin_function(
    facts: &BuiltinFunctionDeclaration<'_>,
    compiler_builtin_owner: bool,
) -> Option<CompilerIntrinsic> {
    if !facts.package.matches("kotlin") || !plain(facts, facts.kind) {
        return None;
    }
    match (facts.name, facts.kind, facts.receiver, facts.params) {
        ("plus", FnKind::Extension, Some(receiver), [parameter])
            if compiler_builtin_owner
                && facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && facts.is_operator
                && receiver == Ty::nullable(Ty::String)
                && *parameter == Ty::nullable(Ty::obj("kotlin/Any"))
                && facts.ret == Ty::String =>
        {
            Some(CompilerIntrinsic::StringPlus)
        }
        ("toString", FnKind::Extension, Some(receiver), [])
            if facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && !facts.is_operator
                && receiver == Ty::nullable(Ty::obj("kotlin/Any"))
                && facts.ret == Ty::String =>
        {
            Some(CompilerIntrinsic::NullableAnyToString)
        }
        ("uintCompare", FnKind::TopLevel, None, [Ty::Int, Ty::Int])
        | ("ulongCompare", FnKind::TopLevel, None, [Ty::Long, Ty::Long])
            if facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && !facts.is_operator
                && !facts.is_infix
                && facts.ret == Ty::Int =>
        {
            Some(CompilerIntrinsic::UnsignedCompare {
                carrier: facts.params[0],
            })
        }
        ("assert", FnKind::TopLevel, None, [Ty::Boolean])
            if facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && !facts.is_operator
                && facts.ret == Ty::Unit =>
        {
            Some(CompilerIntrinsic::Assert {
                platform_default: crate::types::AssertionCompilation::Checked(
                    crate::types::AssertionMode::Runtime,
                ),
            })
        }
        ("assert", FnKind::TopLevel, None, [Ty::Boolean, message])
            if facts.type_parameter_count == 0
                && facts.vararg.is_none()
                && !facts.is_operator
                && facts.ret == Ty::Unit
                && function_shape(*message, 0, false)
                && message.fun_ret() == Some(Ty::obj("kotlin/Any")) =>
        {
            Some(CompilerIntrinsic::Assert {
                platform_default: crate::types::AssertionCompilation::Checked(
                    crate::types::AssertionMode::Runtime,
                ),
            })
        }
        ("enumValues", FnKind::TopLevel, None, [])
            if facts.type_parameter_count == 1
                && facts.vararg.is_none()
                && !facts.is_operator
                && facts.ret.is_reference_array()
                && facts
                    .ret
                    .array_elem()
                    .is_some_and(|element| element.is_ty_param()) =>
        {
            Some(CompilerIntrinsic::EnumValues)
        }
        ("enumValueOf", FnKind::TopLevel, None, [Ty::String])
            if facts.type_parameter_count == 1
                && facts.vararg.is_none()
                && !facts.is_operator
                && facts.ret.is_ty_param() =>
        {
            Some(CompilerIntrinsic::EnumValueOf)
        }
        _ => array_factory(facts),
    }
}

fn console(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if !facts.package.matches("kotlin/io")
        || !plain(facts, FnKind::TopLevel)
        || facts.receiver.is_some()
        || facts.type_parameter_count != 0
        || facts.vararg.is_some()
        || facts.is_operator
        || facts.ret != Ty::Unit
    {
        return None;
    }
    let parameter_is_printable = facts.params.first().is_some_and(|parameter| {
        matches!(
            *parameter,
            Ty::Boolean
                | Ty::Byte
                | Ty::Short
                | Ty::Int
                | Ty::Long
                | Ty::Float
                | Ty::Double
                | Ty::Char
                | Ty::String
        ) || *parameter == Ty::nullable(Ty::obj("kotlin/Any"))
            || *parameter == Ty::array(Ty::Char)
    });
    match (facts.name, facts.params.len()) {
        ("print", 1) if parameter_is_printable => Some(CompilerIntrinsic::Print),
        ("println", 0) => Some(CompilerIntrinsic::Println),
        ("println", 1) if parameter_is_printable => Some(CompilerIntrinsic::Println),
        _ => None,
    }
}

fn collection_or_text(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if !plain(facts, FnKind::Extension)
        || facts.type_parameter_count > 2
        || facts.vararg.is_some()
        || facts.is_operator
    {
        return None;
    }
    let receiver = facts.receiver?;
    if facts.package.matches("kotlin/text") && receiver == Ty::String {
        return match (facts.name, facts.params) {
            ("trimIndent", []) if facts.ret == Ty::String => Some(CompilerIntrinsic::TrimIndent),
            ("trimMargin", [Ty::String]) if facts.ret == Ty::String => {
                Some(CompilerIntrinsic::TrimMargin)
            }
            _ => None,
        };
    }
    let collection_receiver = receiver == receiver.non_null()
        && (receiver.is_array()
            || package_receiver(
                receiver,
                &[
                    "kotlin/collections/Collection",
                    "kotlin/collections/Iterable",
                    "kotlin/collections/List",
                    "kotlin/collections/Map",
                ],
            ));
    if !facts.package.matches("kotlin/collections")
        || !collection_receiver
        || !facts.params.is_empty()
    {
        return None;
    }
    match (facts.name, facts.ret) {
        ("isEmpty", Ty::Boolean) => Some(CompilerIntrinsic::IsEmpty),
        ("isNotEmpty", Ty::Boolean) => Some(CompilerIntrinsic::IsNotEmpty),
        ("count", Ty::Int) => Some(CompilerIntrinsic::Count),
        _ => None,
    }
}

/// `fun <T> Iterable<T>.toList(): List<T>`, the `kotlin.collections` extension whose receiver and
/// result name the declaration's one type parameter.
fn iterable_to_list(facts: &BuiltinFunctionDeclaration<'_>) -> bool {
    use crate::types::wk;
    let Some(receiver) = facts.receiver else {
        return false;
    };
    let [element] = receiver.type_args() else {
        return false;
    };
    facts.name == "toList"
        && facts.package == wk::kotlin_collections_package()
        && plain(facts, FnKind::Extension)
        && facts.params.is_empty()
        && facts.vararg.is_none()
        && !facts.is_operator
        && facts.type_parameter_count == 1
        && receiver == receiver.non_null()
        && receiver.obj_internal() == Some(wk::iterable())
        && element.is_ty_param()
        && facts.ret == Ty::obj_args("kotlin/collections/List", &[*element])
}

/// kotlinc's `WithIndexHandler.matchIterable`, over the complete stdlib declarations:
/// - `kotlin.collections`: `fun <T> Array<out T>.withIndex(): Iterable<IndexedValue<T>>`, each
///   primitive array's `fun IntArray.withIndex(): Iterable<IndexedValue<Int>>`, and
///   `fun <T> Iterable<T>.withIndex(): Iterable<IndexedValue<T>>`;
/// - `kotlin.text`: `fun CharSequence.withIndex(): Iterable<IndexedValue<Char>>`;
/// - `kotlin.sequences`: `fun <T> Sequence<T>.withIndex(): Sequence<IndexedValue<T>>`.
///
/// The result must wrap exactly the receiver's element in `IndexedValue`, so a same-named
/// extension with another result or element relation stays an ordinary call.
fn with_index(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    use crate::types::wk;
    if facts.name != wk::WITH_INDEX
        || !plain(facts, FnKind::Extension)
        || !facts.params.is_empty()
        || facts.vararg.is_some()
        || facts.is_operator
    {
        return None;
    }
    let receiver = facts.receiver?;
    if receiver != receiver.non_null() {
        return None;
    }
    // The receiver's own type parameter `T`, unprojected unless the declaration says otherwise.
    let generic_element = |argument: Ty| {
        (facts.type_parameter_count == 1 && argument.is_ty_param()).then_some(argument)
    };
    let class = receiver.obj_internal();
    let (element, container) = if facts.package == wk::kotlin_collections_package() {
        if receiver.is_reference_array() {
            let [argument] = receiver.type_args() else {
                return None;
            };
            let TyKind::OutProjection(element) = argument.kind() else {
                return None;
            };
            (generic_element(element)?, wk::iterable())
        } else if receiver.is_array() {
            if facts.type_parameter_count != 0 {
                return None;
            }
            (receiver.array_elem()?, wk::iterable())
        } else if class == Some(wk::iterable()) {
            let [element] = receiver.type_args() else {
                return None;
            };
            (generic_element(*element)?, wk::iterable())
        } else {
            return None;
        }
    } else if facts.package == wk::kotlin_text_package() {
        if class != Some(wk::char_sequence())
            || !receiver.type_args().is_empty()
            || facts.type_parameter_count != 0
        {
            return None;
        }
        (Ty::Char, wk::iterable())
    } else if facts.package == wk::kotlin_sequences_package() && class == Some(wk::sequence()) {
        let [element] = receiver.type_args() else {
            return None;
        };
        (generic_element(*element)?, wk::sequence())
    } else {
        return None;
    };
    let indexed = Ty::obj_args_name(wk::indexed_value(), &[element]);
    (facts.ret == Ty::obj_args_name(container, &[indexed])).then_some(CompilerIntrinsic::WithIndex)
}

fn kotlin_test(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if !facts.package.matches("kotlin/test")
        || !plain(facts, FnKind::TopLevel)
        || facts.name != "assertFailsWith"
        || facts.receiver.is_some()
        || facts.type_parameter_count != 1
        || facts.vararg.is_some()
        || facts.is_operator
        || !facts.ret.is_ty_param()
    {
        return None;
    }
    let block = match facts.params {
        [block] => *block,
        [message, block] if *message == Ty::String || *message == Ty::nullable(Ty::String) => {
            *block
        }
        _ => return None,
    };
    (function_shape(block, 0, false) && block.fun_ret() == Some(Ty::Unit))
        .then_some(CompilerIntrinsic::AssertFailsWith)
}

fn reflection(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    (facts.package.matches("kotlin/reflect")
        && facts.name == "typeOf"
        && plain(facts, FnKind::TopLevel)
        && facts.receiver.is_none()
        && facts.params.is_empty()
        && facts.type_parameter_count == 1
        && facts.vararg.is_none()
        && !facts.is_operator
        && facts.ret == Ty::obj("kotlin/reflect/KType"))
    .then_some(CompilerIntrinsic::TypeOf)
}

fn progression_builder(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if facts.kind != FnKind::Extension
        || facts.context_count != 0
        || facts.is_suspend
        || facts.is_operator
        || facts.type_parameter_count != 0
        || facts.vararg.is_some()
    {
        return None;
    }
    let receiver = facts.receiver?;
    let class = |ty: Ty, class: crate::types::wk::ProgressionClass| {
        ty.type_args().is_empty()
            && ty
                .obj_internal()
                .and_then(crate::types::wk::progression_class)
                == Some(class)
    };
    use crate::types::wk::ProgressionBuilder;
    use crate::types::wk::ProgressionClass::{Progression, Range};
    let integral = |ty: Ty| {
        matches!(
            ty,
            Ty::Byte
                | Ty::Short
                | Ty::Int
                | Ty::Long
                | Ty::Char
                | Ty::UByte
                | Ty::UShort
                | Ty::UInt
                | Ty::ULong
        )
    };
    match (
        crate::types::wk::progression_builder(facts.package, facts.name)?,
        facts.params,
    ) {
        (ProgressionBuilder::DownTo, [to])
            if facts.is_infix && integral(receiver) && integral(*to) =>
        {
            class(facts.ret, Progression).then_some(CompilerIntrinsic::RangeDownTo)
        }
        (ProgressionBuilder::Until, [to])
            if facts.is_infix && integral(receiver) && integral(*to) =>
        {
            class(facts.ret, Range).then_some(CompilerIntrinsic::RangeUntil)
        }
        (ProgressionBuilder::Step, [Ty::Int | Ty::Long])
            if facts.is_infix && class(receiver, Progression) && facts.ret == receiver =>
        {
            Some(CompilerIntrinsic::ProgressionStep)
        }
        (ProgressionBuilder::Reversed, [])
            if !facts.is_infix && class(receiver, Progression) && facts.ret == receiver =>
        {
            Some(CompilerIntrinsic::ProgressionReversed)
        }
        _ => None,
    }
}

/// `matchStdlibExtensionContainsCall`: an operator `contains` extension of a closed range with one
/// parameter.
fn closed_range_contains(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    use crate::types::wk;
    if facts.kind != FnKind::Extension
        || facts.name != "contains"
        || !facts.is_operator
        || facts.is_suspend
        || facts.is_infix
        || facts.ret != Ty::Boolean
        || facts.params.len() != 1
        || facts.context_count != 0
        || facts.vararg.is_some()
    {
        return None;
    }
    let receiver = facts.receiver?.obj_internal()?;
    let closed = receiver == wk::closed_range()
        || receiver == wk::closed_floating_point_range()
        || wk::progression_class(receiver) == Some(wk::ProgressionClass::Range);
    closed.then_some(CompilerIntrinsic::ClosedRangeContains)
}

fn coroutine(facts: &BuiltinFunctionDeclaration<'_>) -> Option<CompilerIntrinsic> {
    if facts.context_count != 0
        || facts.vararg.is_some()
        || facts.is_operator
        || facts.is_infix
        || facts.ret == Ty::Error
    {
        return None;
    }
    if facts.package.matches("kotlin/coroutines") {
        return match (facts.name, facts.kind, facts.receiver, facts.params) {
            ("startCoroutine", FnKind::Extension, Some(receiver), parameters)
                if facts.type_parameter_count >= 1
                    && !facts.is_suspend
                    && matches!(receiver.non_null().kind(), TyKind::Fun(signature)
                        if signature.context_count == 0
                            && signature.suspend
                            && parameters.len() == signature.params.len() + 1
                            && parameters[..signature.params.len()] == signature.params[..]
                            && parameters
                                .last()
                                .copied()
                                .and_then(continuation_argument)
                                == Some(signature.ret))
                    && facts.ret == Ty::Unit =>
            {
                Some(CompilerIntrinsic::StartCoroutine)
            }
            _ => None,
        };
    }
    if facts.package.matches("kotlin/coroutines/intrinsics") {
        return match (facts.name, facts.kind, facts.receiver, facts.params) {
            ("suspendCoroutineUninterceptedOrReturn", FnKind::TopLevel, None, [block])
                if facts.type_parameter_count == 1
                    && facts.is_suspend
                    && function_shape(*block, 1, false)
                    && block.fun_ret().is_some_and(|ret| {
                        ret.is_nullable() && ret.non_null() == Ty::obj("kotlin/Any")
                    })
                    && block
                        .fun_params()
                        .and_then(|params| params.first().copied())
                        .and_then(continuation_argument)
                        == Some(facts.ret) =>
            {
                Some(CompilerIntrinsic::SuspendCoroutineUninterceptedOrReturn)
            }
            _ => None,
        };
    }
    None
}

/// `fun <T : Comparable<*>> compareValues(a: T?, b: T?): Int` of `kotlin.comparisons`: both
/// parameters are the nullable form of the declaration's one type parameter, whose bound is
/// `Comparable<*>`.
fn compare_values(facts: &BuiltinFunctionDeclaration<'_>) -> bool {
    let [left, right] = facts.params else {
        return false;
    };
    let value = left.non_null();
    facts.name == "compareValues"
        && facts.package.matches("kotlin/comparisons")
        && plain(facts, FnKind::TopLevel)
        && facts.receiver.is_none()
        && facts.vararg.is_none()
        && !facts.is_operator
        && facts.type_parameter_count == 1
        && left == right
        && *left == Ty::nullable(value)
        && value.is_ty_param()
        && value
            .ty_param_bound()
            .and_then(Ty::obj_internal)
            .is_some_and(|bound| bound.matches("kotlin/Comparable"))
        && facts.ret == Ty::Int
}

fn function_realization_with_stdlib_owner(
    facts: BuiltinFunctionDeclaration<'_>,
    compiler_builtin_owner: bool,
) -> Option<CompilerIntrinsic> {
    if let Some(intrinsic) = with_index(&facts) {
        Some(intrinsic)
    } else if compare_values(&facts) {
        Some(CompilerIntrinsic::CompareValues)
    } else if iterable_to_list(&facts) {
        Some(CompilerIntrinsic::IterableToList)
    } else if facts.package.matches("kotlin") {
        kotlin_function(&facts, compiler_builtin_owner)
    } else if facts.package.matches("kotlin/io") {
        console(&facts)
    } else if facts.package.matches("kotlin/collections") || facts.package.matches("kotlin/text") {
        collection_or_text(&facts)
    } else if facts.package.matches("kotlin/coroutines")
        || facts.package.matches("kotlin/coroutines/intrinsics")
    {
        coroutine(&facts)
    } else if facts.package.matches("kotlin/test") {
        kotlin_test(&facts)
    } else if facts.package.matches("kotlin/reflect") {
        reflection(&facts)
    } else if facts.package == crate::types::wk::kotlin_ranges_package() {
        progression_builder(&facts).or_else(|| {
            compiler_builtin_owner
                .then(|| closed_range_contains(&facts))
                .flatten()
        })
    } else {
        None
    }
}

pub(crate) fn function_realization(
    facts: BuiltinFunctionDeclaration<'_>,
) -> Option<CompilerIntrinsic> {
    function_realization_with_stdlib_owner(facts, true)
}

/// Attach the common rule to an already-normalized provider callable without reopening provider
/// metadata or inspecting a physical descriptor.
pub(crate) fn normalized_function_realization(
    package: TypeName,
    name: &str,
    function: &FunctionInfo,
) -> Option<CompilerIntrinsic> {
    normalized_function_realization_with_stdlib_owner(
        package,
        name,
        function,
        true,
        Some(crate::types::type_name("kotlin/collections/ArrayList")),
    )
}

fn normalized_function_realization_with_stdlib_owner(
    package: TypeName,
    name: &str,
    function: &FunctionInfo,
    compiler_builtin_owner: bool,
    array_list_classifier: Option<TypeName>,
) -> Option<CompilerIntrinsic> {
    let params = function.semantic_params();
    let generic = function.generic_sig.as_ref();
    let facts = BuiltinFunctionDeclaration {
        package,
        name,
        kind: function.kind,
        receiver: function.semantic_receiver(),
        params: params.as_ref(),
        ret: generic.map_or(function.callable.ret, |signature| signature.ret),
        context_count: function.context_count,
        type_parameter_count: generic.map_or(0, |signature| signature.formals.len()),
        vararg: function.call_sig.vararg_index,
        is_suspend: function.flags.suspend,
        is_operator: function.flags.operator,
        is_infix: function.flags.infix,
    };
    if compiler_builtin_owner {
        if let Some(plan) = list_storage_construction(&facts, function, array_list_classifier)
            .or_else(|| array_view_construction(&facts, function))
        {
            return Some(CompilerIntrinsic::ListStorageConstruction(plan));
        }
        return function_realization(facts);
    }
    function_realization_with_stdlib_owner(facts, false)
}

/// Authenticate the complete generic declaration while the provider still owns it. In particular,
/// an array substituted for a singleton's T must not acquire the packed-elements representation.
fn list_storage_construction(
    facts: &BuiltinFunctionDeclaration<'_>,
    function: &FunctionInfo,
    array_list_classifier: Option<TypeName>,
) -> Option<crate::libraries::ListStorageConstruction> {
    use crate::libraries::{GenericReturnPolicy, ListStorageConstruction};

    if !facts.package.matches("kotlin/collections")
        || !plain(facts, FnKind::TopLevel)
        || facts.receiver.is_some()
        || facts.is_operator
        || function.flags.reified
        || function.flags.is_abstract
        || !function.call_sig.reified_type_parameter_ordinals.is_empty()
        || function.call_sig.vararg != facts.vararg.is_some()
        || function
            .call_sig
            .param_defaults
            .iter()
            .any(|default| *default)
    {
        return None;
    }
    let signature = function.generic_sig.as_ref()?;
    let [formal] = signature.formals.as_slice() else {
        return None;
    };
    let [bounds] = signature.formal_bounds.as_slice() else {
        return None;
    };
    let implicit_bound = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    if !(bounds.is_empty() || bounds.as_slice() == [implicit_bound])
        || signature.return_policy != GenericReturnPolicy::Exact
        || signature.receiver.is_some()
    {
        return None;
    }
    let element = Ty::ty_param(formal, implicit_bound);
    let readonly = facts.ret == Ty::obj_args("kotlin/collections/List", &[element]);
    let mutable = facts.ret == Ty::obj_args("kotlin/collections/MutableList", &[element]);
    let array_list = array_list_classifier
        .is_some_and(|classifier| facts.ret == Ty::obj_args_name(classifier, &[element]));
    let empty = facts.params.is_empty() && facts.vararg.is_none();
    let packed = facts.params == [Ty::obj_args("kotlin/Array", &[Ty::out_projection(element)])]
        && facts.vararg == Some(0);
    match facts.name {
        "emptyList" if readonly && empty => Some(ListStorageConstruction::ReadonlyEmpty),
        "listOf" if readonly && empty => Some(ListStorageConstruction::ReadonlyEmpty),
        "listOf" if readonly && facts.params == [element] && facts.vararg.is_none() => {
            Some(ListStorageConstruction::ReadonlySingleton)
        }
        "listOf" if readonly && packed => Some(ListStorageConstruction::ReadonlyPacked),
        "mutableListOf" if mutable && empty => Some(ListStorageConstruction::MutableEmpty),
        "mutableListOf" if mutable && packed => Some(ListStorageConstruction::MutablePacked),
        "arrayListOf" if array_list && empty => Some(ListStorageConstruction::MutableEmpty),
        "arrayListOf" if array_list && packed => Some(ListStorageConstruction::MutablePacked),
        _ => None,
    }
}

/// The read-only list view of an array: the extension on `Array<out T>` that answers `List<T>`
/// with no parameter, authenticated by its complete generic declaration like the factories above.
fn array_view_construction(
    facts: &BuiltinFunctionDeclaration<'_>,
    function: &FunctionInfo,
) -> Option<crate::libraries::ListStorageConstruction> {
    use crate::libraries::{GenericReturnPolicy, ListStorageConstruction};

    if facts.name != "asList"
        || !facts.package.matches("kotlin/collections")
        || !plain(facts, FnKind::Extension)
        || !facts.params.is_empty()
        || facts.vararg.is_some()
        || facts.is_operator
        || function.flags.reified
        || function.flags.is_abstract
        || !function.call_sig.reified_type_parameter_ordinals.is_empty()
    {
        return None;
    }
    let signature = function.generic_sig.as_ref()?;
    let [formal] = signature.formals.as_slice() else {
        return None;
    };
    let [bounds] = signature.formal_bounds.as_slice() else {
        return None;
    };
    let implicit_bound = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    if !(bounds.is_empty() || bounds.as_slice() == [implicit_bound])
        || signature.return_policy != GenericReturnPolicy::Exact
    {
        return None;
    }
    let element = Ty::ty_param(formal, implicit_bound);
    (facts.receiver == Some(Ty::obj_args("kotlin/Array", &[Ty::out_projection(element)]))
        && facts.ret == Ty::obj_args("kotlin/collections/List", &[element]))
    .then_some(ListStorageConstruction::ReadonlyArrayView)
}

/// Attach a semantic language role to an already-normalized provider callable. Unlike a compiler
/// intrinsic this is consumed by every backend and remains tied to the selected declaration.
pub(crate) fn normalized_function_semantic_role(
    package: TypeName,
    name: &str,
    function: &FunctionInfo,
) -> Option<crate::types::SemanticCallRole> {
    let params = function.semantic_params();
    let generic = function.generic_sig.as_ref();
    let facts = BuiltinFunctionDeclaration {
        package,
        name,
        kind: function.kind,
        receiver: function.semantic_receiver(),
        params: params.as_ref(),
        ret: generic.map_or(function.callable.ret, |signature| signature.ret),
        context_count: function.context_count,
        type_parameter_count: generic.map_or(0, |signature| signature.formals.len()),
        vararg: function.call_sig.vararg_index,
        is_suspend: function.flags.suspend,
        is_operator: function.flags.operator,
        is_infix: function.flags.infix,
    };
    function_semantic_role(&facts)
        .or_else(|| {
            crate::libraries::intrinsic_const_numeric::function_operation(
                &facts,
                &function.callable.annotations,
            )
            .map(crate::types::SemanticCallRole::IntrinsicConstNumeric)
        })
        .or_else(|| {
            crate::libraries::intrinsic_const_string::function_operation(&facts)
                .map(crate::types::SemanticCallRole::IntrinsicConstString)
        })
}

/// `IndicesHandler`'s `matchIterable`: the read-only `indices: IntRange` extension of
/// `kotlin.collections` on an array (`Array<out T>` or a primitive array) or on `Collection<*>`,
/// and of `kotlin.text` on `CharSequence`.
fn indices(facts: &BuiltinPropertyDeclaration<'_>) -> Option<CompilerIntrinsic> {
    use crate::libraries::IndicesReceiver;
    use crate::types::wk;
    if facts.name != wk::INDICES
        || facts.kind != PropKind::Extension
        || facts.context_count != 0
        || facts.mutable
        || facts.ty.obj_internal() != Some(wk::int_range())
    {
        return None;
    }
    let receiver = facts.receiver?;
    let receiver = (receiver == receiver.non_null()).then_some(receiver)?;
    let generic = facts.type_parameter_count;
    let kind = if facts.package == wk::kotlin_collections_package() {
        let arguments: Vec<TyKind> = receiver
            .type_args()
            .iter()
            .map(|argument| argument.kind())
            .collect();
        match arguments.as_slice() {
            [TyKind::OutProjection(element)] if receiver.is_reference_array() => {
                (generic == 1 && element.is_ty_param()).then_some(IndicesReceiver::Array)?
            }
            // kotlinc's `isPrimitiveArray()`, and `isUnsignedArray()` under the JVM backend's
            // `optimizeLoopsOverUnsignedArrays`: an unsigned array's `size` is its value class's.
            [] if receiver.is_array() && generic == 0 => IndicesReceiver::Array,
            [TyKind::StarProjection(_)]
                if receiver.obj_internal() == Some(wk::collection()) && generic == 0 =>
            {
                IndicesReceiver::Collection
            }
            _ => return None,
        }
    } else if facts.package == wk::kotlin_text_package()
        && receiver.obj_internal() == Some(wk::char_sequence())
        && receiver.type_args().is_empty()
        && generic == 0
    {
        IndicesReceiver::CharSequence
    } else {
        return None;
    };
    Some(CompilerIntrinsic::Indices(kind))
}

pub(crate) fn property_realization(
    facts: BuiltinPropertyDeclaration<'_>,
) -> Option<CompilerIntrinsic> {
    if let Some(indices) = indices(&facts) {
        return Some(indices);
    }
    if crate::libraries::intrinsic_const_character::is_character_code(&facts) {
        return Some(CompilerIntrinsic::CharCode);
    }
    if facts.context_count != 0 || facts.type_parameter_count != 0 || facts.mutable {
        return None;
    }
    match (
        facts.package,
        facts.name,
        facts.kind,
        facts.receiver,
        facts.ty,
    ) {
        (package, "COROUTINE_SUSPENDED", PropKind::TopLevel, None, ty)
            if package.matches("kotlin/coroutines/intrinsics") && ty == Ty::obj("kotlin/Any") =>
        {
            Some(CompilerIntrinsic::CoroutineSuspended)
        }
        (package, "coroutineContext", PropKind::TopLevel, None, ty)
            if package.matches("kotlin/coroutines")
                && ty == Ty::obj("kotlin/coroutines/CoroutineContext") =>
        {
            Some(CompilerIntrinsic::CoroutineContext)
        }
        _ => None,
    }
}

pub(crate) fn normalized_property_realization(
    package: TypeName,
    name: &str,
    property: &PropertyInfo,
) -> Option<CompilerIntrinsic> {
    property_realization(BuiltinPropertyDeclaration {
        package,
        name,
        kind: property.kind,
        receiver: property.receiver,
        ty: property.ty,
        context_count: property.context_count,
        type_parameter_count: property.formals.len(),
        mutable: property.setter.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::builtin_declaration::BuiltinFunctionDeclaration;
    use crate::types::type_name;

    fn normalized_function_realization_with_stdlib_owner(
        package: TypeName,
        name: &str,
        function: &FunctionInfo,
        compiler_builtin_owner: bool,
    ) -> Option<CompilerIntrinsic> {
        super::normalized_function_realization_with_stdlib_owner(
            package,
            name,
            function,
            compiler_builtin_owner,
            Some(type_name("kotlin/collections/ArrayList")),
        )
    }

    fn storage_factory(name: &str, container: &str, packed: bool, singleton: bool) -> FunctionInfo {
        use crate::libraries::{CallSig, GenericSig, LibraryCallable};
        let formal = Ty::ty_param("storage-element", Ty::nullable(Ty::obj("kotlin/Any")));
        let params = if packed {
            vec![Ty::obj_args("kotlin/Array", &[Ty::out_projection(formal)])]
        } else if singleton {
            vec![formal]
        } else {
            vec![]
        };
        let ret = Ty::obj_args(container, &[formal]);
        let generic = GenericSig {
            formals: vec!["storage-element".into()],
            formal_bounds: vec![vec![]],
            receiver: None,
            params: params.clone(),
            ret,
            return_policy: Default::default(),
        };
        let mut callable =
            LibraryCallable::library("kotlin/collections", name, params.clone(), ret, ret, "");
        callable.generic_sig = Some(crate::shared::Shared::from(generic.clone()));
        let mut function = FunctionInfo::plain(FnKind::TopLevel, None, callable);
        function.generic_sig = Some(generic);
        function.call_sig = CallSig::metadata_member(
            params.len(),
            vec!["elements".into(); params.len()],
            vec![false; params.len()],
            packed.then_some(0),
        );
        function
    }

    fn array_extension(name: &str, receiver: &str, container: &str) -> FunctionInfo {
        use crate::libraries::{CallSig, GenericSig, LibraryCallable};
        let formal = Ty::ty_param("view-element", Ty::nullable(Ty::obj("kotlin/Any")));
        let receiver = Ty::obj_args(receiver, &[Ty::out_projection(formal)]);
        let ret = Ty::obj_args(container, &[formal]);
        let generic = GenericSig {
            formals: vec!["view-element".into()],
            formal_bounds: vec![vec![]],
            receiver: Some(receiver),
            params: vec![],
            ret,
            return_policy: Default::default(),
        };
        let mut callable =
            LibraryCallable::library("kotlin/collections", name, vec![receiver], ret, ret, "");
        callable.generic_sig = Some(crate::shared::Shared::from(generic.clone()));
        let mut function = FunctionInfo::plain(FnKind::Extension, Some(receiver), callable);
        function.generic_sig = Some(generic);
        function.call_sig = CallSig::metadata_member(0, vec![], vec![], None);
        function
    }

    #[test]
    fn an_array_list_view_is_a_declaration_owned_plan() {
        let package = type_name("kotlin/collections");
        let function = array_extension("asList", "kotlin/Array", "kotlin/collections/List");
        assert_eq!(
            normalized_function_realization_with_stdlib_owner(package, "asList", &function, true)
                .map(|operation| format!("{operation:?}")),
            Some("ListStorageConstruction(ReadonlyArrayView)".to_string())
        );
        assert_eq!(
            normalized_function_realization_with_stdlib_owner(package, "asList", &function, false),
            None
        );
        // Another receiver, another result, or another name is an ordinary declaration.
        for other in [
            array_extension("asList", "kotlin/Array", "kotlin/collections/MutableList"),
            array_extension(
                "asList",
                "kotlin/collections/List",
                "kotlin/collections/List",
            ),
            array_extension("toList", "kotlin/Array", "kotlin/collections/List"),
        ] {
            let name = other.callable.name.to_string();
            assert_eq!(
                normalized_function_realization_with_stdlib_owner(package, &name, &other, true),
                None,
                "{name}"
            );
        }
    }

    #[test]
    fn list_storage_construction_is_a_declaration_owned_plan() {
        for (name, container, packed, singleton, expected) in [
            (
                "emptyList",
                "kotlin/collections/List",
                false,
                false,
                "ReadonlyEmpty",
            ),
            (
                "listOf",
                "kotlin/collections/List",
                false,
                false,
                "ReadonlyEmpty",
            ),
            (
                "listOf",
                "kotlin/collections/List",
                false,
                true,
                "ReadonlySingleton",
            ),
            (
                "listOf",
                "kotlin/collections/List",
                true,
                false,
                "ReadonlyPacked",
            ),
            (
                "mutableListOf",
                "kotlin/collections/MutableList",
                false,
                false,
                "MutableEmpty",
            ),
            (
                "mutableListOf",
                "kotlin/collections/MutableList",
                true,
                false,
                "MutablePacked",
            ),
            (
                "arrayListOf",
                "kotlin/collections/ArrayList",
                false,
                false,
                "MutableEmpty",
            ),
            (
                "arrayListOf",
                "kotlin/collections/ArrayList",
                true,
                false,
                "MutablePacked",
            ),
        ] {
            let function = storage_factory(name, container, packed, singleton);
            let package = type_name("kotlin/collections");
            let actual =
                normalized_function_realization_with_stdlib_owner(package, name, &function, true);
            assert_eq!(
                actual.map(|operation| format!("{operation:?}")),
                Some(format!("ListStorageConstruction({expected})")),
                "{name} packed={packed} singleton={singleton}",
            );
            assert_eq!(
                normalized_function_realization_with_stdlib_owner(package, name, &function, false),
                None
            );
        }
    }

    #[test]
    fn list_storage_construction_rejects_incomplete_or_changed_generic_contracts() {
        type ContractChange = fn(&mut FunctionInfo);
        let cases: &[(&str, ContractChange)] = &[
            ("missing generic declaration", |f| f.generic_sig = None),
            ("additional formal", |f| {
                f.generic_sig.as_mut().unwrap().formals.push("other".into())
            }),
            ("missing full bounds", |f| {
                f.generic_sig.as_mut().unwrap().formal_bounds.clear()
            }),
            ("non-default bound", |f| {
                f.generic_sig.as_mut().unwrap().formal_bounds[0] = vec![Ty::obj("kotlin/Number")]
            }),
            ("extra bound", |f| {
                f.generic_sig.as_mut().unwrap().formal_bounds[0] = vec![
                    Ty::nullable(Ty::obj("kotlin/Any")),
                    Ty::obj("kotlin/Number"),
                ]
            }),
            ("different result formal", |f| {
                f.generic_sig.as_mut().unwrap().ret = Ty::obj_args(
                    "kotlin/collections/List",
                    &[Ty::ty_param("other", Ty::nullable(Ty::obj("kotlin/Any")))],
                )
            }),
            ("nullable result", |f| {
                let g = f.generic_sig.as_mut().unwrap();
                g.ret = Ty::nullable(g.ret);
            }),
            ("different collection", |f| {
                f.generic_sig.as_mut().unwrap().ret = Ty::obj("kotlin/collections/Set")
            }),
            ("flexible return policy", |f| {
                f.generic_sig.as_mut().unwrap().return_policy =
                    crate::libraries::GenericReturnPolicy::FlexibleReference
            }),
            ("nullable packed array", |f| {
                let g = f.generic_sig.as_mut().unwrap();
                g.params[0] = Ty::nullable(g.params[0]);
            }),
            ("invariant packed array", |f| {
                let g = f.generic_sig.as_mut().unwrap();
                let element = g.ret.type_args()[0];
                g.params[0] = Ty::obj_args("kotlin/Array", &[element]);
            }),
            ("different packed element", |f| {
                f.generic_sig.as_mut().unwrap().params[0] =
                    Ty::obj_args("kotlin/Array", &[Ty::out_projection(Ty::String)])
            }),
            ("additional value parameter", |f| {
                f.generic_sig.as_mut().unwrap().params.push(Ty::Int)
            }),
            ("missing vararg marker", |f| {
                f.call_sig.vararg = false;
                f.call_sig.vararg_index = None;
            }),
            ("wrong vararg position", |f| {
                f.call_sig.vararg_index = Some(1)
            }),
            ("inconsistent vararg marker", |f| f.call_sig.vararg = false),
            ("defaulted parameter", |f| {
                f.call_sig.param_defaults = vec![true].into()
            }),
            ("receiver", |f| f.receiver = Some(Ty::String)),
            ("generic receiver", |f| {
                f.generic_sig.as_mut().unwrap().receiver = Some(Ty::String)
            }),
            ("member", |f| f.kind = FnKind::Member),
            ("context", |f| f.context_count = 1),
            ("suspend", |f| f.flags.suspend = true),
            ("operator", |f| f.flags.operator = true),
            ("infix", |f| f.flags.infix = true),
            ("abstract", |f| f.flags.is_abstract = true),
            ("reified flag", |f| f.flags.reified = true),
            ("reified formal", |f| {
                f.call_sig.reified_type_parameter_ordinals.push(0)
            }),
        ];
        for &(label, change) in cases {
            let mut function = storage_factory("listOf", "kotlin/collections/List", true, false);
            change(&mut function);
            assert_eq!(
                normalized_function_realization_with_stdlib_owner(
                    type_name("kotlin/collections"),
                    "listOf",
                    &function,
                    true
                ),
                None,
                "{label}"
            );
        }
        let function = storage_factory("listOf", "kotlin/collections/List", true, false);
        assert_eq!(
            normalized_function_realization_with_stdlib_owner(
                type_name("other/collections"),
                "listOf",
                &function,
                true
            ),
            None
        );
        assert_eq!(
            normalized_function_realization_with_stdlib_owner(
                type_name("kotlin/collections"),
                "otherFactory",
                &function,
                true
            ),
            None
        );
    }

    fn string_plus<'a>(params: &'a [Ty], ret: Ty) -> BuiltinFunctionDeclaration<'a> {
        BuiltinFunctionDeclaration {
            package: type_name("kotlin"),
            name: "plus",
            kind: FnKind::Extension,
            receiver: Some(Ty::nullable(Ty::String)),
            params,
            ret,
            context_count: 0,
            type_parameter_count: 0,
            vararg: None,
            is_suspend: false,
            is_operator: true,
            is_infix: false,
        }
    }

    #[test]
    fn same_spelling_needs_the_complete_declaration() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        assert_eq!(
            function_realization_with_stdlib_owner(string_plus(&[any], Ty::String), false),
            None
        );
        assert_eq!(
            function_realization(string_plus(&[any], Ty::String)),
            Some(CompilerIntrinsic::StringPlus)
        );
        assert_eq!(
            function_realization(string_plus(&[Ty::Int], Ty::String)),
            None
        );
        assert_eq!(function_realization(string_plus(&[any], Ty::Int)), None);
        let non_operator_params = [any];
        let mut non_operator = string_plus(&non_operator_params, Ty::String);
        non_operator.is_operator = false;
        assert_eq!(function_realization(non_operator), None);
    }

    #[test]
    fn range_membership_requires_a_boolean_stdlib_operator() {
        let declaration = |ret| BuiltinFunctionDeclaration {
            package: crate::types::wk::kotlin_ranges_package(),
            name: "contains",
            kind: FnKind::Extension,
            receiver: Some(Ty::obj("kotlin/ranges/IntRange")),
            params: &[Ty::Byte],
            ret,
            context_count: 0,
            type_parameter_count: 0,
            vararg: None,
            is_suspend: false,
            is_operator: true,
            is_infix: false,
        };
        assert_eq!(
            function_realization_with_stdlib_owner(declaration(Ty::Boolean), true),
            Some(CompilerIntrinsic::ClosedRangeContains)
        );
        assert_eq!(
            function_realization_with_stdlib_owner(declaration(Ty::Boolean), false),
            None
        );
        assert_eq!(
            function_realization_with_stdlib_owner(declaration(Ty::Int), true),
            None
        );
        let mut suspend = declaration(Ty::Boolean);
        suspend.is_suspend = true;
        assert_eq!(function_realization(suspend), None);
    }

    #[test]
    fn reference_array_factory_matches_the_metadata_vararg_projection() {
        let type_parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let parameter = Ty::obj_args("kotlin/Array", &[Ty::out_projection(type_parameter)]);
        let result = Ty::obj_args("kotlin/Array", &[type_parameter]);
        let declaration = |params| BuiltinFunctionDeclaration {
            package: type_name("kotlin"),
            name: "arrayOf",
            kind: FnKind::TopLevel,
            receiver: None,
            params,
            ret: result,
            context_count: 0,
            type_parameter_count: 1,
            vararg: Some(0),
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        };

        assert_eq!(
            function_realization(declaration(std::slice::from_ref(&parameter))),
            Some(CompilerIntrinsic::ArrayFactory(
                ArrayFactoryKind::ReferenceVararg
            ))
        );

        let invariant_parameter = Ty::obj_args("kotlin/Array", &[type_parameter]);
        assert_eq!(
            function_realization(declaration(std::slice::from_ref(&invariant_parameter))),
            None,
            "an ordinary same-named Array<T> parameter is not the builtin vararg declaration"
        );
    }

    fn enum_entries<'a>(params: &'a [Ty], ret: Ty) -> BuiltinFunctionDeclaration<'a> {
        BuiltinFunctionDeclaration {
            package: type_name("kotlin/enums"),
            name: "enumEntries",
            kind: FnKind::TopLevel,
            receiver: None,
            params,
            ret,
            context_count: 0,
            type_parameter_count: 1,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        }
    }

    #[test]
    fn enum_entries_shape_has_no_realization_without_its_public_identity() {
        let parameter = Ty::ty_param("T", Ty::obj("kotlin/Enum"));
        let result = Ty::obj_args("kotlin/enums/EnumEntries", &[parameter]);
        assert_eq!(
            function_realization(enum_entries(&[], result)),
            None,
            "the zero-argument shape is not the stdlib declaration"
        );
        let array = [Ty::array(parameter)];
        assert_eq!(
            function_realization(enum_entries(&array, result)),
            None,
            "the array overload is an ordinary function"
        );
        let mut same_shape = FunctionInfo::plain(
            FnKind::TopLevel,
            None,
            crate::libraries::LibraryCallable::library(
                type_name("kotlin/enums/EnumEntriesKt"),
                "enumEntries",
                Vec::new(),
                result,
                result,
                "",
            ),
        );
        same_shape.generic_sig = Some(crate::libraries::GenericSig {
            formals: vec![crate::types::TyParamName::new("T")],
            formal_bounds: vec![vec![Ty::obj("kotlin/Enum")]],
            receiver: None,
            params: Vec::new(),
            ret: result,
            return_policy: Default::default(),
        });
        same_shape.flags.reified = true;
        assert_eq!(
            normalized_function_realization(type_name("kotlin/enums"), "enumEntries", &same_shape),
            None,
            "normalized package overloads do not acquire the intrinsic from shape"
        );
    }

    #[test]
    fn type_of_requires_the_exact_reflection_declaration_shape() {
        let declaration = |package, result| BuiltinFunctionDeclaration {
            package,
            name: "typeOf",
            kind: FnKind::TopLevel,
            receiver: None,
            params: &[],
            ret: result,
            context_count: 0,
            type_parameter_count: 1,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        };

        assert_eq!(
            function_realization(declaration(
                type_name("kotlin/reflect"),
                Ty::obj("kotlin/reflect/KType")
            )),
            Some(CompilerIntrinsic::TypeOf)
        );
        assert_eq!(
            function_realization(declaration(
                type_name("example/reflection"),
                Ty::obj("kotlin/reflect/KType")
            )),
            None
        );
        assert_eq!(
            function_realization(declaration(type_name("kotlin/reflect"), Ty::String)),
            None
        );
    }

    fn with_index_declaration<'a>(
        package: &str,
        receiver: Ty,
        type_parameter_count: usize,
        ret: Ty,
    ) -> BuiltinFunctionDeclaration<'a> {
        BuiltinFunctionDeclaration {
            package: type_name(package),
            name: "withIndex",
            kind: FnKind::Extension,
            receiver: Some(receiver),
            params: &[],
            ret,
            context_count: 0,
            type_parameter_count,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        }
    }

    fn to_list_declaration<'a>(
        name: &'a str,
        receiver: Ty,
        type_parameter_count: usize,
        ret: Ty,
    ) -> BuiltinFunctionDeclaration<'a> {
        BuiltinFunctionDeclaration {
            name,
            ..with_index_declaration("kotlin/collections", receiver, type_parameter_count, ret)
        }
    }

    /// Only `fun <T> Iterable<T>.toList(): List<T>` is the snapshot a target may answer itself:
    /// not the array, map or sequence overloads, another name, or a result that is not the
    /// read-only list of the receiver's own element.
    #[test]
    fn iterable_to_list_matches_only_the_complete_iterable_declaration() {
        let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let iterable = Ty::obj_args("kotlin/collections/Iterable", &[t]);
        let list = Ty::obj_args("kotlin/collections/List", &[t]);
        assert_eq!(
            function_realization(to_list_declaration("toList", iterable, 1, list)),
            Some(CompilerIntrinsic::IterableToList)
        );
        for other in [
            to_list_declaration("toMutableList", iterable, 1, list),
            to_list_declaration(
                "toList",
                iterable,
                1,
                Ty::obj_args("kotlin/collections/MutableList", &[t]),
            ),
            to_list_declaration(
                "toList",
                Ty::obj_args("kotlin/Array", &[Ty::out_projection(t)]),
                1,
                list,
            ),
            to_list_declaration(
                "toList",
                Ty::obj_args("kotlin/collections/Iterable", &[Ty::Int]),
                0,
                Ty::obj_args("kotlin/collections/List", &[Ty::Int]),
            ),
            to_list_declaration("toList", Ty::nullable(iterable), 1, list),
            BuiltinFunctionDeclaration {
                package: type_name("kotlin/sequences"),
                ..to_list_declaration("toList", iterable, 1, list)
            },
        ] {
            assert_ne!(
                function_realization(other),
                Some(CompilerIntrinsic::IterableToList)
            );
        }
    }

    fn compare_values_declaration<'a>(
        name: &'a str,
        params: &'a [Ty],
        type_parameter_count: usize,
        ret: Ty,
    ) -> BuiltinFunctionDeclaration<'a> {
        BuiltinFunctionDeclaration {
            package: type_name("kotlin/comparisons"),
            name,
            kind: FnKind::TopLevel,
            receiver: None,
            params,
            ret,
            context_count: 0,
            type_parameter_count,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        }
    }

    /// Only `fun <T : Comparable<*>> compareValues(a: T?, b: T?): Int` is the order a target may
    /// answer for two scalars itself: not a same-named function of another package, name, bound,
    /// nullability, arity or result.
    #[test]
    fn compare_values_matches_only_the_complete_declaration() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let comparable = Ty::obj_args("kotlin/Comparable", &[Ty::star_projection(any)]);
        let t = Ty::ty_param("T", comparable);
        let nullable = Ty::nullable(t);
        assert_eq!(
            function_realization(compare_values_declaration(
                "compareValues",
                &[nullable, nullable],
                1,
                Ty::Int
            )),
            Some(CompilerIntrinsic::CompareValues)
        );
        let unbounded = Ty::nullable(Ty::ty_param("T", any));
        for other in [
            compare_values_declaration("maxOf", &[nullable, nullable], 1, Ty::Int),
            compare_values_declaration("compareValues", &[t, t], 1, Ty::Int),
            compare_values_declaration("compareValues", &[nullable, t], 1, Ty::Int),
            compare_values_declaration("compareValues", &[unbounded, unbounded], 1, Ty::Int),
            compare_values_declaration(
                "compareValues",
                &[nullable, nullable, nullable],
                1,
                Ty::Int,
            ),
            compare_values_declaration("compareValues", &[nullable, nullable], 1, Ty::Long),
            compare_values_declaration(
                "compareValues",
                &[Ty::nullable(comparable), Ty::nullable(comparable)],
                0,
                Ty::Int,
            ),
            BuiltinFunctionDeclaration {
                package: type_name("kotlin/collections"),
                ..compare_values_declaration("compareValues", &[nullable, nullable], 1, Ty::Int)
            },
            BuiltinFunctionDeclaration {
                kind: FnKind::Extension,
                receiver: Some(nullable),
                ..compare_values_declaration("compareValues", &[nullable, nullable], 1, Ty::Int)
            },
        ] {
            assert_ne!(
                function_realization(other),
                Some(CompilerIntrinsic::CompareValues)
            );
        }
    }

    fn indexed(container: &str, element: Ty) -> Ty {
        Ty::obj_args(
            container,
            &[Ty::obj_args("kotlin/collections/IndexedValue", &[element])],
        )
    }

    #[test]
    fn with_index_matches_each_stdlib_overload_completely() {
        let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let iterable = "kotlin/collections/Iterable";
        let sequence = "kotlin/sequences/Sequence";
        for declaration in [
            with_index_declaration(
                "kotlin/collections",
                Ty::obj_args("kotlin/Array", &[Ty::out_projection(t)]),
                1,
                indexed(iterable, t),
            ),
            with_index_declaration(
                "kotlin/collections",
                Ty::array(Ty::Int),
                0,
                indexed(iterable, Ty::Int),
            ),
            with_index_declaration(
                "kotlin/collections",
                Ty::obj_args(iterable, &[t]),
                1,
                indexed(iterable, t),
            ),
            with_index_declaration(
                "kotlin/text",
                Ty::obj("kotlin/CharSequence"),
                0,
                indexed(iterable, Ty::Char),
            ),
            with_index_declaration(
                "kotlin/sequences",
                Ty::obj_args(sequence, &[t]),
                1,
                indexed(sequence, t),
            ),
        ] {
            assert_eq!(
                function_realization(declaration),
                Some(CompilerIntrinsic::WithIndex)
            );
        }
    }

    #[test]
    fn a_same_spelled_with_index_with_another_signature_has_no_realization() {
        let t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let iterable = "kotlin/collections/Iterable";
        let sequence = "kotlin/sequences/Sequence";
        let generic_iterable = Ty::obj_args(iterable, &[t]);
        for (declaration, why) in [
            (
                with_index_declaration("example", generic_iterable, 1, indexed(iterable, t)),
                "a repository package declaring the same extension",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    Ty::obj_args("example/Bag", &[t]),
                    1,
                    indexed(iterable, t),
                ),
                "a repository classifier receiver",
            ),
            (
                with_index_declaration("kotlin/collections", generic_iterable, 1, generic_iterable),
                "a result that is not IndexedValue",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    generic_iterable,
                    1,
                    indexed(iterable, Ty::Int),
                ),
                "an IndexedValue that does not carry the receiver's element",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    generic_iterable,
                    1,
                    indexed(sequence, t),
                ),
                "a Sequence result over an Iterable receiver",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    generic_iterable,
                    2,
                    indexed(iterable, t),
                ),
                "an extra type parameter",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    Ty::obj_args("kotlin/Array", &[t]),
                    1,
                    indexed(iterable, t),
                ),
                "an invariant Array<T> receiver",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    Ty::obj_args(iterable, &[Ty::Int]),
                    0,
                    indexed(iterable, Ty::Int),
                ),
                "a receiver argument that is not the declaration's type parameter",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    Ty::array(Ty::Int),
                    0,
                    indexed(iterable, Ty::Long),
                ),
                "a primitive array yielding another element",
            ),
            (
                with_index_declaration(
                    "kotlin/text",
                    Ty::obj("kotlin/CharSequence"),
                    0,
                    indexed(sequence, Ty::Char),
                ),
                "a CharSequence overload returning a Sequence",
            ),
            (
                with_index_declaration(
                    "kotlin/sequences",
                    Ty::obj_args(sequence, &[t]),
                    1,
                    indexed(iterable, t),
                ),
                "a Sequence overload returning an Iterable",
            ),
            (
                with_index_declaration(
                    "kotlin/collections",
                    Ty::nullable(generic_iterable),
                    1,
                    indexed(iterable, t),
                ),
                "a nullable receiver",
            ),
        ] {
            assert_eq!(function_realization(declaration), None, "{why}");
        }
    }

    #[test]
    fn a_shape_equivalent_floating_range_has_no_realization() {
        let package = crate::types::wk::kotlin_ranges_package();
        let result = Ty::obj_args("kotlin/ranges/ClosedFloatingPointRange", &[Ty::Double]);
        let callable = crate::libraries::LibraryCallable::library(
            package,
            "rangeTo",
            vec![Ty::Double, Ty::Double],
            result,
            result,
            "",
        );
        let mut same_shape = FunctionInfo::plain(FnKind::Extension, Some(Ty::Double), callable);
        same_shape.flags.operator = true;
        assert_eq!(
            normalized_function_realization(package, "rangeTo", &same_shape),
            None
        );
    }

    #[test]
    fn indices_roles_require_the_complete_extension_property() {
        use crate::libraries::IndicesReceiver;
        let element = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        let property =
            |package: &str, receiver: Ty, type_parameter_count| BuiltinPropertyDeclaration {
                package: type_name(package),
                name: "indices",
                kind: PropKind::Extension,
                receiver: Some(receiver),
                ty: Ty::obj("kotlin/ranges/IntRange"),
                context_count: 0,
                type_parameter_count,
                mutable: false,
            };
        let int_array = Ty::obj("kotlin/IntArray");
        let array = Ty::obj_args("kotlin/Array", &[Ty::out_projection(element)]);
        let collection = Ty::obj_args("kotlin/collections/Collection", &[star]);
        let char_sequence = Ty::obj("kotlin/CharSequence");
        for (declaration, expected) in [
            (
                property("kotlin/collections", array, 1),
                IndicesReceiver::Array,
            ),
            (
                property("kotlin/collections", int_array, 0),
                IndicesReceiver::Array,
            ),
            (
                property("kotlin/collections", Ty::obj("kotlin/UIntArray"), 0),
                IndicesReceiver::Array,
            ),
            (
                property("kotlin/collections", collection, 0),
                IndicesReceiver::Collection,
            ),
            (
                property("kotlin/text", char_sequence, 0),
                IndicesReceiver::CharSequence,
            ),
        ] {
            assert_eq!(
                property_realization(declaration),
                Some(CompilerIntrinsic::Indices(expected))
            );
        }
        let list = Ty::obj_args("kotlin/collections/List", &[star]);
        let invariant_array = Ty::obj_args("kotlin/Array", &[element]);
        for (declaration, why) in [
            (property("fixture", int_array, 0), "another package"),
            (
                property("kotlin/text", collection, 0),
                "a Collection in kotlin.text",
            ),
            (
                property("kotlin/collections", char_sequence, 0),
                "a CharSequence in kotlin.collections",
            ),
            (
                property("kotlin/collections", Ty::nullable(int_array), 0),
                "a nullable receiver",
            ),
            (property("kotlin/collections", list, 0), "a List receiver"),
            (
                property("kotlin/collections", invariant_array, 1),
                "an invariant array receiver",
            ),
            (
                property("kotlin/collections", array, 0),
                "an array of no type parameter",
            ),
            (
                BuiltinPropertyDeclaration {
                    ty: Ty::obj("kotlin/ranges/LongRange"),
                    ..property("kotlin/collections", int_array, 0)
                },
                "another range type",
            ),
            (
                BuiltinPropertyDeclaration {
                    mutable: true,
                    ..property("kotlin/collections", int_array, 0)
                },
                "a mutable property",
            ),
            (
                BuiltinPropertyDeclaration {
                    name: "lastIndex",
                    ty: Ty::Int,
                    ..property("kotlin/collections", int_array, 0)
                },
                "another property",
            ),
        ] {
            assert_eq!(property_realization(declaration), None, "{why}");
        }
    }

    #[test]
    fn char_sequence_iterator_role_requires_the_complete_stdlib_declaration() {
        let declaration = BuiltinFunctionDeclaration {
            package: crate::types::type_name("kotlin/text"),
            name: "iterator",
            kind: FnKind::Extension,
            receiver: Some(Ty::obj_name(crate::types::wk::char_sequence())),
            params: &[],
            ret: Ty::obj("kotlin/collections/CharIterator"),
            context_count: 0,
            type_parameter_count: 0,
            vararg: None,
            is_suspend: false,
            is_operator: true,
            is_infix: false,
        };
        assert_eq!(
            function_semantic_role(&declaration),
            Some(crate::types::SemanticCallRole::KotlinCharSequenceIterator)
        );
        assert_eq!(
            function_semantic_role(&BuiltinFunctionDeclaration {
                package: crate::types::type_name("fixture"),
                ..declaration
            }),
            None
        );
    }

    #[test]
    fn iterator_identity_role_requires_the_complete_stdlib_declaration() {
        let value = Ty::ty_param("T", Ty::nullable(Ty::obj_name(crate::types::wk::any())));
        let iterator = Ty::obj_args_name(crate::types::wk::iterator(), &[value]);
        let declaration = BuiltinFunctionDeclaration {
            package: crate::types::type_name("kotlin/collections"),
            name: "iterator",
            kind: FnKind::Extension,
            receiver: Some(iterator),
            params: &[],
            ret: iterator,
            context_count: 0,
            type_parameter_count: 1,
            vararg: None,
            is_suspend: false,
            is_operator: true,
            is_infix: false,
        };
        assert_eq!(
            function_semantic_role(&declaration),
            Some(crate::types::SemanticCallRole::KotlinIteratorIdentity)
        );
        let list = Ty::obj_args("kotlin/collections/List", &[value]);
        for (why, declaration) in [
            (
                "another package",
                BuiltinFunctionDeclaration {
                    package: crate::types::type_name("fixture"),
                    ..declaration
                },
            ),
            (
                "another receiver class",
                BuiltinFunctionDeclaration {
                    receiver: Some(list),
                    ret: list,
                    ..declaration
                },
            ),
            (
                "a result that is not the receiver",
                BuiltinFunctionDeclaration {
                    ret: Ty::obj_args_name(crate::types::wk::iterator(), &[Ty::String]),
                    ..declaration
                },
            ),
            (
                "no operator modifier",
                BuiltinFunctionDeclaration {
                    is_operator: false,
                    ..declaration
                },
            ),
        ] {
            assert_eq!(function_semantic_role(&declaration), None, "{why}");
        }
    }

    #[test]
    fn suspend_coroutine_role_requires_the_complete_stdlib_declaration() {
        let value = Ty::ty_param("T", Ty::nullable(Ty::obj_name(crate::types::wk::any())));
        let block = [Ty::fun(
            vec![Ty::obj_args("kotlin/coroutines/Continuation", &[value])],
            Ty::Unit,
        )];
        let declaration = BuiltinFunctionDeclaration {
            package: crate::types::type_name("kotlin/coroutines"),
            name: "suspendCoroutine",
            kind: FnKind::TopLevel,
            receiver: None,
            params: &block,
            ret: value,
            context_count: 0,
            type_parameter_count: 1,
            vararg: None,
            is_suspend: true,
            is_operator: false,
            is_infix: false,
        };
        assert_eq!(
            function_semantic_role(&declaration),
            Some(crate::types::SemanticCallRole::KotlinSuspendCoroutine)
        );
        assert_eq!(
            function_semantic_role(&BuiltinFunctionDeclaration {
                package: crate::types::type_name("fixture"),
                ..declaration
            }),
            None
        );
        assert_eq!(
            function_semantic_role(&BuiltinFunctionDeclaration {
                is_suspend: false,
                ..declaration
            }),
            None
        );
        assert_eq!(
            function_semantic_role(&BuiltinFunctionDeclaration {
                ret: Ty::String,
                ..declaration
            }),
            None
        );
    }
}
