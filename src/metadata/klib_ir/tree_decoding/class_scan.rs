//! The classes one serialized top-level declaration declares, at any depth, without its tree.
//!
//! A class can be declared by any body, so a question about every class of a component has to read
//! every body. This walk follows the fields [`super::TreeDecoder`] follows to reach a statement,
//! an expression or a member, and builds nothing but the supertypes of the classes it meets. It
//! does not read annotations: their arguments are constants and references, which declare nothing.
//! The tests hold it to the full decode of every declaration of the platform stdlib.

use super::{current_operation, FileTables, KlibIrDecodeError, Msg, TreeDecoder, DECLARATIONS};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::symbols::KlibIrSymbol;

/// A class a declaration declares, with the public classes it directly names as supertypes.
#[derive(Debug, Eq, PartialEq)]
pub(in crate::metadata::klib_ir) struct DeclaredClass {
    pub(in crate::metadata::klib_ir) symbol: KlibIrSymbol,
    pub(in crate::metadata::klib_ir) public_supertypes: Vec<KlibPublicIdSignature>,
}

/// Every class the top-level declaration `bytes` of one file declares, itself included.
pub(in crate::metadata::klib_ir) fn declared_classes(
    file: &mut FileTables<'_>,
    bytes: &[u8],
) -> Result<Vec<DeclaredClass>, KlibIrDecodeError> {
    let msg = Msg::parse(bytes, 0, DECLARATIONS)?;
    let mut scan = ClassScan {
        decoder: TreeDecoder::new(file),
        classes: Vec::new(),
    };
    scan.declaration(&msg)?;
    Ok(scan.classes)
}

struct ClassScan<'t, 'a> {
    /// Reads the tables; its arena holds only the supertypes read so far.
    decoder: TreeDecoder<'t, 'a>,
    classes: Vec<DeclaredClass>,
}

impl ClassScan<'_, '_> {
    /// Run `scan` one nesting level deeper, under the limit [`TreeDecoder::nested`] sets. A body
    /// table entry can name itself through a class, a function or an expression.
    fn nested(
        &mut self,
        at: &Msg<'_>,
        scan: impl FnOnce(&mut Self) -> Result<(), KlibIrDecodeError>,
    ) -> Result<(), KlibIrDecodeError> {
        if self.decoder.depth >= super::MAX_DEPTH {
            return Err(at.error(format!("nesting exceeds {} levels", super::MAX_DEPTH)));
        }
        self.decoder.depth += 1;
        let result = crate::wide_stack::on_wide_stack(|| scan(self));
        self.decoder.depth -= 1;
        result
    }

    /// Any `IrDeclaration`: at file or class level, or as a statement.
    fn declaration(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let (kind, declaration) = msg
            .oneof(1..=12, "IrDeclaration")?
            .ok_or_else(|| msg.error("declaration is empty"))?;
        match kind {
            1 => self.body_entry(
                declaration.required_varint(2, "anonymous initializer body")?,
                "anonymous initializer body",
            ),
            2 => self.class(&declaration),
            3 | 6 => self.function(&declaration),
            4 => {
                self.expression_entry(&declaration, 3, "enum entry initializer")?;
                match declaration.message(4, "enum entry class")? {
                    Some(class) => self.class(&class),
                    None => Ok(()),
                }
            }
            5 => self.field(&declaration),
            7 => {
                if let Some(field) = declaration.message(3, "backing field")? {
                    self.field(&field)?;
                }
                self.optional_function(&declaration, 4, "getter")?;
                self.optional_function(&declaration, 5, "setter")
            }
            9 => self.variable(&declaration),
            11 => {
                if let Some(delegate) = declaration.message(3, "delegate")? {
                    self.variable(&delegate)?;
                }
                self.optional_function(&declaration, 4, "getter")?;
                self.optional_function(&declaration, 5, "setter")
            }
            12 => Ok(()),
            other => Err(declaration.error(format!("unknown declaration kind {other}"))),
        }
    }

    fn class(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        self.nested(msg, |scan| scan.nested_class(msg))
    }

    fn nested_class(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let base = msg.required(1, "declaration base")?;
        let symbol = self
            .decoder
            .required_symbol(&base, 1, "declaration symbol")?;
        let mut public_supertypes = Vec::new();
        for raw in msg.packed(6, "supertype")? {
            let supertype = self.decoder.ty(raw)?;
            public_supertypes.extend(self.decoder.arena.public_class(supertype).cloned());
        }
        self.classes.push(DeclaredClass {
            symbol,
            public_supertypes,
        });
        if let Some(receiver) = msg.message(3, "this receiver")? {
            self.parameter(&receiver)?;
        }
        for member in msg.messages(5, "class member")? {
            self.declaration(&member)?;
        }
        Ok(())
    }

    fn function(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        self.nested(msg, |scan| scan.nested_function(msg))
    }

    fn nested_function(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let function = msg.required(1, "function base")?;
        for (number, context) in [(4, "dispatch receiver"), (5, "extension receiver")] {
            if let Some(parameter) = function.message(number, context)? {
                self.parameter(&parameter)?;
            }
        }
        for (number, context) in [(9, "context parameter"), (6, "regular parameter")] {
            for parameter in function.messages(number, context)? {
                self.parameter(&parameter)?;
            }
        }
        match function.varint(7, "function body")? {
            Some(raw) => self.body_entry(raw, "function body"),
            None => Ok(()),
        }
    }

    fn optional_function(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<(), KlibIrDecodeError> {
        match msg.message(number, context)? {
            Some(function) => self.function(&function),
            None => Ok(()),
        }
    }

    fn parameter(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        self.expression_entry(msg, 4, "default value")
    }

    fn field(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        self.expression_entry(msg, 3, "field initializer")
    }

    fn variable(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        self.optional_expression(msg, 3, "variable initializer")
    }

    /// The statement body table entry `raw`.
    fn body_entry(&mut self, raw: u64, context: &str) -> Result<(), KlibIrDecodeError> {
        let msg = self.decoder.body_entry(raw, context)?;
        let (kind, body) = msg
            .oneof(2..=7, "body statement")?
            .ok_or_else(|| msg.error(format!("{context} is not a statement")))?;
        match kind {
            4 => self.statements(&body, 1),
            7 => Ok(()),
            _ => Err(body.error(format!("{context} is statement kind {kind}, not a body"))),
        }
    }

    /// The expression whose body table entry field `number` of `msg` names, if it names one.
    fn expression_entry(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<(), KlibIrDecodeError> {
        match msg.varint(number, context)? {
            Some(raw) => {
                let expression = self.decoder.body_entry(raw, context)?;
                self.expression(&expression)
            }
            None => Ok(()),
        }
    }

    fn statements(&mut self, msg: &Msg<'_>, number: u64) -> Result<(), KlibIrDecodeError> {
        for statement in msg.messages(number, "statement")? {
            let (kind, value) = statement
                .oneof(2..=7, "IrStatement")?
                .ok_or_else(|| statement.error("statement is empty"))?;
            match kind {
                2 => self.statement_declaration(&value)?,
                3 => self.expression(&value)?,
                other => {
                    return Err(value.error(format!("statement kind {other} outside its owner")))
                }
            }
        }
        Ok(())
    }

    /// A declaration standing as a statement, which only the kinds
    /// [`TreeDecoder::statement`] accepts can.
    fn statement_declaration(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let (kind, declaration) = msg
            .oneof(1..=12, "IrDeclaration")?
            .ok_or_else(|| msg.error("declaration is empty"))?;
        match kind {
            2 | 6 | 9 | 11 | 12 => self.declaration(msg),
            other => {
                Err(declaration.error(format!("declaration kind {other} cannot be a statement")))
            }
        }
    }

    fn expression(&mut self, msg: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        let current = msg.oneof(5..=44, "IrExpression operation")?;
        let (number, operation) = match current {
            Some(current) => current,
            None => {
                let legacy = msg.required(1, "pre-2.4 operation")?;
                let (number, operation) = legacy
                    .oneof(1..=39, "pre-2.4 operation")?
                    .ok_or_else(|| legacy.error("pre-2.4 operation has no alternative"))?;
                let number = current_operation(number)
                    .ok_or_else(|| legacy.error(format!("unknown operation {number}")))?;
                (number, operation)
            }
        };
        self.nested(msg, |scan| scan.operation(number, &operation))
    }

    fn optional_expression(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<(), KlibIrDecodeError> {
        match msg.message(number, context)? {
            Some(expression) => self.expression(&expression),
            None => Ok(()),
        }
    }

    fn required_expression(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<(), KlibIrDecodeError> {
        let expression = msg.required(number, context)?;
        self.expression(&expression)
    }

    fn expressions(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<(), KlibIrDecodeError> {
        for expression in msg.messages(number, context)? {
            self.expression(&expression)?;
        }
        Ok(())
    }

    /// The arguments of a member access in either layout, numbered as
    /// [`TreeDecoder::access`] numbers them.
    fn access(
        &mut self,
        msg: &Msg<'_>,
        legacy: u64,
        arguments: u64,
    ) -> Result<(), KlibIrDecodeError> {
        self.expressions(msg, arguments, "argument")?;
        let Some(access) = msg.message(legacy, "pre-2.4 member access")? else {
            return Ok(());
        };
        self.optional_expression(&access, 1, "dispatch receiver")?;
        self.optional_expression(&access, 2, "extension receiver")?;
        for (number, context) in [(6, "pre-2.4 argument"), (3, "regular argument")] {
            for argument in access.messages(number, context)? {
                self.optional_expression(&argument, 1, "nullable argument")?;
            }
        }
        Ok(())
    }

    /// The nested statements, expressions and functions of the operation `number`, the numbering
    /// of [`TreeDecoder::operation`].
    fn operation(&mut self, number: u64, op: &Msg<'_>) -> Result<(), KlibIrDecodeError> {
        match number {
            5 | 6 | 17 | 19 | 20 | 22 | 23 | 28 | 35 | 37 | 44 => Ok(()),
            7 => self.required_expression(op, 2, "written value"),
            8 => self.access(op, 2, 5),
            9 => self.access(op, 3, 5),
            10 | 21 => self.statements(op, 1),
            11 => self.statements(&op.required(2, "returnable block base")?, 1),
            12 => self.required_expression(op, 2, "returned value"),
            13 => {
                for statement in op.messages(1, "when branch")? {
                    let branch = statement.required(5, "when branch")?;
                    self.required_expression(&branch, 1, "branch condition")?;
                    self.required_expression(&branch, 2, "branch result")?;
                }
                Ok(())
            }
            14 => self.required_expression(op, 3, "type operator argument"),
            15 | 16 => {
                let access = op.required(1, "field access")?;
                self.optional_expression(&access, 3, "field receiver")?;
                if number == 16 {
                    self.required_expression(op, 2, "field value")?;
                }
                Ok(())
            }
            18 => self.required_expression(op, 1, "class of"),
            24 | 25 => {
                let found = op.required(1, "loop")?;
                self.required_expression(&found, 2, "loop condition")?;
                self.optional_expression(&found, 4, "loop body")
            }
            26 | 27 => self.access(op, 2, 3),
            29 => self.expressions(op, 1, "concatenated value"),
            30 => self.required_expression(op, 1, "thrown value"),
            31 => {
                self.required_expression(op, 1, "try result")?;
                for statement in op.messages(2, "catch")? {
                    let catch = statement.required(6, "catch")?;
                    self.variable(&catch.required(1, "catch parameter")?)?;
                    self.required_expression(&catch, 2, "catch result")?;
                }
                self.optional_expression(op, 3, "finally")
            }
            32 => {
                for element in op.messages(2, "vararg element")? {
                    let (kind, value) = element
                        .oneof(1..=2, "vararg element")?
                        .ok_or_else(|| element.error("vararg element is empty"))?;
                    if kind == 1 {
                        self.expression(&value)?;
                    } else {
                        self.required_expression(&value, 1, "spread")?;
                    }
                }
                Ok(())
            }
            33 => self.required_expression(op, 2, "dynamic receiver"),
            34 => {
                self.required_expression(op, 2, "dynamic receiver")?;
                self.expressions(op, 3, "dynamic argument")
            }
            36 => self.function(&op.required(1, "function expression")?),
            38 => {
                self.optional_expression(op, 2, "error receiver")?;
                self.expressions(op, 3, "error argument")
            }
            39 => self.access(op, 3, 5),
            40 => self.access(op, 5, 7),
            41 => {
                self.expressions(op, 1, "bound value")?;
                self.function(&op.required(4, "invoke function")?)
            }
            42 => {
                self.expressions(op, 1, "bound value")?;
                self.function(&op.required(3, "getter function")?)?;
                self.optional_function(op, 4, "setter function")
            }
            43 => self.statements(&op.required(3, "inlined block base")?, 1),
            other => Err(op.error(format!("unknown operation {other}"))),
        }
    }
}
