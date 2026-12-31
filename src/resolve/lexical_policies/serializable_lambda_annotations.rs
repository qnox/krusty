//! kotlinc's checks of `@JvmSerializableLambda`, which it judges on its own path rather than by the
//! annotation class's `@Target`: the annotation asks for a serializable lambda class, so it is
//! applicable only to a lambda or an anonymous function, and not to one written for an inlined
//! parameter.
//!
//! The declaration a misplaced application names is the NEAREST containing declaration, not the
//! annotated expression, so this module finds it by walking the declarations' bodies.

use super::super::*;
use super::AnnotationHostKind;
use crate::ast::{ClassInit, CtorDelegation, FunBody, Param};

const APPLICABLE_TARGETS: &str = "lambda expression";

/// The syntax node an application is written on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::resolve) enum AnnotatedNode {
    Expression(ExprId),
    Statement(StmtId),
}

/// What contains an annotated node: a lambda or anonymous function, or a declaration kotlinc
/// names by `description`.
#[derive(Clone, Copy)]
enum Container {
    AnonymousFunction,
    Declaration(&'static str),
}

struct ContainerSearch<'f> {
    file: &'f File,
    target: AnnotatedNode,
}

impl ContainerSearch<'_> {
    fn expression(&self, e: ExprId, container: Container) -> Option<Container> {
        // A declaration whose body was not retained points at no expression.
        if e.0 as usize >= self.file.expr_arena.len() {
            return None;
        }
        if self.target == AnnotatedNode::Expression(e) {
            return Some(container);
        }
        let inner = match self.file.expr(e) {
            Expr::Lambda { .. } => Container::AnonymousFunction,
            _ => container,
        };
        let found = std::cell::Cell::new(None);
        self.file.any_child_expr(
            e,
            &mut |child| {
                found.set(self.expression(child, inner));
                found.get().is_some()
            },
            &mut |child| {
                found.set(self.statement(child, inner));
                found.get().is_some()
            },
        );
        found.get()
    }

    fn statement(&self, s: StmtId, container: Container) -> Option<Container> {
        if self.target == AnnotatedNode::Statement(s) {
            return Some(container);
        }
        let mut found = None;
        let inner = match self.file.stmt(s) {
            Stmt::LocalFun(function) => return self.function(function, "local function"),
            Stmt::Local { .. }
            | Stmt::LocalLateinit { .. }
            | Stmt::LocalDelegate { .. }
            | Stmt::Destructure { .. } => Container::Declaration("local variable"),
            _ => container,
        };
        self.file.any_child_stmt(s, &mut |child| {
            found = self.expression(child, inner);
            found.is_some()
        });
        found
    }

    fn parameters(&self, parameters: &[Param]) -> Option<Container> {
        let host = Container::Declaration("value parameter");
        parameters
            .iter()
            .filter_map(|parameter| parameter.default)
            .find_map(|default| self.expression(default, host))
    }

    fn body(&self, body: &FunBody, host: Container) -> Option<Container> {
        match body {
            FunBody::Expr(e) | FunBody::Block(e) => self.expression(*e, host),
            FunBody::None => None,
        }
    }

    fn function(&self, function: &FunDecl, description: &'static str) -> Option<Container> {
        self.parameters(&function.params)
            .or_else(|| self.body(&function.body, Container::Declaration(description)))
    }

    fn property(&self, property: &PropDecl, with_storage: &'static str) -> Option<Container> {
        self.parameters(&property.context_params)
            .or_else(|| {
                property
                    .init
                    .and_then(|init| self.expression(init, Container::Declaration(with_storage)))
            })
            .or_else(|| {
                property
                    .delegate
                    .and_then(|d| self.expression(d, Container::Declaration("property delegate")))
            })
            .or_else(|| {
                property
                    .getter
                    .as_ref()
                    .and_then(|body| self.body(body, Container::Declaration("getter")))
            })
            .or_else(|| {
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.body.as_ref())
                    .and_then(|body| self.body(body, Container::Declaration("setter")))
            })
    }

    fn class(&self, class: &ClassDecl) -> Option<Container> {
        let constructor = Container::Declaration("constructor");
        let initializer = Container::Declaration("initializer");
        let value_parameter = Container::Declaration("value parameter");
        class
            .props
            .iter()
            .filter_map(|parameter| parameter.default)
            .find_map(|default| self.expression(default, value_parameter))
            .or_else(|| {
                class
                    .base_args
                    .iter()
                    .find_map(|&argument| self.expression(argument, constructor))
            })
            .or_else(|| {
                class.init_order.iter().find_map(|step| match step {
                    ClassInit::Block(body) => self.expression(*body, initializer),
                    ClassInit::PropInit(_) => None,
                })
            })
            .or_else(|| {
                class.secondary_ctors.iter().find_map(|secondary| {
                    let arguments = match &secondary.delegation {
                        CtorDelegation::None => &[][..],
                        CtorDelegation::This(call) | CtorDelegation::Super(call) => {
                            call.args.as_slice()
                        }
                    };
                    self.parameters(&secondary.params)
                        .or_else(|| {
                            arguments
                                .iter()
                                .find_map(|&argument| self.expression(argument, constructor))
                        })
                        .or_else(|| {
                            secondary
                                .body
                                .and_then(|body| self.expression(body, constructor))
                        })
                })
            })
            .or_else(|| {
                class
                    .methods
                    .iter()
                    .find_map(|method| self.function(method, "member function"))
            })
            .or_else(|| {
                class.body_props.iter().find_map(|property| {
                    self.property(property, "member property with backing field")
                })
            })
    }

    fn declaration(&self, declaration: DeclId) -> Option<Container> {
        match self.file.decl(declaration) {
            Decl::Fun(function) => self.function(function, "top level function"),
            Decl::Property(property) => {
                self.property(property, "top level property with backing field")
            }
            Decl::Class(class) => self.class(class),
        }
    }
}

impl Checker<'_> {
    /// Whether `annotation` is an application of `kotlin.jvm.JvmSerializableLambda`.
    pub(super) fn is_serializable_lambda_annotation(&self, annotation: &AnnotationRef) -> bool {
        self.applied_annotations
            .get(&(annotation.span.lo, annotation.span.hi))
            .is_some_and(|applied| {
                applied.internal == crate::types::type_name("kotlin/jvm/JvmSerializableLambda")
            })
    }

    /// kotlinc's WRONG_ANNOTATION_TARGET for `@JvmSerializableLambda` written on `annotated`, of
    /// host kind `host`. A lambda or anonymous function is the one target it has. An expression
    /// inside a lambda is judged by that lambda (it is no declaration kotlinc objects to), and
    /// any other is reported against the declaration that contains it. Returns whether the
    /// application is valid.
    pub(super) fn check_serializable_lambda_target(
        &mut self,
        annotation: &AnnotationRef,
        annotated: AnnotatedNode,
        host: AnnotationHostKind,
    ) -> bool {
        let description = match host {
            AnnotationHostKind::AnonymousFunction => return true,
            AnnotationHostKind::ObjectLiteral | AnnotationHostKind::LocalVariable => {
                host.description()
            }
            _ => {
                let search = ContainerSearch {
                    file: self.file,
                    target: annotated,
                };
                let found = self
                    .file
                    .decl_arena
                    .iter()
                    .enumerate()
                    .find_map(|(index, _)| search.declaration(DeclId(index as u32)));
                match found {
                    Some(Container::AnonymousFunction) => return true,
                    Some(Container::Declaration(description)) => description,
                    None => host.description(),
                }
            }
        };
        if self.suppresses_diagnostic("WRONG_ANNOTATION_TARGET") {
            return true;
        }
        self.diags.error_named(
            Span::new(annotation.at, annotation.span.hi),
            crate::diag::names::WRONG_ANNOTATION_TARGET,
            format!(
                "This annotation is not applicable to target '{description}'. Applicable targets: \
                 {APPLICABLE_TARGETS}"
            ),
        );
        false
    }
}
