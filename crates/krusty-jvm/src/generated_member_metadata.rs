//! JVM realization of producer-owned generated-function metadata.
//!
//! The class's declaration record describes a generated function from the language-level identity,
//! visibility, and exact parameter names its producer published. This boundary adds how the JVM
//! realizes that function after lowering, without inventing names or selecting declarations by
//! spelling.

use krusty::fx_hash::HashSet;
use krusty::ir::IrFile;
use krusty::metadata::class_builder::{FnMeta, JvmFunctionSignature};
use krusty::types::TypeName;

/// How the JVM realizes the generated `function` its class's record describes as `record`: the
/// physical name and descriptor, each recorded only where a reader cannot rebuild it.
pub(super) fn signature(
    ir: &IrFile,
    function: u32,
    record: &FnMeta,
    local_classifiers: &HashSet<TypeName>,
) -> JvmFunctionSignature {
    let realized = &ir.functions[function as usize];
    let params = record.params.iter().map(|(_, ty)| *ty);
    let physical_descriptor = krusty::jvm::names::method_descriptor(
        &crate::ir_emit::jvm_tys(&realized.params),
        realized.ret,
    );
    let needs_desc = crate::metadata_method_signatures::requires_function_signature(
        None,
        params,
        record.ret,
        &physical_descriptor,
        local_classifiers,
    );
    JvmFunctionSignature {
        name: (realized.name != record.name).then(|| realized.name.clone()),
        desc: needs_desc.then_some(physical_descriptor),
    }
}

#[cfg(test)]
mod tests {
    use super::signature;
    use krusty::fx_hash::HashSet;
    use krusty::ir::{IrFile, IrFunction};
    use krusty::metadata::class_builder::FnMeta;
    use krusty::types::{type_name, Ty};

    fn function(ir: &mut IrFile, name: &str, params: Vec<Ty>, ret: Ty) -> u32 {
        ir.add_fun(IrFunction {
            name: name.to_string(),
            params,
            ret,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        })
    }

    #[test]
    fn a_lowered_generated_function_records_its_physical_name_and_descriptor() {
        let mut ir = IrFile::default();
        let lowered = function(
            &mut ir,
            "write$Self$app",
            vec![Ty::Long, Ty::obj("kotlin/String"), Ty::obj("kotlin/Unit")],
            Ty::Unit,
        );
        let record = FnMeta::plain(
            "write$Self".to_string(),
            vec![
                ("self".to_string(), Ty::obj("sample/Value")),
                ("output".to_string(), Ty::String),
                ("serialDesc".to_string(), Ty::Unit),
            ],
            Ty::Unit,
        );

        let signature = signature(&ir, lowered, &record, &HashSet::default());
        assert_eq!(signature.name.as_deref(), Some("write$Self$app"));
        assert_eq!(
            signature.desc.as_deref(),
            Some("(JLjava/lang/String;Lkotlin/Unit;)V")
        );
    }

    #[test]
    fn generated_array_of_star_metadata_keeps_its_physical_descriptor() {
        let mut ir = IrFile::default();
        let element = Ty::obj_args(
            "fixtures/Coffer",
            &[Ty::star_projection(Ty::nullable(Ty::obj("fixtures/Token")))],
        );
        let array = Ty::obj_args("kotlin/Array", &[element]);
        let release = function(&mut ir, "release", Vec::new(), array);
        let record = FnMeta::plain("release".to_string(), Vec::new(), array);

        let signature = signature(&ir, release, &record, &HashSet::default());
        assert_eq!(signature.name, None);
        assert_eq!(signature.desc.as_deref(), Some("()[Lfixtures/Coffer;"));
    }

    #[test]
    fn generated_function_referencing_local_classifier_records_descriptor() {
        let mut ir = IrFile::default();
        let local = type_name("sample/MainKt$foo$Local");
        let local_ty = Ty::obj_name(local);
        let deserialize = function(
            &mut ir,
            "deserialize",
            vec![Ty::obj("kotlinx/serialization/encoding/Decoder")],
            local_ty,
        );
        let record = FnMeta::plain(
            "deserialize".to_string(),
            vec![(
                "decoder".to_string(),
                Ty::obj("kotlinx/serialization/encoding/Decoder"),
            )],
            local_ty,
        );
        let locals = [local].into_iter().collect();

        let signature = signature(&ir, deserialize, &record, &locals);
        assert_eq!(signature.name, None);
        assert_eq!(
            signature.desc.as_deref(),
            Some("(Lkotlinx/serialization/encoding/Decoder;)Lsample/MainKt$foo$Local;")
        );
    }
}
