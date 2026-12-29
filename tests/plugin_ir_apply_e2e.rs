use std::io::Write;
use std::path::PathBuf;

use krusty::backend::Entry;
use krusty::compilation_target::CompilationTarget;
use krusty::compiler::{emit_analyzed_to, ArtifactOrigin};
use krusty::diag::{DiagSink, DiagnosticKind};
use krusty::features::{LangFeatures, Session};
use krusty::frontend::{
    analyze_source_set_in_and_prepare, analyze_source_set_streaming, PlatformProvider,
};
use krusty::jvm::jvm_libraries::JvmLibraries;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::plugin_ir_apply::{
    emit_analyzed_with_module_ir_plugin, emit_module_with_module_ir_plugin,
};
use krusty::source::SourceInput;
use krusty_jvm::JvmBackend;
use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, BodyIr, BranchIr, CallIr, CallOrigin, CallableIdentity, CallableKind,
    Callee, CatchIr, ClassName, Classifier, Constant, ExpressionIr, ExpressionKind,
    FunctionExpressionIr, ModuleIr, ParameterIr, Span, StatementIr, TryIr, TypeArgument,
    TypeIdentity, TypeParameterOwner, ValueId, VariableIr, WhenIr, WhenOrigin,
};
use krusty_plugin_api::{ModuleIrPlugin, ModuleIrRefusal};
use krusty_wasm::{WasmBackend, WasmTarget};

use crate::common::{fresh_classpath, jdk_modules, run_box, scratch_dir, stdlib_jar};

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
            definitely_non_null: false,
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
    compile_with_plugin_on(sources, paths, &[], plugin)
}

fn compile_with_plugin_on(
    sources: &[(&str, &str)],
    paths: &[String],
    extra_jars: &[PathBuf],
    plugin: &mut dyn ModuleIrPlugin,
) -> TransformReport {
    let stdlib = stdlib_jar();
    let jdk = jdk_modules();
    let mut jars = vec![stdlib];
    jars.extend(extra_jars.iter().cloned());
    let cp = fresh_classpath(&jars, Some(&jdk));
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

fn build_dependency_jar(name: &str, sources: &[(&str, &str)]) -> PathBuf {
    let dir = scratch_dir().expect("scratch dir");
    let jar_path = dir.join(name);
    let stdlib = stdlib_jar();
    let jdk = jdk_modules();
    let cp = fresh_classpath(std::slice::from_ref(&stdlib), Some(&jdk));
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
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        PlatformProvider::jvm(platform),
        &Session::from(LangFeatures::from_source_in_environment("")),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let mut artifacts = Vec::new();
    emit_analyzed_to(analysis, &stems, &backend, &mut diags, &mut |artifact| {
        artifacts.push(artifact);
    });
    assert!(!diags.has_errors(), "{:#?}", diags.diags);

    let file = std::fs::File::create(&jar_path).expect("create dependency jar");
    let mut archive = zip::ZipWriter::new(file);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (entry, bytes) in artifacts {
        archive.start_file(entry, opts).expect("start jar entry");
        archive.write_all(&bytes).expect("write jar bytes");
    }
    archive.finish().expect("finish jar");
    jar_path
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
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::Constant(Constant::Int(3)))),
            )))];

        // Main.untouched(x): left identical to verify untouched bodies stay intact.

        // Other.remote(x): return parameter x directly
        out.files[1].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::GetValue(ValueId(0)))),
            )))];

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
                origin: CallOrigin::None,
                ty: kotlin_type("String", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(acc), Some(arg)],
            })))
        };
        let sep = || expr(ExpressionKind::Constant(Constant::String("|".into())));

        out.files[0].functions[2].body.as_mut().unwrap().statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "a".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 0,
                    },
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(2))))],
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "b".into(),
                ty: kotlin_type("Long", false),
                mutable: true,
                temporary: false,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Boolean(true)))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "nothing".into(),
                ty: kotlin_type("String", true),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Null(kotlin_type(
                    "String", true,
                ))))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "c".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 1,
                        function: 0,
                    },
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(repeat)),
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(sub_sequence)),
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(list_of)),
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(empty_list)),
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(to_string)),
                    origin: CallOrigin::None,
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
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 1,
                    },
                    origin: CallOrigin::None,
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(9))))],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(println)),
                origin: CallOrigin::None,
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
                                                            expr(ExpressionKind::GetValue(
                                                                ValueId(1),
                                                            )),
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
                        sep(),
                    ),
                    expr(ExpressionKind::GetValue(ValueId(8))),
                ),
                concat(sep(), expr(ExpressionKind::GetValue(ValueId(10)))),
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
            annotations: Vec::new(),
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
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::GetValue(ValueId(99)))),
            )))];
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
        out.files[0].functions[0].body.as_mut().unwrap().statements[1] =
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
        out.files[0].functions[0].body.as_mut().unwrap().statements[0] =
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
                origin: CallOrigin::None,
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
        out.files[0].functions[0].body.as_mut().unwrap().statements[1] =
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

#[test]
fn plugin_type_checks_and_shape_refusals() {
    let dep_jar = build_dependency_jar(
        "plugin-dep.jar",
        &[(
            "Dep",
            "package dep\nsuspend fun work(x: Int): Int = x + 1\nvar counter: Int = 10\n",
        )],
    );
    let sources = [(
        "Main",
        "package test\n\
         fun helper(a: Int): Int = a\n\
         fun box(x: Int): String {\n\
             var y = x\n\
             return \"OK\"\n\
         }\n",
    )];
    let paths = vec!["Main.kt".to_string()];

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

    // 1. Variable initializer type mismatch
    let mut bad_var = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1]
            .body
            .as_mut()
            .unwrap()
            .statements
            .insert(
                0,
                StatementIr::Variable(VariableIr {
                    span: Span::UNDEFINED,
                    name: "bad".into(),
                    ty: kotlin_type("Int", false),
                    mutable: false,
                    temporary: false,
                    initializer: Some(expr(ExpressionKind::Constant(Constant::String(
                        "no".into(),
                    )))),
                }),
            );
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_var);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR initialized variable `bad`: `String` is not assignable to `Int`".into()
        )]
    );

    // 2. SetValue type mismatch
    let mut bad_set = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[1] =
            StatementIr::Expression(expr(ExpressionKind::SetValue {
                value: ValueId(1),
                to: Box::new(expr(ExpressionKind::Constant(Constant::String(
                    "no".into(),
                )))),
            }));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_set);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR assigned local slot 1: `String` is not assignable to `Int`".into()
        )]
    );

    // 3. Return type mismatch
    let mut bad_ret = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[1] =
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Constant(Constant::Int(123)),
            )))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_ret);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR returned incompatible value: `Int` is not assignable to `String`".into()
        )]
    );

    // 4. Module call argument type mismatch
    let mut bad_mod_arg = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::Module {
                    file: 0,
                    function: 0,
                },
                origin: CallOrigin::None,
                ty: kotlin_type("Int", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::Constant(Constant::String(
                    "no".into(),
                ))))],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_mod_arg);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR passed argument 0 to module function `helper`: `String` is not assignable to `Int`".into()
        )]
    );

    // 5. Module call call.ty mismatch
    let mut bad_mod_ty = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::Module {
                    file: 0,
                    function: 0,
                },
                origin: CallOrigin::None,
                ty: kotlin_type("String", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(1))))],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_mod_ty);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR typed call to module function `helper`: `Int` is not assignable to `String`"
                .into()
        )]
    );

    // 6. External call wrong receiver and nullable receiver
    let mut bad_ext_recv = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("CharSequence", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(0)))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                ],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_ext_recv);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR passed receiver `Int` to member `subSequence`".into()
        )]
    );

    let mut null_ext_recv = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("CharSequence", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::Null(kotlin_type(
                        "String", true,
                    ))))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(0)))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                ],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut null_ext_recv);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR passed receiver `String?` to member `subSequence`".into()
        )]
    );

    // 7. External call argument type mismatch
    let mut bad_ext_arg = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("CharSequence", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::String(
                        "ok".into(),
                    )))),
                    Some(expr(ExpressionKind::Constant(Constant::String(
                        "no".into(),
                    )))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                ],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_ext_arg);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR passed argument 0 to `subSequence`: `String` is not assignable to `Int`"
                .into()
        )]
    );

    // 8. External call call.ty mismatch
    let mut bad_ext_ty = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("Int", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::String(
                        "ok".into(),
                    )))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(0)))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                ],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut bad_ext_ty);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR typed call to `subSequence`: `CharSequence` is not assignable to `Int`"
                .into()
        )]
    );

    // 9. Unknown dependency class on member call
    let mut unknown_class = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: "ping".into(),
                    },
                    package: "kotlin".into(),
                    classes: vec!["NoSuchClass".into()],
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: Vec::new(),
                })),
                origin: CallOrigin::None,
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(0))))],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut unknown_class);
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR named unknown dependency class `NoSuchClass` in `kotlin`".into()
        )]
    );

    // 10. Calling a suspend dependency from a non-suspend function
    let mut suspend_dep = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[1].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: "work".into(),
                    },
                    package: "dep".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: vec![kotlin_type("Int", false)],
                })),
                origin: CallOrigin::None,
                ty: kotlin_type("Int", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(1))))],
            }))));
        Ok(out)
    });
    let report = compile_with_plugin_on(
        &sources,
        &paths,
        std::slice::from_ref(&dep_jar),
        &mut suspend_dep,
    );
    assert!(report.classes.is_empty());
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR called suspend dependency `work` from a non-suspend function".into()
        )]
    );
}

#[test]
fn plugin_rewrites_dependency_properties_and_defaults() {
    let dep_jar = build_dependency_jar(
        "plugin-prop-dep.jar",
        &[(
            "Dep",
            "package dep\n\
             var counter: Int = 10\n\
             fun addWithDefault(a: Int, b: Int = 5): Int = a + b\n\
             fun formatResult(a: Int, b: Int, c: Int): String = \"$a|$b|$c\"\n",
        )],
    );
    let sources = [("Main", "package test\nfun box(): String = \"initial\"\n")];
    let paths = vec!["Main.kt".to_string()];

    let counter_get = CallableIdentity {
        kind: CallableKind::Property {
            name: "counter".into(),
        },
        package: "dep".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: Vec::new(),
    };
    let counter_set = CallableIdentity {
        kind: CallableKind::PropertySetter {
            name: "counter".into(),
        },
        package: "dep".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin_type("Int", false)],
    };
    let string_length = CallableIdentity {
        kind: CallableKind::Property {
            name: "length".into(),
        },
        package: "kotlin".into(),
        classes: vec!["String".into()],
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: Vec::new(),
    };
    let add_with_default = CallableIdentity {
        kind: CallableKind::Function {
            name: "addWithDefault".into(),
        },
        package: "dep".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin_type("Int", false), kotlin_type("Int", false)],
    };

    let format_result = CallableIdentity {
        kind: CallableKind::Function {
            name: "formatResult".into(),
        },
        package: "dep".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![
            kotlin_type("Int", false),
            kotlin_type("Int", false),
            kotlin_type("Int", false),
        ],
    };

    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "initial".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(counter_get.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: Vec::new(),
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "added".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(add_with_default.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(0)))), None],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(counter_set.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(1))))],
            })))),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "updated".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(counter_get.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: Vec::new(),
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "len".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(string_length.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::String(
                        "hello".into(),
                    ))))],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(format_result.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![
                        Some(expr(ExpressionKind::GetValue(ValueId(0)))),
                        Some(expr(ExpressionKind::GetValue(ValueId(3)))),
                        Some(expr(ExpressionKind::GetValue(ValueId(2)))),
                    ],
                })),
            ))))),
        ];
        Ok(out)
    });

    let report = compile_with_plugin_on(
        &sources,
        &paths,
        std::slice::from_ref(&dep_jar),
        &mut plugin,
    );
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    assert_eq!(
        run_box(&report.classes, "test.MainKt", &[stdlib_jar(), dep_jar]).as_deref(),
        Some("10|5|15")
    );
}

#[test]
fn plugin_rewrites_module_on_wasm_klib_backend() {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);

    let initial_sources = [
        ("Helper", "package test\nfun passCount(x: Int): Int = x\n"),
        ("Main", "package test\nfun box(): String = \"initial\"\n"),
    ];
    let paths = vec!["Helper.kt".to_string(), "Main.kt".to_string()];
    let stems = vec!["Helper".to_string(), "Main".to_string()];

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

    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[1].functions[0].body.as_mut().unwrap().statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "count".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 0,
                    },
                    origin: CallOrigin::None,
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(2))))],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(repeat.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin_type("String", false),
                    type_arguments: Vec::new(),
                    arguments: vec![
                        Some(expr(ExpressionKind::Constant(Constant::String(
                            "OK".into(),
                        )))),
                        Some(expr(ExpressionKind::GetValue(ValueId(0)))),
                    ],
                })),
            ))))),
        ];
        Ok(out)
    });

    let emit_wasm = |sources: &[(&str, &str)], plugin: Option<&mut dyn ModuleIrPlugin>| {
        let inputs: Vec<SourceInput<'_>> = sources
            .iter()
            .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
            .collect();
        let mut diags = DiagSink::new();
        let analysis = analyze_source_set_streaming(
            &inputs,
            PlatformProvider::new(
                CompilationTarget::WasmJs,
                Box::new(libraries.for_compilation()),
            ),
            &Session::from(LangFeatures::from_source_in_environment("")),
            &mut diags,
        );
        let mut artifacts = Vec::new();
        if !diags.has_errors() {
            if let Some(plugin) = plugin {
                emit_analyzed_with_module_ir_plugin(
                    analysis,
                    &stems,
                    &paths,
                    &backend,
                    plugin,
                    &mut diags,
                    &mut |_, artifact| artifacts.push(artifact),
                );
            } else {
                emit_analyzed_to(analysis, &stems, &backend, &mut diags, &mut |artifact| {
                    artifacts.push(artifact)
                });
            }
        }
        assert!(!diags.has_errors(), "{:#?}", diags.diags);
        artifacts
    };

    let run_wasm = |label: &str, artifacts: &[(String, Vec<u8>)]| -> String {
        let dir = scratch_dir().expect("wasm scratch dir").join(label);
        std::fs::create_dir_all(&dir).expect("create wasm run dir");
        let mut loader = None;
        for (name, bytes) in artifacts {
            std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
            if name.ends_with(".mjs") {
                loader = Some(dir.join(name));
            }
        }
        let loader = loader.expect("emitted wasm loader .mjs");
        let output = std::process::Command::new("node")
            .arg("--no-warnings")
            .arg(loader)
            .output()
            .expect("run node on WasmGC loader");
        assert!(
            output.status.success(),
            "node failed ({:?}): {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    let rewritten = emit_wasm(&initial_sources, Some(&mut plugin));
    assert!(rewritten
        .iter()
        .any(|(name, bytes)| name.ends_with(".wasm") && !bytes.is_empty()));
    let reference_sources = [
        ("Helper", "package test\nfun passCount(x: Int): Int = x\n"),
        (
            "Main",
            "package test\nfun box(): String {\n    val count = passCount(2)\n    return \"OK\".repeat(count)\n}\n",
        ),
    ];
    let reference = emit_wasm(&reference_sources, None);
    let rewritten_out = run_wasm("rewritten", &rewritten);
    let reference_out = run_wasm("reference", &reference);
    assert_eq!(rewritten_out, reference_out);
    assert!(
        rewritten_out.ends_with(&format!("{}OKOK", krusty::backend::BOX_RESULT_FRAME)),
        "unexpected wasm box output: {rewritten_out:?}"
    );
}

fn function0_type(ret: TypeIdentity) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec!["Function0".into()],
            },
            arguments: vec![TypeArgument::Invariant(ret)],
        },
        nullable: false,
        annotations: Vec::new(),
    }
}

#[test]
fn synthetic_power_assert_rewrite_runs_on_jvm_and_wasm() {
    let sources = [
        (
            "Helper",
            "package test\nfun myAssert(cond: Boolean, msg: String) {\n    if (!cond) error(msg)\n}\n",
        ),
        (
            "Main",
            "package test\nfun checkEq(a: Int, b: Int) {\n    require(a == b)\n}\nfun checkCustom(a: Int, b: Int) {\n    myAssert(a == b, \"plain\")\n}\nfun box(): String = \"untouched\"\n",
        ),
    ];
    let paths = vec!["Helper.kt".to_string(), "Main.kt".to_string()];

    let eqeq = CallableIdentity {
        kind: CallableKind::Function {
            name: "EQEQ".into(),
        },
        package: "kotlin.internal.ir".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin_type("Any", true), kotlin_type("Any", true)],
    };
    let require_lazy = CallableIdentity {
        kind: CallableKind::Function {
            name: "require".into(),
        },
        package: "kotlin".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![
            kotlin_type("Boolean", false),
            function0_type(kotlin_type("Any", false)),
        ],
    };
    let throwable_message = CallableIdentity {
        kind: CallableKind::Property {
            name: "message".into(),
        },
        package: "kotlin".into(),
        classes: vec!["Throwable".into()],
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: Vec::new(),
    };

    let build_rewritten = |input: &ModuleIr| {
        let mut out = input.clone();
        // Function 0 of Main.kt: checkEq(a: Int, b: Int)
        out.files[1].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Block(
                Box::new(BlockIr {
                    ty: kotlin_type("Unit", false),
                    origin: BlockOrigin::None,
                    statements: vec![
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "tmp0".into(),
                            ty: kotlin_type("Int", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::GetValue(ValueId(0)))),
                        }),
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "tmp1".into(),
                            ty: kotlin_type("Int", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::GetValue(ValueId(1)))),
                        }),
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "tmp2".into(),
                            ty: kotlin_type("Boolean", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::External(Box::new(eqeq.clone())),
                                origin: CallOrigin::Eqeq,
                                ty: kotlin_type("Boolean", false),
                                type_arguments: Vec::new(),
                                arguments: vec![
                                    Some(expr(ExpressionKind::GetValue(ValueId(2)))),
                                    Some(expr(ExpressionKind::GetValue(ValueId(3)))),
                                ],
                            })))),
                        }),
                        StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                            callee: Callee::External(Box::new(require_lazy.clone())),
                            origin: CallOrigin::None,
                            ty: kotlin_type("Unit", false),
                            type_arguments: Vec::new(),
                            arguments: vec![
                                Some(expr(ExpressionKind::GetValue(ValueId(4)))),
                                Some(expr(ExpressionKind::FunctionExpression(Box::new(
                                    FunctionExpressionIr {
                                        ty: function0_type(kotlin_type("Any", false)),
                                        function_span: Span::UNDEFINED,
                                        parameters: Vec::new(),
                                        return_type: kotlin_type("String", false),
                                        body: BodyIr {
                                            span: Span::UNDEFINED,
                                            statements: vec![StatementIr::Expression(expr(
                                                ExpressionKind::Return(Box::new(expr(
                                                    ExpressionKind::StringConcatenation(vec![
                                                        expr(ExpressionKind::Constant(
                                                            Constant::String("require(".into()),
                                                        )),
                                                        expr(ExpressionKind::GetValue(ValueId(2))),
                                                        expr(ExpressionKind::Constant(
                                                            Constant::String(" == ".into()),
                                                        )),
                                                        expr(ExpressionKind::GetValue(ValueId(3))),
                                                        expr(ExpressionKind::Constant(
                                                            Constant::String(") -> ".into()),
                                                        )),
                                                        expr(ExpressionKind::GetValue(ValueId(4))),
                                                    ]),
                                                ))),
                                            ))],
                                        },
                                    },
                                )))),
                            ],
                        })))),
                    ],
                }),
            )))];

        // Function 1 of Main.kt: checkCustom(a: Int, b: Int) -> calls Helper.kt::myAssert(cond, msg)
        out.files[1].functions[1].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Block(
                Box::new(BlockIr {
                    ty: kotlin_type("Unit", false),
                    origin: BlockOrigin::None,
                    statements: vec![
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "c0".into(),
                            ty: kotlin_type("Int", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::GetValue(ValueId(0)))),
                        }),
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "c1".into(),
                            ty: kotlin_type("Int", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::GetValue(ValueId(1)))),
                        }),
                        StatementIr::Variable(VariableIr {
                            span: Span::UNDEFINED,
                            name: "c2".into(),
                            ty: kotlin_type("Boolean", false),
                            mutable: false,
                            temporary: false,
                            initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::External(Box::new(eqeq.clone())),
                                origin: CallOrigin::Eqeq,
                                ty: kotlin_type("Boolean", false),
                                type_arguments: Vec::new(),
                                arguments: vec![
                                    Some(expr(ExpressionKind::GetValue(ValueId(2)))),
                                    Some(expr(ExpressionKind::GetValue(ValueId(3)))),
                                ],
                            })))),
                        }),
                        StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                            callee: Callee::Module {
                                file: 0,
                                function: 0,
                            },
                            origin: CallOrigin::None,
                            ty: kotlin_type("Unit", false),
                            type_arguments: Vec::new(),
                            arguments: vec![
                                Some(expr(ExpressionKind::GetValue(ValueId(4)))),
                                Some(expr(ExpressionKind::StringConcatenation(vec![
                                    expr(ExpressionKind::Constant(Constant::String(
                                        "custom:".into(),
                                    ))),
                                    expr(ExpressionKind::GetValue(ValueId(2))),
                                    expr(ExpressionKind::Constant(Constant::String("!=".into()))),
                                    expr(ExpressionKind::GetValue(ValueId(3))),
                                ]))),
                            ],
                        })))),
                    ],
                }),
            )))];

        // Function 2 of Main.kt: box(): String — tries both assertions + when + throw/catch
        out.files[1].functions[2].body.as_mut().unwrap().statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "first".into(),
                ty: kotlin_type("String", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Try(Box::new(TryIr {
                    ty: kotlin_type("String", false),
                    try_result: Box::new(expr(ExpressionKind::Block(Box::new(BlockIr {
                        ty: kotlin_type("String", false),
                        origin: BlockOrigin::None,
                        statements: vec![
                            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::Module {
                                    file: 1,
                                    function: 0,
                                },
                                origin: CallOrigin::None,
                                ty: kotlin_type("Unit", false),
                                type_arguments: Vec::new(),
                                arguments: vec![
                                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                                    Some(expr(ExpressionKind::Constant(Constant::Int(2)))),
                                ],
                            })))),
                            StatementIr::Expression(expr(ExpressionKind::Constant(
                                Constant::String("no-throw".into()),
                            ))),
                        ],
                    })))),
                    catches: vec![CatchIr {
                        span: Span::UNDEFINED,
                        parameter: VariableIr {
                            span: Span::UNDEFINED,
                            name: "e".into(),
                            ty: kotlin_type("Throwable", false),
                            mutable: false,
                            temporary: false,
                            initializer: None,
                        },
                        result: expr(ExpressionKind::StringConcatenation(vec![expr(
                            ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::External(Box::new(throwable_message.clone())),
                                origin: CallOrigin::GetProperty,
                                ty: kotlin_type("String", true),
                                type_arguments: Vec::new(),
                                arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(0))))],
                            })),
                        )])),
                    }],
                    finally: None,
                })))),
            }),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "second".into(),
                ty: kotlin_type("String", false),
                mutable: false,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Try(Box::new(TryIr {
                    ty: kotlin_type("String", false),
                    try_result: Box::new(expr(ExpressionKind::When(Box::new(WhenIr {
                        ty: kotlin_type("String", false),
                        origin: WhenOrigin::If,
                        branches: vec![
                            BranchIr {
                                span: Span::UNDEFINED,
                                condition: expr(ExpressionKind::Constant(Constant::Boolean(true))),
                                result: expr(ExpressionKind::Block(Box::new(BlockIr {
                                    ty: kotlin_type("String", false),
                                    origin: BlockOrigin::None,
                                    statements: vec![
                                        StatementIr::Expression(expr(ExpressionKind::Call(
                                            Box::new(CallIr {
                                                callee: Callee::Module {
                                                    file: 1,
                                                    function: 1,
                                                },
                                                origin: CallOrigin::None,
                                                ty: kotlin_type("Unit", false),
                                                type_arguments: Vec::new(),
                                                arguments: vec![
                                                    Some(expr(ExpressionKind::Constant(
                                                        Constant::Int(3),
                                                    ))),
                                                    Some(expr(ExpressionKind::Constant(
                                                        Constant::Int(4),
                                                    ))),
                                                ],
                                            }),
                                        ))),
                                        StatementIr::Expression(expr(ExpressionKind::Constant(
                                            Constant::String("no-throw".into()),
                                        ))),
                                    ],
                                }))),
                            },
                            BranchIr {
                                span: Span::UNDEFINED,
                                condition: expr(ExpressionKind::Constant(Constant::Boolean(true))),
                                result: expr(ExpressionKind::Constant(Constant::String(
                                    "unreachable".into(),
                                ))),
                            },
                        ],
                    })))),
                    catches: vec![CatchIr {
                        span: Span::UNDEFINED,
                        parameter: VariableIr {
                            span: Span::UNDEFINED,
                            name: "e".into(),
                            ty: kotlin_type("Throwable", false),
                            mutable: false,
                            temporary: false,
                            initializer: None,
                        },
                        result: expr(ExpressionKind::StringConcatenation(vec![expr(
                            ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::External(Box::new(throwable_message.clone())),
                                origin: CallOrigin::GetProperty,
                                ty: kotlin_type("String", true),
                                type_arguments: Vec::new(),
                                arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(1))))],
                            })),
                        )])),
                    }],
                    finally: None,
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::StringConcatenation(vec![
                    expr(ExpressionKind::GetValue(ValueId(0))),
                    expr(ExpressionKind::Constant(Constant::String("|".into()))),
                    expr(ExpressionKind::GetValue(ValueId(1))),
                ]),
            ))))),
        ];
        Ok(out)
    };

    let expected = "require(1 == 2) -> false|custom:3!=4";

    // JVM verification
    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| build_rewritten(input));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    // Wasm verification (exercises Inline Lambda `ExpandInIr` for `kotlin.require`)
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Helper".to_string(), "Main".to_string()];
    let inputs: Vec<SourceInput<'_>> = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect();
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| build_rewritten(input));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("synthetic-power-assert");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}

#[test]
fn emit_module_with_module_ir_plugin_transforms_before_klib_metadata_and_wasm_emission() {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let metadata = krusty::klib_writer::backend::KlibBackend::new(
        krusty::klib::write::KlibPlatform::WasmJs,
        krusty::klib::write::KlibStamp::new(
            krusty::kotlin_version::environment_release(),
            LangFeatures::from_source_in_environment("").language_version(),
        ),
    );

    let sources = [("Main", "package test\nfun box(): String = \"initial\"\n")];
    let paths = vec!["Main.kt".to_string()];
    let stems = vec!["Main".to_string()];
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::Constant(Constant::String(
                    "OK".into(),
                )))),
            )))];
        Ok(out)
    });

    let inputs: Vec<SourceInput<'_>> = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect();
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);

    let mut session = krusty::compiler::EmissionSession::new(&backend);
    let emitted = emit_module_with_module_ir_plugin(
        &mut session,
        analysis,
        &stems,
        &paths,
        &metadata,
        &mut plugin,
        &mut diags,
    )
    .expect("KLIB dependency module emitted");
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    assert!(emitted
        .artifacts()
        .iter()
        .any(|(name, bytes)| name == "default/ir/irDeclarations.knd" && !bytes.is_empty()));

    let artifacts = session.finish("box", &mut diags);
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("emit-module-plugin-wasm");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, "OK");
}

#[test]
fn power_assert_ir_constructs_refuse_invalid_shapes_explicitly() {
    let sources = [("Main", "package test\nfun box(): String = \"ok\"\n")];
    let paths = vec!["Main.kt".to_string()];

    // Empty non-Unit block
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::Block(Box::new(BlockIr {
                    ty: kotlin_type("String", false),
                    origin: BlockOrigin::None,
                    statements: Vec::new(),
                })))),
            )))];
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR produced an empty non-Unit block".to_string()
        )]
    );

    // Non-Unit block ending in Variable declaration
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::Block(Box::new(BlockIr {
                    ty: kotlin_type("String", false),
                    origin: BlockOrigin::None,
                    statements: vec![StatementIr::Variable(VariableIr {
                        span: Span::UNDEFINED,
                        name: "s".into(),
                        ty: kotlin_type("String", false),
                        mutable: false,
                        temporary: false,
                        initializer: Some(expr(ExpressionKind::Constant(Constant::String(
                            "x".into(),
                        )))),
                    })],
                })))),
            )))];
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR ended a value-producing block with a declaration".to_string()
        )]
    );

    // Mutable outer capture inside FunctionExpression
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "x".into(),
                ty: kotlin_type("Int", false),
                mutable: true,
                temporary: false,
                initializer: Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
            }),
            StatementIr::Expression(expr(ExpressionKind::FunctionExpression(Box::new(
                FunctionExpressionIr {
                    ty: function0_type(kotlin_type("Unit", false)),
                    function_span: Span::UNDEFINED,
                    parameters: Vec::new(),
                    return_type: kotlin_type("Unit", false),
                    body: BodyIr {
                        span: Span::UNDEFINED,
                        statements: vec![StatementIr::Expression(expr(ExpressionKind::SetValue {
                            value: ValueId(0),
                            to: Box::new(expr(ExpressionKind::Constant(Constant::Int(2)))),
                        }))],
                    },
                },
            )))),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Constant(Constant::String("ok".into())),
            ))))),
        ];
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR lambda mutated captured outer local slot 0".to_string()
        )]
    );

    // Non-Throwable Throw operand
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Throw(Box::new(expr(
                ExpressionKind::Constant(Constant::Int(1)),
            )))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR threw non-Throwable value: `Int` is not assignable to `Throwable`"
                .to_string()
        )]
    );

    // Non-Throwable Catch parameter
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Try(Box::new(TryIr {
                    ty: kotlin_type("String", false),
                    try_result: Box::new(expr(ExpressionKind::Constant(Constant::String(
                        "ok".into(),
                    )))),
                    catches: vec![CatchIr {
                        span: Span::UNDEFINED,
                        parameter: VariableIr {
                            span: Span::UNDEFINED,
                            name: "x".into(),
                            ty: kotlin_type("Int", false),
                            mutable: false,
                            temporary: false,
                            initializer: None,
                        },
                        result: expr(ExpressionKind::Constant(Constant::String("bad".into()))),
                    }],
                    finally: None,
                })),
            )))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR catch parameter type: `Int` is not assignable to `Throwable`".to_string()
        )]
    );

    // Non-Boolean When condition
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::When(Box::new(WhenIr {
                    ty: kotlin_type("String", false),
                    origin: WhenOrigin::If,
                    branches: vec![BranchIr {
                        span: Span::UNDEFINED,
                        condition: expr(ExpressionKind::Constant(Constant::Int(1))),
                        result: expr(ExpressionKind::Constant(Constant::String("ok".into()))),
                    }],
                })),
            )))));
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR when condition: `Int` is not assignable to `Boolean`".to_string()
        )]
    );

    // Unsupported kotlin.internal.ir callable
    let mut plugin = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements = vec![
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: "noSuchInternal".into(),
                    },
                    package: "kotlin.internal.ir".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: vec![kotlin_type("Int", false), kotlin_type("Int", false)],
                })),
                origin: CallOrigin::None,
                ty: kotlin_type("Boolean", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(2)))),
                ],
            })))),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Constant(Constant::String("ok".into())),
            ))))),
        ];
        Ok(out)
    });
    let report = compile_with_plugin(&sources, &paths, &mut plugin);
    assert_eq!(
        report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "plugin IR called unsupported internal callable `kotlin.internal.ir.noSuchInternal`"
                .to_string()
        )]
    );
}

#[test]
fn plugin_inline_lambda_non_tail_return_runs_on_jvm_and_wasm() {
    let sources = [(
        "Main",
        r#"package test
fun runCheck(flag: Boolean): String = if (flag) "early" else "fallthrough"
fun box(): String {
    var a = ""
    try { runCheck(true) } catch (e: Throwable) { a = "${e.message}" }
    var b = ""
    try { runCheck(false) } catch (e: Throwable) { b = "${e.message}" }
    return "$a|$b"
}
"#,
    )];
    let paths = vec!["Main.kt".to_string()];

    let require_lazy = CallableIdentity {
        kind: CallableKind::Function {
            name: "require".into(),
        },
        package: "kotlin".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![
            kotlin_type("Boolean", false),
            function0_type(kotlin_type("Any", false)),
        ],
    };

    let build_rewritten = |input: &ModuleIr| -> ModuleIr {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements = vec![
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(require_lazy.clone())),
                origin: CallOrigin::None,
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Constant(Constant::Boolean(false)))),
                    Some(expr(ExpressionKind::FunctionExpression(Box::new(
                        FunctionExpressionIr {
                            ty: function0_type(kotlin_type("String", false)),
                            function_span: Span::UNDEFINED,
                            parameters: Vec::new(),
                            return_type: kotlin_type("String", false),
                            body: BodyIr {
                                span: Span::UNDEFINED,
                                statements: vec![
                                    StatementIr::Expression(expr(ExpressionKind::When(Box::new(
                                        WhenIr {
                                            ty: kotlin_type("Unit", false),
                                            origin: WhenOrigin::If,
                                            branches: vec![BranchIr {
                                                span: Span::UNDEFINED,
                                                condition: expr(ExpressionKind::GetValue(ValueId(
                                                    0,
                                                ))),
                                                result: expr(ExpressionKind::Return(Box::new(
                                                    expr(ExpressionKind::Constant(
                                                        Constant::String("early-msg".into()),
                                                    )),
                                                ))),
                                            }],
                                        },
                                    )))),
                                    StatementIr::Expression(expr(ExpressionKind::Return(
                                        Box::new(expr(ExpressionKind::Constant(Constant::String(
                                            "fall-msg".into(),
                                        )))),
                                    ))),
                                ],
                            },
                        },
                    )))),
                ],
            })))),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Constant(Constant::String("ok".into())),
            ))))),
        ];
        out
    };

    let expected = "early-msg|fall-msg";

    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Main".to_string()];
    let inputs = vec![SourceInput::kotlin(sources[0].1).with_file_stem("Main")];
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("plugin-non-tail-return");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}

#[test]
fn plugin_string_concatenation_folds_adjacent_constants_on_jvm_and_wasm() {
    let sources = [(
        "Main",
        "package test\nfun formatValue(x: Int): String = \"\"\nfun box(): String = formatValue(7)\n",
    )];
    let paths = vec!["Main.kt".to_string()];
    let build_rewritten = |input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::StringConcatenation(vec![
                    expr(ExpressionKind::Constant(Constant::String("alpha".into()))),
                    expr(ExpressionKind::StringConcatenation(vec![
                        expr(ExpressionKind::Constant(Constant::String("|".into()))),
                        expr(ExpressionKind::Constant(Constant::String("beta:".into()))),
                    ])),
                    expr(ExpressionKind::GetValue(ValueId(0))),
                ]))),
            )))];
        out
    };

    let expected = "alpha|beta:7";
    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    let needle = b"alpha|beta:";
    assert!(
        jvm_report
            .classes
            .iter()
            .any(|(_, bytes)| bytes.windows(needle.len()).any(|window| window == needle)),
        "expected folded string constant `alpha|beta:` in JVM class constant pool"
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Main".to_string()];
    let inputs = vec![SourceInput::kotlin(sources[0].1).with_file_stem("Main")];
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("plugin-concat-folding");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}

#[test]
fn plugin_rewrites_class_and_object_member_functions_on_jvm_and_wasm() {
    let sources = [
        (
            "Model",
            r#"package test
open class Counter {
    fun base(): Int = 10
    fun compute(x: Int): Int = x
}
object MathBox {
    fun scale(x: Int): Int = x
    fun calc(x: Int): Int = x
}
fun forward(c: Counter, x: Int): Int = c.compute(x)
"#,
        ),
        (
            "Main",
            r#"package test
fun box(): String = "initial"
"#,
        ),
    ];
    let paths = vec!["Model.kt".to_string(), "Main.kt".to_string()];

    let int_plus = CallableIdentity {
        kind: CallableKind::Function {
            name: "plus".into(),
        },
        package: "kotlin".into(),
        classes: vec!["Int".into()],
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin_type("Int", false)],
    };
    let math_box_name = ClassName {
        package: "test".into(),
        classes: vec!["MathBox".into()],
    };

    let build_rewritten = |input: &ModuleIr| -> ModuleIr {
        let mut out = input.clone();
        // Rewrite Counter.compute(x) to `this.base() + x` using <this> at ValueId(0) and x at ValueId(1).
        out.files[0].classes[0].functions[1]
            .body
            .as_mut()
            .unwrap()
            .statements = vec![StatementIr::Expression(expr(ExpressionKind::Return(
            Box::new(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(int_plus.clone())),
                origin: CallOrigin::Plus,
                ty: kotlin_type("Int", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::ModuleMember {
                            file: 0,
                            class: 0,
                            function: 0,
                            inherited_by: None,
                        },
                        origin: CallOrigin::None,
                        ty: kotlin_type("Int", false),
                        type_arguments: Vec::new(),
                        arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(0))))],
                    })))),
                    Some(expr(ExpressionKind::GetValue(ValueId(1)))),
                ],
            })))),
        )))];
        // Rewrite MathBox.calc(x) to `this.scale(x) + 100`.
        out.files[0].classes[1].functions[1]
            .body
            .as_mut()
            .unwrap()
            .statements = vec![StatementIr::Expression(expr(ExpressionKind::Return(
            Box::new(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(int_plus.clone())),
                origin: CallOrigin::Plus,
                ty: kotlin_type("Int", false),
                type_arguments: Vec::new(),
                arguments: vec![
                    Some(expr(ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::ModuleMember {
                            file: 0,
                            class: 1,
                            function: 0,
                            inherited_by: None,
                        },
                        origin: CallOrigin::None,
                        ty: kotlin_type("Int", false),
                        type_arguments: Vec::new(),
                        arguments: vec![
                            Some(expr(ExpressionKind::GetValue(ValueId(0)))),
                            Some(expr(ExpressionKind::GetValue(ValueId(1)))),
                        ],
                    })))),
                    Some(expr(ExpressionKind::Constant(Constant::Int(100)))),
                ],
            })))),
        )))];
        // Rewrite Main.box() to call `"${MathBox.calc(5)}"` via GetObject + ModuleMember + StringConcatenation.
        out.files[1].functions[0].body.as_mut().unwrap().statements =
            vec![StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::StringConcatenation(vec![expr(
                    ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::ModuleMember {
                            file: 0,
                            class: 1,
                            function: 1,
                            inherited_by: None,
                        },
                        origin: CallOrigin::None,
                        ty: kotlin_type("Int", false),
                        type_arguments: Vec::new(),
                        arguments: vec![
                            Some(expr(ExpressionKind::GetObject(math_box_name.clone()))),
                            Some(expr(ExpressionKind::Constant(Constant::Int(5)))),
                        ],
                    })),
                )]))),
            )))];
        out
    };

    let expected = "105";

    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    // Mutated class header refusal check
    let mut bad_header = ClosurePlugin(|input: &ModuleIr| {
        let mut out = input.clone();
        out.files[0].classes[0].name = "Renamed".into();
        Ok(out)
    });
    let refusal_report = compile_with_plugin(&sources, &paths, &mut bad_header);
    assert_eq!(
        refusal_report.diagnostics,
        vec![(
            0,
            DiagnosticKind::PluginRefusal,
            "compiler plugin changed declaration of class `Counter`".to_string()
        )]
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Model".to_string(), "Main".to_string()];
    let inputs = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("plugin-class-object");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}

#[test]
fn plugin_rewrites_arithmetic_unary_bitwise_and_string_plus_on_jvm_and_wasm() {
    let sources = [(
        "Main",
        r#"package test
fun eval(
    a: Int,
    b: Int,
    by: Byte,
    sh: Short,
    l: Long,
    f: Float,
    d: Double,
    c: Char,
    s: String,
    sOpt: String?,
    flag: Boolean,
): String {
    val arith = (a + b) * 2 - (a / 3) + (a % 3) + (-a) + (+b) + a.inv()
    val bits = ((a and b) or (a xor b)) + ((a shl 1) shr 1) + (a ushr 2)
    val longBits = ((l and 0xffL) or 1L).inv() + ((l shl 1) ushr 1)
    val mixed = (by + sh) + (-by) + (+sh)
    val widened = (a + l).toInt() + (f + d).toInt()
    val ch = ((c + 2) - 1) - c
    val boolBits = (!flag and (flag or true)) xor false
    return "${s + arith}|${sOpt + bits}|$longBits|$mixed|$widened|$ch|$boolBits"
}

fun box(): String = eval(11, 5, 3, 4, 9L, 1.5f, 2.5, 'a', "R:", null, false)
"#,
    )];
    let paths = vec!["Main.kt".to_string()];

    // Verify identity plugin pass-through and rewritten call through plugin IR.
    let int_plus = CallableIdentity {
        kind: CallableKind::Function {
            name: "plus".into(),
        },
        package: "kotlin".into(),
        classes: vec!["Int".into()],
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin_type("Int", false)],
    };
    let build_rewritten = |input: &ModuleIr| -> ModuleIr {
        let mut out = input.clone();
        let original_call = out.files[0].functions[1]
            .body
            .as_mut()
            .unwrap()
            .statements
            .pop()
            .unwrap();
        let StatementIr::Expression(ExpressionIr {
            kind: ExpressionKind::Return(inner),
            ..
        }) = original_call
        else {
            panic!("expected return in box()");
        };
        let ExpressionKind::Call(mut box_call) = inner.kind else {
            panic!("expected eval call in box()");
        };
        // Rewrite `a` argument from `11` to `11 + 1` in plugin IR.
        let arg0 = box_call.arguments[0].take().unwrap();
        box_call.arguments[0] = Some(expr(ExpressionKind::Call(Box::new(CallIr {
            callee: Callee::External(Box::new(int_plus.clone())),
            origin: CallOrigin::Plus,
            ty: kotlin_type("Int", false),
            type_arguments: Vec::new(),
            arguments: vec![
                Some(arg0),
                Some(expr(ExpressionKind::Constant(Constant::Int(1)))),
            ],
        }))));
        out.files[0].functions[1]
            .body
            .as_mut()
            .unwrap()
            .statements
            .push(StatementIr::Expression(expr(ExpressionKind::Return(
                Box::new(expr(ExpressionKind::Call(box_call))),
            ))));
        out
    };

    // a=12, b=5, by=3, sh=4, l=9L, f=1.5f, d=2.5, c='a', s="R:", sOpt=null, flag=false
    // arith = (12 + 5)*2 - 4 + 0 - 12 + 5 + (-13) = 34 - 4 + 0 - 12 + 5 - 13 = 10
    // bits = (4 or 9) + (24 shr 1) + (12 ushr 2) = 13 + 12 + 3 = 28
    // longBits = (~9L) + 9L = -10 + 9 = -1
    // mixed = 7 + (-3) + 4 = 8
    // widened = 21 + 4 = 25
    // ch = 1
    // boolBits = true
    let expected = "R:10|null28|-1|8|25|1|true";

    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Main".to_string()];
    let inputs = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(build_rewritten(input)));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("plugin-arithmetic");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}

#[test]
fn plugin_preserves_reordered_named_args_and_ieee754_equality_on_jvm_and_wasm() {
    let sources = [(
        "Main",
        r#"package test
object Box {
    fun m(a: Int, b: Int): String = "m:$a:$b"
}

fun f(a: Int, b: Int): String = "f:$a:$b"

fun record(log: MutableList<String>, label: String, value: Int): Int {
    log.add(label)
    return value
}

fun makeBox(log: MutableList<String>, label: String): Box {
    log.add(label)
    return Box
}

fun evalOrder(log: MutableList<String>): String {
    val top = f(b = record(log, "topB", 2), a = record(log, "topA", 1))
    val mem = makeBox(log, "recv").m(b = record(log, "memB", 4), a = record(log, "memA", 3))
    val mut = f(b = log.size, a = record(log, "mutA", 9))
    return "$top|$mem|$mut|${log.toString()}"
}

fun ieee(posF: Float, negF: Float, nanF: Float, posD: Double, negD: Double, nanD: Double): String {
    val fz = posF == negF
    val fnan = nanF == nanF
    val fneq = nanF != nanF
    val dz = posD == negD
    val dnan = nanD == nanD
    val dneq = nanD != nanD
    return "$fz:$fnan:$fneq:$dz:$dnan:$dneq"
}

fun box(): String {
    val log = mutableListOf<String>()
    val order = evalOrder(log)
    val zeroF = 0.0f
    val negZeroF = -0.0f
    val nanF = 0.0f / 0.0f
    val zeroD = 0.0
    val negZeroD = -0.0
    val nanD = 0.0 / 0.0
    val floats = ieee(zeroF, negZeroF, nanF, zeroD, negZeroD, nanD)
    return "$order||$floats"
}
"#,
    )];
    let paths = vec!["Main.kt".to_string()];
    let expected =
        "f:1:2|m:3:4|f:9:5|[topB, topA, recv, memB, memA, mutA]||true:false:true:true:false:true";

    // Mark evalOrder and ieee bodies changed with a no-op constant expression so plugin_ir_apply
    // decodes and lowers their full bodies rather than reusing the unchecked originals.
    let int_zero = expr(ExpressionKind::Constant(Constant::Int(0)));
    let mark_body = |input: &ModuleIr| -> ModuleIr {
        let mut out = input.clone();
        for fn_ir in &mut out.files[0].functions {
            if fn_ir.name == "evalOrder" || fn_ir.name == "ieee" {
                fn_ir
                    .body
                    .as_mut()
                    .unwrap()
                    .statements
                    .insert(0, StatementIr::Expression(int_zero.clone()));
            }
        }
        out
    };

    let mut jvm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(mark_body(input)));
    let jvm_report = compile_with_plugin(&sources, &paths, &mut jvm_plugin);
    assert!(
        jvm_report.diagnostics.is_empty(),
        "{:#?}",
        jvm_report.diagnostics
    );
    assert_eq!(
        run_box(&jvm_report.classes, "test.MainKt", &[stdlib_jar()]).as_deref(),
        Some(expected)
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("WasmJs stdlib KLIB");
    let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    )])
    .expect("open WasmJs stdlib KLIB");
    let backend = WasmBackend::new(WasmTarget::Js).with_entry(Entry::Box);
    let stems = vec!["Main".to_string()];
    let inputs = sources
        .iter()
        .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &inputs,
        PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(LangFeatures::from_source_in_environment("")),
        &mut diags,
    );
    let mut artifacts = Vec::new();
    let mut wasm_plugin = ClosurePlugin(|input: &ModuleIr| Ok(mark_body(input)));
    emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut wasm_plugin,
        &mut diags,
        &mut |_, artifact| artifacts.push(artifact),
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let dir = scratch_dir()
        .expect("wasm scratch dir")
        .join("plugin-reordered-ieee");
    std::fs::create_dir_all(&dir).expect("create wasm run dir");
    let mut loader = None;
    for (name, bytes) in &artifacts {
        std::fs::write(dir.join(name), bytes).expect("write wasm artifact");
        if name.ends_with(".mjs") {
            loader = Some(dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on WasmGC loader");
    assert!(
        output.status.success(),
        "node failed ({:?}): {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(wasm_actual, expected);
}
