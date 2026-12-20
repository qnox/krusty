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
use krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin;
use krusty::source::SourceInput;
use krusty_jvm::JvmBackend;
use krusty_plugin_api::ir::{
    CallIr, CallableIdentity, CallableKind, Callee, ClassName, Classifier, Constant, ExpressionIr,
    ExpressionKind, ModuleIr, ParameterIr, Span, StatementIr, TypeArgument, TypeIdentity,
    TypeParameterOwner, ValueId, VariableIr,
};
use krusty_plugin_api::{ModuleIrPlugin, ModuleIrRefusal};
use krusty_wasm::{WasmBackend, WasmTarget};

use crate::common::{cached_classpath, jdk_modules, run_box, scratch_dir, stdlib_jar};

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
    let cp = cached_classpath(&jars, Some(&jdk));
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
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(2))))],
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
        out.files[0].functions[1].body.statements.insert(
            0,
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "bad".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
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
        out.files[0].functions[1].body.statements[1] =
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
        out.files[0].functions[1].body.statements[1] = StatementIr::Expression(expr(
            ExpressionKind::Return(Box::new(expr(ExpressionKind::Constant(Constant::Int(123))))),
        ));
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::Module {
                    file: 0,
                    function: 0,
                },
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::Module {
                    file: 0,
                    function: 0,
                },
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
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
        out.files[0].functions[1].body.statements[0] =
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(sub_sequence.clone())),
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
        out.files[0].functions[1].body.statements[0] =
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
        out.files[0].functions[1].body.statements[0] =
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
        out.files[0].functions[0].body.statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "initial".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(counter_get.clone())),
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
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(add_with_default.clone())),
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(0)))), None],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(counter_set.clone())),
                ty: kotlin_type("Unit", false),
                type_arguments: Vec::new(),
                arguments: vec![Some(expr(ExpressionKind::GetValue(ValueId(1))))],
            })))),
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "updated".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(counter_get.clone())),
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
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(string_length.clone())),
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
        out.files[1].functions[0].body.statements = vec![
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "count".into(),
                ty: kotlin_type("Int", false),
                mutable: false,
                initializer: Some(expr(ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 0,
                    },
                    ty: kotlin_type("Int", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(expr(ExpressionKind::Constant(Constant::Int(2))))],
                })))),
            }),
            StatementIr::Expression(expr(ExpressionKind::Return(Box::new(expr(
                ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(repeat.clone())),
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
