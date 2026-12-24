//! The parameter list and result a callable carries in common IR, derived once from its header.
//!
//! Common lowering builds a function's IR signature from these, and a backend that numbers the
//! dispatch slots of a class declared in another file reads the same answer from the header, so
//! the two can never disagree about a member's representation.

use crate::types::Ty;

use super::{CallableId, DeclarationFlags, DeclaredReceiver, ResolvedModuleIndex};

impl ResolvedModuleIndex {
    /// The parameters (context parameters, then the extension receiver, then the declared value
    /// parameters) and result of `callable` as common IR declares its function.
    ///
    /// A member the language generates stores its parameters as values, so `Unit` parameters cross
    /// as the `kotlin.Unit` singleton while its return type keeps the semantic result (`Unit` for
    /// `componentN()V`). A compiler plugin's declaration keeps its semantic signature, as a
    /// written one does: Parcelize's `writeToParcel` returns `Unit` like
    /// `Parcelable.writeToParcel`. A `companion { … }` member's extension receiver is a
    /// name-resolution coordinate, never a value, and is left out. `None` when the callable has no
    /// published header or its receiver position is out of range.
    pub(crate) fn callable_carriers(&self, callable: CallableId) -> Option<(Vec<Ty>, Ty)> {
        let header = self.callable(callable)?;
        let flags = self.declaration_header(header.declaration)?.flags;
        let signature = self.signature(header.declaration)?;
        let stores_values = flags.has(DeclarationFlags::COMPILER_GENERATED)
            && self.callable_behavior(callable).plugin_expression.is_none();
        let carried = |ty: Ty| {
            if stores_values {
                crate::types::stored_value_ty(ty)
            } else {
                ty
            }
        };
        let mut parameters = signature
            .parameters
            .iter()
            .map(|parameter| carried(parameter.get()))
            .collect::<Vec<_>>();
        if let Some(receiver) = self
            .callable_receiver(header)
            .and_then(DeclaredReceiver::value)
        {
            let position = header.shape.context_parameter_count as usize;
            if position > parameters.len() {
                return None;
            }
            parameters.insert(position, receiver.get());
        }
        Some((parameters, signature.result.get()))
    }
}

#[cfg(test)]
mod tests {
    use crate::diag::DiagSink;
    use crate::features::Session;
    use crate::libraries::EmptySymbolSource;
    use crate::source::SourceInput;
    use crate::types::Ty;

    #[test]
    fn unit_data_class_component_returns_unit_while_copy_takes_unit_singleton() {
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &[SourceInput::kotlin("data class Box(val value: Unit)\n").with_file_stem("Box")],
            crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &Session::default(),
            &mut diagnostics,
        );
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let index = analysis
            .streamed
            .as_ref()
            .expect("streamed module index")
            .module
            .index();
        let box_id = (0..index.declaration_count())
            .map(|raw| super::super::DeclarationId::from_raw(raw as u32))
            .find(|&id| index.declaration_name(id) == Some("Box"))
            .expect("Box classifier");
        let carriers_of = |name: &str| {
            let member = index
                .owned_declarations(box_id)
                .iter()
                .copied()
                .find(|&id| index.declaration_name(id) == Some(name))
                .expect(name);
            let callable = index.callable_for_declaration(member).expect(name);
            index.callable_carriers(callable.id).expect(name)
        };

        let (component_params, component_ret) = carriers_of("component1");
        assert!(component_params.is_empty());
        assert_eq!(component_ret, Ty::Unit);

        let (copy_params, copy_ret) = carriers_of("copy");
        assert_eq!(copy_params, vec![Ty::obj("kotlin/Unit")]);
        assert_eq!(copy_ret, Ty::obj("Box"));
    }
}
