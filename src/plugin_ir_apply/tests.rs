use super::*;
use crate::backend::{Artifact, Backend, CheckedIrFile};
use crate::compilation_target::CompilationTarget;
use crate::features::{LangFeatures, Session};
use crate::fir::SourceFileId;
use crate::fx_hash::HashMap;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;
use krusty_plugin_api::ir::{CallOrigin, ClassName, Classifier, Span as IrSpan, TypeIdentity};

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
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, suspended),
            Err(
                "plugin IR called suspend module function `suspended` from a non-suspend function"
                    .into()
            )
        );

        let (_, inlined) = by_name["inlined"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, inlined),
            Err("plugin IR called inline module function `inlined`".into())
        );

        let (_, variadic) = by_name["variadic"];
        let int_arg = Some(ExpressionIr {
            span: IrSpan::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::Int(1)),
        });
        assert_eq!(
            decoder.module_call(&empty_call(vec![int_arg]), Ty::Int, variadic),
            Err("plugin IR called vararg module function `variadic`".into())
        );

        let (_, member) = by_name["member"];
        assert_eq!(
            decoder.module_call(&empty_call(Vec::new()), Ty::Int, member),
            Err("plugin IR called member module function `member`".into())
        );
    }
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
