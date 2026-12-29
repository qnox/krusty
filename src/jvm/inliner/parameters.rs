//! Where an inlined body's parameters and locals land in the caller's frame: kotlinc's
//! `Parameters` and `LocalVarRemapper`.
//!
//! A parameter occupies its declaration slot in the callee (`this` first, then each parameter by
//! its descriptor size). At the call site it is either a temporary of the inline frame, stored
//! right after its argument is evaluated, or a caller local the argument already lives in. The
//! temporaries are numbered from the frame base in declaration order, skipping parameters bound to
//! caller locals; the body's own locals follow the last temporary.

use crate::jvm::method_node::{Category, Insn, LocalVariable, MethodNode, Node};

use super::InlineError;

const ALOAD: u8 = 0x19;
const GETFIELD: u8 = 0xb4;
const CHECKCAST: u8 = 0xc0;

/// How one parameter's value reaches the inlined body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Stored to a temporary of the inline frame right after its argument is evaluated.
    Temporary,
    /// Read from the caller local the argument already lives in (kotlinc's `genOrGetLocal`), so no
    /// temporary is written. A load is coerced to the parameter's class with a `checkcast` when
    /// `checkcast` names one: kotlinc's `StackValue.coerce` between two reference types.
    CallerLocal {
        slot: u16,
        category: Category,
        checkcast: Option<String>,
    },
    /// The inline lambda at this index of the call's lambdas. The body's uses of it are removed
    /// before it is placed (`markPlacesForInlineAndRemoveInlinable`), and each `invoke` of it
    /// becomes the lambda's own body, so it has no slot in the caller.
    Lambda(usize),
    /// An omitted inline lambda parameter whose default lambda, read from its class, is inlined
    /// like [`Self::Lambda`]. It still keeps a temporary that nothing writes, as kotlinc enters
    /// one for every default parameter; the final slot compaction drops it when it stays unused.
    DefaultLambda(usize),
    /// The body never reads this parameter once its null check is gone. The call still evaluates
    /// the argument, then pops it, and the parameter takes no slot in the caller.
    Unread,
    /// A value an inline lambda captured, which a regenerated anonymous object keeps in a field of
    /// its own (kotlinc's `RegeneratedLambdaFieldRemapper`): read as `aload 0; getfield`, never
    /// written, and without a slot in the object's method.
    Field {
        owner: String,
        name: String,
        desc: String,
    },
}

/// One parameter of the inlined callee, in declaration order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub category: Category,
    pub binding: Binding,
}

/// The inlined callee's parameters, `this` included, followed by the values its inline lambdas
/// capture (kotlinc's captured parameters, which `prepareNode` places after the real ones).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parameters {
    pub parameters: Vec<Parameter>,
    /// Each lambda's captured values, the lambdas in argument order.
    pub captured: Vec<Parameter>,
    /// The lambda each captured value belongs to, parallel to `captured`. A captured temporary is
    /// stored where its lambda's argument is evaluated, as kotlinc stores a captured value the
    /// caller has in no local, so its slot follows the temporaries of the arguments before that
    /// lambda. Without an owner, a captured temporary follows every argument.
    pub capture_owners: Vec<usize>,
    /// The parameters, by index into `parameters`, that take a function value for an inline
    /// suspend parameter: kotlinc's `NonInlineArgumentForInlineSuspendParameter.OTHER`. An object
    /// the body constructs keeps such a value in a field, and its regenerated suspend methods mark
    /// each invoke of it as a suspension point.
    pub non_inline_suspend: Vec<usize>,
}

/// Where one of the body's slots lives in the caller.
enum Remapped<'a> {
    /// A slot of the inline frame: a temporary or one of the body's own locals.
    Frame(u16),
    /// A caller local bound to a parameter.
    Caller {
        slot: u16,
        category: Category,
        checkcast: Option<&'a str>,
    },
    /// An inline lambda, which the body no longer reads.
    Lambda,
    /// A captured value kept in a field of the object the body belongs to.
    Field {
        owner: &'a str,
        name: &'a str,
        desc: &'a str,
    },
    /// A parameter the prepared body no longer reads.
    Unread,
}

impl Parameters {
    /// Every parameter, the captured values last, in declaration-slot order.
    fn all(&self) -> impl Iterator<Item = &Parameter> {
        self.parameters.iter().chain(&self.captured)
    }

    /// The words the parameters occupy in the callee (`argsSizeOnStack`), captured values
    /// included.
    pub(crate) fn args_size(&self) -> u16 {
        self.all()
            .map(|parameter| parameter.category.words() as u16)
            .sum()
    }

    /// The words the callee's own parameters occupy (`realParametersSizeOnStack`).
    pub(crate) fn real_size(&self) -> u16 {
        self.parameters
            .iter()
            .map(|parameter| parameter.category.words() as u16)
            .sum()
    }

    /// The words the captured values occupy (`capturedParametersSizeOnStack`).
    pub(crate) fn captured_size(&self) -> u16 {
        self.args_size() - self.real_size()
    }

    /// The slots of the captured values, after the real parameters.
    pub(crate) fn captured_slots(&self) -> std::ops::Range<u16> {
        self.real_size()..self.args_size()
    }

    /// The inline lambda a parameter's declaration slot holds (`getFunctionalArgumentIfExists`).
    pub(super) fn lambda_at(&self, slot: usize) -> Option<usize> {
        let mut declaration = 0usize;
        for parameter in self.all() {
            let words = parameter.category.words() as usize;
            if slot < declaration + words {
                return match parameter.binding {
                    Binding::Lambda(lambda) | Binding::DefaultLambda(lambda) => Some(lambda),
                    _ => None,
                };
            }
            declaration += words;
        }
        None
    }

    /// Whether a parameter's declaration slot holds a function value of an inline suspend parameter
    /// the call does not inline.
    pub(super) fn non_inline_suspend_at(&self, slot: usize) -> bool {
        let mut declaration = 0usize;
        for (index, parameter) in self.parameters.iter().enumerate() {
            let words = parameter.category.words() as usize;
            if slot < declaration + words {
                return self.non_inline_suspend.contains(&index);
            }
            declaration += words;
        }
        false
    }

    /// The temporary each parameter is stored to, relative to the inline frame's base, indexed like
    /// [`Self::all`]; `None` for a parameter that is not a temporary. Temporaries are numbered in
    /// store order: the arguments in turn, each lambda's captured temporaries at its argument.
    pub fn temporaries(&self) -> Vec<Option<u16>> {
        let real = self.parameters.len();
        let mut slots = vec![None; real + self.captured.len()];
        let mut next = 0u16;
        let mut assign = |index: usize, parameter: &Parameter, slots: &mut Vec<Option<u16>>| {
            if matches!(
                parameter.binding,
                Binding::Temporary | Binding::DefaultLambda(_)
            ) {
                slots[index] = Some(next);
                next += parameter.category.words() as u16;
            }
        };
        let mut owned = vec![false; self.captured.len()];
        for (index, parameter) in self.parameters.iter().enumerate() {
            assign(index, parameter, &mut slots);
            // A default lambda's captured values are stored by the inlined body, never at an
            // argument: like kotlinc's captured parameters they follow every parameter.
            let Binding::Lambda(lambda) = parameter.binding else {
                continue;
            };
            for (capture, _) in self
                .capture_owners
                .iter()
                .enumerate()
                .filter(|&(_, &owner)| owner == lambda)
            {
                owned[capture] = true;
                assign(real + capture, &self.captured[capture], &mut slots);
            }
        }
        for (capture, parameter) in self.captured.iter().enumerate() {
            if !owned[capture] {
                assign(real + capture, parameter, &mut slots);
            }
        }
        slots
    }

    /// The words the temporaries take (`actualParamsSize`).
    fn temporaries_size(&self) -> u16 {
        self.all()
            .filter(|parameter| {
                matches!(
                    parameter.binding,
                    Binding::Temporary | Binding::DefaultLambda(_)
                )
            })
            .map(|parameter| parameter.category.words() as u16)
            .sum()
    }

    /// `LocalVarRemapper.doRemap`: where the body's `slot` lives in the caller.
    fn place(&self, slot: u16, frame_base: u16) -> Remapped<'_> {
        let args_size = self.args_size();
        if slot >= args_size {
            return Remapped::Frame(frame_base + self.temporaries_size() + (slot - args_size));
        }
        let temporaries = self.temporaries();
        let mut declaration = 0u16;
        for (index, parameter) in self.all().enumerate() {
            let words = parameter.category.words() as u16;
            if slot < declaration + words {
                return match &parameter.binding {
                    Binding::Lambda(_) | Binding::DefaultLambda(_) => Remapped::Lambda,
                    Binding::Unread => Remapped::Unread,
                    Binding::Field { owner, name, desc } => Remapped::Field { owner, name, desc },
                    Binding::Temporary => Remapped::Frame(
                        frame_base + temporaries[index].expect("a temporary has a slot"),
                    ),
                    Binding::CallerLocal {
                        slot,
                        category,
                        checkcast,
                    } => Remapped::Caller {
                        slot: *slot,
                        category: *category,
                        checkcast: checkcast.as_deref(),
                    },
                };
            }
            declaration += words;
        }
        unreachable!("a slot below the parameters' size belongs to a parameter")
    }

    /// kotlinc's `RemapVisitor` over a prepared body: every local access moves to the caller's
    /// frame, and only the locals that moved keep a local-variable entry (a parameter read from a
    /// caller local is described by the caller's own entry).
    pub(super) fn remap(
        &self,
        body: &MethodNode,
        frame_base: u16,
    ) -> Result<MethodNode, InlineError> {
        let mut out = body.clone();
        out.nodes = Vec::with_capacity(body.nodes.len());
        for node in &body.nodes {
            match node {
                Node::Insn(Insn::Var { op, slot }) => match self.place(*slot, frame_base) {
                    Remapped::Frame(slot) => {
                        out.nodes.push(Node::Insn(Insn::Var { op: *op, slot }))
                    }
                    Remapped::Caller {
                        slot,
                        category,
                        checkcast,
                    } => {
                        let store = (0x36..=0x3a).contains(op);
                        let op = if store {
                            category.store_op()
                        } else {
                            category.load_op()
                        };
                        out.nodes.push(Node::Insn(Insn::Var { op, slot }));
                        if let (false, Some(class)) = (store, checkcast) {
                            out.nodes.push(Node::Insn(Insn::Type {
                                op: CHECKCAST,
                                class: class.to_string().into(),
                            }));
                        }
                    }
                    Remapped::Field { owner, name, desc } => {
                        if (0x36..=0x3a).contains(op) {
                            return Err(InlineError::StoreToCapturedField);
                        }
                        out.nodes.push(Node::Insn(Insn::Var { op: ALOAD, slot: 0 }));
                        out.nodes.push(Node::Insn(Insn::Field {
                            op: GETFIELD,
                            owner: owner.to_string().into(),
                            name: name.to_string().into(),
                            desc: desc.to_string().into(),
                        }));
                    }
                    Remapped::Lambda => return Err(InlineError::LambdaParameterAccess),
                    Remapped::Unread => return Err(InlineError::UnreadParameterAccess),
                },
                Node::Insn(Insn::Iinc { slot, delta }) => {
                    let slot = match self.place(*slot, frame_base) {
                        Remapped::Frame(slot) => slot,
                        Remapped::Caller {
                            slot,
                            category: Category::Int,
                            ..
                        } => slot,
                        Remapped::Caller { .. } | Remapped::Field { .. } => {
                            return Err(InlineError::IncrementOfCallerValue)
                        }
                        Remapped::Lambda => return Err(InlineError::LambdaParameterAccess),
                        Remapped::Unread => return Err(InlineError::UnreadParameterAccess),
                    };
                    out.nodes.push(Node::Insn(Insn::Iinc {
                        slot,
                        delta: *delta,
                    }));
                }
                other => out.nodes.push(other.clone()),
            }
        }
        out.local_variables = body
            .local_variables
            .iter()
            .filter_map(|local| match self.place(local.slot, frame_base) {
                Remapped::Frame(slot) => Some(LocalVariable {
                    slot,
                    ..local.clone()
                }),
                Remapped::Caller { .. }
                | Remapped::Lambda
                | Remapped::Field { .. }
                | Remapped::Unread => None,
            })
            .collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{Binding, Parameter, Parameters};
    use crate::jvm::method_node::Category;

    fn parameter(category: Category, binding: Binding) -> Parameter {
        Parameter { category, binding }
    }

    #[test]
    fn a_captured_temporary_is_numbered_at_its_lambdas_argument() {
        let parameters = Parameters {
            parameters: vec![
                parameter(Category::Reference, Binding::Temporary),
                parameter(Category::Reference, Binding::Lambda(0)),
                parameter(Category::Long, Binding::Temporary),
            ],
            captured: vec![parameter(Category::Reference, Binding::Temporary)],
            capture_owners: vec![0],
            non_inline_suspend: Vec::new(),
        };
        assert_eq!(
            parameters.temporaries(),
            vec![Some(0), None, Some(2), Some(1)]
        );
    }

    #[test]
    fn a_captured_caller_local_takes_no_temporary() {
        let parameters = Parameters {
            parameters: vec![
                parameter(Category::Reference, Binding::Lambda(0)),
                parameter(Category::Int, Binding::Temporary),
            ],
            captured: vec![parameter(
                Category::Int,
                Binding::CallerLocal {
                    slot: 1,
                    category: Category::Int,
                    checkcast: None,
                },
            )],
            capture_owners: vec![0],
            non_inline_suspend: Vec::new(),
        };
        assert_eq!(parameters.temporaries(), vec![None, Some(0), None]);
    }

    #[test]
    fn a_default_lambdas_captured_temporary_follows_every_parameter() {
        // kotlinc's `cap(a, f = { a + "?" }, b = "z")`: a, f's unwritten temporary, b, then the
        // value the default lambda captured, which the body stores where its arm constructed it.
        let parameters = Parameters {
            parameters: vec![
                parameter(Category::Reference, Binding::Temporary),
                parameter(Category::Reference, Binding::DefaultLambda(0)),
                parameter(Category::Reference, Binding::Temporary),
            ],
            captured: vec![parameter(Category::Reference, Binding::Temporary)],
            capture_owners: vec![0],
            non_inline_suspend: Vec::new(),
        };
        assert_eq!(
            parameters.temporaries(),
            vec![Some(0), Some(1), Some(2), Some(3)]
        );
    }
}
