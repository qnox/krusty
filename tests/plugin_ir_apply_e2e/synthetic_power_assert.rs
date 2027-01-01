//! A plugin that rewrites a module the way Power-Assert does, built by hand.

use super::*;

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
