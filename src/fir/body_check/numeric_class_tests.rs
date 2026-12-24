use super::*;
use crate::kotlin_version::KotlinVersion;
use crate::language_settings::LanguageSettings;
use crate::language_version::LanguageVersion;
use crate::source::SourceInput;

struct NumericClassPlatform {
    ns_integer: std::sync::Arc<crate::libraries::LibraryType>,
    size_t: std::sync::Arc<crate::libraries::LibraryType>,
}

impl NumericClassPlatform {
    fn new() -> Self {
        let mut classifier = crate::libraries::LibraryType::declaration_header();
        classifier.is_kotlin = true;
        classifier.kind = crate::libraries::TypeKind::Class;
        let classifier = std::sync::Arc::new(classifier);
        Self {
            ns_integer: std::sync::Arc::clone(&classifier),
            size_t: classifier,
        }
    }

    fn classifier_for(
        &self,
        internal: crate::types::TypeName,
    ) -> Option<&std::sync::Arc<crate::libraries::LibraryType>> {
        if internal == crate::types::type_name("test/NSInteger") {
            Some(&self.ns_integer)
        } else if internal == crate::types::type_name("test/SizeT") {
            Some(&self.size_t)
        } else {
            None
        }
    }
}

impl crate::symbol_source::SymbolSource for NumericClassPlatform {
    fn package_exists(&self, parent: crate::types::TypeName, name: &str) -> bool {
        parent == crate::types::TypeName::ROOT && name == "test"
    }

    fn declared_classifier(
        &self,
        internal: crate::types::TypeName,
    ) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        self.classifier_for(internal).cloned()
    }

    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        let package =
            crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("test"));
        let classifier_name = (namespace == package && (name == "NSInteger" || name == "SizeT"))
            .then(|| crate::types::type_name(&format!("test/{name}")));
        let classifier = classifier_name.and_then(|id| self.classifier_for(id).cloned());
        std::sync::Arc::new(crate::libraries::ResolvedSymbols {
            classifier_name,
            classifier,
            ..crate::libraries::ResolvedSymbols::default()
        })
    }

    fn numeric_class_actualizations(&self, internal: crate::types::TypeName) -> Option<Vec<Ty>> {
        if internal == crate::types::type_name("test/NSInteger") {
            Some(vec![Ty::Long])
        } else if internal == crate::types::type_name("test/SizeT") {
            Some(vec![Ty::Int])
        } else {
            None
        }
    }
}

impl crate::libraries::SemanticPlatform for NumericClassPlatform {}

fn checked_2_5_common_body(function_name: &str) -> FirBody {
    let source = "\
        fun getSize(value: test.SizeT): test.SizeT = value\n\
        fun Long.widen(): Long = this + 1L\n\
        fun useExtension(value: test.SizeT): Long = getSize(value).widen()\n\
        fun sameBranch(flag: Boolean, value: test.SizeT): Long = if (flag) getSize(value) else getSize(value)\n\
        fun convertConstants(flag: Boolean): test.NSInteger {\n\
            val sum: test.NSInteger = 1 + 2\n\
            val neg: test.NSInteger = -7\n\
            return if (flag) sum else neg\n\
        }\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("Numeric")];
    let settings =
        LanguageSettings::for_release(KotlinVersion::V2_5_0, LanguageVersion::V2_5, None, &[])
            .expect("Kotlin 2.5.0 settings");
    test_support::try_checked_source_set_function_body_rewriting(
        &inputs,
        0,
        function_name,
        Box::new(NumericClassPlatform::new()),
        &settings.features,
        |_, _| {},
    )
    .expect("checked FIR body")
    .0
}

#[test]
fn explicit_extension_receiver_publishes_numeric_class_conversion() {
    let body = checked_2_5_common_body("useExtension");
    let has_extension_conversion = (0..body.expression_count()).any(|raw| {
        let Some(expr) = body.expr(crate::fir::FirExprId::from_raw(raw as u32)) else {
            return false;
        };
        let FirExprKind::Call(call) = &expr.kind else {
            return false;
        };
        call.extension_receiver.as_ref().is_some_and(|receiver| {
            matches!(
                receiver.conversion,
                Some(FirConversion {
                    kind: FirConversionKind::NumericClassConversion { to },
                    ..
                }) if to.get() == Ty::Long
            )
        })
    });
    assert!(
        has_extension_conversion,
        "widening extension receiver must record NumericClassConversion to Long"
    );
}

#[test]
fn non_literal_constant_to_numeric_class_avoids_numeric_conversion() {
    let body = checked_2_5_common_body("convertConstants");
    let mut numeric_class_conversions = 0usize;
    let mut numeric_conversions = 0usize;
    let mut record_conversion = |conversion: &FirConversion| match conversion.kind {
        FirConversionKind::NumericClassConversion { to }
            if to
                .get()
                .kotlin_class_internal()
                .is_some_and(|name| name == crate::types::type_name("test/NSInteger")) =>
        {
            numeric_class_conversions += 1;
        }
        FirConversionKind::NumericConversion { .. } => {
            numeric_conversions += 1;
        }
        _ => {}
    };
    for raw in 0..body.statement_count() {
        let Some(stmt) = body.statement(crate::fir::FirStatementId::from_raw(raw as u32)) else {
            continue;
        };
        if let crate::fir::FirStatementKind::Local {
            conversion: Some(conversion),
            ..
        } = &stmt.kind
        {
            record_conversion(conversion);
        }
    }
    for raw in 0..body.expression_count() {
        let Some(expr) = body.expr(crate::fir::FirExprId::from_raw(raw as u32)) else {
            continue;
        };
        if let FirExprKind::ImplicitConversion { conversion, .. } = &expr.kind {
            record_conversion(conversion);
        }
    }
    assert_eq!(numeric_class_conversions, 2);
    assert_eq!(numeric_conversions, 0);
}

#[test]
fn if_expression_converts_as_whole_preserving_branch_types() {
    let body = checked_2_5_common_body("sameBranch");
    let size_t = crate::types::type_name("test/SizeT");
    let mut size_calls = 0usize;
    let mut outer_if_conversions = 0usize;
    for raw in 0..body.expression_count() {
        let Some(expr) = body.expr(crate::fir::FirExprId::from_raw(raw as u32)) else {
            continue;
        };
        match &expr.kind {
            FirExprKind::Call(_) => {
                assert_eq!(
                    expr.ty.get().kotlin_class_internal(),
                    Some(size_t),
                    "branch call must retain nominal SizeT type inside if branches"
                );
                size_calls += 1;
            }
            FirExprKind::Conditional {
                then_conversion,
                else_conversion,
                ..
            } => {
                assert_eq!(
                    expr.ty.get().kotlin_class_internal(),
                    Some(size_t),
                    "conditional expression must keep SizeT before enclosing conversion"
                );
                assert!(then_conversion.is_none());
                assert!(else_conversion.is_none());
            }
            FirExprKind::ImplicitConversion {
                value,
                conversion:
                    FirConversion {
                        kind: FirConversionKind::NumericClassConversion { to },
                        ..
                    },
            } if to.get() == Ty::Long
                && matches!(
                    body.expr(*value).map(|inner| &inner.kind),
                    Some(FirExprKind::Conditional { .. })
                ) =>
            {
                outer_if_conversions += 1;
            }
            _ => {}
        }
    }
    assert_eq!(size_calls, 2);
    assert_eq!(outer_if_conversions, 1);
}
