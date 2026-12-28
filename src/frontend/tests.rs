use super::*;
use crate::diag::{Diagnostic, Span};
use crate::libraries::{
    CallSig, Callables, FnKind, FunctionInfo, FunctionSet, GenericSig, LibraryCallable,
    LibraryType, PropKind, PropertyInfo, PropertySet, ResolvedSymbols, TypeKind,
};
use crate::source::SourceInput;
use crate::types::{Ty, TypeName, TypeNameList, Visibility};

mod analysis;
mod annotation_publication;
mod builtin_formals;
mod module_symbol_records;
mod retention;
mod script_definition_lookup;
mod signature_default_containers;
mod signature_forward_references;
mod streaming;

#[test]
fn local_class_naming_records_exact_source_ownership_without_jvm_spelling() {
    let source = r#"
interface Probe { fun `class`(): Int }
fun consume(value: Any?) {}
fun calculate() {
    val holder = object { fun nested() = object {} }
    consume(Probe::class)
    consume(object {})
    consume(Probe::`class`)
    consume(object {})
    class Token
}
"#;
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut file = parse_source(source, &LangFeatures::new(), &mut diagnostics);
    assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
    record_local_class_name_provenance(&mut file);

    let mut anonymous = file
        .anonymous_object_classes
        .iter()
        .map(|(expression, declaration)| {
            (
                file.expr_spans[expression.0 as usize].lo,
                *declaration,
                file.local_class_name_provenance[declaration].clone(),
            )
        })
        .collect::<Vec<_>>();
    anonymous.sort_unstable_by_key(|(offset, _, _)| *offset);
    assert_eq!(anonymous.len(), 4);
    assert_eq!(anonymous[0].2.lexical_owner, None);
    assert_eq!(anonymous[0].2.segments, ["calculate", "holder"]);
    assert_eq!(anonymous[0].2.ordinal, Some(1));
    assert_eq!(anonymous[1].2.lexical_owner, Some(anonymous[0].1));
    assert_eq!(anonymous[1].2.segments, ["nested"]);
    assert_eq!(anonymous[1].2.ordinal, Some(1));
    assert_eq!(anonymous[2].2.lexical_owner, None);
    assert_eq!(anonymous[2].2.segments, ["calculate"]);
    assert_eq!(anonymous[2].2.ordinal, Some(1));
    assert_eq!(anonymous[3].2.lexical_owner, None);
    assert_eq!(anonymous[3].2.segments, ["calculate"]);
    // kotlinc 2.4.10: `calculate$1`, `calculate$2` for `Probe::`class``, then `calculate$3`.
    // A property initializer's object counts under `calculate$holder`, not `calculate`.
    assert_eq!(anonymous[3].2.ordinal, Some(3));

    let local = file
        .local_class_decls
        .values()
        .copied()
        .next()
        .expect("source declares one named local class");
    assert_eq!(
        file.local_class_name_provenance[&local],
        crate::ast::LocalClassNameProvenance {
            lexical_owner: None,
            segments: vec!["calculate".to_string(), "Token".to_string()],
            ordinal: None,
            parents: vec![
                crate::enclosing_declarations::EnclosingDeclaration::Function(
                    "calculate".to_string()
                )
            ],
        }
    );
}

#[test]
fn settled_conversions_take_sequence_positions_and_number_per_callable() {
    let source = "fun names(g: () -> String) {\n    consume(g)\n    later { 1 }\n    consume(g)\n}";
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut file = parse_source(source, &LangFeatures::new(), &mut diagnostics);
    assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
    record_local_class_name_provenance(&mut file);
    let mut values = (0..file.expr_arena.len())
        .map(|raw| crate::ast::ExprId(raw as u32))
        .filter(|expression| matches!(file.expr(*expression), crate::ast::Expr::Name(name) if name == "g"))
        .collect::<Vec<_>>();
    values.sort_unstable_by_key(|expression| file.expr_spans[expression.0 as usize].lo);
    let lambda = (0..file.expr_arena.len())
        .map(|raw| crate::ast::ExprId(raw as u32))
        .find(|expression| matches!(file.expr(*expression), crate::ast::Expr::Lambda { .. }))
        .expect("the source has one lambda");
    assert_eq!(values.len(), 2);
    assert_eq!(
        file.callable_reference_provenance[&lambda.0].ordinal,
        Some(1),
        "unsettled, the lambda is first in its sequence"
    );

    let resolved = super::ResolvedNamingFacts {
        converted: values.iter().copied().collect(),
        contract_descriptions: Default::default(),
        name_reads: Default::default(),
        released_syntax: false,
    };
    let settled = settle_generated_class_names(&file, resolved);

    let named = |ordinal| crate::ast::LocalClassNameProvenance {
        lexical_owner: None,
        segments: vec!["names".to_string()],
        ordinal: Some(ordinal),
        parents: vec![
            crate::enclosing_declarations::EnclosingDeclaration::Function("names".to_string()),
        ],
    };
    assert_eq!(
        values
            .iter()
            .map(|value| settled.conversions[value].clone())
            .collect::<Vec<_>>(),
        [
            local_class_names::FunctionValueConversionName {
                provenance: named(1),
                ordinal: 0,
            },
            local_class_names::FunctionValueConversionName {
                provenance: named(3),
                ordinal: 1,
            },
        ]
    );
    assert_eq!(settled.reference(&file, lambda), Some(&named(2)));
}

#[test]
fn continuation_positions_are_keyed_by_exact_declarations_in_source_order() {
    let source = "suspend fun first() {}\nsuspend fun First() {}";
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut file = parse_source(source, &LangFeatures::new(), &mut diagnostics);
    assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
    record_local_class_name_provenance(&mut file);

    let declarations = file
        .decls
        .iter()
        .copied()
        .filter(|declaration| matches!(file.decl(*declaration), crate::ast::Decl::Fun(_)))
        .collect::<Vec<_>>();
    assert_eq!(declarations.len(), 2);
    assert_eq!(
        file.suspend_continuation_ordinals
            .get(&crate::ast::AnonymousEnclosingFunction::TopLevel(
                declarations[0]
            )),
        Some(&1)
    );
    assert_eq!(
        file.suspend_continuation_ordinals
            .get(&crate::ast::AnonymousEnclosingFunction::TopLevel(
                declarations[1]
            )),
        Some(&2)
    );
}

#[test]
fn invalid_written_setters_keep_diagnostics_without_publishing_a_setter_parameter() {
    let source = r#"
class Properties {
    val immutable: String = ""
        set(value) {}
    protected var member: String = ""
        internal set
    lateinit var initializedLater: String
        set(value) { field = value }
}
"#;
    let mut diagnostics = DiagSink::new();
    analyze_source_standalone(source, &mut diagnostics);
    let observed = diagnostics
        .diags
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.severity,
                diagnostic.name,
                diagnostic.span,
                diagnostic.msg.as_str(),
            )
        })
        .collect::<Vec<_>>();
    let range = |text: &str| {
        let start = source
            .find(text)
            .expect("a diagnostic range in the fixture");
        Span::new(start as u32, (start + text.len()) as u32)
    };
    use crate::diag::{names, Severity};
    assert_eq!(
        observed,
        [
            (
                Severity::Error,
                Some(names::VAL_WITH_SETTER),
                range("set(value) {}"),
                "A 'val' property cannot have a setter.",
            ),
            (
                Severity::Error,
                Some(names::SETTER_VISIBILITY_INCONSISTENT_WITH_PROPERTY_VISIBILITY),
                range("internal"),
                "Setter visibility cannot be more permissive than property visibility.",
            ),
            (
                Severity::Error,
                Some(names::INAPPLICABLE_LATEINIT_MODIFIER),
                range("lateinit"),
                "'lateinit' modifier is not allowed on properties with a custom getter or setter.",
            ),
        ]
    );
}

fn compacted_file_with_conversion_and_contract(
) -> (crate::ast::File, crate::ast::ExprId, crate::ast::ExprId) {
    let source = r#"
class Holder(val s: String) {
    val field = s.length
    init {
        val local = field + 1
        consume(local)
    }
    constructor(a: Int, b: Int) : this(a.toString()) {
        val unused = b
        consume(unused)
    }
    fun makeObject(): Any = object {}
}

inline fun runContract(block: () -> Unit) {
    contract { callsInPlace(block) }
    block()
}

inline fun forward(noinline f: () -> String) {
    sink(f)
}
"#;
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut file = parse_source(source, &LangFeatures::new(), &mut diagnostics);
    assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
    record_local_class_name_provenance(&mut file);
    super::retained_syntax::compact(&mut file);
    let converted = (0..file.expr_arena.len())
        .map(|raw| crate::ast::ExprId(raw as u32))
        .find(|expression| {
            matches!(file.expr(*expression), crate::ast::Expr::Name(name) if name == "f")
        })
        .expect("compacted file retains inline forward body and its `f` argument");
    let contract_call = (0..file.expr_arena.len())
        .map(|raw| crate::ast::ExprId(raw as u32))
        .find(|expression| {
            matches!(
                file.expr(*expression),
                crate::ast::Expr::Call { callee, .. }
                    if matches!(file.expr(*callee), crate::ast::Expr::Name(name) if name == "contract")
            )
        })
        .expect("compacted file retains inline runContract body and its contract call");
    (file, converted, contract_call)
}

#[test]
fn settled_conversions_and_contracts_skip_compacted_siblings() {
    let (file, converted, contract_call) = compacted_file_with_conversion_and_contract();
    let settled = settle_generated_class_names(
        &file,
        super::ResolvedNamingFacts {
            converted: [converted].into_iter().collect(),
            contract_descriptions: [contract_call].into_iter().collect(),
            name_reads: Default::default(),
            released_syntax: true,
        },
    );
    assert_eq!(
        settled.conversions.get(&converted),
        Some(&local_class_names::FunctionValueConversionName {
            provenance: crate::ast::LocalClassNameProvenance {
                lexical_owner: None,
                segments: vec!["forward".to_string()],
                ordinal: Some(1),
                parents: vec![
                    crate::enclosing_declarations::EnclosingDeclaration::Function(
                        "forward".to_string()
                    ),
                ],
            },
            ordinal: 0,
        })
    );
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn settle_generated_class_names_stays_fail_closed_without_released_syntax() {
    let (file, converted, contract_call) = compacted_file_with_conversion_and_contract();
    drop(settle_generated_class_names(
        &file,
        super::ResolvedNamingFacts {
            converted: [converted].into_iter().collect(),
            contract_descriptions: [contract_call].into_iter().collect(),
            name_reads: Default::default(),
            released_syntax: false,
        },
    ));
}

fn assert_single_unresolved_reference(
    diagnostics: &DiagSink,
    source: &str,
    identifier: &str,
    context: &str,
) {
    let start = source
        .find(identifier)
        .unwrap_or_else(|| panic!("{context}: missing `{identifier}` in source"))
        as u32;
    let actual: Vec<_> = diagnostics
        .diags
        .iter()
        .map(|diag| {
            (
                diag.file,
                diag.span,
                diag.editor_span,
                diag.severity,
                diag.name,
                diag.kind,
                diag.msg.as_str(),
            )
        })
        .collect();
    let expected_msg = format!("Unresolved reference '{identifier}'.");
    assert_eq!(
        actual,
        vec![(
            0,
            crate::diag::Span::new(start, start + identifier.len() as u32),
            None,
            crate::diag::Severity::Error,
            Some(crate::diag::names::UNRESOLVED_REFERENCE),
            crate::diag::DiagnosticKind::Compiler,
            expected_msg.as_str(),
        )],
        "{context}: unexpected diagnostics"
    );
}

#[test]
fn local_classifier_inline_host_body_reports_errors_once() {
    let source = "class Host {\n\
                  fun brokenHost(): Int {\n\
                      val obj = object {\n\
                          var local = 1\n\
                          inline fun run(block: () -> Int): Int {\n\
                              local += 1\n\
                              return block()\n\
                          }\n\
                      }\n\
                      val unused: Int = missingValue\n\
                      return obj.run { 40 }\n\
                  }\n\
              }\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("LocalInlineHostDiag")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(analysis.streamed.is_some(), "Pass 1 must finalize");
    let _census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
    assert_single_unresolved_reference(&diagnostics, source, "missingValue", "LocalInlineHostDiag");
}

#[test]
fn local_classifier_inline_member_reports_errors_once() {
    // Ordinary-member errors alongside a valid inline method exercise the full Pass-1 -> Pass-2
    // scratch capture probe and verify diagnostics inside local/anonymous classes are not doubled.
    for (stem, source) in [
        (
            "AnonymousOrdinaryWithInlineDiag",
            "class Host(private val tag: Int) {\n\
                 fun broken(): Int {\n\
                     val obj = object {\n\
                         var local = 1\n\
                         inline fun run(): Int = tag + local\n\
                         fun fail(): Int = missingValue\n\
                     }\n\
                     return obj.run() + obj.fail()\n\
                 }\n\
             }\n",
        ),
        (
            "LocalClassOrdinaryWithInlineDiag",
            "class Host(private val tag: Int) {\n\
                 fun broken(): Int {\n\
                     class Local {\n\
                         var local = 1\n\
                         inline fun run(): Int = tag + local\n\
                         fun fail(): Int = missingValue\n\
                     }\n\
                     val l = Local()\n\
                     return l.run() + l.fail()\n\
                 }\n\
             }\n",
        ),
    ] {
        let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
        let mut diagnostics = DiagSink::new();
        let analysis = analyze_source_set_in_and_prepare(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &crate::features::Session::default(),
            |_, _| {},
            &mut diagnostics,
        );
        assert!(analysis.streamed.is_some(), "{stem}: Pass 1 must finalize");
        let _census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
        assert_single_unresolved_reference(&diagnostics, source, "missingValue", stem);
    }

    // Errors directly inside the inline method are reported once in Pass 1 and never doubled.
    for (stem, source) in [
        (
            "AnonymousInlineDiag",
            "class Host {\n\
                 fun broken(): Int {\n\
                     val obj = object {\n\
                         var local = 1\n\
                         inline fun run(): Int = missingInline + local\n\
                     }\n\
                     return obj.run()\n\
                 }\n\
             }\n",
        ),
        (
            "LocalClassInlineDiag",
            "class Host {\n\
                 fun broken(): Int {\n\
                     class Local {\n\
                         var local = 1\n\
                         inline fun run(): Int = missingInline + local\n\
                     }\n\
                     return Local().run()\n\
                 }\n\
             }\n",
        ),
    ] {
        let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
        let mut diagnostics = DiagSink::new();
        let analysis = analyze_source_set_in_and_prepare(
            &inputs,
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &crate::features::Session::default(),
            |_, _| {},
            &mut diagnostics,
        );
        let _census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
        assert_single_unresolved_reference(&diagnostics, source, "missingInline", stem);
    }
}

#[test]
fn shared_when_subject_and_compound_index_lambdas_number_once() {
    let source = r#"
inline fun pick(block: () -> Int): Int = block()
fun matchSubject(xs: List<Int>): Int {
    return when (pick { 1 }) {
        in xs -> 10
        is Int -> pick { 2 }
        else -> 3
    }
}
fun compoundIndex(arr: IntArray) {
    arr[pick { 0 }] += pick { 1 }
}
"#;
    let mut diagnostics = crate::diag::DiagSink::new();
    let mut file = parse_source(source, &LangFeatures::new(), &mut diagnostics);
    assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
    record_local_class_name_provenance(&mut file);

    let mut by_function: std::collections::BTreeMap<String, Vec<(u32, Option<u32>)>> =
        std::collections::BTreeMap::new();
    for (&expr, provenance) in &file.callable_reference_provenance {
        let fn_name = provenance.segments.first().cloned().unwrap_or_default();
        by_function
            .entry(fn_name)
            .or_default()
            .push((file.expr_spans[expr as usize].lo, provenance.ordinal));
    }
    for entries in by_function.values_mut() {
        entries.sort_unstable();
    }
    assert_eq!(
        by_function["matchSubject"]
            .iter()
            .map(|(_, ordinal)| *ordinal)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2)]
    );
    assert_eq!(
        by_function["compoundIndex"]
            .iter()
            .map(|(_, ordinal)| *ordinal)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2)]
    );
}
