//! Why a call's arguments could not be assigned to a callable's parameters, as kotlinc words it.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallArgMappingFailure {
    pub errors: Vec<CallArgMappingError>,
    /// First positional argument rejected after named arguments.
    pub recovery_argument: Option<usize>,
    /// Source arguments that did land on a parameter, as `(argument index, parameter index)`.
    /// Later diagnostics read this instead of mapping the call again.
    pub placed: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallArgMappingError {
    NoParameterNamed {
        name: String,
        argument: usize,
    },
    AlreadyPassed {
        argument: usize,
    },
    PositionalAfterNamed {
        argument: usize,
    },
    TooManyArguments {
        argument: usize,
        expected: usize,
    },
    TrailingLambdaOnVararg {
        argument: usize,
    },
    MissingRequired {
        name: String,
    },
    /// A named argument to a callee whose parameter names are not stable.
    NamedArgumentNotAllowed {
        argument: usize,
    },
}

impl CallArgMappingError {
    pub(crate) fn highlights_callee(&self) -> bool {
        matches!(self, Self::MissingRequired { .. })
    }
}

impl CallArgMappingError {
    /// The diagnostic kotlinc reports for this error.
    pub(crate) fn finding(&self) -> crate::diag::Finding {
        match self {
            Self::NoParameterNamed { name, .. } => {
                format!("no parameter with name '{name}' found.").into()
            }
            Self::AlreadyPassed { .. } => {
                "argument already passed for this parameter.".to_string().into()
            }
            Self::PositionalAfterNamed { .. } => {
                "mixing named and positional arguments is not allowed unless the order of the arguments matches the order of the parameters."
                    .to_string()
                    .into()
            }
            Self::TooManyArguments { expected, .. } => {
                format!("too many arguments: expected at most {expected}").into()
            }
            Self::TrailingLambdaOnVararg { .. } => {
                "passing value as a vararg is allowed only inside a parenthesized argument list."
                    .to_string()
                    .into()
            }
            Self::NamedArgumentNotAllowed { .. } => {
                "named arguments are prohibited for non-Kotlin functions.".to_string().into()
            }
            Self::MissingRequired { name } => {
                crate::diagnostic_wording::no_value_for_parameter(name).into()
            }
        }
    }
}
