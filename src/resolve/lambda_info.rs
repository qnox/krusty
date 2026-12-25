//! What the checker publishes about one checked lambda literal.

use crate::types::Ty;

#[derive(Clone, Copy, Debug, Default)]
pub struct LambdaInfo {
    pub receiver: Option<Ty>,
    pub capture: LambdaCapture,
    /// The lambda's inputs, as bits over its function type's parameters (context, receiver, then
    /// values), that carry kotlinc's `EnhancedNullability`: a Java value inferred into one of the
    /// call's type parameters and read back as the lambda's input. Such an input is a non-null
    /// value held as a box, which the lambda guards at entry like any non-null parameter.
    pub enhanced_inputs: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LambdaCapture {
    #[default]
    Closure,
    InlineSplice,
}
