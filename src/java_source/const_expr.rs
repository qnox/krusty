//! Java constant expressions (JLS §15.29) of a field initializer.
//!
//! The parser keeps the whole initializer as a small index-based tree; the names it mentions stay
//! unresolved, so the caller binds them to Java or Kotlin constant fields and evaluation proceeds
//! once every one has a value. Evaluation follows the JLS typing rules: binary numeric promotion,
//! shift counts masked to the left operand's width, integral division by zero as a non-constant,
//! narrowing and widening casts to a primitive type or `String`, and string concatenation with
//! `Double.toString`/`Float.toString` spelling.

use super::{constants::number_literal, decode_java_char, decode_java_string, JavaConstant, Tok};
use crate::diag::Span;
use crate::kt_string::{KtString, KtStringBuf};

/// A parsed constant expression: nodes in a parallel arena addressed by `u32` ids.
#[derive(Clone, Debug)]
pub(crate) struct JavaConstExpr {
    nodes: Vec<Node>,
    root: u32,
}

#[derive(Clone, Debug)]
enum Node {
    Literal(JavaConstant),
    Name {
        qualifier: Option<String>,
        name: String,
    },
    Unary(UnaryOp, u32),
    Binary(BinaryOp, u32, u32),
    Cast(CastTarget, u32),
    Conditional(u32, u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnaryOp {
    Plus,
    Minus,
    BitNot,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinaryOp {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Shl,
    Shr,
    UShr,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Xor,
    Or,
    AndAnd,
    OrOr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CastTarget {
    Boolean,
    Byte,
    Short,
    Char,
    Int,
    Long,
    Float,
    Double,
    String,
}

/// A simple or qualified name inside a constant expression, as spelled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct JavaConstName<'a> {
    pub(crate) id: u32,
    pub(crate) qualifier: Option<&'a str>,
    pub(crate) name: &'a str,
}

impl JavaConstExpr {
    /// The names the expression reads, in source order of their first node.
    pub(crate) fn names(&self) -> impl Iterator<Item = JavaConstName<'_>> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| match node {
                Node::Name { qualifier, name } => Some(JavaConstName {
                    id: id as u32,
                    qualifier: qualifier.as_deref(),
                    name,
                }),
                _ => None,
            })
    }

    /// Evaluate the expression; `names` supplies the constant a name denotes, or `None` when it
    /// denotes no constant variable. `None` is returned when any operand is no constant, and for
    /// operations javac rejects in a constant expression, such as integral division by zero.
    pub(crate) fn evaluate(
        &self,
        names: &mut dyn FnMut(JavaConstName<'_>) -> Option<JavaConstant>,
    ) -> Option<JavaConstant> {
        self.eval(self.root, names)
    }

    fn eval(
        &self,
        id: u32,
        names: &mut dyn FnMut(JavaConstName<'_>) -> Option<JavaConstant>,
    ) -> Option<JavaConstant> {
        match &self.nodes[id as usize] {
            Node::Literal(value) => Some(value.clone()),
            Node::Name { qualifier, name } => names(JavaConstName {
                id,
                qualifier: qualifier.as_deref(),
                name,
            }),
            &Node::Unary(op, operand) => unary(op, self.eval(operand, names)?),
            &Node::Binary(op, left, right) => {
                let left = self.eval(left, names)?;
                let right = self.eval(right, names)?;
                binary(op, left, right)
            }
            &Node::Cast(target, operand) => cast(target, self.eval(operand, names)?),
            &Node::Conditional(condition, then, otherwise) => {
                let JavaConstant::Boolean(condition) = self.eval(condition, names)? else {
                    return None;
                };
                let then = self.eval(then, names)?;
                let otherwise = self.eval(otherwise, names)?;
                conditional(condition, then, otherwise)
            }
        }
    }
}

// --- Evaluation --------------------------------------------------------------------------------

/// A numeric operand after unary promotion: `byte`, `short` and `char` are `int`.
#[derive(Clone, Copy)]
enum Number {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
}

fn number(value: &JavaConstant) -> Option<Number> {
    Some(match *value {
        JavaConstant::Int(value) => Number::Int(value),
        JavaConstant::Char(value) => Number::Int(i32::from(value)),
        JavaConstant::Long(value) => Number::Long(value),
        JavaConstant::Float(value) => Number::Float(value),
        JavaConstant::Double(value) => Number::Double(value),
        JavaConstant::Boolean(_) | JavaConstant::String(_) => return None,
    })
}

fn constant(value: Number) -> JavaConstant {
    match value {
        Number::Int(value) => JavaConstant::Int(value),
        Number::Long(value) => JavaConstant::Long(value),
        Number::Float(value) => JavaConstant::Float(value),
        Number::Double(value) => JavaConstant::Double(value),
    }
}

/// Binary numeric promotion (JLS §5.6.2).
fn promote(left: Number, right: Number) -> (Number, Number) {
    use Number::*;
    let rank = |value: Number| match value {
        Int(_) => 0,
        Long(_) => 1,
        Float(_) => 2,
        Double(_) => 3,
    };
    let widest = rank(left).max(rank(right));
    let widen = |value: Number| match (widest, value) {
        (1, Int(value)) => Long(i64::from(value)),
        (2, Int(value)) => Float(value as f32),
        (2, Long(value)) => Float(value as f32),
        (3, Int(value)) => Double(f64::from(value)),
        (3, Long(value)) => Double(value as f64),
        (3, Float(value)) => Double(f64::from(value)),
        (_, value) => value,
    };
    (widen(left), widen(right))
}

fn unary(op: UnaryOp, operand: JavaConstant) -> Option<JavaConstant> {
    if op == UnaryOp::Not {
        let JavaConstant::Boolean(value) = operand else {
            return None;
        };
        return Some(JavaConstant::Boolean(!value));
    }
    let value = number(&operand)?;
    Some(constant(match (op, value) {
        (UnaryOp::Plus, value) => value,
        (UnaryOp::Minus, Number::Int(value)) => Number::Int(value.wrapping_neg()),
        (UnaryOp::Minus, Number::Long(value)) => Number::Long(value.wrapping_neg()),
        (UnaryOp::Minus, Number::Float(value)) => Number::Float(-value),
        (UnaryOp::Minus, Number::Double(value)) => Number::Double(-value),
        (UnaryOp::BitNot, Number::Int(value)) => Number::Int(!value),
        (UnaryOp::BitNot, Number::Long(value)) => Number::Long(!value),
        _ => return None,
    }))
}

fn binary(op: BinaryOp, left: JavaConstant, right: JavaConstant) -> Option<JavaConstant> {
    use BinaryOp::*;
    if let (JavaConstant::Boolean(left), JavaConstant::Boolean(right)) = (&left, &right) {
        return Some(JavaConstant::Boolean(match op {
            And | AndAnd => *left && *right,
            Or | OrOr => *left || *right,
            Xor | Ne => left != right,
            Eq => left == right,
            _ => return None,
        }));
    }
    if matches!(left, JavaConstant::String(_)) || matches!(right, JavaConstant::String(_)) {
        return match (op, &left, &right) {
            (Add, ..) => Some(JavaConstant::String(concatenate(&left, &right)?)),
            (Eq, JavaConstant::String(left), JavaConstant::String(right)) => {
                Some(JavaConstant::Boolean(left == right))
            }
            (Ne, JavaConstant::String(left), JavaConstant::String(right)) => {
                Some(JavaConstant::Boolean(left != right))
            }
            _ => None,
        };
    }
    let (left, right) = (number(&left)?, number(&right)?);
    if matches!(op, Shl | Shr | UShr) {
        let count = match right {
            Number::Int(count) => i64::from(count),
            Number::Long(count) => count,
            _ => return None,
        };
        return Some(constant(match left {
            Number::Int(value) => {
                let count = (count & 31) as u32;
                Number::Int(match op {
                    Shl => value.wrapping_shl(count),
                    Shr => value.wrapping_shr(count),
                    _ => ((value as u32).wrapping_shr(count)) as i32,
                })
            }
            Number::Long(value) => {
                let count = (count & 63) as u32;
                Number::Long(match op {
                    Shl => value.wrapping_shl(count),
                    Shr => value.wrapping_shr(count),
                    _ => ((value as u64).wrapping_shr(count)) as i64,
                })
            }
            _ => return None,
        }));
    }
    let (left, right) = promote(left, right);
    macro_rules! compare {
        ($left:expr, $right:expr) => {
            JavaConstant::Boolean(match op {
                Lt => $left < $right,
                Gt => $left > $right,
                Le => $left <= $right,
                Ge => $left >= $right,
                Eq => $left == $right,
                Ne => $left != $right,
                _ => unreachable!("comparison operator"),
            })
        };
    }
    if matches!(op, Lt | Gt | Le | Ge | Eq | Ne) {
        return Some(match (left, right) {
            (Number::Int(left), Number::Int(right)) => compare!(left, right),
            (Number::Long(left), Number::Long(right)) => compare!(left, right),
            (Number::Float(left), Number::Float(right)) => compare!(left, right),
            (Number::Double(left), Number::Double(right)) => compare!(left, right),
            _ => return None,
        });
    }
    Some(constant(match (left, right) {
        (Number::Int(left), Number::Int(right)) => Number::Int(match op {
            Add => left.wrapping_add(right),
            Sub => left.wrapping_sub(right),
            Mul => left.wrapping_mul(right),
            Div if right != 0 => left.wrapping_div(right),
            Rem if right != 0 => left.wrapping_rem(right),
            And => left & right,
            Or => left | right,
            Xor => left ^ right,
            _ => return None,
        }),
        (Number::Long(left), Number::Long(right)) => Number::Long(match op {
            Add => left.wrapping_add(right),
            Sub => left.wrapping_sub(right),
            Mul => left.wrapping_mul(right),
            Div if right != 0 => left.wrapping_div(right),
            Rem if right != 0 => left.wrapping_rem(right),
            And => left & right,
            Or => left | right,
            Xor => left ^ right,
            _ => return None,
        }),
        (Number::Float(left), Number::Float(right)) => Number::Float(match op {
            Add => left + right,
            Sub => left - right,
            Mul => left * right,
            Div => left / right,
            Rem => left % right,
            _ => return None,
        }),
        (Number::Double(left), Number::Double(right)) => Number::Double(match op {
            Add => left + right,
            Sub => left - right,
            Mul => left * right,
            Div => left / right,
            Rem => left % right,
            _ => return None,
        }),
        _ => return None,
    }))
}

/// `left + right` where one side is a `String` (JLS §15.18.1).
fn concatenate(left: &JavaConstant, right: &JavaConstant) -> Option<KtString> {
    let mut out = KtStringBuf::new();
    for part in [left, right] {
        match part {
            JavaConstant::String(value) => out.push_kt(value),
            JavaConstant::Boolean(value) => out.push_str(if *value { "true" } else { "false" }),
            JavaConstant::Int(value) => out.push_str(&value.to_string()),
            JavaConstant::Long(value) => out.push_str(&value.to_string()),
            JavaConstant::Char(value) => out.push_unit(*value),
            JavaConstant::Float(value) => out.push_str(&java_float_string(*value)),
            JavaConstant::Double(value) => out.push_str(&java_double_string(*value)),
        }
    }
    Some(out.finish())
}

fn java_double_string(value: f64) -> String {
    java_decimal_string(value.is_nan(), value.is_infinite(), value, || {
        format!("{value:e}")
    })
}

fn java_float_string(value: f32) -> String {
    java_decimal_string(
        value.is_nan(),
        value.is_infinite(),
        f64::from(value),
        || format!("{value:e}"),
    )
}

/// The spelling of `Double.toString`/`Float.toString`: the shortest digits that round-trip, in
/// plain notation for a magnitude in `[1e-3, 1e7)` and computerized scientific notation otherwise.
fn java_decimal_string(
    nan: bool,
    infinite: bool,
    value: f64,
    scientific: impl FnOnce() -> String,
) -> String {
    if nan {
        return "NaN".into();
    }
    if infinite {
        return if value < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .into();
    }
    let rendered = scientific();
    let (sign, rendered) = match rendered.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", rendered.as_str()),
    };
    let (mantissa, exponent) = rendered.split_once('e').expect("`{:e}` writes an exponent");
    let exponent: i32 = exponent.parse().expect("`{:e}` writes a decimal exponent");
    let digits = mantissa.replace('.', "");
    let magnitude = value.abs();
    let mut out = String::from(sign);
    if (1e-3..1e7).contains(&magnitude) {
        if exponent >= 0 {
            let integral = exponent as usize + 1;
            let mut padded = digits.clone();
            while padded.len() < integral {
                padded.push('0');
            }
            out.push_str(&padded[..integral]);
            out.push('.');
            let fraction = &padded[integral..];
            out.push_str(if fraction.is_empty() { "0" } else { fraction });
        } else {
            out.push_str("0.");
            for _ in 0..(-exponent - 1) {
                out.push('0');
            }
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(if digits.len() > 1 { &digits[1..] } else { "0" });
        out.push('E');
        out.push_str(&exponent.to_string());
    }
    out
}

fn cast(target: CastTarget, operand: JavaConstant) -> Option<JavaConstant> {
    match (target, &operand) {
        (CastTarget::String, JavaConstant::String(_)) => return Some(operand),
        (CastTarget::Boolean, JavaConstant::Boolean(_)) => return Some(operand),
        (CastTarget::String | CastTarget::Boolean, _) => return None,
        _ => {}
    }
    let value = number(&operand)?;
    // A floating-point operand reaches `byte`, `short` and `char` through `int` (JLS §5.1.3).
    let integral = |value: Number| match value {
        Number::Int(value) => i64::from(value),
        Number::Long(value) => value,
        Number::Float(value) => i64::from(value as i32),
        Number::Double(value) => i64::from(value as i32),
    };
    Some(match target {
        CastTarget::Byte => JavaConstant::Int(i32::from(integral(value) as i8)),
        CastTarget::Short => JavaConstant::Int(i32::from(integral(value) as i16)),
        CastTarget::Char => JavaConstant::Char(integral(value) as u16),
        CastTarget::Int => JavaConstant::Int(match value {
            Number::Int(value) => value,
            Number::Long(value) => value as i32,
            Number::Float(value) => value as i32,
            Number::Double(value) => value as i32,
        }),
        CastTarget::Long => JavaConstant::Long(match value {
            Number::Int(value) => i64::from(value),
            Number::Long(value) => value,
            Number::Float(value) => value as i64,
            Number::Double(value) => value as i64,
        }),
        CastTarget::Float => JavaConstant::Float(match value {
            Number::Int(value) => value as f32,
            Number::Long(value) => value as f32,
            Number::Float(value) => value,
            Number::Double(value) => value as f32,
        }),
        CastTarget::Double => JavaConstant::Double(match value {
            Number::Int(value) => f64::from(value),
            Number::Long(value) => value as f64,
            Number::Float(value) => f64::from(value),
            Number::Double(value) => value,
        }),
        CastTarget::Boolean | CastTarget::String => return None,
    })
}

/// `condition ? then : otherwise` and its operand typing (JLS §15.25).
fn conditional(
    condition: bool,
    then: JavaConstant,
    otherwise: JavaConstant,
) -> Option<JavaConstant> {
    let chosen = if condition { &then } else { &otherwise };
    match (&then, &otherwise) {
        (JavaConstant::Boolean(_), JavaConstant::Boolean(_))
        | (JavaConstant::String(_), JavaConstant::String(_))
        | (JavaConstant::Char(_), JavaConstant::Char(_)) => Some(chosen.clone()),
        (JavaConstant::Char(_), JavaConstant::Int(other))
        | (JavaConstant::Int(other), JavaConstant::Char(_))
            if u16::try_from(*other).is_ok() =>
        {
            let value = number(chosen)?;
            let Number::Int(value) = value else {
                return None;
            };
            Some(JavaConstant::Char(value as u16))
        }
        _ => {
            let (then, otherwise) = promote(number(&then)?, number(&otherwise)?);
            Some(constant(if condition { then } else { otherwise }))
        }
    }
}

// --- Parsing -----------------------------------------------------------------------------------

/// Parse a complete initializer, `None` when it is no constant expression's shape: a method call,
/// an allocation, an array access, an unsupported literal, or trailing tokens.
pub(super) fn parse(tokens: &[Tok], spans: &[Span]) -> Option<JavaConstExpr> {
    let mut parser = Parser {
        tokens,
        spans,
        at: 0,
        nodes: Vec::new(),
    };
    let root = parser.conditional()?;
    (parser.at == tokens.len()).then_some(JavaConstExpr {
        nodes: parser.nodes,
        root,
    })
}

const KEYWORDS: &[&str] = &[
    "null",
    "new",
    "this",
    "super",
    "class",
    "instanceof",
    "switch",
    "void",
    "int",
    "long",
    "short",
    "byte",
    "char",
    "float",
    "double",
    "boolean",
];

struct Parser<'a> {
    tokens: &'a [Tok],
    spans: &'a [Span],
    at: usize,
    nodes: Vec<Node>,
}

impl Parser<'_> {
    fn push(&mut self, node: Node) -> u32 {
        self.nodes.push(node);
        (self.nodes.len() - 1) as u32
    }

    fn punct(&self, at: usize) -> Option<char> {
        match self.tokens.get(at) {
            Some(Tok::Punct(c)) => Some(*c),
            _ => None,
        }
    }

    /// Whether the punctuation tokens at `at` and `at + 1` are written without a gap, so they
    /// form one multi-character operator.
    fn adjacent(&self, at: usize) -> bool {
        match (self.spans.get(at), self.spans.get(at + 1)) {
            (Some(first), Some(second)) => first.hi == second.lo,
            _ => false,
        }
    }

    /// The binary operator at the cursor and the number of tokens it spans.
    fn operator(&self) -> Option<(BinaryOp, usize)> {
        use BinaryOp::*;
        let first = self.punct(self.at)?;
        let second = self.punct(self.at + 1).filter(|_| self.adjacent(self.at));
        let third = self
            .punct(self.at + 2)
            .filter(|_| second.is_some() && self.adjacent(self.at + 1));
        Some(match (first, second, third) {
            ('>', Some('>'), Some('>')) => (UShr, 3),
            ('>', Some('>'), _) => (Shr, 2),
            ('<', Some('<'), _) => (Shl, 2),
            ('<', Some('='), _) => (Le, 2),
            ('>', Some('='), _) => (Ge, 2),
            ('=', Some('='), _) => (Eq, 2),
            ('!', Some('='), _) => (Ne, 2),
            ('&', Some('&'), _) => (AndAnd, 2),
            ('|', Some('|'), _) => (OrOr, 2),
            ('<', ..) => (Lt, 1),
            ('>', ..) => (Gt, 1),
            ('&', ..) => (And, 1),
            ('|', ..) => (Or, 1),
            ('^', ..) => (Xor, 1),
            ('+', ..) => (Add, 1),
            ('-', ..) => (Sub, 1),
            ('*', ..) => (Mul, 1),
            ('/', ..) => (Div, 1),
            ('%', ..) => (Rem, 1),
            _ => return None,
        })
    }

    fn precedence(op: BinaryOp) -> u8 {
        use BinaryOp::*;
        match op {
            OrOr => 1,
            AndAnd => 2,
            Or => 3,
            Xor => 4,
            And => 5,
            Eq | Ne => 6,
            Lt | Gt | Le | Ge => 7,
            Shl | Shr | UShr => 8,
            Add | Sub => 9,
            Mul | Div | Rem => 10,
        }
    }

    fn conditional(&mut self) -> Option<u32> {
        let condition = self.binary(1)?;
        if self.punct(self.at) != Some('?') {
            return Some(condition);
        }
        self.at += 1;
        let then = self.conditional()?;
        if self.punct(self.at) != Some(':') {
            return None;
        }
        self.at += 1;
        let otherwise = self.conditional()?;
        Some(self.push(Node::Conditional(condition, then, otherwise)))
    }

    fn binary(&mut self, minimum: u8) -> Option<u32> {
        let mut left = self.unary()?;
        while let Some((op, width)) = self.operator() {
            let precedence = Self::precedence(op);
            if precedence < minimum {
                break;
            }
            self.at += width;
            let right = self.binary(precedence + 1)?;
            left = self.push(Node::Binary(op, left, right));
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<u32> {
        let op = match self.punct(self.at) {
            Some('+') => UnaryOp::Plus,
            Some('-') => UnaryOp::Minus,
            Some('~') => UnaryOp::BitNot,
            Some('!') => UnaryOp::Not,
            Some('(') => return self.parenthesized_or_cast(),
            _ => return self.primary(),
        };
        self.at += 1;
        // A decimal literal states a magnitude that only `-` may take to the type's minimum.
        if op == UnaryOp::Minus {
            if let Some(Tok::Number(literal)) = self.tokens.get(self.at) {
                if !self.number_continues(self.at + 1) {
                    let value = number_literal(literal, true)?;
                    self.at += 1;
                    return Some(self.push(Node::Literal(value)));
                }
            }
        }
        let operand = self.unary()?;
        Some(self.push(Node::Unary(op, operand)))
    }

    /// Whether a postfix selector follows the literal ending at `at`; no constant has one.
    fn number_continues(&self, at: usize) -> bool {
        self.punct(at) == Some('.')
    }

    fn parenthesized_or_cast(&mut self) -> Option<u32> {
        if let Some((target, end)) = self.cast_prefix() {
            self.at = end;
            let operand = if matches!(target, CastTarget::String) {
                self.unary_not_plus_minus()?
            } else {
                self.unary()?
            };
            return Some(self.push(Node::Cast(target, operand)));
        }
        self.at += 1;
        let inner = self.conditional()?;
        if self.punct(self.at) != Some(')') {
            return None;
        }
        self.at += 1;
        Some(inner)
    }

    fn unary_not_plus_minus(&mut self) -> Option<u32> {
        if matches!(self.punct(self.at), Some('+' | '-')) {
            return None;
        }
        self.unary()
    }

    /// The cast target at `(` and the index after its `)`.
    fn cast_prefix(&self) -> Option<(CastTarget, usize)> {
        let mut at = self.at + 1;
        let first = match self.tokens.get(at)? {
            Tok::Ident(word) => word.as_str(),
            _ => return None,
        };
        let target = match first {
            "boolean" => CastTarget::Boolean,
            "byte" => CastTarget::Byte,
            "short" => CastTarget::Short,
            "char" => CastTarget::Char,
            "int" => CastTarget::Int,
            "long" => CastTarget::Long,
            "float" => CastTarget::Float,
            "double" => CastTarget::Double,
            "String" => CastTarget::String,
            "java" => {
                let qualified = ["java", ".", "lang", ".", "String"];
                for (offset, expected) in qualified.iter().enumerate() {
                    let matches = match self.tokens.get(at + offset)? {
                        Tok::Ident(word) => word == expected,
                        Tok::Punct('.') => *expected == ".",
                        _ => false,
                    };
                    if !matches {
                        return None;
                    }
                }
                at += qualified.len() - 1;
                CastTarget::String
            }
            _ => return None,
        };
        at += 1;
        (self.punct(at) == Some(')')).then_some((target, at + 1))
    }

    fn primary(&mut self) -> Option<u32> {
        let node = match self.tokens.get(self.at)? {
            Tok::StringLiteral(raw) => {
                Node::Literal(JavaConstant::String(decode_java_string(raw)?.into()))
            }
            Tok::CharLiteral(raw) => Node::Literal(JavaConstant::Char(decode_java_char(raw)?)),
            Tok::Number(literal) => Node::Literal(number_literal(literal, false)?),
            Tok::Ident(word) if word == "true" => Node::Literal(JavaConstant::Boolean(true)),
            Tok::Ident(word) if word == "false" => Node::Literal(JavaConstant::Boolean(false)),
            Tok::Ident(_) => return self.name(),
            Tok::Punct(_) => return None,
        };
        self.at += 1;
        Some(self.push(node))
    }

    fn name(&mut self) -> Option<u32> {
        let mut segments = Vec::new();
        loop {
            let Some(Tok::Ident(segment)) = self.tokens.get(self.at) else {
                return None;
            };
            if KEYWORDS.contains(&segment.as_str()) {
                return None;
            }
            segments.push(segment.clone());
            self.at += 1;
            if self.punct(self.at) == Some('.')
                && matches!(self.tokens.get(self.at + 1), Some(Tok::Ident(_)))
            {
                self.at += 1;
                continue;
            }
            break;
        }
        // A call, an index and a `.class` selector are no constant names.
        if matches!(self.punct(self.at), Some('(' | '[' | '.')) {
            return None;
        }
        let name = segments.pop()?;
        let qualifier = (!segments.is_empty()).then(|| segments.join("."));
        Some(self.push(Node::Name { qualifier, name }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java_source::lex_java;

    fn eval(source: &str) -> Option<JavaConstant> {
        eval_with(source, |_| None)
    }

    fn eval_with(
        source: &str,
        mut names: impl FnMut(JavaConstName<'_>) -> Option<JavaConstant>,
    ) -> Option<JavaConstant> {
        let lexed = lex_java(source);
        parse(&lexed.tokens, &lexed.spans)?.evaluate(&mut names)
    }

    fn string(value: &str) -> JavaConstant {
        JavaConstant::String(value.into())
    }

    #[test]
    fn arithmetic_follows_binary_numeric_promotion() {
        assert_eq!(eval("1 + 2 * 3"), Some(JavaConstant::Int(7)));
        assert_eq!(eval("(1 + 2) * 3"), Some(JavaConstant::Int(9)));
        assert_eq!(eval("1 + 2L"), Some(JavaConstant::Long(3)));
        assert_eq!(eval("1 / 2.0"), Some(JavaConstant::Double(0.5)));
        assert_eq!(eval("'a' + 1"), Some(JavaConstant::Int(98)));
        assert_eq!(eval("7 % -3"), Some(JavaConstant::Int(1)));
        assert_eq!(eval("2147483647 + 1"), Some(JavaConstant::Int(i32::MIN)));
        assert_eq!(eval("-2147483648"), Some(JavaConstant::Int(i32::MIN)));
        assert_eq!(eval("2147483648"), None);
        assert_eq!(eval("1 / 0"), None);
        assert_eq!(eval("1 % 0L"), None);
        assert_eq!(eval("1.0 / 0"), Some(JavaConstant::Double(f64::INFINITY)));
    }

    #[test]
    fn shifts_mask_their_count_to_the_left_operand_width() {
        assert_eq!(eval("1 << 3"), Some(JavaConstant::Int(8)));
        assert_eq!(eval("1 << 33"), Some(JavaConstant::Int(2)));
        assert_eq!(eval("1L << 33"), Some(JavaConstant::Long(1 << 33)));
        assert_eq!(eval("-8 >> 1"), Some(JavaConstant::Int(-4)));
        assert_eq!(eval("-8 >>> 28"), Some(JavaConstant::Int(15)));
        assert_eq!(eval("-1L >>> 63"), Some(JavaConstant::Long(1)));
        assert_eq!(eval("1 << 2L"), Some(JavaConstant::Int(4)));
        assert_eq!(eval("1.5 << 1"), None);
    }

    #[test]
    fn logical_and_comparison_operators_yield_booleans() {
        assert_eq!(eval("1 < 2 && 2 <= 2"), Some(JavaConstant::Boolean(true)));
        assert_eq!(eval("1 > 2 || 3 >= 4"), Some(JavaConstant::Boolean(false)));
        assert_eq!(eval("!(1 == 1)"), Some(JavaConstant::Boolean(false)));
        assert_eq!(eval("1 != 2"), Some(JavaConstant::Boolean(true)));
        assert_eq!(eval("true ^ true"), Some(JavaConstant::Boolean(false)));
        assert_eq!(
            eval("true & false | true"),
            Some(JavaConstant::Boolean(true))
        );
        assert_eq!(eval("\"a\" == \"a\""), Some(JavaConstant::Boolean(true)));
        assert_eq!(eval("6 & 3 | 8 ^ 1"), Some(JavaConstant::Int(11)));
        assert_eq!(eval("~5"), Some(JavaConstant::Int(-6)));
        assert_eq!(eval("1 < 2 == true"), Some(JavaConstant::Boolean(true)));
    }

    #[test]
    fn conditionals_are_typed_by_both_branches() {
        assert_eq!(eval("true ? 1 : 2"), Some(JavaConstant::Int(1)));
        assert_eq!(eval("true ? 1 : 2L"), Some(JavaConstant::Long(1)));
        assert_eq!(eval("false ? 1 : 2.5"), Some(JavaConstant::Double(2.5)));
        assert_eq!(eval("true ? 'a' : 0"), Some(JavaConstant::Char(97)));
        assert_eq!(eval("1 > 2 ? \"x\" : \"y\""), Some(string("y")));
        assert_eq!(eval("true ? 1 : false ? 2 : 3"), Some(JavaConstant::Int(1)));
        assert_eq!(
            eval("false ? 1 : false ? 2 : 3"),
            Some(JavaConstant::Int(3))
        );
        assert_eq!(eval("true ? \"x\" : 1"), None);
    }

    #[test]
    fn casts_narrow_and_widen_like_java() {
        assert_eq!(eval("(byte) 200"), Some(JavaConstant::Int(-56)));
        assert_eq!(eval("(short) 70000"), Some(JavaConstant::Int(4464)));
        assert_eq!(eval("(char) 65"), Some(JavaConstant::Char(65)));
        assert_eq!(eval("(char) -1"), Some(JavaConstant::Char(65535)));
        assert_eq!(eval("(int) 3.99"), Some(JavaConstant::Int(3)));
        assert_eq!(eval("(int) 1e20"), Some(JavaConstant::Int(i32::MAX)));
        assert_eq!(eval("(int) (0.0 / 0)"), Some(JavaConstant::Int(0)));
        assert_eq!(eval("(long) 1.5f"), Some(JavaConstant::Long(1)));
        assert_eq!(eval("(float) 1"), Some(JavaConstant::Float(1.0)));
        assert_eq!(eval("(double) 'a'"), Some(JavaConstant::Double(97.0)));
        assert_eq!(eval("(char) 70000.5"), Some(JavaConstant::Char(4464)));
        assert_eq!(eval("(String) \"s\""), Some(string("s")));
        assert_eq!(eval("(java.lang.String) \"s\" + 1"), Some(string("s1")));
        assert_eq!(eval("(int) -5"), Some(JavaConstant::Int(-5)));
        assert_eq!(eval("(int) \"s\""), None);
        assert_eq!(eval("(boolean) 1"), None);
    }

    #[test]
    fn string_concatenation_spells_operands_like_java() {
        assert_eq!(eval("\"a\" + 1 + 2"), Some(string("a12")));
        assert_eq!(eval("1 + 2 + \"a\""), Some(string("3a")));
        assert_eq!(eval("\"a\" + 'b'"), Some(string("ab")));
        assert_eq!(eval("\"a\" + true"), Some(string("atrue")));
        assert_eq!(eval("\"a\" + 1L"), Some(string("a1")));
        assert_eq!(eval("\"\" + 1.0"), Some(string("1.0")));
        assert_eq!(eval("\"\" + 100.0f"), Some(string("100.0")));
        assert_eq!(eval("\"\" + 1.5e10"), Some(string("1.5E10")));
        assert_eq!(eval("\"\" + 1e7"), Some(string("1.0E7")));
        assert_eq!(eval("\"\" + 9999999.0"), Some(string("9999999.0")));
        assert_eq!(eval("\"\" + 0.001"), Some(string("0.001")));
        assert_eq!(eval("\"\" + 0.0001"), Some(string("1.0E-4")));
        assert_eq!(eval("\"\" + 0.1f"), Some(string("0.1")));
        assert_eq!(eval("\"\" + 123.456"), Some(string("123.456")));
        assert_eq!(eval("\"\" + -0.0"), Some(string("-0.0")));
        assert_eq!(eval("\"\" + (1.0 / 0)"), Some(string("Infinity")));
        assert_eq!(eval("\"\" + (0.0 / 0)"), Some(string("NaN")));
        assert_eq!(
            eval("\"a\" + \"b\" == \"ab\""),
            Some(JavaConstant::Boolean(true))
        );
    }

    #[test]
    fn names_are_supplied_by_the_caller() {
        let value = eval_with("Foo.FOO + 1 + BAR", |name| {
            match (name.qualifier, name.name) {
                (Some("Foo"), "FOO") => Some(JavaConstant::Int(10)),
                (None, "BAR") => Some(JavaConstant::Int(5)),
                _ => None,
            }
        });
        assert_eq!(value, Some(JavaConstant::Int(16)));
        assert_eq!(eval("Foo.FOO + 1"), None);
        let lexed = lex_java("a.b.C.D * (E + 1)");
        let expr = parse(&lexed.tokens, &lexed.spans).expect("names parse");
        let spelled = expr
            .names()
            .map(|name| (name.qualifier.map(str::to_owned), name.name.to_owned()))
            .collect::<Vec<_>>();
        assert_eq!(
            spelled,
            [
                (Some("a.b.C".to_owned()), "D".to_owned()),
                (None, "E".to_owned())
            ]
        );
    }

    #[test]
    fn only_constant_expression_shapes_parse() {
        for source in [
            "f(1)",
            "new Object()",
            "a[0]",
            "Foo.class",
            "this.x",
            "null",
            "1 +",
            "1 2",
            "(1",
            "0x1.8p1",
            "a.b()",
            "(Object) \"s\"",
            "1 ? 2",
        ] {
            let lexed = lex_java(source);
            assert!(
                parse(&lexed.tokens, &lexed.spans).is_none(),
                "{source} is no constant expression"
            );
        }
    }
}
