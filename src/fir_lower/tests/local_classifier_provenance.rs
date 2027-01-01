use super::*;

#[test]
fn inline_function_and_accessor_carry_nested_local_classifier_bodies() {
    let sources = [
        (
            r#"inline fun first(): String = object {
                       fun read(): String {
                           abstract class Abstract
                           open class Open
                           data class Data(val value: Int)
                           Open()
                           Data(1)
                           return "O"
                       }
                   }.read()

                   inline val second: String get() = object {
                       fun read(): String {
                           fun local() {}
                           class Local
                           local()
                           Local()
                           return "K"
                       }
                   }.read()"#,
            "Library",
        ),
        ("fun use(): String = first() + second", "Consumer"),
    ];
    let library = lower_source_from_set(&sources, 0);
    let consumer = lower_source_from_set(&sources, 1);

    assert!(library.foreign_inline_templates.is_empty());
    assert_eq!(
        library
            .classes
            .iter()
            .filter(|class| class.is_local_class && !class.is_anonymous_object)
            .count(),
        4,
    );
    assert_eq!(
        library
            .classes
            .iter()
            .filter(|class| class.is_anonymous_object)
            .count(),
        2,
    );
    assert_eq!(library.local_class_name_provenance.len(), 6);
    assert!(library
        .local_class_name_provenance
        .values()
        .any(|provenance| provenance.segments.last().map(String::as_str) == Some("Local")));
    assert!(!consumer.foreign_inline_templates.is_empty());
    for class in &consumer.classes {
        assert!(
            class.fields.len() >= class.ctor_args.iter().filter(|argument| argument.is_field).count(),
            "every selected constructor storage argument must have an explicit common-IR field: {class:?}",
        );
    }
}

#[test]
fn original_class_context_distinguishes_members_initializers_and_executable_bodies() {
    use crate::ir::IrClassDeclarationContext as Context;

    let ir = lower_single_source_with_jvm_stdlib(
        r#"class Contexts {
            private val property = object { inner class Member }
            init { val fromInit = object {} }
            constructor() { val fromConstructor = object {} }
            val getter: Any get() = object {}
            fun factory(): Any {
                class Local
                Local()
                return object {}
            }
        }"#,
        "ClassDeclarationContexts",
    );
    let owner = ir
        .classes
        .iter()
        .find(|class| class.declaration_context == Some(Context::TopLevel))
        .expect("the source class is top level")
        .fq_name;
    let contexts = ir
        .local_class_name_provenance
        .iter()
        .map(|(&class, provenance)| {
            (
                provenance.segments.last().unwrap().as_str(),
                ir.classes[class as usize].declaration_context.unwrap(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(
        contexts,
        std::collections::BTreeMap::from([
            ("property", Context::ClassInitializer { owner }),
            ("fromInit", Context::ClassInitializer { owner }),
            ("fromConstructor", Context::Executable),
            ("getter", Context::Executable),
            ("factory", Context::Executable),
            ("Local", Context::Executable),
            ("Member", Context::Member),
        ])
    );
    let nested_members = ir
        .classes
        .iter()
        .filter(|class| class.is_local_class && class.declaration_context == Some(Context::Member))
        .collect::<Vec<_>>();
    assert_eq!(nested_members.len(), 1);
    assert!(!nested_members[0].is_anonymous_object);
    assert!(nested_members[0].enclosure.is_none());
}

#[test]
fn enum_entry_initialization_retains_the_selected_entry_owner() {
    use crate::ir::IrClassDeclarationContext as Context;

    let ir = lower_single_source(
        include_str!("../../../tests/box_regressions/deepInnerClassInEnumEntryClass2.kt"),
        "DeepEnumEntryContext",
    );
    let entry = ir.classes.iter().find(|class| class.is_enum_entry).unwrap();
    assert_eq!(entry.declaration_context, Some(Context::Member));
    let anonymous = ir
        .classes
        .iter()
        .find(|class| class.is_anonymous_object)
        .unwrap();
    assert_eq!(
        anonymous.declaration_context,
        Some(Context::ClassInitializer {
            owner: entry.fq_name
        })
    );
}

#[test]
fn selected_enum_properties_apply_their_registered_entry_receiver() {
    let ir = lower_single_source_with_jvm_stdlib(
        include_str!("../../../tests/box_regressions/enumEntryReceiverFunctionProperty.kt"),
        "EnumEntryReceiverFunctionProperty",
    );
    let entries = ir
        .checked_enum_entry_classes
        .values()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(entries.len(), 1, "one complete-program entry subclass");
    let (mut this_reads, mut captured_reads) = (0, 0);
    for expression in &ir.exprs {
        let IrExpr::Checked(operation) = expression else {
            continue;
        };
        let (target, receiver) = match &**operation {
            crate::ir::IrCheckedOperation::PropertyRead {
                target,
                dispatch_receiver,
                ..
            }
            | crate::ir::IrCheckedOperation::PropertyWrite {
                target,
                dispatch_receiver,
                ..
            }
            | crate::ir::IrCheckedOperation::BackingFieldRead {
                target,
                dispatch_receiver,
            }
            | crate::ir::IrCheckedOperation::BackingFieldWrite {
                target,
                dispatch_receiver,
                ..
            }
            | crate::ir::IrCheckedOperation::LateinitFieldRead {
                target,
                dispatch_receiver,
            } => (target, dispatch_receiver),
            _ => continue,
        };
        let property = ir
            .checked_properties
            .get(target)
            .expect("selected property declaration");
        if !property.class.is_some_and(|class| entries.contains(&class)) {
            continue;
        }
        let receiver = receiver.expect("an entry-owned property needs its selected instance");
        match ir.expr(receiver) {
            // `this` of the entry's class, or the instance its anonymous object captured.
            IrExpr::GetValue(0) => this_reads += 1,
            IrExpr::GetField {
                class: captor,
                index: 0,
                ..
            } if ir.classes[*captor as usize].is_anonymous_object => captured_reads += 1,
            other => panic!("an entry property needs the entry's own instance, got {other:?}"),
        }
    }
    assert_eq!((this_reads, captured_reads), (7, 5));
}

#[test]
fn interface_delegation_initializer_reads_enclosing_instance_after_super() {
    let ir = lower_single_source(
        "interface IFoo { fun foo(): String }\n\
         abstract class Base(val x: IFoo)\n\
         enum class Test : IFoo {\n\
             FOO {\n\
                 inner class Inner : Base(FOO), IFoo by FOO\n\
                 override fun foo() = \"OK\"\n\
             }\n\
         }\n",
        "InnerDelegateOuter",
    );
    let inner_class = ir
        .classes
        .iter()
        .find(|class| class.fq_name_id() == crate::types::type_name("Test$FOO$Inner"))
        .expect("Test$FOO$Inner class");
    let [super_arg] = inner_class.super_args.as_slice() else {
        panic!(
            "expected one superclass argument: {:?}",
            inner_class.super_args
        );
    };
    assert!(
        matches!(ir.expr(*super_arg), IrExpr::GetValue(1)),
        "pre-super argument must read constructor outer parameter slot 1, got {:?}",
        ir.expr(*super_arg)
    );

    let init_body = inner_class.init_body.expect("inner class init body");
    let has_post_super_enclosing_setfield =
        super::expression_subtree_contains(&ir, init_body, &|_, expr| {
            let IrExpr::SetField { value, .. } = expr else {
                return false;
            };
            matches!(
                ir.expr(*value),
                IrExpr::EnclosingInstance { receiver, inner, outer }
                    if matches!(ir.expr(*receiver), IrExpr::GetValue(0))
                        && *inner == crate::types::type_name("Test$FOO$Inner")
                        && *outer == crate::types::type_name("Test$FOO")
            )
        });
    assert!(
        has_post_super_enclosing_setfield,
        "post-super interface delegation field initializer must read this$0 from this"
    );
}

#[test]
fn enum_entry_root_enclosure_requires_checked_body_class_without_falling_back() {
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &[crate::source::SourceInput::kotlin(
            "enum class Entries {\n\
             \x20   PLAIN,\n\
             \x20   WITH_BODY { fun marker() = 1 };\n\
             }\n",
        )
        .with_file_stem("Entries")],
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.take().expect("Pass 1 must finalize");
    let (index, ..) = streamed.module.into_parts();

    let enum_decl = index
        .classifier_declaration(crate::types::type_name("Entries"))
        .expect("enum declaration");
    let mut plain_entry = None;
    let mut body_entry = None;
    for declaration in index.owned_declarations(enum_decl).iter().copied() {
        if index
            .declaration_anchor(declaration)
            .is_none_or(|anchor| anchor.kind != crate::fir::DeclarationKind::EnumEntry)
        {
            continue;
        }
        if index.enum_entry_has_body(declaration) {
            body_entry = Some(declaration);
        } else {
            plain_entry = Some(declaration);
        }
    }
    let plain_entry = plain_entry.expect("plain enum entry");
    let body_entry = body_entry.expect("body enum entry");

    let mut ir = IrFile::default();
    let enum_class = ir.add_class(crate::ir::IrClass::synthetic(crate::types::type_name(
        "Entries",
    )));
    assert!(matches!(
        crate::fir_lower::root_enclosure(&index, &ir, plain_entry),
        Ok(Some(crate::ir::IrEnclosure::Classifier(class))) if class == enum_class
    ));
    assert!(matches!(
        crate::fir_lower::root_enclosure(&index, &ir, body_entry),
        Err(crate::fir_lower::FirLoweringFailure::MissingEnumEntryClass(decl)) if decl == body_entry
    ));

    let body_class = ir.add_class(crate::ir::IrClass::synthetic(crate::types::type_name(
        "Entries$WITH_BODY",
    )));
    ir.checked_enum_entry_classes.insert(body_entry, body_class);
    assert!(matches!(
        crate::fir_lower::root_enclosure(&index, &ir, body_entry),
        Ok(Some(crate::ir::IrEnclosure::Constructor { class, ordinal: 0 })) if class == body_class
    ));
}

#[test]
fn default_argument_lambdas_record_default_enclosure_across_declaration_forms() {
    let ir = lower_single_source_with_jvm_stdlib(
        r#"inline fun makeEscaping(crossinline fn: () -> String): () -> String = { fn() }

fun nonInlineTop(fn: () -> String = { "OK" }): String = fn()

fun nonInlineEscaping(fn: () -> String = makeEscaping { "OK" }): String = fn()

inline fun inlineTop(fn: () -> String = { "OK" }): String = fn()

fun host(): String {
    fun localNonInline(fn: () -> String = { "OK" }): String = fn()
    return nonInlineTop() + nonInlineEscaping() + inlineTop() + localNonInline()
}
"#,
        "DefaultLambdaEnclosures",
    );

    let function_named = |name: &str| -> crate::ir::FunId {
        ir.functions
            .iter()
            .position(|function| {
                function.name == name || function.name.starts_with(&format!("{name}$fir_"))
            })
            .map(|id| id as crate::ir::FunId)
            .unwrap_or_else(|| panic!("missing function {name}"))
    };
    let default_node = |owner: crate::ir::FunId| -> crate::ir::ExprId {
        ir.facts(owner)
            .params
            .as_ref()
            .and_then(|info| info.defaults.as_ref())
            .and_then(|defaults| defaults.iter().flatten().copied().next())
            .unwrap_or_else(|| panic!("missing default expression for function {owner}"))
    };

    for owner_name in ["nonInlineTop", "inlineTop", "localNonInline"] {
        let owner = function_named(owner_name);
        let default_expr = default_node(owner);
        assert!(
            matches!(ir.expr(default_expr), IrExpr::Lambda { .. }),
            "expected lambda default on {owner_name}, got {:?}",
            ir.expr(default_expr),
        );
        assert_eq!(
            ir.callable_reference_enclosures.get(&default_expr).copied(),
            Some(crate::ir::IrEnclosure::DefaultFunction(owner)),
            "{owner_name} default lambda must record DefaultFunction enclosure"
        );
    }

    let escaping_owner = function_named("nonInlineEscaping");
    let mut escaping_default = default_node(escaping_owner);
    while let IrExpr::Block {
        value: Some(inner), ..
    } = ir.expr(escaping_default)
    {
        escaping_default = *inner;
    }
    assert!(
        matches!(ir.expr(escaping_default), IrExpr::Lambda { .. }),
        "expected specialized escaping lambda default on nonInlineEscaping, got {:?}",
        ir.expr(escaping_default),
    );
    assert_eq!(
        ir.callable_reference_enclosures
            .get(&escaping_default)
            .copied(),
        Some(crate::ir::IrEnclosure::DefaultFunction(escaping_owner)),
        "escaping lambda specialized into a default argument must record DefaultFunction enclosure"
    );
}
