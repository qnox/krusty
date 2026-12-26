//! The callee description an argument-mapping report quotes: the signature facts of a rejected
//! callable and the declaration kotlinc prints for it.

use crate::types::Ty;

#[derive(Clone)]
pub(super) struct DiagnosticFunction<'a> {
    pub(super) name: &'a str,
    pub(super) params: &'a [Ty],
    pub(super) param_names: &'a [String],
    pub(super) param_defaults: &'a [bool],
    pub(super) required: usize,
    pub(super) vararg_index: Option<usize>,
    pub(super) context_count: usize,
    pub(super) ret: Ty,
    pub(super) source_display: Option<String>,
}

impl<'a> DiagnosticFunction<'a> {
    /// The callee of a local function or value, known by the `signature` it was declared with.
    pub(super) fn of_signature(
        name: &'a str,
        signature: &'a super::Signature,
        context_count: usize,
    ) -> Self {
        Self {
            name,
            params: &signature.params,
            param_names: &signature.param_names,
            param_defaults: &signature.param_defaults,
            required: signature.required,
            vararg_index: signature.vararg_index,
            context_count,
            ret: signature.ret,
            source_display: None,
        }
    }

    /// The declaration kotlinc quotes for this callee: the source display when the caller has one,
    /// else the signature rebuilt from its parameter names and types; `None` when the names do not
    /// cover the parameters.
    pub(super) fn declaration(&self) -> Option<String> {
        if let Some(display) = &self.source_display {
            return Some(display.clone());
        }
        let Self {
            name,
            params,
            param_names,
            param_defaults,
            vararg_index,
            context_count,
            ret,
            ..
        } = *self;
        if param_names.len() != params.len() {
            return None;
        }
        let context_count = context_count.min(params.len());
        let render_params = |start: usize, end: usize| {
            param_names[start..end]
                .iter()
                .zip(&params[start..end])
                .enumerate()
                .map(|(offset, (parameter, ty))| {
                    let index = start + offset;
                    let default = if param_defaults.get(index).copied().unwrap_or(false) {
                        " = ..."
                    } else {
                        ""
                    };
                    let vararg = if vararg_index == Some(index) {
                        "vararg "
                    } else {
                        ""
                    };
                    format!("{vararg}{parameter}: {}{default}", ty.source_name())
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let context = if context_count == 0 {
            String::new()
        } else {
            format!("context({}) ", render_params(0, context_count))
        };
        let values = render_params(context_count, params.len());
        Some(format!(
            "{context}fun {name}({values}): {}",
            ret.source_name()
        ))
    }
}
