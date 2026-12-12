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

struct NoopBackend;

impl Backend for NoopBackend {
    type State = ();

    fn compilation_target(&self) -> CompilationTarget {
        CompilationTarget::Native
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
            values: Vec::new(),
            next_ir_slot: 0,
        };

        let (_, suspended) = by_name["suspended"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, suspended, None),
            Err(
                "plugin IR called suspend module function `suspended` from a non-suspend function"
                    .into()
            )
        );

        let (_, inlined) = by_name["inlined"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, inlined, None),
            Err("plugin IR called inline module function `inlined`".into())
        );

        let (_, variadic) = by_name["variadic"];
        let int_arg = Some(ExpressionIr {
            span: IrSpan::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::Int(1)),
        });
        assert_eq!(
            decoder.module_call(&empty_call(vec![int_arg]), Ty::Int, variadic, None),
            Err("plugin IR called vararg module function `variadic`".into())
        );

        let (_, member) = by_name["member"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, member, None),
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
            decoder.module_call(&empty_call(vec![None]), Ty::Int, member, Some(singleton),),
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
            ),
            Err("plugin IR passed receiver to module method `member`: `Int` is not assignable to `Singleton`".into())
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
        &NoopBackend,
        Some(&mut transform),
        &mut diags,
        &mut |_, _| {},
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
}
