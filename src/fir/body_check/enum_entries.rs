//! Checked representation of enum-entry reads.
//!
//! Resolution supplies the exact entry declaration when it belongs to this module. A read from
//! code lexically owned by that declaration uses the already-recorded receiver/capture graph;
//! every other entry read remains a target-realized static value.

use super::*;

impl BodyFirChecker<'_> {
    pub(super) fn selected_enum_entry_property(
        &self,
        selected: crate::resolve::EnumEntryProperty,
    ) -> Option<PropertyId> {
        let owner = selected.owner?;
        if self.index.declaration_anchor(owner)?.kind != crate::fir::DeclarationKind::EnumEntry {
            return None;
        }
        let declaration = self.index.owned_declaration(
            owner,
            crate::fir::DeclarationKind::Property,
            selected.sibling,
        )?;
        self.index.property_for_declaration(declaration)
    }

    pub(super) fn enum_entry_kind(
        &mut self,
        expression: ExprId,
        entry: &crate::resolve::ResolvedEnumEntry,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ordinary = || FirExprKind::EnumEntry {
            classifier: entry.classifier,
            ordinal: entry.ordinal,
            name: entry.name.clone().into_boxed_str(),
            self_receiver: None,
        };
        let Some(declaration) = entry.declaration else {
            return Ok(ordinary());
        };
        let expected_owner = crate::fir::EnclosingInstanceOwner {
            declaration,
            kind: crate::fir::EnclosingInstanceKind::EnumEntry,
        };
        if let Some(binding) = self
            .class_receivers
            .iter()
            .copied()
            .filter(|binding| binding.enclosing_instance_owner == Some(expected_owner))
            .min_by_key(|binding| binding.enclosing_depth)
        {
            let origin = self.expression_origin(expression)?;
            return self.class_storage_read_kind(binding, origin);
        }
        let Some(path) = self.enclosing_enum_entry_path(declaration) else {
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
                    receiver: self.enclosing_instance(declaration),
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
                if !self
                    .index
                    .declaration_header(current)
                    .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::INNER))
                {
                    return None;
                }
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
        prepared
            .check_all_bodies(&mut sink)
            .expect("enum entry bodies must check");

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

    #[test]
    fn enum_entry_implicit_receivers_type_as_entry_subclass_while_casts_keep_enum() {
        let source = "\
enum class Choice {
    ENTRY {
        override val value: String = \"OK\"
        val rThis = this::value
        val rImplicit = ::value
        val rLambda = { this::value }
        val rNested = object {
            fun outerRef() = this@ENTRY::value
        }
        val rCast = (this as Choice)::value
        val rFoo = this::foo
        override fun foo(): String = \"OK\"
        fun explicitEnum(): () -> String {
            val e: Choice = this
            return e::value
        }
    };
    abstract val value: String
    abstract fun foo(): String
}
";
        let inputs = [SourceInput::kotlin(source).with_file_stem("EnumEntryImplicitThisTypes")];
        let mut prepared = prepare_fir_source(
            &inputs,
            0,
            Box::new(EmptySymbolSource),
            &LangFeatures::new(),
        );
        let mut sink = RecordingSink::default();
        prepared
            .check_all_bodies(&mut sink)
            .expect("enum entry bodies must check");

        let entry_owner = crate::types::type_name("Choice$ENTRY");
        let enum_owner = crate::types::type_name("Choice");
        let mut property_owners = Vec::new();
        let mut callable_owners = Vec::new();
        fn visit_body(
            body: &FirBody,
            property_owners: &mut Vec<(Option<crate::types::TypeName>, Option<Ty>)>,
            callable_owners: &mut Vec<Option<crate::types::TypeName>>,
        ) {
            for raw in 0..body.expression_count() {
                let Some(expression) = body.expr(FirExprId::from_raw(raw as u32)) else {
                    continue;
                };
                match &expression.kind {
                    FirExprKind::PropertyReference {
                        target:
                            crate::fir::FirPropertyReferenceTarget::SpecializedModule {
                                reflection_owner,
                                ..
                            },
                        dispatch_receiver,
                        ..
                    } => {
                        let recv_ty = dispatch_receiver
                            .and_then(|receiver| body.expr(receiver.value))
                            .map(|expr| expr.ty.get());
                        property_owners.push((*reflection_owner, recv_ty));
                    }
                    FirExprKind::CallableReference {
                        reflection_owner, ..
                    } => callable_owners.push(*reflection_owner),
                    FirExprKind::Lambda { body: nested, .. } => {
                        visit_body(nested, property_owners, callable_owners);
                    }
                    _ => {}
                }
            }
        }
        for (_, body) in &sink.0 {
            visit_body(body, &mut property_owners, &mut callable_owners);
        }

        let entry_prop_count = property_owners
            .iter()
            .filter(|(owner, _)| *owner == Some(entry_owner))
            .count();
        let enum_prop_count = property_owners
            .iter()
            .filter(|(owner, _)| *owner == Some(enum_owner))
            .count();
        // `this::value`, `::value`, `{ this::value }`, `this@ENTRY::value` -> `Choice$ENTRY`;
        // `(this as Choice)::value`, `val e: Choice = this; e::value` -> `Choice`.
        assert_eq!(entry_prop_count, 4, "{property_owners:?}");
        assert_eq!(enum_prop_count, 2, "{property_owners:?}");
        assert_eq!(callable_owners, vec![Some(entry_owner)]);
    }

    #[test]
    fn anonymous_object_in_enum_entry_reads_captured_entry_storage_not_enclosing_receiver() {
        let source = "\
interface Signal { fun text(): String }
enum class EntryHost(val label: String) {
    TWO(\"two\") {
        val extra: Signal = object : Signal {
            override fun text(): String = TWO.label
        }
    }
}
";
        let inputs = [SourceInput::kotlin(source).with_file_stem("EnumEntryAnonCapture")];
        let mut prepared = prepare_fir_source(
            &inputs,
            0,
            Box::new(EmptySymbolSource),
            &LangFeatures::new(),
        );
        let mut sink = RecordingSink::default();
        prepared
            .check_all_bodies(&mut sink)
            .expect("enum entry bodies must check");

        let anon_decl = (0..prepared.index.declaration_count())
            .map(|raw| DeclarationId::from_raw(raw as u32))
            .find(|decl| {
                prepared
                    .index
                    .declaration_header(*decl)
                    .is_some_and(|header| {
                        header.kind == crate::fir::DeclarationKind::Classifier
                            && header
                                .flags
                                .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
                    })
            })
            .expect("anonymous object declaration");
        let text_body = sink
            .0
            .iter()
            .map(|(_, body)| body)
            .find(|body| {
                let owner = DeclarationId::from_raw(body.owner().raw());
                prepared.index.declaration_name(owner) == Some("text")
                    && prepared
                        .index
                        .declaration_anchor(owner)
                        .and_then(|anchor| anchor.owner)
                        == Some(anon_decl)
            })
            .expect("checked text() body on anonymous object");

        let has_class_storage_read = (0..text_body.expression_count()).any(|raw| {
            matches!(
                text_body
                    .expr(FirExprId::from_raw(raw as u32))
                    .map(|expression| &expression.kind),
                Some(FirExprKind::ClassStorageRead { owner, field: 0 }) if *owner == anon_decl
            )
        });
        assert!(
            has_class_storage_read,
            "expected ClassStorageRead {{ owner: EntryHost$TWO$extra$1, field: 0 }}"
        );

        let has_enclosing_receiver = (0..text_body.expression_count()).any(|raw| {
            matches!(
                text_body
                    .expr(FirExprId::from_raw(raw as u32))
                    .map(|expression| &expression.kind),
                Some(FirExprKind::EnclosingReceiver { .. })
            )
        });
        assert!(
            !has_enclosing_receiver,
            "non-inner anonymous object in enum entry must not emit EnclosingReceiver"
        );
    }

    #[test]
    fn when_subject_equality_preserves_enum_entry_identity_for_enclosing_entry() {
        let source = "\
fun other(): Test = Test.BAR
enum class Test {
    BAR,
    FOO {
        inner class Inner {
            fun nestedSwitch(x: Test): Int = when (x) {
                FOO -> 1
                BAR -> 2
            }
        }
        fun ownSwitch(x: Test): Int = when (x) {
            FOO -> 1
            BAR -> 2
        }
        fun literalThis(x: Test): Int = when (x) {
            this -> 1
            BAR -> 2
            else -> 3
        }
        fun nonSwitch(x: Test): Int = when (x) {
            FOO -> 1
            other() -> 2
            else -> 3
        }
    }
}
";
        let inputs = [SourceInput::kotlin(source).with_file_stem("EnumEntryWhenSwitch")];
        let mut prepared = prepare_fir_source(
            &inputs,
            0,
            Box::new(EmptySymbolSource),
            &LangFeatures::new(),
        );
        let test_enum = prepared
            .index
            .classifier_declaration(crate::types::type_name("Test"))
            .expect("Test enum declaration");
        let entry_order: Vec<_> = prepared
            .index
            .owned_declarations(test_enum)
            .iter()
            .copied()
            .filter(|declaration| {
                prepared
                    .index
                    .declaration_anchor(*declaration)
                    .is_some_and(|anchor| anchor.kind == crate::fir::DeclarationKind::EnumEntry)
            })
            .filter_map(|declaration| prepared.index.declaration_name(declaration))
            .collect();
        assert_eq!(entry_order, vec!["BAR", "FOO"]);
        let mut sink = RecordingSink::default();
        prepared
            .check_all_bodies(&mut sink)
            .expect("enum entry when bodies must check");

        let find_body = |name: &str| -> &FirBody {
            &sink
                .0
                .iter()
                .find(|(_, body)| {
                    prepared
                        .index
                        .declaration_name(DeclarationId::from_raw(body.owner().raw()))
                        == Some(name)
                })
                .expect("checked method body")
                .1
        };
        fn first_subject_condition(body: &FirBody) -> Option<&FirExprKind> {
            (0..body.expression_count())
                .filter_map(|raw| body.expr(FirExprId::from_raw(raw as u32)))
                .find_map(|expr| match &expr.kind {
                    FirExprKind::When { branches, .. } => branches
                        .first()?
                        .conditions
                        .first()
                        .and_then(|cond| match cond {
                            crate::fir::FirWhenCondition::SubjectEquals { candidate, .. } => {
                                Some(&body.expr(*candidate)?.kind)
                            }
                            crate::fir::FirWhenCondition::Predicate(_) => None,
                        }),
                    _ => None,
                })
        }

        assert!(matches!(
            first_subject_condition(find_body("ownSwitch")),
            Some(FirExprKind::EnumEntry {
                name,
                self_receiver: Some(_),
                ..
            }) if &**name == "FOO"
        ));
        assert!(matches!(
            first_subject_condition(find_body("nestedSwitch")),
            Some(FirExprKind::EnumEntry {
                name,
                self_receiver: Some(_),
                ..
            }) if &**name == "FOO"
        ));
        assert!(matches!(
            first_subject_condition(find_body("nonSwitch")),
            Some(FirExprKind::EnumEntry {
                name,
                self_receiver: Some(_),
                ..
            }) if &**name == "FOO"
        ));
        let literal_this = first_subject_condition(find_body("literalThis"));
        assert!(
            matches!(
                literal_this,
                Some(FirExprKind::EnclosingReceiver { path }) if path.is_empty()
            ),
            "unexpected literalThis condition: {literal_this:?}"
        );
    }
}
