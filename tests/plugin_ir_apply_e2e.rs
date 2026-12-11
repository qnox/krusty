use std::path::PathBuf;

use krusty::compiler::ArtifactOrigin;
use krusty::diag::{DiagSink, DiagnosticKind};
use krusty::features::{LangFeatures, Session};
use krusty::frontend::{analyze_source_set_in_and_prepare, PlatformProvider};
use krusty::jvm::jvm_libraries::JvmLibraries;
use krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin;
use krusty::source::SourceInput;
use krusty_jvm::JvmBackend;
use krusty_plugin_api::ir::{
    CallIr, CallableIdentity, CallableKind, Callee, ClassName, Classifier, Constant, ExpressionIr,
    ExpressionKind, ModuleIr, ParameterIr, Span, StatementIr, TypeArgument, TypeIdentity,
    TypeParameterOwner, ValueId, VariableIr,
};
use krusty_plugin_api::{ModuleIrPlugin, ModuleIrRefusal};

use crate::common::{cached_classpath, jdk_modules, run_box, stdlib_jar};

fn kotlin_type(name: &str, nullable: bool) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec![name.into()],
            },
            arguments: Vec::new(),
        },
        nullable,
        annotations: Vec::new(),
    }
}

fn collection_type(name: &str, argument: TypeIdentity) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin.collections".into(),
                classes: vec![name.into()],
            },
            arguments: vec![TypeArgument::Invariant(argument)],
        },
        nullable: false,
        annotations: Vec::new(),
    }
}

fn callable_type_param(index: u32) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::TypeParameter {
            owner: TypeParameterOwner::Callable,
            index,
        },
        nullable: false,
        annotations: Vec::new(),
    }
}

fn expr(kind: ExpressionKind) -> ExpressionIr {
    ExpressionIr {
        span: Span::UNDEFINED,
        kind,
    }
}

struct TransformReport {
    classes: Vec<(String, Vec<u8>)>,
    diagnostics: Vec<(u32, DiagnosticKind, String)>,
}

fn compile_with_plugin(
    sources: &[(&str, &str)],
    paths: &[String],
    plugin: &mut dyn ModuleIrPlugin,
) -> TransformReport {
    let stdlib = stdlib_jar();
    let jdk = jdk_modules();
    let cp = cached_classpath(std::slice::from_ref(&stdlib), Some(&jdk));
    let platform = Box::new(JvmLibraries::new(cp.clone()).expect("JVM libraries"));
    let backend = JvmBackend::new(cp);

    let inputs: Vec<SourceInput<'_>> = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect();
    let stems: Vec<String> = sources
        .iter()
        .map(|(stem, _)| (*stem).to_string())
        .collect();

    let combined_text = sources
        .iter()
        .map(|(_, text)| *text)
        .collect::<Vec<_>>()
        .join("\n");
    let features = LangFeatures::from_source_in_environment(&combined_text);
    let session = Session::from(features);

    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        PlatformProvider::jvm(platform),
        &session,
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diags,
    );

    let mut classes = Vec::new();
    if !diags.has_errors() {
        emit_analyzed_with_module_ir_plugin(
            analysis,
            &stems,
            paths,
            &backend,
            plugin,
            &mut diags,
            &mut |origin: ArtifactOrigin, (path, bytes)| {
                let _ = origin;
                if let Some(internal) = path.strip_suffix(".class") {
                    classes.push((internal.to_string(), bytes));
                }
            },
        );
    }

    let diagnostics = diags
        .diags
        .iter()
        .map(|diag| (diag.file, diag.kind, diag.msg.clone()))
        .collect();
    TransformReport {
        classes,
        diagnostics,
    }
}

struct ClosurePlugin<F>(F);

impl<F> ModuleIrPlugin for ClosurePlugin<F>
where
    F: FnMut(&ModuleIr) -> Result<ModuleIr, ModuleIrRefusal>,
{
    fn transform(&mut self, module: &ModuleIr) -> Result<ModuleIr, ModuleIrRefusal> {
        (self.0)(module)
    }
}

#[test]
fn plugin_rewrites_constants_locals_assignments_and_module_calls() {
    let sources = [
        (
            "Main",
            "package test\n\
             fun helper(a: Int): Int { return a }\n\
             fun untouched(x: String): String { return x }\n\
             fun box(): String {\n\
                 var acc = 10\n\
                 acc = 20\n\
                 return \"initial\"\n\
             }\n",
        ),
        (
            "Other",
            "package test\n\
             fun remote(x: Int): Int { return x }\n",
        ),
    ];
    let paths = vec!["Main.kt".to_string(), "Other.kt".to_string()];

    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();

        // Main.helper(a): return Int constant 3
        out.files[0].functions[0].body.statements = vec![StatementIr::Expression(expr(
            ExpressionKind::Return(Box::new(expr(ExpressionKind::Constant(Constant::Int(3))))),
        ))];

        // Main.untouched(x): left identical to verify untouched bodies stay intact.

        // Other.remote(x): return parameter x directly
        out.files[1].functions[0].body.statements = vec![StatementIr::Expression(expr(
            ExpressionKind::Return(Box::new(expr(ExpressionKind::GetValue(ValueId(0))))),
        ))];

        let plus = CallableIdentity {
            kind: CallableKind::Function {
                name: "plus".into(),
            },
            package: "kotlin".into(),
            classes: vec!["String".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![kotlin_type("Any", true)],
        };
        let sub_sequence = CallableIdentity {
            kind: CallableKind::Function {
                name: "subSequence".into(),
            },
            package: "kotlin".into(),
            classes: vec!["String".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![kotlin_type("Int", false), kotlin_type("Int", false)],
        };
        let to_string = CallableIdentity {
            kind: CallableKind::Function {
                name: "toString".into(),
            },
            package: "kotlin".into(),
            classes: vec!["CharSequence".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        };
        let repeat = CallableIdentity {
            kind: CallableKind::Function {
                name: "repeat".into(),
            },
            package: "kotlin.text".into(),
            classes: Vec::new(),
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: Some(kotlin_type("CharSequence", false)),
            value_parameters: vec![kotlin_type("Int", false)],
        };
        let list_of = CallableIdentity {
            kind: CallableKind::Function {
                name: "listOf".into(),
            },
            package: "kotlin.collections".into(),
            classes: Vec::new(),
            type_parameters: 1,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![callable_type_param(0)],
        };
        let empty_list = CallableIdentity {
            kind: CallableKind::Function {
                name: "emptyList".into(),
            },
            package: "kotlin.collections".into(),
            classes: Vec::new(),
            type_parameters: 1,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        };
        let println = CallableIdentity {
            kind: CallableKind::Function {
                name: "println".into(),
            },
            package: "kotlin.io".into(),
            classes: Vec::new(),
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![kotlin_type("Any", true)],
        };

        let concat = |acc: ExpressionIr, arg: ExpressionIr| -> ExpressionIr {
            expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(plus.clone())),
                ty: kotlin_type("String", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(acc), Some(arg)],
            })))
        };
        let sep = || expr(ExpressionKind::Constant(Constant::String("|".into())));

        out.files[0].functions[2].body.statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "a".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 0,
                    },
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(1))))],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "b".into(),
                ty: kotlin_type("Long", false),
                mutable: true,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Long(10)))),
            }),
            StatementIr::Expression(expr(ExpressionKind::SetValue {
                value: ValueId(1),
                to: Box::new(expr(ExpressionKind::Constant(Constant::Long(20)))),
            })),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "flag".into(),
                ty: kotlin_type("Boolean", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Boolean(true)))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "nothing".into(),
                ty: kotlin_type("String", true),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Null(kotlin_type(
                    "String", true,
                ))))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "c".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 1,
                        function: 0,
                    },
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(0))))],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "rep".into(),
                ty: kotlin_type("String", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(repeat)),
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![
                        Some(expr(ExpressionKind::Constant(Constant::String(
                            "OK".into(),
                        )))),
                        Some(expr(ExpressionKind::Constant(Constant::Int(2)))),
                    ],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "sub".into(),
                ty: kotlin_type("CharSequence", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(sub_sequence)),
                    ty: kotlin_type("CharSequence", false),
                    type_arguments: Vec::new(),
                    arguments: vec![
                        Some(expr(ExpressionKind::Constant(Constant::String(
                            "xxOK".into(),
                        )))),
                        Some(expr(ExpressionKind::Constant(Constant::Int(2)))),
                        Some(expr(ExpressionKind::Constant(Constant::Int(4)))),
                    ],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "xs".into(),
                ty: collection_type("List", kotlin_type("Int", false)),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(list_of)),
                    ty: collection_type("List", kotlin_type("Int", false)),
                    type_arguments: vec![kotlin_type("Int", false)],
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(4))))],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "emp".into(),
                ty: collection_type("List", kotlin_type("String", false)),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(empty_list)),
                    ty: collection_type("List", kotlin_type("String", false)),
                    type_arguments: vec![kotlin_type("String", false)],
                    arguments: Vec::new(),
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "txt".into(),
                ty: kotlin_type("String", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(to_string)),
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(6))))],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "kept".into(),
                ty: kotlin_type("String", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 1,
                    },
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(9))))],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(println)),
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(10))))],
            })))),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(concat(
                concat(
                    concat(
                        concat(
                            concat(
                                concat(
                                    concat(
                                        concat(
                                            concat(
                                                concat(
                                                    concat(
                                                        concat(
                                                            expr(ExpressionKind::Constant(
                                                                Constant::String("".into()),
                                                            )),
                                                            expr(ExpressionKind::GetValue(
                                                                ValueId(4),
                                                            )),
                                                        ),
                                                        sep(),
                                                    ),
                                                    expr(ExpressionKind::GetValue(ValueId(1))),
                                                ),
                                                sep(),
                                            ),
                                            expr(ExpressionKind::GetValue(ValueId(2))),
                                        ),
                                        sep(),
                                    ),
                                    expr(ExpressionKind::GetValue(ValueId(3))),
                                ),
                                sep(),
                            ),
                            expr(ExpressionKind::GetValue(ValueId(5))),
                        ),
                        sep(),
                    ),
                    expr(ExpressionKind::GetValue(ValueId(7))),
                ),
                concat(
                    sep(),
                    concat(
                        expr(ExpressionKind::GetValue(ValueId(8))),
                        concat(sep(), expr(ExpressionKind::GetValue(ValueId(10)))),
                    ),
                ),
            ))))),
        ];
        Ok(out)
    });

    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert!(!report.classes.is_empty());

    let stdlib: PathBuf = stdlib_jar();
    assert_eq!(
        run_box(&report.classes, "test.MainKt", &[stdlib]).as_deref(),
        Some("3|20|true|null|OKOK|[3]|[]|OK")
    );
}

#[test]
fn plugin_refusals_report_plugin_refusal_and_emit_nothing() {
    let sources = [(
        "Main",
        "package test\nfun box(x: Int): String {\n    val y = x\n    return \"OK\"\n}\n",
    )];
    let paths = vec!["Main.kt".to_string()];

    // 1. paths.len() != stems.len()
    let mut noop = ClosurePlugin(|input: &ModuleIr| Ok(input.clone()));
    let mismatch = compile_with_plugin(&sources, &[], &mut noop);
    assert!(mismatch.classes.is_empty());
    assert_eq!(
        mismatch.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "compiler plugins need the path of every source: 0 paths were given for 1 sources"
                .into()
        )]
    );

    // 2. Plugin returns Err(ModuleIrRefusal)
    let mut err_plugin = ClosurePlugin(|_: &ModuleIr| {
        Err(ModuleIrRefusal {
            message: "explicit refusal".into(),
        })
    });
    let explicit = compile_with_plugin(&sources, &paths, &mut err_plugin);
    assert!(explicit.classes.is_empty());
    assert_eq!(
        explicit.diagnostics,
        vec![(0, DiagnosticKind::PluginRefusal, "explicit refusal".into())]
    );

    // 3. Signature mutation (adding a parameter)
    let mut sig_mutation = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].parameters.push(ParameterIr {
            span: Span::UNDEFINED,
            name: "extra".into(),
            ty: kotlin_type("Int", false),
        });
        Ok(out)
    });
    let sig_report = compile_with_plugin(&sources, &paths, &mut sig_mutation);
    assert!(sig_report.classes.is_empty());
    assert_eq!(
        sig_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "compiler plugin changed signature of function `box`".into()
        )]
    );

    // 4. File count mutation
    let mut file_mutation = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files.clear();
        Ok(out)
    });
    let file_report = compile_with_plugin(&sources, &paths, &mut file_mutation);
    assert!(file_report.classes.is_empty());
    assert_eq!(
        file_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "compiler plugin returned 0 files for a module of 1 files".into()
        )]
    );

    // 5. Function count mutation
    let mut func_mutation = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions.clear();
        Ok(out)
    });
    let func_report = compile_with_plugin(&sources, &paths, &mut func_mutation);
    assert!(func_report.classes.is_empty());
    assert_eq!(
        func_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "compiler plugin returned 0 functions in `Main.kt` for 1 encoded functions".into()
        )]
    );

    // 6. Out-of-range ValueId
    let mut bad_slot = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.statements = vec![StatementIr::Expression(expr(
            ExpressionKind::Return(Box::new(expr(ExpressionKind::GetValue(ValueId(99))))),
        ))];
        Ok(out)
    });
    let slot_report = compile_with_plugin(&sources, &paths, &mut bad_slot);
    assert!(slot_report.classes.is_empty());
    assert_eq!(
        slot_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR referenced unknown local slot 99".into()
        )]
    );

    // 7. Assigning to an immutable val (or parameter)
    let mut assign_val = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.statements[1] =
            StatementIr::Expression(expr(ExpressionKind::SetValue {
                value: ValueId(1),
                to: Box::new(expr(ExpressionKind::Constant(Constant::Int(2)))),
            }));
        Ok(out)
    });
    let assign_report = compile_with_plugin(&sources, &paths, &mut assign_val);
    assert!(assign_report.classes.is_empty());
    assert_eq!(
        assign_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR assigned immutable local slot 1".into()
        )]
    );

    // 8. Calling a non-existent external function
    let mut missing_ext = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: "noSuchFunction".into(),
                    },
                    package: "kotlin.io".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: Vec::new(),
                })),
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: Vec::new(),
            }))));
        Ok(out)
    });
    let ext_report = compile_with_plugin(&sources, &paths, &mut missing_ext);
    assert!(ext_report.classes.is_empty());
    assert_eq!(
        ext_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR called unknown external callable `noSuchFunction` in `kotlin.io`".into()
        )]
    );

    // 9. Non-nullable Constant::Null
    let mut non_null_null = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.statements[1] =
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Constant(Constant::Null(kotlin_type("String", false))),
            )))));
        Ok(out)
    });
    let non_null_report = compile_with_plugin(&sources, &paths, &mut non_null_null);
    assert!(non_null_report.classes.is_empty());
    assert_eq!(
        non_null_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR produced a non-nullable null constant".into()
        )]
    );
}
