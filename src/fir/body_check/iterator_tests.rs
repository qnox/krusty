use super::test_support::{
    checked_function_body, checked_function_body_with_platform,
    checked_function_body_with_platform_and_features, jvm_stdlib_semantics, root_expression,
};
use super::*;
use crate::features::LangFeatures;
use crate::fir::FirRangeCounterKind;

#[test]
fn source_iterator_loop_keeps_all_selected_convention_targets() {
    let (body, index) = checked_function_body(
        "class WordsIterator {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): String = \"word\"\n\
         }\n\
         class Words { operator fun iterator(): WordsIterator = WordsIterator() }\n\
         fun run(words: Words) { for (word in words) { word } }\n",
        "run",
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Iterator {
                iterator,
                has_next,
                next,
                iterator_ty,
                variable_ty,
                variable,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("custom for-loop must retain its iterator protocol")
    };
    for call in [iterator, has_next, next] {
        let FirCallTarget::Module(target) = call.target else {
            panic!("source iterator convention must retain its module identity")
        };
        assert!(index.callable(target).is_some());
    }
    assert_eq!(variable_ty.get(), crate::types::Ty::String);
    assert_eq!(body.debug_value_name(*variable), Some("word"));
    assert_eq!(
        iterator_ty
            .get()
            .obj_internal()
            .map(|name| name.segment_ref()),
        Some("WordsIterator")
    );
}

#[test]
fn context_extension_iterator_keeps_its_checked_context_operand() {
    let (body, _) = checked_function_body(
        "// LANGUAGE: +ContextReceivers\n\
         class Context\n\
         class Values\n\
         class ValuesIterator {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): Int = 1\n\
         }\n\
         context(Context)\n\
         operator fun Values.iterator(): ValuesIterator = ValuesIterator()\n\
         context(Context)\n\
         fun run() { for (value in Values()) { value } }\n",
        "run",
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::Iterator { iterator, .. },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("context extension must remain a checked iterator call")
    };
    assert_eq!(iterator.context_arguments.len(), 1);
    assert!(matches!(
        body.expr(iterator.context_arguments[0].receiver.value)
            .map(|expression| &expression.kind),
        Some(FirExprKind::ImplicitReceiver { .. })
    ));
}

#[test]
fn member_extension_next_keeps_both_iterator_protocol_receivers() {
    let (body, index) = checked_function_body(
        "class It {\n\
             operator fun hasNext(): Boolean = false\n\
         }\n\
         class C { operator fun iterator(): It = It() }\n\
         class X {\n\
             operator fun It.next(): Int = 5\n\
             fun run() { for (value in C()) { value } }\n\
         }\n",
        "run",
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::Iterator { next, .. },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("member-extension next must remain a checked iterator loop")
    };
    let FirCallTarget::Module(target) = next.target else {
        panic!("source member extension must retain its module identity")
    };
    assert!(index.callable(target).is_some());
    let crate::fir::FirIteratorReceiver::MemberExtension { dispatch_receiver } = &next.receiver
    else {
        panic!("member extension must retain dispatch and extension receiver placement")
    };
    assert!(matches!(
        body.expr(dispatch_receiver.value)
            .map(|expression| &expression.kind),
        Some(FirExprKind::ImplicitReceiver { .. })
    ));
}

#[test]
fn user_defined_range_loop_keeps_range_and_iterator_selections() {
    let (body, index) = checked_function_body(
        "class Cursor {\n\
             operator fun hasNext(): Boolean = false\n\
             operator fun next(): Point = Point()\n\
         }\n\
         class Points { operator fun iterator(): Cursor = Cursor() }\n\
         class Point { operator fun rangeTo(other: Point): Points = Points() }\n\
         fun run(first: Point, last: Point) { for (point in first..last) { point } }\n",
        "run",
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Iterator {
                iterable,
                iterator,
                has_next,
                next,
                variable_ty,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("a user-defined range must publish an iterator loop")
    };
    let FirExprKind::Call(range) = &body.expr(*iterable).expect("range call").kind else {
        panic!("the iterable must be the checked rangeTo call")
    };
    for target in [
        &range.target,
        &iterator.target,
        &has_next.target,
        &next.target,
    ] {
        let FirCallTarget::Module(callable) = target else {
            panic!("source convention must retain a module callable identity")
        };
        assert!(index.callable(*callable).is_some());
    }
    assert_eq!(
        variable_ty
            .get()
            .obj_internal()
            .map(|name| name.segment_ref()),
        Some("Point")
    );
}

#[test]
fn range_loop_commits_a_platform_integer_bound_to_its_checked_lower_bound() {
    let Some(jdk) = crate::toolchain::jdk_modules() else {
        return;
    };
    let mut classpath = crate::toolchain::classpath_jars_for("// WITH_STDLIB");
    classpath.push(jdk);
    let platform = Box::new(
        crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
            crate::jvm::classpath::Classpath::new(classpath),
        ))
        .expect("JVM provider initialization"),
    );
    let (body, _) = checked_function_body_with_platform(
        "// WITH_STDLIB\n\
         fun run(values: ArrayList<Int>) {\n\
             for (value in values[0]..3) { value }\n\
        }\n",
        "run",
        platform,
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::Range { counter, .. },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("platform integer bounds must form a checked range loop")
    };
    assert_eq!(*counter, FirRangeCounterKind::Int);
}

#[test]
fn unsigned_down_to_forms_a_checked_uint_range_loop() {
    let (body, _) = checked_function_body_with_platform(
        "fun run(first: UByte, last: UByte) {\n\
             for (value in first downTo last) { value }\n\
         }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Range {
                counter,
                operation,
                unsigned_compare,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("UByte.downTo must form a checked unsigned range loop")
    };
    assert_eq!(*counter, FirRangeCounterKind::UInt);
    assert_eq!(*operation, crate::fir::FirRangeOperation::DownTo);
    assert!(unsigned_compare.is_some());
}

#[test]
fn unsigned_array_for_each_selects_size_and_get_members() {
    let (body, _) = checked_function_body_with_platform(
        "@OptIn(ExperimentalUnsignedTypes::class)\n\
         fun run(values: UIntArray): UInt {\n\
             var sum = 0u\n\
             for (value in values) { sum += value }\n\
             return sum\n\
         }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Iterable {
                kind: crate::fir::FirBuiltinIterableKind::UnsignedArray(indexing),
                ..
            },
        ..
    } = &body.statement(statements[1]).unwrap().kind
    else {
        panic!("for-loop over UIntArray must select UnsignedArray indexing")
    };
    let crate::fir::FirPropertyTarget::External {
        receiver: Some(size_receiver),
        parameters: size_params,
        result: size_result,
        ..
    } = &indexing.size
    else {
        panic!("unsigned array size must select external property target")
    };
    assert_eq!(
        size_receiver.get(),
        crate::types::Ty::obj("kotlin/UIntArray")
    );
    assert!(size_params.is_empty());
    assert_eq!(size_result.get(), crate::types::Ty::Int);
    let FirCallTarget::External {
        receiver: Some(get_receiver),
        parameters: get_params,
        result: get_result,
        ..
    } = &indexing.get
    else {
        panic!("unsigned array get must select external call target")
    };
    assert_eq!(
        get_receiver.get(),
        crate::types::Ty::obj("kotlin/UIntArray")
    );
    assert_eq!(get_params.len(), 1);
    assert_eq!(get_params[0].get(), crate::types::Ty::Int);
    assert_eq!(get_result.get(), crate::types::Ty::UInt);
}

#[test]
fn unsigned_array_with_index_selects_size_and_get_members() {
    let (body, _) = checked_function_body_with_platform(
        "@OptIn(ExperimentalUnsignedTypes::class)\n\
         fun run(values: UIntArray): UInt {\n\
             var sum = 0u\n\
             for ((i, value) in values.withIndex()) { sum += value + i.toUInt() }\n\
             return sum\n\
         }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::WithIndex(with_index),
        ..
    } = &body.statement(statements[1]).unwrap().kind
    else {
        panic!("withIndex loop over UIntArray must form WithIndex loop")
    };
    let FirLoopHeader::Iterable {
        kind: crate::fir::FirBuiltinIterableKind::UnsignedArray(indexing),
        ..
    } = &with_index.nested
    else {
        panic!("withIndex nested loop over UIntArray must select UnsignedArray indexing")
    };
    let crate::fir::FirPropertyTarget::External {
        receiver: Some(size_receiver),
        parameters: size_params,
        result: size_result,
        ..
    } = &indexing.size
    else {
        panic!("unsigned array size must select external property target")
    };
    assert_eq!(
        size_receiver.get(),
        crate::types::Ty::obj("kotlin/UIntArray")
    );
    assert!(size_params.is_empty());
    assert_eq!(size_result.get(), crate::types::Ty::Int);
    let FirCallTarget::External {
        receiver: Some(get_receiver),
        parameters: get_params,
        result: get_result,
        ..
    } = &indexing.get
    else {
        panic!("unsigned array get must select external call target")
    };
    assert_eq!(
        get_receiver.get(),
        crate::types::Ty::obj("kotlin/UIntArray")
    );
    assert_eq!(get_params.len(), 1);
    assert_eq!(get_params[0].get(), crate::types::Ty::Int);
    assert_eq!(get_result.get(), crate::types::Ty::UInt);
}

#[test]
fn explicit_nullable_range_loop_variable_keeps_declared_type() {
    let (body, _) = checked_function_body(
        "fun run() {\n\
             for (i: Int? in 1..3) { i }\n\
         }\n",
        "run",
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Range {
                variable,
                variable_ty,
                counter,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("range loop must form FirLoopHeader::Range")
    };
    assert_eq!(*counter, FirRangeCounterKind::Int);
    assert_eq!(
        variable_ty.get(),
        crate::types::Ty::nullable(crate::types::Ty::Int)
    );
    assert_eq!(body.debug_value_name(*variable), Some("i"));
}

#[test]
fn explicit_widened_array_loop_variable_keeps_element_and_declared_types() {
    let (body, _) = checked_function_body_with_platform(
        "fun run(xs: DoubleArray) {\n\
             for (x: Any in xs) { x }\n\
         }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Iterable {
                element_ty,
                variable_ty,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("array loop must form FirLoopHeader::Iterable")
    };
    assert_eq!(element_ty.get(), crate::types::Ty::Double);
    assert_eq!(
        variable_ty.get(),
        crate::types::Ty::obj_name(crate::types::wk::any())
    );
}

/// Whether a plain loop over `iterable` selects `next` on the iterable's own source class: the
/// header's receiver `next` is a different target than the protocol's `next`, which stays the
/// `Iterator` member. `None` when the checked loop keeps the protocol as selected.
fn receiver_next_of(declarations: &str, iterable: &str) -> Option<()> {
    receiver_next_with_features(declarations, iterable, &LangFeatures::new())
}

fn receiver_next_with_features(
    declarations: &str,
    iterable: &str,
    features: &LangFeatures,
) -> Option<()> {
    let (body, _) = checked_function_body_with_platform_and_features(
        &format!(
            "{declarations}\nfun run(iterable: {iterable}) {{ for (value in iterable) {{ value }} }}\n"
        ),
        "run",
        jvm_stdlib_semantics(),
        features,
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header:
            FirLoopHeader::Iterator {
                receiver_next,
                next,
                ..
            },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("loop over an iterator must keep its iterator protocol")
    };
    let receiver_next = receiver_next.as_ref()?;
    // The protocol's `next` is selected on `Iterator<T>`; the receiver's is selected on the
    // iterable's own classifier, so the two targets are never the same declaration.
    assert_ne!(receiver_next.target, next.target);
    Some(())
}

#[test]
fn iterator_class_loop_selects_its_own_next() {
    let walk = "class Walk : Iterator<Int> {\n\
                    override fun hasNext() = false\n\
                    override fun next() = 1\n\
                }";
    assert_eq!(receiver_next_of(walk, "Walk"), Some(()));
}

#[test]
fn iterator_interface_loop_selects_its_own_next() {
    assert_eq!(
        receiver_next_of("interface Cursor : Iterator<Int>", "Cursor"),
        Some(())
    );
}

#[test]
fn iterator_class_loop_ignores_next_overloads_with_arguments() {
    let over = "class Over : Iterator<Int> {\n\
                    override fun hasNext() = false\n\
                    override fun next() = 1\n\
                    fun next(count: Int) = count\n\
                }";
    assert_eq!(receiver_next_of(over, "Over"), Some(()));
}

#[test]
fn iterator_class_loop_ignores_a_contextual_next_overload() {
    let over = "class Over : Iterator<Int> {\n\
                    override fun hasNext() = false\n\
                    override fun next() = 1\n\
                    context(count: Int) fun next(): String = \"\"\n\
                }";
    let features = LangFeatures::from_source("// LANGUAGE: +ContextParameters\n");
    assert_eq!(
        receiver_next_with_features(over, "Over", &features),
        Some(())
    );
}

#[test]
fn iterator_loop_keeps_its_protocol_when_the_iterable_is_not_a_strict_iterator_subtype() {
    assert_eq!(receiver_next_of("", "Iterator<Int>"), None);
    assert_eq!(receiver_next_of("", "List<Int>"), None);
    assert_eq!(
        receiver_next_of("abstract class Base : Iterator<String>", "Base"),
        Some(())
    );
}

#[test]
fn iterator_type_parameter_loop_keeps_its_protocol() {
    let (body, _) = checked_function_body_with_platform(
        "fun <T : Iterator<Int>> run(iterable: T) { for (value in iterable) { value } }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::Iterator { receiver_next, .. },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("loop over an iterator must keep its iterator protocol")
    };
    assert!(receiver_next.is_none());
}

#[test]
fn explicit_iterator_call_loop_keeps_its_protocol() {
    let (body, _) = checked_function_body_with_platform(
        "class Walk : Iterator<Int> {\n\
             override fun hasNext() = false\n\
             override fun next() = 1\n\
         }\n\
         fun run(walk: Walk) { for (value in walk.iterator()) { value } }\n",
        "run",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::Block { statements, .. } = &body.expr(root_expression(&body)).unwrap().kind
    else {
        panic!("function body must be a FIR block")
    };
    let FirStatementKind::Loop {
        header: FirLoopHeader::Iterator { receiver_next, .. },
        ..
    } = &body.statement(statements[0]).unwrap().kind
    else {
        panic!("loop over an iterator must keep its iterator protocol")
    };
    assert!(receiver_next.is_none());
}
