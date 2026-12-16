//! Checked representation of enum-entry reads.
//!
//! Resolution supplies the exact entry declaration when it belongs to this module. A read from
//! code lexically owned by that declaration uses the already-recorded receiver/capture graph;
//! every other entry read remains a target-realized static value.

use super::*;

impl BodyFirChecker<'_> {
    pub(super) fn enum_entry_kind(
        &mut self,
        expression: ExprId,
        entry: &crate::resolve::ResolvedEnumEntry,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ordinary = || FirExprKind::EnumEntry {
            classifier: entry.classifier,
            ordinal: entry.ordinal,
            name: entry.name.clone().into_boxed_str(),
        };
        let Some(path) = entry
            .declaration
            .and_then(|declaration| self.enclosing_enum_entry_path(declaration))
        else {
            return Ok(ordinary());
        };

        if self.body.local_callable().is_some() {
            // A callable directly under the entry may execute only after the constructor publishes
            // the static field. A callable nested through an inner classifier is part of that
            // classifier's construction path and must capture its enclosing entry parameter.
            if path.is_empty() {
                return Ok(ordinary());
            }
            let origin = self.expression_origin(expression)?;
            let ty = self.expression_type(expression)?;
            self.body
                .add_implicit_receiver_capture(FirImplicitReceiverCapture {
                    origin,
                    enclosing_depth: 0,
                    current: false,
                    depth: 0,
                    path: path.clone().into_boxed_slice(),
                    ty,
                    receiver: self.enclosing_instance(
                        entry
                            .declaration
                            .expect("an enclosing entry path retains its declaration"),
                    ),
                });
            Ok(FirExprKind::CapturedImplicitReceiver {
                enclosing_depth: 0,
                current: false,
                depth: 0,
                path: path.into_boxed_slice(),
            })
        } else if path.is_empty() {
            let depth = self.receiver_frame().dispatch_depth.ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::MissingStableCallTarget,
                )
            })?;
            Ok(FirExprKind::ImplicitReceiver {
                current: depth == 0,
                depth,
            })
        } else {
            Ok(FirExprKind::EnclosingReceiver {
                path: path.into_boxed_slice(),
            })
        }
    }

    /// Classifiers between this body and its exact enclosing enum-entry declaration, innermost
    /// first. An empty path means the body belongs directly to the entry.
    fn enclosing_enum_entry_path(&self, target: DeclarationId) -> Option<Vec<DeclarationId>> {
        let mut current = DeclarationId::from_raw(self.body.owner().raw());
        let mut path = Vec::new();
        loop {
            if current == target {
                return Some(path);
            }
            let anchor = self.index.declaration_anchor(current)?;
            if anchor.kind == crate::fir::DeclarationKind::EnumEntry {
                return None;
            }
            if anchor.kind == crate::fir::DeclarationKind::Classifier {
                path.push(current);
            }
            current = anchor.owner?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{prepare_fir_source, root_expression};
    use super::*;
    use crate::features::LangFeatures;
    use crate::libraries::EmptySymbolSource;
    use crate::source::SourceInput;

    #[derive(Default)]
    struct RecordingSink(Vec<(BodyOwnerId, FirBody)>);

    impl CheckedBodySink for RecordingSink {
        fn accept_finalized(&mut self, owner: BodyOwnerId, body: FirBody) {
            self.0.push((owner, body));
        }
    }

    #[test]
    fn enclosing_enum_entry_reference_keeps_receiver_node_without_redundant_cast() {
        let source = "\
interface IFoo { fun foo(): String }
abstract class Base(val x: IFoo)
enum class Test : IFoo {
    FOO {
        inner class Inner : Base(FOO), IFoo by FOO
        override fun foo() = \"OK\"
        fun selfRef(): Test = FOO
    }
}
";
        let inputs = [SourceInput::kotlin(source).with_file_stem("EnumEntrySelfRef")];
        let mut prepared = prepare_fir_source(
            &inputs,
            0,
            Box::new(EmptySymbolSource),
            &LangFeatures::new(),
        );
        let mut sink = RecordingSink::default();
        for work in prepared.ordinary {
            let unit = crate::fir::BodyCheckUnit {
                file: &prepared.file,
                info: &prepared.info,
                source: prepared.source,
                index: &prepared.index,
            };
            crate::fir::check_and_dispatch_body(
                unit,
                work,
                prepared.sources.origins_mut(),
                &mut prepared.inline_bodies,
                &mut sink,
            )
            .expect("enum entry body must check");
        }

        let self_ref_body = &sink
            .0
            .iter()
            .find(|(_, body)| {
                prepared
                    .index
                    .declaration_name(DeclarationId::from_raw(body.owner().raw()))
                    == Some("selfRef")
            })
            .expect("checked selfRef method body")
            .1;
        assert!(
            matches!(
                self_ref_body
                    .expr(root_expression(self_ref_body))
                    .map(|expression| &expression.kind),
                Some(FirExprKind::ImplicitReceiver {
                    current: true,
                    depth: 0
                })
            ),
            "expected direct ImplicitReceiver without Cast wrapper"
        );

        let inner_decl = (0..prepared.index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .find(|decl| {
                prepared
                    .index
                    .classifier_header(*decl)
                    .is_some_and(|header| {
                        header.classifier == crate::types::type_name("Test$FOO$Inner")
                    })
            })
            .expect("Inner declaration");
        let inner_bodies: Vec<&FirBody> = sink
            .0
            .iter()
            .map(|(_, body)| body)
            .filter(|body| {
                let owner = DeclarationId::from_raw(body.owner().raw());
                owner == inner_decl
                    || prepared
                        .index
                        .declaration_anchor(owner)
                        .and_then(|anchor| anchor.owner)
                        == Some(inner_decl)
            })
            .collect();
        assert!(!inner_bodies.is_empty());
        let has_direct_enclosing = inner_bodies.iter().any(|body| {
            (0..body.expression_count()).any(|raw| {
                matches!(
                    body.expr(FirExprId::from_raw(raw as u32))
                        .map(|expression| &expression.kind),
                    Some(FirExprKind::EnclosingReceiver { path }) if path.as_ref() == [inner_decl]
                )
            })
        });
        assert!(has_direct_enclosing, "expected EnclosingReceiver directly");
        let has_cast_over_receiver = inner_bodies.iter().any(|body| {
            (0..body.expression_count()).any(|raw| {
                matches!(
                    body.expr(FirExprId::from_raw(raw as u32))
                        .map(|expression| &expression.kind),
                    Some(FirExprKind::TypeOperation {
                        operation: FirTypeOperation::Cast(_),
                        operand,
                        ..
                    }) if matches!(
                        body.expr(*operand).map(|inner| &inner.kind),
                        Some(
                            FirExprKind::EnclosingReceiver { .. }
                                | FirExprKind::ImplicitReceiver { .. }
                                | FirExprKind::CapturedImplicitReceiver { .. }
                        )
                    )
                )
            })
        });
        assert!(
            !has_cast_over_receiver,
            "enum entry receiver must not be wrapped in Cast"
        );
    }
}
