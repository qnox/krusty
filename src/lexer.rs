//! Stage A: byte slice → token stream.
//!
//! Newlines are emitted as `Newline` tokens (Kotlin uses them as statement separators); other
//! whitespace and comments are skipped. The lexer never fails — unknown bytes become
//! `TokenKind::Unknown` with a diagnostic, so later stages can still make progress.

use crate::diag::{DiagSink, Span};
pub(crate) use crate::token::Token;
use crate::token::{decode_char_literal_content, keyword, TokenKind};

pub fn lex(src: &str, diags: &mut DiagSink) -> Vec<Token> {
    lexer(src, diags).run()
}

pub(crate) fn file_header(src: &str, diags: &mut DiagSink) -> crate::token::file_header::Header {
    let mut lexer = lexer(src, diags);
    crate::token::file_header::read(src, || lexer.next_token())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameTokenKind {
    Ident,
    Package,
    Import,
    At,
    Dot,
    Operator,
    Newline,
}

#[derive(Clone, Copy, Debug)]
pub struct NameToken {
    pub kind: NameTokenKind,
    pub span: Span,
}

impl NameToken {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.span.lo as usize..self.span.hi as usize]
    }
}

/// Lex only the tokens needed by semantic analysis (identifiers, namespace/annotation separators,
/// and operator spellings). This follows the exact ordinary lexer path, including templates and
/// backtick names, while avoiding a second full-token allocation for editor symbol indexing.
pub fn lex_name_tokens(src: &str, diags: &mut DiagSink) -> Vec<NameToken> {
    lexer(src, diags).run_names()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormattingTokenKind {
    Code(TokenKind),
    Whitespace,
    Newline,
    LineComment,
    BlockComment,
    Shebang,
    Opaque,
    MarkerOpen,
    MarkerClose,
    TemplateExpressionStart,
    TemplateExpressionEnd,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FormattingToken {
    pub(crate) kind: FormattingTokenKind,
    pub(crate) span: Span,
}

impl FormattingToken {
    pub(crate) fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.span.lo as usize..self.span.hi as usize]
    }
}

pub(crate) fn lex_formatting_tokens(
    src: &str,
    diags: &mut DiagSink,
    max_tokens: usize,
) -> Option<Vec<FormattingToken>> {
    let lexed = lexer(src, diags).run_for_formatting(max_tokens)?;
    FormattingTokenBuilder {
        source: src,
        semantic: &lexed.semantic,
        retained: &lexed.retained,
        index: 0,
        retained_index: 0,
        cursor: 0,
        output: Vec::new(),
        max_tokens,
    }
    .run()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RetainedKind {
    Whitespace,
    Newline,
    CarriageReturn,
    LineComment,
    BlockComment,
    Shebang,
    MarkerOpen,
    MarkerClose,
}

#[derive(Clone, Copy, Debug)]
struct RetainedToken {
    kind: RetainedKind,
    span: Span,
}

struct FormattingLexed {
    semantic: Vec<Token>,
    retained: Vec<RetainedToken>,
}

struct FormattingTokenBuilder<'a> {
    source: &'a str,
    semantic: &'a [Token],
    retained: &'a [RetainedToken],
    index: usize,
    retained_index: usize,
    cursor: usize,
    output: Vec<FormattingToken>,
    max_tokens: usize,
}

impl FormattingTokenBuilder<'_> {
    fn run(mut self) -> Option<Vec<FormattingToken>> {
        while let Some(token) = self.semantic.get(self.index).copied() {
            match token.kind {
                TokenKind::Eof => {
                    self.emit_retained(self.source.len())?;
                    break;
                }
                TokenKind::TemplateStart | TokenKind::RawTemplateStart => {
                    self.emit_template()?;
                }
                _ => self.emit_code()?,
            }
        }
        Some(self.output)
    }

    fn emit_template(&mut self) -> Option<()> {
        let start = self.semantic[self.index];
        let (lo, hi) = self.full_span(start);
        self.emit_retained(lo)?;
        self.push(FormattingTokenKind::Opaque, lo, hi)?;
        self.discard_covered_retained(hi)?;
        self.cursor = hi;
        self.index += 1;

        while let Some(token) = self.semantic.get(self.index).copied() {
            match token.kind {
                TokenKind::TemplateEnd => {
                    let end = token.span.lo as usize;
                    self.push(FormattingTokenKind::Opaque, self.cursor, end)?;
                    self.cursor = end;
                    self.index += 1;
                    return Some(());
                }
                TokenKind::StrChunk => {
                    self.push(
                        FormattingTokenKind::Opaque,
                        self.cursor,
                        token.span.hi as usize,
                    )?;
                    self.cursor = token.span.hi as usize;
                    self.index += 1;
                }
                TokenKind::Dollar
                    if self
                        .semantic
                        .get(self.index + 1)
                        .is_some_and(|next| next.kind == TokenKind::LBrace) =>
                {
                    let expression_open = self.semantic[self.index + 1];
                    self.push(
                        FormattingTokenKind::TemplateExpressionStart,
                        self.cursor,
                        expression_open.span.hi as usize,
                    )?;
                    self.cursor = expression_open.span.hi as usize;
                    self.index += 2;
                    self.emit_template_expression()?;
                }
                TokenKind::Dollar => {
                    let Some(interpolation) = self.semantic.get(self.index + 1).copied() else {
                        self.push(FormattingTokenKind::Opaque, self.cursor, self.source.len())?;
                        self.cursor = self.source.len();
                        return Some(());
                    };
                    let (_, hi) = self.full_span(interpolation);
                    self.push(FormattingTokenKind::Opaque, self.cursor, hi)?;
                    self.cursor = hi;
                    self.index += 2;
                }
                TokenKind::Eof => {
                    self.push(FormattingTokenKind::Opaque, self.cursor, self.source.len())?;
                    self.cursor = self.source.len();
                    return Some(());
                }
                _ => {
                    let (_, hi) = self.full_span(token);
                    self.push(FormattingTokenKind::Opaque, self.cursor, hi)?;
                    self.cursor = hi;
                    self.index += 1;
                }
            }
        }
        Some(())
    }

    fn emit_template_expression(&mut self) -> Option<()> {
        let mut brace_depth = 1usize;
        while let Some(token) = self.semantic.get(self.index).copied() {
            match token.kind {
                TokenKind::TemplateStart | TokenKind::RawTemplateStart => {
                    self.emit_template()?;
                }
                TokenKind::LBrace => {
                    brace_depth = brace_depth.saturating_add(1);
                    self.emit_code()?;
                }
                TokenKind::RBrace if brace_depth == 1 => {
                    let (lo, hi) = self.full_span(token);
                    self.emit_retained(lo)?;
                    self.push(FormattingTokenKind::TemplateExpressionEnd, lo, hi)?;
                    self.discard_covered_retained(hi)?;
                    self.cursor = hi;
                    self.index += 1;
                    return Some(());
                }
                TokenKind::RBrace => {
                    brace_depth = brace_depth.saturating_sub(1);
                    self.emit_code()?;
                }
                TokenKind::Eof => {
                    self.emit_retained(self.source.len())?;
                    self.cursor = self.source.len();
                    return Some(());
                }
                _ => self.emit_code()?,
            }
        }
        Some(())
    }

    fn emit_code(&mut self) -> Option<()> {
        let token = self.semantic[self.index];
        let (lo, hi) = self.full_span(token);
        self.emit_retained(lo)?;
        let kind = if token.kind == TokenKind::Newline && token.text(self.source) != ";" {
            FormattingTokenKind::Newline
        } else {
            FormattingTokenKind::Code(token.kind)
        };
        self.push(kind, lo, hi)?;
        self.discard_covered_retained(hi)?;
        self.cursor = hi;
        self.index += 1;
        Some(())
    }

    fn emit_retained(&mut self, end: usize) -> Option<()> {
        while let Some(token) = self.retained.get(self.retained_index).copied() {
            let lo = token.span.lo as usize;
            let hi = token.span.hi as usize;
            if lo >= end {
                break;
            }
            if lo != self.cursor || hi > end {
                return None;
            }
            let kind = match token.kind {
                RetainedKind::Whitespace => FormattingTokenKind::Whitespace,
                RetainedKind::Newline => FormattingTokenKind::Newline,
                RetainedKind::CarriageReturn => return None,
                RetainedKind::LineComment => FormattingTokenKind::LineComment,
                RetainedKind::BlockComment => FormattingTokenKind::BlockComment,
                RetainedKind::Shebang => FormattingTokenKind::Shebang,
                RetainedKind::MarkerOpen => FormattingTokenKind::MarkerOpen,
                RetainedKind::MarkerClose => FormattingTokenKind::MarkerClose,
            };
            self.push(kind, lo, hi)?;
            self.cursor = hi;
            self.retained_index += 1;
        }
        (self.cursor == end).then_some(())
    }

    fn full_span(&self, token: Token) -> (usize, usize) {
        let mut lo = token.span.lo as usize;
        let mut hi = token.span.hi as usize;
        if token.kind == TokenKind::Ident
            && lo > 0
            && lo > self.cursor
            && self.source.as_bytes().get(lo - 1) == Some(&b'`')
        {
            lo -= 1;
            if self.source.as_bytes().get(hi) == Some(&b'`') {
                hi += 1;
            }
        }
        if token.kind == TokenKind::Newline
            && self.source.as_bytes().get(lo) == Some(&b'\n')
            && lo > 0
            && self.source.as_bytes().get(lo - 1) == Some(&b'\r')
        {
            lo -= 1;
        }
        (lo, hi)
    }

    fn discard_covered_retained(&mut self, end: usize) -> Option<()> {
        while let Some(token) = self
            .retained
            .get(self.retained_index)
            .filter(|token| token.span.hi as usize <= end)
        {
            if token.kind != RetainedKind::CarriageReturn {
                return None;
            }
            self.retained_index += 1;
        }
        Some(())
    }

    fn push(&mut self, kind: FormattingTokenKind, lo: usize, hi: usize) -> Option<()> {
        if lo >= hi {
            return Some(());
        }
        if kind == FormattingTokenKind::Opaque {
            if let Some(previous) = self.output.last_mut() {
                if previous.kind == FormattingTokenKind::Opaque && previous.span.hi as usize == lo {
                    previous.span.hi = u32::try_from(hi).ok()?;
                    return Some(());
                }
            }
        }
        if self.output.len() >= self.max_tokens {
            return None;
        }
        self.output.push(FormattingToken {
            kind,
            span: Span::new(u32::try_from(lo).ok()?, u32::try_from(hi).ok()?),
        });
        Some(())
    }
}

fn lexer<'a>(src: &'a str, diags: &'a mut DiagSink) -> Lexer<'a> {
    let origin = usize::from(src.starts_with('\u{feff}')) * '\u{feff}'.len_utf8();
    Lexer {
        s: src,
        b: src.as_bytes(),
        origin,
        i: origin,
        out: Vec::new(),
        diags,
        pending: std::collections::VecDeque::new(),
        formatting: None,
    }
}

const MAX_FORMATTING_TEMPLATE_DEPTH: usize = 128;

struct FormattingState {
    retained: Vec<RetainedToken>,
    remaining_result_tokens: usize,
    remaining_template_allocations: usize,
    template_depth: usize,
    failed: bool,
}

struct Lexer<'a> {
    /// Valid UTF-8 view used for identifier slices.
    s: &'a str,
    b: &'a [u8],
    /// First source byte. A leading U+FEFF is not source text, so this starts after it.
    origin: usize,
    i: usize,
    out: Vec<Token>,
    diags: &'a mut DiagSink,
    /// Tokens produced ahead of time (string-template expansion), drained before lexing more.
    pending: std::collections::VecDeque<Token>,
    formatting: Option<FormattingState>,
}

/// A numeric literal's text without its `_` digit separators, which Kotlin allows between digits.
pub(crate) fn without_digit_separators(text: &str) -> String {
    text.chars().filter(|c| *c != '_').collect()
}

impl<'a> Lexer<'a> {
    fn run(mut self) -> Vec<Token> {
        loop {
            let tok = self.next_token();
            let is_eof = tok.kind == TokenKind::Eof;
            self.out.push(tok);
            if is_eof {
                break;
            }
        }
        self.out
    }

    fn run_for_formatting(mut self, max_tokens: usize) -> Option<FormattingLexed> {
        self.formatting = Some(FormattingState {
            retained: Vec::new(),
            remaining_result_tokens: max_tokens,
            remaining_template_allocations: max_tokens,
            template_depth: 0,
            failed: false,
        });
        loop {
            let token = self.next_token();
            if self.formatting_failed() || !self.reserve_result_token() {
                return None;
            }
            let is_eof = token.kind == TokenKind::Eof;
            self.out.push(token);
            if is_eof {
                let formatting = self.formatting.take()?;
                return Some(FormattingLexed {
                    semantic: self.out,
                    retained: formatting.retained,
                });
            }
        }
    }

    fn run_names(mut self) -> Vec<NameToken> {
        let mut names = Vec::new();
        let source = self.s;
        let header = crate::token::file_header::read(source, || self.next_token());
        let mut prefix = header.prefix.into_iter();
        loop {
            let token = prefix.next().unwrap_or_else(|| self.next_token());
            let kind = match token.kind {
                TokenKind::Ident if header.import_starts.binary_search(&token.span.lo).is_ok() => {
                    Some(NameTokenKind::Import)
                }
                TokenKind::Ident => Some(NameTokenKind::Ident),
                TokenKind::KwPackage => Some(NameTokenKind::Package),
                TokenKind::At => Some(NameTokenKind::At),
                TokenKind::Dot => Some(NameTokenKind::Dot),
                TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Star
                | TokenKind::Slash
                | TokenKind::Percent
                | TokenKind::EqEq
                | TokenKind::NotEq
                | TokenKind::RefEq
                | TokenKind::RefNe
                | TokenKind::Lt
                | TokenKind::LtEq
                | TokenKind::Gt
                | TokenKind::GtEq
                | TokenKind::AndAnd
                | TokenKind::OrOr
                | TokenKind::Not
                | TokenKind::DotDot
                | TokenKind::DotDotLt
                | TokenKind::PlusPlus
                | TokenKind::MinusMinus
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq => Some(NameTokenKind::Operator),
                TokenKind::Newline => Some(NameTokenKind::Newline),
                _ => None,
            };
            if let Some(kind) = kind {
                names.push(NameToken {
                    kind,
                    span: token.span,
                });
            }
            if token.kind == TokenKind::Eof {
                break;
            }
        }
        names
    }

    /// Return a queued token if any, else lex one fresh.
    fn next_token(&mut self) -> Token {
        if let Some(t) = self.pending.pop_front() {
            return t;
        }
        self.lex_one()
    }

    fn peek(&self) -> u8 {
        if self.i < self.b.len() {
            self.b[self.i]
        } else {
            0
        }
    }
    fn peek2(&self) -> u8 {
        if self.i + 1 < self.b.len() {
            self.b[self.i + 1]
        } else {
            0
        }
    }
    fn peek3(&self) -> u8 {
        if self.i + 2 < self.b.len() {
            self.b[self.i + 2]
        } else {
            0
        }
    }
    fn three(&mut self, kind: TokenKind) -> TokenKind {
        self.i += 3;
        kind
    }

    fn lex_one(&mut self) -> Token {
        self.skip_trivia();
        let lo = self.i as u32;
        if self.i >= self.b.len() {
            return Token {
                kind: TokenKind::Eof,
                span: Span::new(lo, lo),
            };
        }
        let c = self.b[self.i];
        if c == b'$' {
            if let Some(dollars) = self.multi_dollar_prefix_len() {
                return self.prefixed_string(lo, dollars);
            }
        }
        let kind = match c {
            b'\n' | b'\r' => {
                self.i += 1;
                TokenKind::Newline
            }
            b'(' => self.one(TokenKind::LParen),
            b')' => self.one(TokenKind::RParen),
            b'{' => self.one(TokenKind::LBrace),
            b'}' => self.one(TokenKind::RBrace),
            b'[' => self.one(TokenKind::LBracket),
            b']' => self.one(TokenKind::RBracket),
            b',' => self.one(TokenKind::Comma),
            b';' => self.one(TokenKind::Newline), // `;` is a statement/arm separator like a newline
            b':' if self.peek2() == b':' => self.two(TokenKind::ColonColon),
            b':' => self.one(TokenKind::Colon),
            b'.' if self.peek2() == b'.' && self.peek3() == b'<' => self.three(TokenKind::DotDotLt),
            b'.' if self.peek2() == b'.' => self.two(TokenKind::DotDot),
            b'.' if !self.peek2().is_ascii_digit() => self.one(TokenKind::Dot),
            b'+' if self.peek2() == b'+' => self.two(TokenKind::PlusPlus),
            b'+' if self.peek2() == b'=' => self.two(TokenKind::PlusEq),
            b'+' => self.one(TokenKind::Plus),
            b'-' if self.peek2() == b'>' => self.two(TokenKind::Arrow),
            b'-' if self.peek2() == b'-' => self.two(TokenKind::MinusMinus),
            b'-' if self.peek2() == b'=' => self.two(TokenKind::MinusEq),
            b'-' => self.one(TokenKind::Minus),
            b'*' if self.peek2() == b'=' => self.two(TokenKind::StarEq),
            b'*' => self.one(TokenKind::Star),
            b'/' if self.peek2() == b'=' => self.two(TokenKind::SlashEq),
            b'/' => self.one(TokenKind::Slash),
            b'%' if self.peek2() == b'=' => self.two(TokenKind::PercentEq),
            b'%' => self.one(TokenKind::Percent),
            b'=' if self.peek2() == b'=' && self.peek3() == b'=' => self.three(TokenKind::RefEq),
            b'=' if self.peek2() == b'=' => self.two(TokenKind::EqEq),
            b'=' => self.one(TokenKind::Eq),
            b'!' if self.peek2() == b'=' && self.peek3() == b'=' => self.three(TokenKind::RefNe),
            b'!' if self.peek2() == b'=' => self.two(TokenKind::NotEq),
            b'!' => self.one(TokenKind::Not), // `!!` (not-null) is two `Not`s in postfix position
            b'?' => self.one(TokenKind::Question),
            b'@' => self.one(TokenKind::At),
            b'<' if self.peek2() == b'=' => self.two(TokenKind::LtEq),
            b'<' => self.one(TokenKind::Lt),
            b'>' if self.peek2() == b'=' => self.two(TokenKind::GtEq),
            b'>' => self.one(TokenKind::Gt),
            b'&' if self.peek2() == b'&' => self.two(TokenKind::AndAnd),
            b'&' => self.one(TokenKind::Amp),
            b'|' if self.peek2() == b'|' => self.two(TokenKind::OrOr),
            b'"' => return self.string(lo),
            b'\'' => return self.char_lit(lo),
            b'`' => return self.backtick_ident(),
            b'0'..=b'9' => return self.number(lo),
            b'.' => return self.number(lo), // .5
            c if is_ascii_ident_start(c) || (c >= 0x80 && is_ident_start_at(self.b, self.i)) => {
                return self.ident(lo);
            }
            _ => {
                let unexpected = char_at(self.b, self.i).unwrap_or(char::REPLACEMENT_CHARACTER);
                self.i += unexpected.len_utf8().min(self.b.len() - self.i);
                self.diags.syntax_error(
                    Span::new(lo, self.i as u32),
                    format!("unexpected character '{unexpected}'"),
                );
                TokenKind::Unknown
            }
        };
        Token {
            kind,
            span: Span::new(lo, self.i as u32),
        }
    }

    fn one(&mut self, k: TokenKind) -> TokenKind {
        self.i += 1;
        k
    }
    fn two(&mut self, k: TokenKind) -> TokenKind {
        self.i += 2;
        k
    }

    fn skip_trivia(&mut self) {
        loop {
            let start = self.i;
            match self.peek() {
                b'\r' if self.formatting.is_some() && self.peek2() == b'\n' => {
                    self.i += 1;
                    self.retain(RetainedKind::CarriageReturn, start, self.i);
                }
                b'\r' if self.formatting.is_some() => {
                    self.i += 1;
                    self.retain(RetainedKind::Newline, start, self.i);
                }
                // kotlinc reads a lone `\r` as a line break, which `lex_token` tokenizes; the `\r` of
                // a `\r\n` is whitespace before the `\n` that is the line break.
                b' ' | b'\t' => {
                    self.i += 1;
                    self.retain(RetainedKind::Whitespace, start, self.i);
                }
                b'\r' if self.peek2() == b'\n' => {
                    self.i += 1;
                    self.retain(RetainedKind::Whitespace, start, self.i);
                }
                // Kotlin's grammar starts a file with an optional shebang line. A leading
                // byte-order mark is not source text, so the shebang may begin after it.
                b'#' if self.i == self.origin && self.peek2() == b'!' => {
                    self.i += 2;
                    while self.i < self.b.len() && !matches!(self.b[self.i], b'\r' | b'\n') {
                        self.i += 1;
                    }
                    self.retain_line_suffix(RetainedKind::Shebang, start, self.i);
                }
                b'/' if self.peek2() == b'/' => {
                    while self.i < self.b.len() && !matches!(self.b[self.i], b'\r' | b'\n') {
                        self.i += 1;
                    }
                    self.retain_line_suffix(RetainedKind::LineComment, start, self.i);
                }
                b'/' if self.peek2() == b'*' => {
                    // Block comments nest in Kotlin: `/** see `/* */` */` is one comment.
                    self.i += 2;
                    let mut depth = 1usize;
                    while self.i < self.b.len() && depth > 0 {
                        if self.peek() == b'/' && self.peek2() == b'*' {
                            depth = depth.saturating_add(1);
                            self.i += 2;
                        } else if self.peek() == b'*' && self.peek2() == b'/' {
                            depth -= 1;
                            self.i += 2;
                        } else {
                            self.i += 1;
                        }
                    }
                    // An unclosed comment runs to the end of the file, where kotlinc reports it.
                    // The formatter keeps the comment text as written.
                    if depth > 0 && self.formatting.is_none() {
                        let end = self.b.len() as u32;
                        self.diags.syntax_error(
                            Span::new(end, end),
                            "Syntax error: Unclosed comment.".to_string(),
                        );
                    }
                    self.retain(RetainedKind::BlockComment, start, self.i);
                }
                // Diagnostic-test markers `<!DIAGNOSTIC_NAME!>` (open) and `<!>` (close) that wrap an
                // expression/declaration in kotlinc's test corpus — strip them as trivia. The close
                // `<!>` is unambiguous. An open marker is only recognized when an UPPER-snake-case name
                // follows AND a closing `!>` exists on the same line — so a real `a < !b` (`<` then
                // unary `!`) is left intact (lowercase/expr operand, no `!>`), never eaten to EOF.
                b'<' if self.peek2() == b'!' && self.peek3() == b'>' => {
                    self.i += 3; // `<!>`
                    self.retain(RetainedKind::MarkerClose, start, self.i);
                }
                b'<' if self.peek2() == b'!'
                    && (self.peek3().is_ascii_uppercase() || self.peek3() == b'_') =>
                {
                    let mut j = self.i + 2;
                    while j + 1 < self.b.len()
                        && !matches!(self.b[j], b'\r' | b'\n')
                        && !(self.b[j] == b'!' && self.b[j + 1] == b'>')
                    {
                        j += 1;
                    }
                    if j + 1 < self.b.len() && self.b[j] == b'!' && self.b[j + 1] == b'>' {
                        self.i = j + 2; // consume through `!>`
                        self.retain(RetainedKind::MarkerOpen, start, self.i);
                    } else {
                        break; // not a marker — a real `<` token follows
                    }
                }
                _ => break,
            }
            if self.formatting_failed() {
                break;
            }
        }
    }

    fn retain(&mut self, kind: RetainedKind, lo: usize, hi: usize) {
        if lo >= hi {
            return;
        }
        let Some(state) = self.formatting.as_mut() else {
            return;
        };
        if let Some(previous) = state.retained.last_mut() {
            if previous.kind == kind && previous.span.hi as usize == lo {
                previous.span.hi = hi as u32;
                return;
            }
        }
        if state.remaining_result_tokens == 0 {
            state.failed = true;
            return;
        }
        state.remaining_result_tokens -= 1;
        state.retained.push(RetainedToken {
            kind,
            span: Span::new(lo as u32, hi as u32),
        });
    }

    fn retain_line_suffix(&mut self, kind: RetainedKind, lo: usize, hi: usize) {
        if self.formatting.is_none() {
            return;
        }
        let mut suffix = hi;
        while suffix > lo && matches!(self.b[suffix - 1], b' ' | b'\t') {
            suffix -= 1;
        }
        self.retain(kind, lo, suffix);
        self.retain(RetainedKind::Whitespace, suffix, hi);
    }

    fn reserve_result_token(&mut self) -> bool {
        let Some(state) = self.formatting.as_mut() else {
            return true;
        };
        if state.remaining_result_tokens == 0 {
            state.failed = true;
            return false;
        }
        state.remaining_result_tokens -= 1;
        true
    }

    fn formatting_failed(&self) -> bool {
        self.formatting.as_ref().is_some_and(|state| state.failed)
    }

    /// A backtick-quoted identifier (`` `in` ``, `` `is` ``, `` `name with spaces` ``) — Kotlin's escape
    /// for using a keyword or an otherwise-illegal name as an identifier. The token is always an `Ident`
    /// (never re-mapped to a keyword) and its span/text is the CONTENT between the backticks.
    fn backtick_ident(&mut self) -> Token {
        self.i += 1; // opening backtick
        let start = self.i as u32;
        while self.i < self.b.len() && !matches!(self.b[self.i], b'`' | b'\r' | b'\n') {
            self.i += 1;
        }
        let end = self.i as u32;
        if self.peek() == b'`' {
            self.i += 1; // closing backtick
        } else {
            // No closing backtick before a newline/EOF — malformed source; report it (the token still
            // becomes the content read so far, so parsing can continue).
            self.diags.syntax_error(
                Span::new(start.saturating_sub(1), end),
                "unterminated backtick-quoted identifier".to_string(),
            );
        }
        Token {
            kind: TokenKind::Ident,
            span: Span::new(start, end),
        }
    }

    fn ident(&mut self, lo: u32) -> Token {
        while self.i < self.b.len() && is_ident_continue_at(self.b, self.i) {
            self.i += utf8_char_len(self.b[self.i]);
        }
        let span = Span::new(lo, self.i as u32);
        let text = &self.s[lo as usize..self.i];
        let kind = keyword(text).unwrap_or(TokenKind::Ident);
        Token { kind, span }
    }

    /// Digits and `_` separators of a floating literal's fraction or exponent. Where the `_` stand is
    /// judged for the whole literal by [`Lexer::check_digit_separators`].
    fn digits_with_separators(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_digit() || self.b[self.i] == b'_') {
            self.i += 1;
        }
    }

    /// kotlinc's rule for `_` in a numeric literal: each run of them sits between two digits, so
    /// neither a trailing `_` (`1.5_`, `1_L`), one before the exponent's digits (`1e_5`) nor one
    /// after a radix prefix (`0x_1`) is a separator. The literal stays one token, as kotlinc has it.
    fn check_digit_separators(&mut self, lo: u32, digits_from: usize) {
        let text = &self.b[lo as usize..self.i];
        let digit = |byte: u8, index: usize| {
            index >= digits_from - lo as usize
                && if digits_from > lo as usize {
                    byte.is_ascii_hexdigit()
                } else {
                    byte.is_ascii_digit()
                }
        };
        let misplaced = text.iter().enumerate().any(|(index, &byte)| {
            byte == b'_'
                && !(text[..index]
                    .iter()
                    .rposition(|&before| before != b'_')
                    .is_some_and(|before| digit(text[before], before))
                    && text[index..]
                        .iter()
                        .position(|&after| after != b'_')
                        .is_some_and(|after| digit(text[index + after], index + after)))
        });
        if misplaced {
            self.diags.error(
                Span::new(lo, self.i as u32),
                "incorrect usage of underscore in numeric literal.",
            );
        }
    }

    fn number(&mut self, lo: u32) -> Token {
        // Hex (`0xFF`) / binary (`0b1010`) integer literals (digits, `_` separators, optional `L`).
        if self.b[self.i] == b'0' && matches!(self.peek2(), b'x' | b'X' | b'b' | b'B') {
            self.i += 2; // consume `0x`/`0b`
                         // hex digits (a superset of binary) or `_` separators — stops at the `L` long suffix.
            while self.i < self.b.len()
                && (self.b[self.i].is_ascii_hexdigit() || self.b[self.i] == b'_')
            {
                self.i += 1;
            }
            let kind = if self.peek() == b'L' {
                self.i += 1;
                TokenKind::LongLit
            } else if self.peek() == b'u' || self.peek() == b'U' {
                // `0xFFu` (UInt) / `0xFFuL` (ULong).
                self.i += 1;
                if self.peek() == b'L' || self.peek() == b'l' {
                    self.i += 1;
                    TokenKind::ULongLit
                } else {
                    TokenKind::UIntLit
                }
            } else {
                TokenKind::IntLit
            };
            self.check_digit_separators(lo, lo as usize + 2);
            return Token {
                kind,
                span: Span::new(lo, self.i as u32),
            };
        }
        let mut is_double = false;
        while self.i < self.b.len() && (self.b[self.i].is_ascii_digit() || self.b[self.i] == b'_') {
            self.i += 1;
        }
        if self.peek() == b'.' && self.peek2().is_ascii_digit() {
            is_double = true;
            self.i += 1;
            self.digits_with_separators();
        }
        // Scientific notation: `1e5`, `1.5E-3`, `9.2E18f`.
        if self.peek() == b'e' || self.peek() == b'E' {
            is_double = true;
            self.i += 1;
            if self.peek() == b'+' || self.peek() == b'-' {
                self.i += 1;
            }
            self.digits_with_separators();
        }
        let kind = if self.peek() == b'f' || self.peek() == b'F' {
            self.i += 1; // `1.5f` / `1f` — a Float literal
            TokenKind::FloatLit
        } else if (self.peek() == b'u' || self.peek() == b'U') && !is_double {
            // `1u`/`42U` (UInt) and `1uL`/`42UL` (ULong) — unsigned literals.
            self.i += 1; // consume `u`/`U`
            if self.peek() == b'L' || self.peek() == b'l' {
                self.i += 1;
                TokenKind::ULongLit
            } else {
                TokenKind::UIntLit
            }
        } else if self.peek() == b'L' && !is_double {
            self.i += 1;
            TokenKind::LongLit
        } else if is_double {
            if self.peek() == b'd' || self.peek() == b'D' {
                self.i += 1; // optional `d`/`D` suffix on a Double literal
            }
            TokenKind::DoubleLit
        } else {
            TokenKind::IntLit
        };
        self.check_digit_separators(lo, lo as usize);
        Token {
            kind,
            span: Span::new(lo, self.i as u32),
        }
    }

    fn char_lit(&mut self, lo: u32) -> Token {
        self.i += 1; // opening quote
        while self.i < self.b.len() && self.b[self.i] != b'\'' {
            if self.b[self.i] == b'\\' && self.i + 1 < self.b.len() {
                self.i += 2; // escape
            } else {
                self.i += 1;
            }
        }
        if self.i < self.b.len() {
            self.i += 1; // closing quote

            // The literal is closed, so its content is known. Validate through the token-layer
            // decoder that the parser also uses: malformed text must be diagnosed HERE, before a
            // parser recovery value can hide truncation, without maintaining a second escape list.
            let inner = &self.s[lo as usize + 1..self.i - 1];
            if let Err(error) = decode_char_literal_content(inner) {
                self.diags
                    .error(Span::new(lo, self.i as u32), error.message());
            }
        } else {
            self.diags.syntax_error(
                Span::new(lo, self.i as u32),
                "unterminated character literal",
            );
        }
        Token {
            kind: TokenKind::CharLit,
            span: Span::new(lo, self.i as u32),
        }
    }

    fn string(&mut self, lo: u32) -> Token {
        if self.peek2() == b'"' && self.b.get(self.i + 2) == Some(&b'"') {
            return self.raw_string(lo);
        }
        if self.string_has_interpolation(self.i, false, 1) {
            return self.string_template(lo, self.i, false, 1);
        }
        self.i += 1; // opening quote
        while self.i < self.b.len() && self.b[self.i] != b'"' {
            if self.b[self.i] == b'\\' && self.i + 1 < self.b.len() {
                self.i += 2; // escape
            } else {
                self.i += 1;
            }
        }
        if self.i < self.b.len() {
            self.i += 1; // closing quote
        } else {
            self.diags
                .syntax_error(Span::new(lo, self.i as u32), "unterminated string literal");
        }
        Token {
            kind: TokenKind::StringLit,
            span: Span::new(lo, self.i as u32),
        }
    }

    fn raw_string(&mut self, lo: u32) -> Token {
        if self.string_has_interpolation(self.i, true, 1) {
            return self.string_template(lo, self.i, true, 1);
        }
        self.i += 3; // opening `"""`
        loop {
            if self.i >= self.b.len() {
                self.diags
                    .syntax_error(Span::new(lo, self.i as u32), "unterminated string literal");
                break;
            }
            if self.b[self.i] == b'"' {
                let mut q = 0;
                while self.b.get(self.i + q) == Some(&b'"') {
                    q += 1;
                }
                if q >= 3 {
                    self.i += q; // consume the whole quote run; the final three are the delimiter
                    break;
                }
                self.i += q; // a run of one or two quotes is ordinary content
            } else {
                self.i += 1;
            }
        }
        Token {
            kind: TokenKind::StringLit,
            span: Span::new(lo, self.i as u32),
        }
    }

    fn string_has_interpolation(
        &self,
        quote_start: usize,
        raw: bool,
        interpolation_dollars: usize,
    ) -> bool {
        let mut at = quote_start + if raw { 3 } else { 1 };
        while at < self.b.len() {
            if self.b[at] == b'"' {
                let mut quotes = 0;
                while self.b.get(at + quotes) == Some(&b'"') {
                    quotes += 1;
                }
                if !raw || quotes >= 3 {
                    return false;
                }
                at += quotes;
                continue;
            }
            if !raw && self.b[at] == b'\\' {
                at = (at + 2).min(self.b.len());
                continue;
            }
            if self
                .interpolation_marker_at(at, interpolation_dollars)
                .is_some()
            {
                return true;
            }
            at += utf8_char_len(self.b[at]);
        }
        false
    }

    fn string_template(
        &mut self,
        lo: u32,
        quote_start: usize,
        raw: bool,
        interpolation_dollars: usize,
    ) -> Token {
        let first = Token {
            kind: if raw {
                TokenKind::RawTemplateStart
            } else {
                TokenKind::TemplateStart
            },
            span: Span::new(lo, (quote_start + if raw { 3 } else { 1 }) as u32),
        };
        if !self.enter_template() {
            return first;
        }
        let result = self.string_template_inner(first, lo, quote_start, raw, interpolation_dollars);
        self.leave_template();
        result
    }

    fn string_template_inner(
        &mut self,
        first: Token,
        lo: u32,
        quote_start: usize,
        raw: bool,
        interpolation_dollars: usize,
    ) -> Token {
        let mut toks = Vec::new();
        if !self.push_template_token(&mut toks, first) {
            return first;
        }
        self.i = quote_start + if raw { 3 } else { 1 };
        let mut chunk_lo = self.i;
        loop {
            if self.i >= self.b.len() {
                if self.i > chunk_lo
                    && !self.push_template_token(
                        &mut toks,
                        Token {
                            kind: TokenKind::StrChunk,
                            span: Span::new(chunk_lo as u32, self.i as u32),
                        },
                    )
                {
                    return first;
                }
                self.diags
                    .syntax_error(Span::new(lo, self.i as u32), "unterminated string literal");
                break;
            }
            let c = self.b[self.i];
            if c == b'"' {
                let mut quotes = 0;
                while self.b.get(self.i + quotes) == Some(&b'"') {
                    quotes += 1;
                }
                let closes = if raw { quotes >= 3 } else { true };
                if closes {
                    let content_hi = if raw { self.i + quotes - 3 } else { self.i };
                    if content_hi > chunk_lo
                        && !self.push_template_token(
                            &mut toks,
                            Token {
                                kind: TokenKind::StrChunk,
                                span: Span::new(chunk_lo as u32, content_hi as u32),
                            },
                        )
                    {
                        return first;
                    }
                    self.i += if raw { quotes } else { 1 };
                    break;
                }
                self.i += quotes;
                continue;
            }
            if !raw && c == b'\\' && self.i + 1 < self.b.len() {
                self.i += 2;
                continue;
            }
            if let Some((marker_lo, after_dollars)) =
                self.interpolation_marker_at(self.i, interpolation_dollars)
            {
                if marker_lo > chunk_lo
                    && !self.push_template_token(
                        &mut toks,
                        Token {
                            kind: TokenKind::StrChunk,
                            span: Span::new(chunk_lo as u32, marker_lo as u32),
                        },
                    )
                {
                    return first;
                }
                self.i = after_dollars;
                if !self.push_template_token(
                    &mut toks,
                    Token {
                        kind: TokenKind::Dollar,
                        span: Span::new(marker_lo as u32, self.i as u32),
                    },
                ) {
                    return first;
                }
                if self.b[self.i] == b'{' {
                    let lb = self.i;
                    self.i += 1;
                    if !self.push_template_token(
                        &mut toks,
                        Token {
                            kind: TokenKind::LBrace,
                            span: Span::new(lb as u32, self.i as u32),
                        },
                    ) {
                        return first;
                    }
                    let mut depth = 1;
                    loop {
                        let t = self.next_token();
                        if self.formatting_failed() {
                            return first;
                        }
                        if t.kind == TokenKind::Eof {
                            break;
                        }
                        if t.kind == TokenKind::LBrace {
                            depth += 1;
                        } else if t.kind == TokenKind::RBrace {
                            depth -= 1;
                            if depth == 0 {
                                if !self.push_template_token(&mut toks, t) {
                                    return first;
                                }
                                break;
                            }
                        }
                        if !self.push_template_token(&mut toks, t) {
                            return first;
                        }
                    }
                } else if self.b[self.i] == b'`' {
                    let token = self.backtick_ident();
                    if !self.push_template_token(&mut toks, token) {
                        return first;
                    }
                } else {
                    let id_lo = self.i;
                    while self.i < self.b.len() && is_ident_continue_at(self.b, self.i) {
                        self.i += utf8_char_len(self.b[self.i]);
                    }
                    if !self.push_template_token(
                        &mut toks,
                        Token {
                            kind: TokenKind::Ident,
                            span: Span::new(id_lo as u32, self.i as u32),
                        },
                    ) {
                        return first;
                    }
                }
                chunk_lo = self.i;
            } else if c == b'$' {
                while self.b.get(self.i) == Some(&b'$') {
                    self.i += 1;
                }
            } else {
                self.i += utf8_char_len(c);
            }
        }
        if !self.push_template_token(
            &mut toks,
            Token {
                kind: TokenKind::TemplateEnd,
                span: Span::new(self.i as u32, self.i as u32),
            },
        ) {
            return first;
        }
        let mut tokens = toks.into_iter();
        let first = tokens.next().unwrap_or(first);
        self.pending.extend(tokens);
        first
    }

    fn enter_template(&mut self) -> bool {
        let Some(state) = self.formatting.as_mut() else {
            return true;
        };
        if state.template_depth >= MAX_FORMATTING_TEMPLATE_DEPTH {
            state.failed = true;
            return false;
        }
        state.template_depth += 1;
        true
    }

    fn leave_template(&mut self) {
        if let Some(state) = self.formatting.as_mut() {
            state.template_depth = state.template_depth.saturating_sub(1);
        }
    }

    fn push_template_token(&mut self, tokens: &mut Vec<Token>, token: Token) -> bool {
        if let Some(state) = self.formatting.as_mut() {
            if state.remaining_template_allocations == 0 {
                state.failed = true;
                return false;
            }
            state.remaining_template_allocations -= 1;
        }
        tokens.push(token);
        true
    }

    fn multi_dollar_prefix_len(&self) -> Option<usize> {
        let mut quote = self.i;
        while self.b.get(quote) == Some(&b'$') {
            quote += 1;
        }
        (quote > self.i && self.b.get(quote) == Some(&b'"')).then_some(quote - self.i)
    }

    fn prefixed_string(&mut self, lo: u32, dollars: usize) -> Token {
        let quote_start = self.i + dollars;
        let raw = self.b.get(quote_start + 1) == Some(&b'"')
            && self.b.get(quote_start + 2) == Some(&b'"');
        self.string_template(lo, quote_start, raw, dollars)
    }

    fn interpolation_marker_at(&self, at: usize, required: usize) -> Option<(usize, usize)> {
        if self.b.get(at) != Some(&b'$') {
            return None;
        }
        let mut after = at;
        while self.b.get(after) == Some(&b'$') {
            after += 1;
        }
        if after - at < required {
            return None;
        }
        self.b
            .get(after)
            .is_some_and(|next| {
                *next == b'{'
                    || is_ident_start_at(self.b, after)
                    || escaped_identifier_at(self.b, after)
            })
            .then_some((after - required, after))
    }
}

/// Kotlin's `ESCAPED_IDENTIFIER`: a backtick, at least one character that is neither a backtick nor
/// a line break, and the closing backtick. A `$` before any other backtick is literal text.
fn escaped_identifier_at(bytes: &[u8], index: usize) -> bool {
    if bytes.get(index) != Some(&b'`') {
        return false;
    }
    let content = &bytes[index + 1..];
    content
        .iter()
        .position(|byte| matches!(byte, b'`' | b'\n' | b'\r'))
        .is_some_and(|end| end > 0 && content[end] == b'`')
}

fn is_ascii_ident_start(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphabetic()
}

fn is_ident_start_at(bytes: &[u8], index: usize) -> bool {
    bytes.get(index).is_some_and(|byte| {
        is_ascii_ident_start(*byte)
            || (*byte >= 0x80
                && char_at(bytes, index).is_some_and(crate::names::is_identifier_start))
    })
}

fn is_ident_continue_at(bytes: &[u8], index: usize) -> bool {
    bytes.get(index).is_some_and(|byte| {
        *byte == b'_'
            || byte.is_ascii_alphanumeric()
            || (*byte >= 0x80
                && char_at(bytes, index).is_some_and(crate::names::is_identifier_continue))
    })
}

fn char_at(bytes: &[u8], index: usize) -> Option<char> {
    let length = utf8_char_len(*bytes.get(index)?);
    std::str::from_utf8(bytes.get(index..index.checked_add(length)?)?)
        .ok()?
        .chars()
        .next()
}

fn utf8_char_len(first: u8) -> usize {
    match first {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        let mut d = DiagSink::new();
        lex(src, &mut d)
            .into_iter()
            .map(|t| t.kind)
            .filter(|k| *k != TokenKind::Newline)
            .collect()
    }

    #[test]
    fn function_signature() {
        use TokenKind::*;
        let k = kinds("fun f(a: Int, b: String): String = a");
        assert_eq!(
            k,
            vec![
                KwFun, Ident, LParen, Ident, Colon, Ident, Comma, Ident, Colon, Ident, RParen,
                Colon, Ident, Eq, Ident, Eof
            ]
        );
    }

    #[test]
    fn literals() {
        use TokenKind::*;
        assert_eq!(kinds("123"), vec![IntLit, Eof]);
        assert_eq!(kinds("123L"), vec![LongLit, Eof]);
        assert_eq!(kinds("1.5"), vec![DoubleLit, Eof]);
        assert_eq!(kinds("\"hi\\n\""), vec![StringLit, Eof]);
        assert_eq!(kinds("true false"), vec![KwTrue, KwFalse, Eof]);
    }

    #[test]
    fn digit_separators_in_floating_literals() {
        use TokenKind::*;
        assert_eq!(
            kinds("3_600_000.0 1.2_5 1_000.5e2 2_5e-1"),
            vec![DoubleLit, DoubleLit, DoubleLit, DoubleLit, Eof]
        );
        // A misplaced `_` stays part of the literal, as kotlinc has it, and is reported there.
        assert_eq!(
            kinds("1e_1 1.5_ 1_.5"),
            vec![DoubleLit, DoubleLit, DoubleLit, Eof]
        );
    }

    #[test]
    fn operators_multichar() {
        use TokenKind::*;
        assert_eq!(
            kinds("== != <= >= && || ! = < >"),
            vec![EqEq, NotEq, LtEq, GtEq, AndAnd, OrOr, Not, Eq, Lt, Gt, Eof]
        );
    }

    #[test]
    fn comments_and_layout() {
        use TokenKind::*;
        let k = kinds("val x // line\n /* block */ = 1");
        assert_eq!(k, vec![KwVal, Ident, Eq, IntLit, Eof]);
    }

    #[test]
    fn a_lone_carriage_return_is_a_line_break() {
        use TokenKind::*;
        let with_breaks = |src: &str| {
            let mut d = DiagSink::new();
            lex(src, &mut d)
                .into_iter()
                .map(|t| t.kind)
                .collect::<Vec<_>>()
        };
        // kotlinc reads `\r` as `\n`: a line comment ends there, and it separates statements.
        assert_eq!(
            with_breaks("val a = 1 // c\rval b = 2"),
            vec![KwVal, Ident, Eq, IntLit, Newline, KwVal, Ident, Eq, IntLit, Eof]
        );
        assert_eq!(
            with_breaks("val a = 1\rval b = 2"),
            with_breaks("val a = 1\nval b = 2")
        );
        // `\r\n` stays one line break.
        assert_eq!(
            with_breaks("val a = 1\r\nval b = 2"),
            with_breaks("val a = 1\nval b = 2")
        );
    }

    #[test]
    fn formatting_lexer_preserves_bytes_and_exposes_template_expressions() {
        let source =
            "val text = \"sum=${left+right}; raw=$left\" /* outer /* nested */ */ // tail  \r\n";
        let mut diagnostics = DiagSink::new();
        let tokens = lex_formatting_tokens(source, &mut diagnostics, 128).unwrap();
        let reconstructed = tokens
            .iter()
            .map(|token| token.text(source))
            .collect::<String>();
        assert_eq!(reconstructed, source);
        assert!(tokens
            .iter()
            .any(|token| token.kind == FormattingTokenKind::TemplateExpressionStart));
        assert!(tokens
            .iter()
            .any(|token| token.kind == FormattingTokenKind::TemplateExpressionEnd));
        assert!(tokens.iter().any(|token| token.kind
            == FormattingTokenKind::Code(TokenKind::Plus)
            && token.text(source) == "+"));
        assert!(tokens
            .iter()
            .any(|token| token.kind == FormattingTokenKind::BlockComment));
        assert!(tokens.iter().any(
            |token| token.kind == FormattingTokenKind::Whitespace && token.text(source) == "  "
        ));
        assert!(tokens.iter().any(
            |token| token.kind == FormattingTokenKind::Newline && token.text(source) == "\r\n"
        ));
        assert!(!diagnostics.has_errors());
    }

    #[test]
    fn formatting_lexer_bounds_retained_and_template_tokens() {
        let mut diagnostics = DiagSink::new();
        assert!(lex_formatting_tokens("a+b+c", &mut diagnostics, 2).is_none());
        let interpolations = format!("\"{}\"", "${value}".repeat(64));
        assert!(lex_formatting_tokens(&interpolations, &mut diagnostics, 16).is_none());
    }

    #[test]
    fn formatting_lexer_bounds_nested_template_expansion() {
        let mut source = "value".to_string();
        for _ in 0..=MAX_FORMATTING_TEMPLATE_DEPTH {
            source = format!("\"${{{source}}}\"");
        }
        let mut diagnostics = DiagSink::new();
        assert!(lex_formatting_tokens(
            &source,
            &mut diagnostics,
            MAX_FORMATTING_TEMPLATE_DEPTH * MAX_FORMATTING_TEMPLATE_DEPTH * 16
        )
        .is_none());
    }

    #[test]
    fn formatting_lexer_partitions_adjacent_backticks_without_overlap() {
        let source = "`a`b";
        let mut diagnostics = DiagSink::new();
        let tokens = lex_formatting_tokens(source, &mut diagnostics, 16).unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text(source))
                .collect::<String>(),
            source
        );
        assert!(tokens
            .windows(2)
            .all(|pair| pair[0].span.hi == pair[1].span.lo));
    }

    #[test]
    fn formatting_lexer_reconstructs_malformed_backticks_and_multi_dollar_templates() {
        let source = "val `broken\nval text = $$\"raw=$value; sum=$${left+right}\"";
        let mut diagnostics = DiagSink::new();
        let tokens = lex_formatting_tokens(source, &mut diagnostics, 64).unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text(source))
                .collect::<String>(),
            source
        );
        assert!(tokens.iter().any(|token| {
            token.kind == FormattingTokenKind::Code(TokenKind::Plus) && token.text(source) == "+"
        }));
        assert!(tokens.iter().any(|token| {
            token.kind == FormattingTokenKind::Opaque && token.text(source).contains("raw=$value")
        }));
    }

    #[test]
    fn formatting_lexer_retains_diagnostic_markers_as_exact_boundaries() {
        let source = "listOf(1<!COMMA!>,<!><!OUTER!>call(2)<!>)";
        let mut diagnostics = DiagSink::new();
        let tokens = lex_formatting_tokens(source, &mut diagnostics, 64).unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|token| token.text(source))
                .collect::<String>(),
            source
        );
        assert_eq!(
            tokens
                .iter()
                .filter(|token| token.kind == FormattingTokenKind::MarkerOpen)
                .count(),
            2
        );
        assert_eq!(
            tokens
                .iter()
                .filter(|token| token.kind == FormattingTokenKind::MarkerClose)
                .count(),
            2
        );
    }

    #[test]
    fn a_byte_order_mark_is_skipped_only_at_the_start() {
        let mut diagnostics = DiagSink::new();
        let tokens = lex("\u{feff}val value = 1", &mut diagnostics);
        assert!(!diagnostics.has_errors());
        assert_eq!(
            tokens.first().map(|token| token.kind),
            Some(TokenKind::KwVal)
        );

        let mut diagnostics = DiagSink::new();
        let _tokens = lex("val value = 1\n\u{feff}", &mut diagnostics);
        assert!(diagnostics.has_errors());
    }

    #[test]
    fn ordinary_lexer_skips_a_leading_shebang_and_nests_block_comments() {
        let source = "#!/bin\n/* outer /* inner */ tail */ val value = 1";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let token_text = tokens
            .iter()
            .filter(|token| token.kind != TokenKind::Eof)
            .map(|token| (token.kind, token.text(source)))
            .collect::<Vec<_>>();
        assert_eq!(
            token_text,
            vec![
                (TokenKind::Newline, "\n"),
                (TokenKind::KwVal, "val"),
                (TokenKind::Ident, "value"),
                (TokenKind::Eq, "="),
                (TokenKind::IntLit, "1"),
            ]
        );

        let names = lex_name_tokens(source, &mut diagnostics)
            .into_iter()
            .map(|token| (token.kind, token.text(source)))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                (NameTokenKind::Newline, "\n"),
                (NameTokenKind::Ident, "value"),
            ]
        );
    }

    #[test]
    fn newlines_emitted() {
        let mut d = DiagSink::new();
        let toks = lex("a\nb", &mut d);
        assert!(toks.iter().any(|t| t.kind == TokenKind::Newline));
        assert!(!d.has_errors());
    }

    #[test]
    fn member_call_dotted() {
        use TokenKind::*;
        // `a.toString()` — Dot must not be confused with a double literal.
        assert_eq!(
            kinds("a.toString()"),
            vec![Ident, Dot, Ident, LParen, RParen, Eof]
        );
    }

    #[test]
    fn name_lexer_uses_the_same_identifiers_without_retaining_other_tokens() {
        use NameTokenKind::*;
        let mut diagnostics = DiagSink::new();
        let tokens = lex_name_tokens(
            "package demo\n@Deprecated fun greet(name: String) = \"hi $name\"",
            &mut diagnostics,
        );
        let kinds: Vec<_> = tokens.iter().map(|token| token.kind).collect();
        assert_eq!(
            kinds,
            vec![Package, Ident, Newline, At, Ident, Ident, Ident, Ident, Ident]
        );
        assert!(!diagnostics.has_errors());
        assert!(tokens.len() < lex("fun greet(name: String) = 1", &mut diagnostics).len());
    }

    #[test]
    fn name_lexer_retains_compound_assignment_operators_for_editor_highlighting() {
        let source = "a += b; c -= d; e *= f; g /= h; i %= j";
        let mut diagnostics = DiagSink::new();
        let operators = lex_name_tokens(source, &mut diagnostics)
            .into_iter()
            .filter(|token| token.kind == NameTokenKind::Operator)
            .map(|token| token.text(source))
            .collect::<Vec<_>>();

        assert_eq!(operators, ["+=", "-=", "*=", "/=", "%="]);
        assert!(!diagnostics.has_errors());
    }

    #[test]
    fn unicode_identifiers_keep_utf8_byte_spans_in_full_and_name_lexers() {
        let source = "fun unicode(π: String) = π";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let identifiers = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Ident)
            .map(|token| {
                (
                    token.span,
                    &source[token.span.lo as usize..token.span.hi as usize],
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            identifiers,
            vec![
                (Span::new(4, 11), "unicode"),
                (Span::new(12, 14), "π"),
                (Span::new(16, 22), "String"),
                (Span::new(26, 28), "π"),
            ]
        );
        assert!(!diagnostics.has_errors());

        let names = lex_name_tokens(source, &mut diagnostics);
        assert_eq!(
            names
                .iter()
                .filter(|token| token.kind == NameTokenKind::Ident)
                .map(|token| token.text(source))
                .collect::<Vec<_>>(),
            vec!["unicode", "π", "String", "π"]
        );
        assert!(!diagnostics.has_errors());
    }

    #[test]
    fn unicode_identifiers_follow_kotlin_categories_and_exact_utf8_spans() {
        use TokenKind::*;

        // Arabic-Indic ٢ is Nd and may continue an identifier. Roman Ⅻ is Nl,
        // superscript ² is No, and the combining acute accent is Mn; Kotlin's
        // ordinary identifier grammar admits none of those three categories.
        let source = "π٢ Ⅻ ² a\u{301}";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        assert_eq!(
            tokens
                .iter()
                .map(|token| (token.kind, token.span))
                .collect::<Vec<_>>(),
            vec![
                (Ident, Span::new(0, 4)),
                (Unknown, Span::new(5, 8)),
                (Unknown, Span::new(9, 11)),
                (Ident, Span::new(12, 13)),
                (Unknown, Span::new(13, 15)),
                (Eof, Span::new(15, 15)),
            ]
        );
        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| (diagnostic.span, diagnostic.msg.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (Span::new(5, 8), "unexpected character 'Ⅻ'"),
                (Span::new(9, 11), "unexpected character '²'"),
                (Span::new(13, 15), "unexpected character '\u{301}'"),
            ]
        );
    }

    #[test]
    fn unicode_identifier_categories_are_shared_with_string_templates() {
        let source = "\"value=$π٢\"";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let identifiers = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Ident)
            .map(|token| {
                (
                    token.span,
                    &source[token.span.lo as usize..token.span.hi as usize],
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(identifiers, vec![(Span::new(8, 12), "π٢")]);
        assert!(!diagnostics.has_errors());
    }

    #[test]
    fn multi_dollar_marker_uses_the_end_of_a_dollar_run() {
        use TokenKind::*;

        let source = r#"$$"a$short$$name$$$`when`""#;
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let actual = tokens
            .iter()
            .map(|token| (token.kind, token.text(source)))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                (TemplateStart, "$$\""),
                (StrChunk, "a$short"),
                (Dollar, "$$"),
                (Ident, "name"),
                (StrChunk, "$"),
                (Dollar, "$$"),
                (Ident, "when"),
                (TemplateEnd, ""),
                (Eof, ""),
            ]
        );
        assert!(!diagnostics.has_errors());
    }

    #[test]
    fn raw_template_keeps_quotes_before_the_closing_delimiter() {
        use TokenKind::*;

        let source = "$$\"\"\"[$$name]\"\"\"\"\"";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let actual = tokens
            .iter()
            .map(|token| (token.kind, token.text(source)))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                (RawTemplateStart, "$$\"\"\""),
                (StrChunk, "["),
                (Dollar, "$$"),
                (Ident, "name"),
                (StrChunk, "]\"\""),
                (TemplateEnd, ""),
                (Eof, ""),
            ]
        );
        assert!(!diagnostics.has_errors());
    }

    /// Only import-list positions in the file preamble receive the directive role.
    #[test]
    fn only_a_preamble_import_is_a_directive_name_token() {
        let source = "package p; import q.Semi\nimport q.Shown\nval import = q.import\n";
        let mut diagnostics = DiagSink::new();
        let names = lex_name_tokens(source, &mut diagnostics)
            .into_iter()
            .filter(|token| token.text(source) == "import")
            .map(|token| token.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                NameTokenKind::Import,
                NameTokenKind::Import,
                NameTokenKind::Ident,
                NameTokenKind::Ident,
            ]
        );
        assert!(!diagnostics.has_errors());
    }
}
