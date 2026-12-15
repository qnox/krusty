use super::*;
use crate::backend::{Artifact, Backend, CheckedIrFile};
use crate::compilation_target::CompilationTarget;
use crate::features::{LangFeatures, Session};
use crate::fir::SourceFileId;
use crate::fx_hash::HashMap;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;
use krusty_plugin_api::ir::{
    CallOrigin, CallableIdentity, CallableKind, ClassName, Classifier, FunctionExpressionIr,
    Span as IrSpan, TypeIdentity,
};

struct NoopBackend(CompilationTarget);

impl Backend for NoopBackend {
    type State = ();

    fn compilation_target(&self) -> CompilationTarget {
        self.0
    }

    fn lower_ir_file(
        &self,
        _file: CheckedIrFile<'_>,
        _state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        Vec::new()
    }

    fn finalize(&self, _state: Self::State, _module_name: &str) -> Vec<Artifact> {
        Vec::new()
    }
}

struct CheckRefusalsTransform;

impl CheckedModuleTransform for CheckRefusalsTransform {
    fn transform(
        &mut self,
        files: &mut [ModuleFile<'_>],
        context: &ModuleTransformContext<'_>,
        _diags: &mut DiagSink,
    ) {
        let index = context.index;
        let platform = context.symbols.semantic_platform();
        let source = SourceFileId::from_raw(0);
        let mut by_name = HashMap::default();
        for &decl in index.source_inventory(source) {
            if let Some(name) = index.declaration_name(decl) {
                if let Some(header) = index.callable_for_declaration(decl) {
                    by_name.insert(name.to_string(), (decl, header.id));
                }
            }
        }
        let (host_decl, _) = by_name["host"];
        let dummy_encoded = EncodedModule {
            ir: ModuleIr { files: Vec::new() },
            files: Vec::new(),
        };
        let int_ty = TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Int".into()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        };
        let empty_call = |args| CallIr {
            callee: Callee::Module {
                file: 0,
                function: 0,
            },
            origin: CallOrigin::None,
            ty: int_ty.clone(),
            type_arguments: Vec::new(),
            arguments: args,
        };
        let mut templates = DependencyTemplateCache::default();
        let file = &mut files[0];
        let module_source = crate::ir::IrModuleSource {
            source: file.source,
            package: index.source_package(file.source).expect("test package"),
        };
        let mut decoder = BodyDecoder {
            ir: file.ir,
            callables: file.callables,
            file_idx: 0,
            source: module_source,
            owner: host_decl,
            enclosing_name: "host".to_string(),
            parent_lambdas: 0,
            return_type: Ty::Int,
            platform,
            index,
            templates: std::mem::take(&mut templates),
            encoded: &dummy_encoded,
            line_starts: Vec::new(),
            values: Vec::new(),
            next_ir_slot: 0,
        };

        let (_, suspended) = by_name["suspended"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, suspended, None, -1),
            Err(
                "plugin IR called suspend module function `suspended` from a non-suspend function"
                    .into()
            )
        );

        let (_, inlined) = by_name["inlined"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, inlined, None, -1),
            Err("plugin IR called inline module function `inlined`".into())
        );

        let (_, variadic) = by_name["variadic"];
        let int_arg = Some(ExpressionIr {
            span: IrSpan::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::Int(1)),
        });
        assert_eq!(
            decoder.module_call(&empty_call(vec![int_arg]), Ty::Int, variadic, None, -1),
            Err("plugin IR called vararg module function `variadic`".into())
        );

        let (_, member) = by_name["member"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, member, None, -1),
            Err("plugin IR called member module function `member` as top-level".into())
        );

        let singleton = classifier_type_name(&ClassName {
            package: "demo".into(),
            classes: vec!["Singleton".into()],
        })
        .unwrap();
        let other_class = classifier_type_name(&ClassName {
            package: "demo".into(),
            classes: vec!["Other".into()],
        })
        .unwrap();
        assert_eq!(
            decoder.module_call(
                &empty_call(vec![None]),
                Ty::Int,
                member,
                Some(singleton),
                -1
            ),
            Err("plugin IR omitted dispatch receiver on module method `member`".into())
        );
        let wrong_recv = Some(ExpressionIr {
            span: IrSpan::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::Int(1)),
        });
        assert_eq!(
            decoder.module_call(
                &empty_call(vec![wrong_recv]),
                Ty::Int,
                member,
                Some(singleton),
                -1,
            ),
            Err("plugin IR passed receiver to module method `member`: `Int` is not assignable to `demo/Singleton`".into())
        );
        assert_eq!(
            decoder.module_call(
                &empty_call(vec![Some(ExpressionIr {
                    span: IrSpan::UNDEFINED,
                    kind: ExpressionKind::GetObject(ClassName {
                        package: "demo".into(),
                        classes: vec!["Other".into()],
                    }),
                })]),
                Ty::Int,
                member,
                Some(other_class),
                -1,
            ),
            Err(
                "plugin IR called module method `member` whose owner does not match its class"
                    .into()
            )
        );
        assert_eq!(
            decoder.expression(&ExpressionIr {
                span: IrSpan::UNDEFINED,
                kind: ExpressionKind::GetObject(ClassName {
                    package: "demo".into(),
                    classes: vec!["Other".into()],
                }),
            }),
            Err("plugin IR read `Other` as an object, but it is Class".into())
        );
        decoder.values.insert(
            0,
            Some(ScopedLocal {
                ir_slot: 0,
                ty: Ty::obj_name(other_class),
                mutable: false,
                is_parameter: true,
                name: "<this>".into(),
            }),
        );
        assert_eq!(
            decoder.expression(&ExpressionIr {
                span: IrSpan::UNDEFINED,
                kind: ExpressionKind::SetValue {
                    value: ValueId(0),
                    to: Box::new(ExpressionIr {
                        span: IrSpan::UNDEFINED,
                        kind: ExpressionKind::Constant(Constant::Int(1)),
                    }),
                },
            }),
            Err("plugin IR assigned immutable local slot 0".into())
        );

        decoder.values.push(Some(ScopedLocal {
            ir_slot: 1,
            ty: Ty::Int,
            mutable: true,
            is_parameter: false,
            name: "counter".into(),
        }));
        let fn0_ty = TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Function0".into()],
                },
                arguments: vec![krusty_plugin_api::ir::TypeArgument::Invariant(
                    int_ty.clone(),
                )],
            },
            nullable: false,
            annotations: Vec::new(),
        };
        assert_eq!(
            decoder.function_expression(&FunctionExpressionIr {
                function_span: IrSpan::UNDEFINED,
                ty: fn0_ty,
                parameters: Vec::new(),
                return_type: int_ty.clone(),
                body: BodyIr {
                    span: IrSpan::UNDEFINED,
                    statements: vec![StatementIr::Expression(ExpressionIr {
                        span: IrSpan::UNDEFINED,
                        kind: ExpressionKind::Return(Box::new(ExpressionIr {
                            span: IrSpan::UNDEFINED,
                            kind: ExpressionKind::GetValue(ValueId(1)),
                        })),
                    })],
                },
            }),
            Err("plugin IR lambda captured mutable outer local `counter`".into())
        );

        let bool_ty = TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Boolean".into()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        };
        let boolean_not = CallableIdentity {
            kind: CallableKind::Function { name: "not".into() },
            package: "kotlin".into(),
            classes: vec!["Boolean".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        };
        assert_eq!(
            decoder.external_call(
                &CallIr {
                    callee: Callee::External(Box::new(boolean_not.clone())),
                    origin: CallOrigin::None,
                    ty: bool_ty,
                    type_arguments: Vec::new(),
                    arguments: vec![Some(ExpressionIr {
                        span: IrSpan::UNDEFINED,
                        kind: ExpressionKind::Constant(Constant::Boolean(true)),
                    })],
                },
                Ty::Boolean,
                &boolean_not,
                -1,
            ),
            Err("plugin IR called unknown external callable `not` in `kotlin`".into())
        );

        let byte_to_int = CallableIdentity {
            kind: CallableKind::Function {
                name: "toInt".into(),
            },
            package: "kotlin".into(),
            classes: vec!["Byte".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        };
        assert_eq!(
            decoder.external_call(
                &CallIr {
                    callee: Callee::External(Box::new(byte_to_int.clone())),
                    origin: CallOrigin::None,
                    ty: int_ty,
                    type_arguments: Vec::new(),
                    arguments: vec![Some(ExpressionIr {
                        span: IrSpan::UNDEFINED,
                        kind: ExpressionKind::Constant(Constant::Byte(1)),
                    })],
                },
                Ty::Int,
                &byte_to_int,
                -1,
            ),
            Err("plugin IR called unknown external callable `toInt` in `kotlin`".into())
        );
    }
}

#[test]
fn verify_class_header_refuses_mutated_header_or_method_count() {
    use krusty_plugin_api::ir::{ClassIr, ClassKind, Modality, Visibility};

    let any = TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec!["Any".into()],
            },
            arguments: Vec::new(),
        },
        nullable: false,
        annotations: Vec::new(),
    };
    let base = ClassIr {
        span: IrSpan::UNDEFINED,
        name: "Holder".into(),
        kind: ClassKind::Class,
        visibility: Visibility::Public,
        modality: Modality::Final,
        super_types: vec![any],
        functions: Vec::new(),
    };
    let source = SourceFileId::from_raw(0);
    assert!(verify_class_header(source, &base, &base).is_ok());

    let mut renamed = base.clone();
    renamed.name = "Changed".into();
    assert_eq!(
        verify_class_header(source, &base, &renamed),
        Err((
            source,
            "compiler plugin changed declaration of class `Holder`".into()
        ))
    );

    let mut rekinded = base.clone();
    rekinded.kind = ClassKind::Object;
    assert_eq!(
        verify_class_header(source, &base, &rekinded),
        Err((
            source,
            "compiler plugin changed declaration of class `Holder`".into()
        ))
    );

    let mut extra_method = base.clone();
    extra_method.functions.push(FunctionIr {
        span: IrSpan::UNDEFINED,
        name: "f".into(),
        visibility: Visibility::Public,
        parameters: Vec::new(),
        return_type: TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Unit".into()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        },
        body: BodyIr {
            span: IrSpan::UNDEFINED,
            statements: Vec::new(),
        },
    });
    assert_eq!(
        verify_class_header(source, &base, &extra_method),
        Err((
            source,
            "compiler plugin returned 1 methods in `Holder` for 0 encoded methods".into()
        ))
    );
}

#[test]
fn module_call_refuses_suspend_inline_vararg_and_member_callees() {
    let source = "\
package demo
fun host(): Int = 0
suspend fun suspended(): Int = 1
inline fun inlined(): Int = 2
fun variadic(vararg xs: Int): Int = 3
object Singleton { fun member(): Int = 4 }
class Other { fun nope(): Int = 5 }
";
    let mut diags = DiagSink::new();
    let inputs = [SourceInput::kotlin(source).with_file_stem("Demo")];
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::new(
            CompilationTarget::Native,
            Box::new(EmptySymbolSource),
        ),
        &Session::new(LangFeatures::new(), "app"),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
    let mut transform = CheckRefusalsTransform;
    crate::compiler::emit_analyzed_transforming(
        analysis,
        &["Demo".to_string()],
        &NoopBackend(CompilationTarget::Native),
        Some(&mut transform),
        &mut diags,
        &mut |_, _| {},
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
}

#[test]
fn string_concatenation_folds_adjacent_constants_and_records_utf16_line_numbers() {
    let source_text = "// h1\n// \u{1F600}\npackage demo\nfun fmt(x: Int): String = \"\"\n";
    let line_starts = utf16_line_starts(source_text);
    // Line 1: "// h1\n" (6), Line 2: "// 😀\n" (3 + 2 + 1 = 6 => start 12), Line 3: "package demo\n" (13 => start 25), Line 4: 29 => 54
    assert_eq!(line_starts, vec![0, 6, 12, 25, 54]);

    let mut diags = DiagSink::new();
    let inputs = [SourceInput::kotlin(source_text).with_file_stem("Demo")];
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::new(
            CompilationTarget::Native,
            Box::new(EmptySymbolSource),
        ),
        &Session::new(LangFeatures::new(), "app"),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);

    let line4_offset = 25i32;
    let line2_start = 9i32;

    struct CheckFoldingAndLines {
        line2_start: i32,
        line4_offset: i32,
    }

    impl CheckedModuleTransform for CheckFoldingAndLines {
        fn transform(
            &mut self,
            files: &mut [ModuleFile<'_>],
            context: &ModuleTransformContext<'_>,
            _diags: &mut DiagSink,
        ) {
            let index = context.index;
            let platform = context.symbols.semantic_platform();
            let source = SourceFileId::from_raw(0);
            let decl = *index.source_inventory(source).first().expect("fmt decl");
            let file = &mut files[0];
            let module_source = crate::ir::IrModuleSource {
                source: file.source,
                package: index.source_package(file.source).expect("demo package"),
            };
            let encoded = EncodedModule {
                ir: ModuleIr { files: Vec::new() },
                files: Vec::new(),
            };
            let mut decoder = BodyDecoder {
                ir: file.ir,
                callables: file.callables,
                file_idx: 0,
                source: module_source,
                owner: decl,
                enclosing_name: "fmt".into(),
                parent_lambdas: 0,
                return_type: Ty::String,
                platform,
                index,
                templates: DependencyTemplateCache::default(),
                encoded: &encoded,
                line_starts: utf16_line_starts(
                    "// h1\n// \u{1F600}\npackage demo\nfun fmt(x: Int): String = \"\"\n",
                ),
                values: vec![Some(ScopedLocal {
                    ir_slot: 0,
                    ty: Ty::Int,
                    mutable: false,
                    is_parameter: true,
                    name: "x".into(),
                })],
                next_ir_slot: 1,
            };
            let span2 = IrSpan {
                start: self.line2_start,
                end: self.line2_start + 2,
            };
            let span4 = IrSpan {
                start: self.line4_offset,
                end: self.line4_offset + 5,
            };
            let stmt = StatementIr::Expression(ExpressionIr {
                span: span4,
                kind: ExpressionKind::Return(Box::new(ExpressionIr {
                    span: span4,
                    kind: ExpressionKind::StringConcatenation(vec![
                        ExpressionIr {
                            span: span2,
                            kind: ExpressionKind::Constant(Constant::String("a".into())),
                        },
                        ExpressionIr {
                            span: span4,
                            kind: ExpressionKind::Constant(Constant::String("b".into())),
                        },
                        ExpressionIr {
                            span: IrSpan::UNDEFINED,
                            kind: ExpressionKind::StringConcatenation(vec![ExpressionIr {
                                span: span4,
                                kind: ExpressionKind::Constant(Constant::String("c".into())),
                            }]),
                        },
                        ExpressionIr {
                            span: span4,
                            kind: ExpressionKind::GetValue(ValueId(0)),
                        },
                    ]),
                })),
            });
            let lowered_stmt = decoder.statement(&stmt).expect("statement lowers");
            assert_eq!(file.ir.statement_line(lowered_stmt), Some(4));
            let IrExpr::Return(Some(concat_id)) = file.ir.expr(lowered_stmt) else {
                panic!("expected return expression");
            };
            let IrExpr::StringConcat(parts, _) = file.ir.expr(*concat_id) else {
                panic!("expected string concat expression");
            };
            assert_eq!(parts.len(), 2);
            assert!(matches!(
                file.ir.expr(parts[0]),
                IrExpr::Const(IrConst::String(s)) if s.as_str() == Some("abc")
            ));
            assert_eq!(file.ir.source_line(parts[0]), Some(2));
        }
    }

    let mut transform = CheckFoldingAndLines {
        line2_start,
        line4_offset,
    };
    crate::compiler::emit_analyzed_transforming(
        analysis,
        &["Demo".to_string()],
        &NoopBackend(CompilationTarget::Native),
        Some(&mut transform),
        &mut diags,
        &mut |_, _| {},
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
}

#[test]
fn scalar_calls_lower_through_shared_path_and_record_builtin_provenance() {
    use crate::fir::FirUnaryOperation;
    use crate::ir::{Callee as IrCallee, IrBuiltinCall, IrBuiltinCallKind, IrIntrinsic, IrTypeOp};

    let source_text = "package demo\nfun host(): Int = 0\n";
    let mut diags = DiagSink::new();
    let inputs = [SourceInput::kotlin(source_text).with_file_stem("Demo")];
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(
            crate::fir_lower::single_source_lowering::jvm_stdlib_platform(),
        ),
        &Session::new(LangFeatures::new(), "app"),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);

    struct CheckScalarProvenance;

    impl CheckedModuleTransform for CheckScalarProvenance {
        fn transform(
            &mut self,
            files: &mut [ModuleFile<'_>],
            context: &ModuleTransformContext<'_>,
            _diags: &mut DiagSink,
        ) {
            let index = context.index;
            let platform = context.symbols.semantic_platform();
            let source = SourceFileId::from_raw(0);
            let decl = *index.source_inventory(source).first().expect("host decl");
            let file = &mut files[0];
            let module_source = crate::ir::IrModuleSource {
                source: file.source,
                package: index.source_package(file.source).expect("demo package"),
            };
            let encoded = EncodedModule {
                ir: ModuleIr { files: Vec::new() },
                files: Vec::new(),
            };
            let mut decoder = BodyDecoder {
                ir: file.ir,
                callables: file.callables,
                file_idx: 0,
                source: module_source,
                owner: decl,
                enclosing_name: "host".into(),
                parent_lambdas: 0,
                return_type: Ty::Int,
                platform,
                index,
                templates: DependencyTemplateCache::default(),
                encoded: &encoded,
                line_starts: utf16_line_starts("package demo\nfun host(): Int = 0\n"),
                values: Vec::new(),
                next_ir_slot: 0,
            };

            let scalar_ty = |name: &str| TypeIdentity {
                classifier: Classifier::Class {
                    class: ClassName {
                        package: "kotlin".into(),
                        classes: vec![name.into()],
                    },
                    arguments: Vec::new(),
                },
                nullable: false,
                annotations: Vec::new(),
            };

            let boolean_not = CallableIdentity {
                kind: CallableKind::Function { name: "not".into() },
                package: "kotlin".into(),
                classes: vec!["Boolean".into()],
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: Vec::new(),
            };
            let (not_expr, not_ty) = decoder
                .external_call(
                    &CallIr {
                        callee: Callee::External(Box::new(boolean_not.clone())),
                        origin: CallOrigin::None,
                        ty: scalar_ty("Boolean"),
                        type_arguments: Vec::new(),
                        arguments: vec![Some(ExpressionIr {
                            span: IrSpan::UNDEFINED,
                            kind: ExpressionKind::Constant(Constant::Boolean(true)),
                        })],
                    },
                    Ty::Boolean,
                    &boolean_not,
                    -1,
                )
                .expect("Boolean.not lowers");
            assert_eq!(not_ty, Ty::Boolean);
            assert_eq!(
                decoder.ir.builtin_calls.get(&not_expr),
                Some(&IrBuiltinCall {
                    kind: IrBuiltinCallKind::Unary(FirUnaryOperation::BooleanNot),
                    result: Ty::Boolean,
                    operands: vec![Ty::Boolean],
                })
            );

            let byte_to_int = CallableIdentity {
                kind: CallableKind::Function {
                    name: "toInt".into(),
                },
                package: "kotlin".into(),
                classes: vec!["Byte".into()],
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: Vec::new(),
            };
            let (conv_expr, conv_ty) = decoder
                .external_call(
                    &CallIr {
                        callee: Callee::External(Box::new(byte_to_int.clone())),
                        origin: CallOrigin::None,
                        ty: scalar_ty("Int"),
                        type_arguments: Vec::new(),
                        arguments: vec![Some(ExpressionIr {
                            span: IrSpan::UNDEFINED,
                            kind: ExpressionKind::Constant(Constant::Byte(5)),
                        })],
                    },
                    Ty::Int,
                    &byte_to_int,
                    -1,
                )
                .expect("Byte.toInt lowers");
            assert_eq!(conv_ty, Ty::Int);
            assert!(matches!(
                decoder.ir.expr(conv_expr),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    type_operand: Ty::Int,
                    ..
                }
            ));
            assert_eq!(
                decoder.ir.builtin_calls.get(&conv_expr),
                Some(&IrBuiltinCall {
                    kind: IrBuiltinCallKind::NumericConversion,
                    result: Ty::Int,
                    operands: vec![Ty::Byte],
                })
            );

            let int_compare_long = CallableIdentity {
                kind: CallableKind::Function {
                    name: "compareTo".into(),
                },
                package: "kotlin".into(),
                classes: vec!["Int".into()],
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: vec![scalar_ty("Long")],
            };
            let (cmp_expr, cmp_ty) = decoder
                .external_call(
                    &CallIr {
                        callee: Callee::External(Box::new(int_compare_long.clone())),
                        origin: CallOrigin::None,
                        ty: scalar_ty("Int"),
                        type_arguments: Vec::new(),
                        arguments: vec![
                            Some(ExpressionIr {
                                span: IrSpan::UNDEFINED,
                                kind: ExpressionKind::Constant(Constant::Int(1)),
                            }),
                            Some(ExpressionIr {
                                span: IrSpan::UNDEFINED,
                                kind: ExpressionKind::Constant(Constant::Long(2)),
                            }),
                        ],
                    },
                    Ty::Int,
                    &int_compare_long,
                    -1,
                )
                .expect("Int.compareTo(Long) lowers");
            assert_eq!(cmp_ty, Ty::Int);
            assert!(matches!(
                decoder.ir.expr(cmp_expr),
                IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(lhs),
                    args,
                } if matches!(
                    callee.as_ref(),
                    IrCallee::Intrinsic {
                        operation: IrIntrinsic::PrimitiveCompare {
                            operand: Ty::Long,
                            relational_operator: false,
                        },
                        ret: Ty::Int,
                    }
                ) && args.len() == 1
                    && matches!(
                        decoder.ir.expr(*lhs),
                        IrExpr::TypeOp {
                            op: IrTypeOp::ImplicitCoercion,
                            type_operand: Ty::Long,
                            ..
                        }
                    )
            ));
            assert_eq!(
                decoder.ir.builtin_calls.get(&cmp_expr),
                Some(&IrBuiltinCall {
                    kind: IrBuiltinCallKind::Intrinsic,
                    result: Ty::Int,
                    operands: Vec::new(),
                })
            );
            assert_eq!(decoder.ir.builtin_calls.len(), 3);
        }
    }

    let mut transform = CheckScalarProvenance;
    crate::compiler::emit_analyzed_transforming(
        analysis,
        &["Demo".to_string()],
        &NoopBackend(CompilationTarget::Jvm),
        Some(&mut transform),
        &mut diags,
        &mut |_, _| {},
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
}
