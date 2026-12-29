use super::*;

#[test]
fn same_file_inline_call_normalizes_reified_function_type_class_literals() {
    let ir = lower_single_source_with_jvm_stdlib(
        "inline fun <reified T : Any> kclassOf() = T::class\n\
         fun use() {\n\
             kclassOf<(Int) -> Boolean>()\n\
             kclassOf<Int.(String, Int) -> Unit>()\n\
         }\n",
        "ReifiedFunctionTypeClassLiteral",
    );

    let classifiers = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::KClassLiteral {
                classifier: Some(classifier),
                ..
            } => classifier.obj_internal(),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        classifiers.contains(&crate::types::type_name("kotlin/Function1")),
        "{classifiers:?}"
    );
    assert!(
        classifiers.contains(&crate::types::type_name("kotlin/Function3")),
        "{classifiers:?}"
    );
}
