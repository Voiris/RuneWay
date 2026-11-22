use std::borrow::Cow;
use std::iter::Peekable;
use std::num::IntErrorKind;
use std::vec::IntoIter;

use runec_ast::SpannedStr;
use runec_ast::ast_type::{GenericArgument, SpannedTypeAnnotation, TypeAnnotation};
use runec_ast::expression::{
    ElseBranch, Expr, FloatSuffix, IfExpr, IntSuffix, PrimitiveValue, SpannedExpr,
};
use runec_ast::operators::{BinaryOp, UnaryOp};
use runec_ast::statement::{
    DestructPattern, FunctionArg, SpannedDestructPattern, SpannedStmt, SpannedStmtBlock, Stmt,
};
use runec_errors::diagnostics::Diagnostic;
use runec_errors::labels::{DiagLabel, DiagNote};
use runec_errors::message::DiagMessage;
use runec_source::byte_pos::BytePos;
use runec_source::source_map::{Source, SourceId, SourceMap};
use runec_source::span;
use runec_source::span::Span;

use crate::lexer::token::{Radix, SpannedToken, Token, token_display};
use crate::parser::pratt;
use crate::parser::result::ParseResult;

macro_rules! expect_token {
    ($self:expr, $expected:pat, $expected_str:expr) => {{
        if let Some(token) = $self.tokens.next() {
            match token.node {
                $expected => Ok(token),
                token => Err(unexpected_token!(token, $expected_str)),
            }
        } else {
            Err($self.unexpected_eof())
        }
    }};

    ($self:expr, $expected:pat, [$($expected_str:expr),*], *) => {{
        if let Some(token) = $self.tokens.next() {
            match token.node {
                $expected => Ok(token),
                token => Err(unexpected_token!(token, [$($expected_str),*], *))
            }
        } else {
            Err($self.unexpected_eof())
        }
    }};
}

macro_rules! unexpected_token {
    ($token:expr, $expected_str:expr) => {{
        InnerParseErr::with_skip(Diagnostic::error(
            DiagMessage::new(
                super::messages::UNEXPECTED_TOKEN,
                &[
                    ("expected", $expected_str),
                    ("got", $token.display())
                ]
            )
        ))
    }};

    ($token:expr, [$($expected_str:expr),*], *) => {{
        InnerParseErr::with_skip(Diagnostic::error(
            DiagMessage::new(
                super::messages::UNEXPECTED_TOKEN,
                &[
                    ("expected", &([$($expected_str),*].join("` or `"))),
                    ("got", $token.display())
                ]
            )
        ))
    }}
}

pub(super) type InnerParserResult<'diag, T> = Result<T, InnerParseErr<'diag>>;

#[derive(Debug)]
pub(super) struct InnerParseErr<'diag> {
    diag: Box<Diagnostic<'diag>>,
    should_skip_until_new_stmt: bool,
}

impl<'diag> InnerParseErr<'diag> {
    fn with_skip(diag: Box<Diagnostic<'diag>>) -> Self {
        Self { diag, should_skip_until_new_stmt: true }
    }

    fn without_skip(diag: Box<Diagnostic<'diag>>) -> Self {
        Self { diag, should_skip_until_new_stmt: false }
    }
}

pub struct Parser<'src, 'diag> {
    tokens: Peekable<IntoIter<SpannedToken<'src>>>,
    pending_generic_closers: Vec<BytePos>,
    source_id: SourceId,
    source_file: &'src Source,
    source_hi: BytePos,
    res: ParseResult<'src, 'diag>,
}

impl<'src, 'diag> Parser<'src, 'diag> {
    pub fn new(
        tokens: Vec<SpannedToken<'src>>,
        source_id: SourceId,
        source_map: &'src SourceMap,
    ) -> Self {
        let source_file = source_map.get_file(&source_id).unwrap();
        Self {
            tokens: tokens.into_iter().peekable(),
            pending_generic_closers: Vec::new(),
            source_id,
            source_hi: BytePos::from_usize(source_file.src().len()),
            source_file,
            res: ParseResult::new(),
        }
    }

    fn unexpected_token(got: &'static str) -> Box<Diagnostic<'diag>> {
        Diagnostic::error(DiagMessage::new(super::messages::UNEXPECTED_TOKEN, &[("token", got)]))
    }

    fn unexpected_eof(&self) -> InnerParseErr<'diag> {
        InnerParseErr::without_skip(Diagnostic::error(DiagMessage::new(
            crate::messages::UNEXPECTED_EOF,
            &[("path", &self.source_file.path().display().to_string())],
        )))
    }

    fn unsupported_syntax(feature: &str, span: Span) -> InnerParseErr<'diag> {
        InnerParseErr::with_skip(
            Diagnostic::error(DiagMessage::new(
                super::messages::UNSUPPORTED_SYNTAX,
                &[("feature", feature)],
            ))
            .add_label(DiagLabel::silent_primary(span)),
        )
    }

    fn peek(&mut self) -> InnerParserResult<'diag, &SpannedToken<'src>> {
        // Keep this as a boolean to avoid overlapping borrows.
        if self.tokens.peek().is_none() {
            Err(self.unexpected_eof())
        } else {
            Ok(self.tokens.peek().unwrap())
        }
    }

    fn bump(&mut self) -> InnerParserResult<'diag, SpannedToken<'src>> {
        self.tokens.next().ok_or_else(|| self.unexpected_eof())
    }

    fn parse_stmt(&mut self) -> InnerParserResult<'diag, SpannedStmt<'src>> {
        let token = self.peek()?;
        match token.node {
            Token::Act => self.parse_act(),
            Token::Let => self.parse_let(),
            Token::If
            | Token::Ident(..)
            | Token::IntLiteral { .. }
            | Token::FloatLiteral { .. }
            | Token::RawStringLiteral(..)
            | Token::StringLiteral(..)
            | Token::CharLiteral(..)
            | Token::Tilde
            | Token::Bang
            | Token::Minus
            | Token::Plus
            | Token::PlusPlus
            | Token::MinusMinus
            | Token::OpenParen
            | Token::OpenBrace
            | Token::OpenBracket
            | Token::True
            | Token::False => {
                let expr = self.parse_expr(0)?;
                let stmt = match self.tokens.peek() {
                    Some(t) if t.node == Token::Semicolon => {
                        let lo = expr.span.lo;
                        let hi = self.bump()?.span.hi;
                        SpannedStmt::new(Stmt::SemiExpr(expr), Span::new(lo, hi, self.source_id))
                    }
                    _ => {
                        let span = expr.span;
                        SpannedStmt::new(Stmt::TailExpr(expr), span)
                    }
                };
                Ok(stmt)
            }
            _ => Err(InnerParseErr::with_skip(Self::unexpected_token(token.node.display()))),
        }
    }

    fn parse_act(&mut self) -> InnerParserResult<'diag, SpannedStmt<'src>> {
        let lo = expect_token!(self, Token::Act, Token::Act.display())?.span.lo;

        let ident = if let Some(token) = self.tokens.next() {
            match token.node {
                Token::Ident(ident) => (ident, token.span),
                _ => return Err(unexpected_token!(token, token_display::IDENTIFIER)),
            }
        } else {
            return Err(self.unexpected_eof());
        };

        expect_token!(self, Token::OpenParen, Token::OpenParen.display())?;
        let mut args = Vec::new();
        let mut args_terminating_hi = None;
        let mut args_lo_opt = None;

        while let Some(token) = self.tokens.peek() {
            args_lo_opt.get_or_insert(token.span.lo);
            match token.node {
                Token::Ident(ident) => {
                    let token = self.tokens.next().unwrap();
                    expect_token!(self, Token::Colon, Token::Colon.display())?;
                    let ty = self.parse_type_annotation()?;
                    args.push(FunctionArg { ident: SpannedStr::new(ident, token.span), ty });
                }
                Token::CloseParen => {
                    let hi = expect_token!(self, Token::CloseParen, Token::CloseParen.display())?
                        .span
                        .hi;
                    args_terminating_hi = Some(hi);
                    break;
                }
                _ => return Err(unexpected_token!(token, token_display::IDENTIFIER)),
            }
            let token = expect_token!(self, Token::CloseParen | Token::Comma, [Token::CloseParen.display(), Token::Comma.display()], *)?;
            if token.node == Token::CloseParen {
                args_terminating_hi = Some(token.span.hi);
                break;
            } else if self.tokens.peek().is_some_and(|t| t.node == Token::CloseParen) {
                args_terminating_hi = Some(self.tokens.next().unwrap().span.hi);
                break;
            }
        }

        if let Some(args_hi) = args_terminating_hi {
            let ret_ty = if self.tokens.peek().is_some_and(|t| t.node == Token::Arrow) {
                self.tokens.next();

                self.parse_type_annotation()?
            } else {
                SpannedTypeAnnotation::new(
                    TypeAnnotation::Unit,
                    Span::new(args_hi, args_hi, self.source_id),
                )
            };

            let stmt_block = self.parse_stmt_block()?;
            let hi = stmt_block.span.hi;

            Ok(SpannedStmt::new(
                Stmt::DefineFunction {
                    ident: SpannedStr::new(ident.0, ident.1),
                    args: args.into_boxed_slice(),
                    ret_ty,
                    body: stmt_block,
                },
                Span::new(lo, hi, self.source_id),
            ))
        } else if let Some(args_lo) = args_lo_opt {
            Err(InnerParseErr::without_skip(
                Diagnostic::error(DiagMessage::new(super::messages::UNTERMINATED_ARGS_BLOCK, &[]))
                    .add_label(DiagLabel::silent_primary(
                        span!(self.source_id => args_lo..self.source_hi),
                    )),
            ))
        } else {
            Err(self.unexpected_eof())
        }
    }

    fn parse_let(&mut self) -> InnerParserResult<'diag, SpannedStmt<'src>> {
        let lo = expect_token!(self, Token::Let, Token::Let.display())?.span.lo;

        let is_mutable = if self.tokens.peek().is_some_and(|t| t.node == Token::Mut) {
            self.tokens.next();
            true
        } else {
            false
        };

        let pattern = self.parse_destruct_pattern()?;

        let ty = if self.tokens.peek().is_some_and(|t| t.node == Token::Colon) {
            self.tokens.next();
            Some(self.parse_type_annotation()?)
        } else {
            None
        };

        let init_expr = if self.tokens.peek().is_some_and(|t| t.node == Token::Eq) {
            self.tokens.next();
            Some(self.parse_expr(0)?)
        } else {
            None
        };

        let hi = expect_token!(self, Token::Semicolon, Token::Semicolon.display())?.span.hi;

        Ok(SpannedStmt::new(
            Stmt::DefineLet { pattern, is_mutable, ty, init_expr },
            Span::new(lo, hi, self.source_id),
        ))
    }

    fn parse_destruct_primary(&mut self) -> InnerParserResult<'diag, SpannedDestructPattern<'src>> {
        let token = expect_token!(self, Token::Ident ( .. ) | Token::OpenParen, [token_display::IDENTIFIER, Token::OpenParen.display()], *)?;
        match token.node {
            Token::Ident(ident) => {
                Ok(SpannedDestructPattern::new(DestructPattern::Ident(ident), token.span))
            }
            Token::OpenParen => {
                let lo = token.span.lo;
                let mut patterns = Vec::new();
                let mut terminating_hi = None;
                while self.tokens.peek().is_some() {
                    let pattern = self.parse_destruct_pattern()?;
                    patterns.push(pattern);
                    let token = expect_token!(self, Token::Comma | Token::CloseParen, [Token::Comma.display(), Token::CloseParen.display()], *)?;
                    if token.node == Token::CloseParen {
                        terminating_hi = Some(token.span.hi);
                        break;
                    }
                }

                if let Some(hi) = terminating_hi {
                    Ok(SpannedDestructPattern::new(
                        DestructPattern::Tuple(patterns.into_boxed_slice()),
                        Span::new(lo, hi, self.source_id),
                    ))
                } else {
                    Err(self.unexpected_eof())
                }
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn parse_destruct_pattern(
        &mut self,
    ) -> InnerParserResult<'diag, SpannedDestructPattern<'src>> {
        let mut pat = self.parse_destruct_primary()?;
        while let Some(token) = self.tokens.peek() {
            match token.node {
                Token::Dot => {
                    self.tokens.next();
                    let token = expect_token!(self, Token::Ident(..), token_display::IDENTIFIER)?;
                    let Token::Ident(attr) = token.node else { unreachable!() };
                    let span = Span::new(pat.span.lo, token.span.hi, self.source_id);
                    pat = SpannedDestructPattern::new(
                        DestructPattern::AttributeAccess {
                            pattern: Box::new(pat),
                            attribute: SpannedStr::new(attr, token.span),
                        },
                        span,
                    );
                }
                _ => break,
            }
        }
        Ok(pat)
    }

    fn parse_type_primary(&mut self) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        if let Some(token) = self.tokens.next() {
            let lo = token.span.lo;
            match &token.node {
                Token::Ident(ident) => Ok(SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident(ident),
                    Span::new(lo, token.span.hi, self.source_id),
                )),
                Token::OpenParen => {
                    let mut items = Vec::new();
                    let mut terminating_hi = None;
                    while let Some(token) = self.tokens.peek() {
                        if token.node == Token::CloseParen {
                            terminating_hi = Some(token.span.hi);
                            self.tokens.next();
                            break;
                        }
                        items.push(self.parse_type_annotation()?);
                        if self.tokens.peek().is_some_and(|t| t.node == Token::Comma) {
                            self.tokens.next();
                        }
                    }
                    if let Some(hi) = terminating_hi {
                        Ok(SpannedTypeAnnotation::new(
                            {
                                if items.is_empty() {
                                    TypeAnnotation::Unit
                                } else {
                                    TypeAnnotation::Tuple(items.into_boxed_slice())
                                }
                            },
                            Span::new(lo, hi, self.source_id),
                        ))
                    } else {
                        Err(InnerParseErr::without_skip(
                            Diagnostic::error(DiagMessage::new(
                                super::messages::UNTERMINATED_TUPLE_TYPE_ANNOTATION,
                                &[],
                            ))
                            .add_label(DiagLabel::silent_primary(
                                span!(self.source_id => lo..self.source_hi),
                            )),
                        ))
                    }
                }
                _ => {
                    // TODO: Replace this diagnostic with support for the remaining type syntax.
                    Err(Self::unsupported_syntax("type annotation", token.span))
                }
            }
        } else {
            Err(self.unexpected_eof())
        }
    }

    fn parse_array_type_postfix(
        &mut self,
        ty: SpannedTypeAnnotation<'src>,
    ) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        expect_token!(self, Token::OpenBracket, Token::OpenBracket.display())?;

        let length = self.parse_expr(0)?;

        let hi = expect_token!(self, Token::CloseBracket, Token::CloseBracket.display())?.span.hi;
        let lo = ty.span.lo;

        Ok(SpannedTypeAnnotation::new(
            TypeAnnotation::Array { item: Box::new(ty), length },
            Span::new(lo, hi, self.source_id),
        ))
    }

    fn parse_generic_type_annotation(
        &mut self,
        ty: SpannedTypeAnnotation<'src>,
    ) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        expect_token!(self, Token::Lt, Token::Lt.display())?;
        let lo = ty.span.lo;
        let mut args = Vec::new();

        loop {
            if let Some(hi) = self.take_generic_closer() {
                return Ok(SpannedTypeAnnotation::new(
                    TypeAnnotation::Generic { ty: Box::new(ty), args: args.into_boxed_slice() },
                    Span::new(lo, hi, self.source_id),
                ));
            }

            if self.tokens.peek().is_none() {
                return Err(InnerParseErr::without_skip(
                    Diagnostic::error(DiagMessage::new(super::messages::UNTERMINATED_GENERIC, &[]))
                        .add_label(DiagLabel::silent_primary(Span::new(
                            lo,
                            self.source_hi,
                            self.source_id,
                        ))),
                ));
            }

            args.push(self.parse_generic_argument()?);
            if self.tokens.peek().is_some_and(|token| token.node == Token::Comma) {
                self.tokens.next();
            } else if self.peek_generic_closer() {
                continue;
            } else {
                let token = self.bump()?;
                return Err(unexpected_token!(
                    token,
                    [Token::Comma.display(), Token::Gt.display()],
                    *
                ));
            }
        }
    }

    fn parse_generic_argument(&mut self) -> InnerParserResult<'diag, GenericArgument<'src>> {
        match self.tokens.peek().map(|token| &token.node) {
            Some(Token::Ident(_)) => {
                let token = self.bump()?;
                let Token::Ident(name) = token.node else { unreachable!() };
                if self
                    .tokens
                    .peek()
                    .is_some_and(|next| matches!(next.node, Token::Lt | Token::OpenBracket))
                {
                    let ty = SpannedTypeAnnotation::new(TypeAnnotation::Ident(name), token.span);
                    Ok(GenericArgument::Type(self.parse_type_secondary(ty, true)?))
                } else if self.peek_generic_closer()
                    || self.tokens.peek().is_some_and(|next| next.node == Token::Comma)
                {
                    Ok(GenericArgument::Unresolved(SpannedStr::new(name, token.span)))
                } else {
                    let lhs = SpannedExpr::new(Expr::Ident(name), token.span);
                    Ok(GenericArgument::Expr(self.parse_expr_from_lhs(
                        lhs,
                        pratt::lbp(&Token::Gt) + 1,
                        None,
                    )?))
                }
            }
            Some(Token::OpenParen) => Ok(GenericArgument::Type(self.parse_type_annotation()?)),
            _ => Ok(GenericArgument::Expr(self.parse_expr(pratt::lbp(&Token::Gt) + 1)?)),
        }
    }

    fn peek_generic_closer(&mut self) -> bool {
        !self.pending_generic_closers.is_empty()
            || self.tokens.peek().is_some_and(|token| matches!(token.node, Token::Gt | Token::Shr))
    }

    fn take_generic_closer(&mut self) -> Option<BytePos> {
        if let Some(hi) = self.pending_generic_closers.pop() {
            return Some(hi);
        }
        if self.tokens.peek().is_some_and(|token| token.node == Token::Gt) {
            return self.tokens.next().map(|token| token.span.hi);
        }
        if self.tokens.peek().is_some_and(|token| token.node == Token::Shr) {
            let token = self.tokens.next().expect("peeked generic closer");
            self.pending_generic_closers.push(token.span.hi);
            return Some(token.span.lo + 1);
        }
        None
    }

    pub(super) fn parse_type_annotation(
        &mut self,
    ) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        let ty = self.parse_type_primary()?;
        self.parse_type_secondary(ty, true)
    }

    fn parse_path_type_annotation(
        &mut self,
        ty: SpannedTypeAnnotation<'src>,
    ) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        let mut path = vec![ty];
        while let Some(token) = self.tokens.peek() {
            if token.node == Token::DColon {
                self.tokens.next();
                let ty = self.parse_type_primary()?;
                let ty = self.parse_type_secondary(ty, false)?;
                path.push(ty)
            } else {
                break;
            }
        }
        // SAFETY: `path` always has more than 2 elements
        let lo = path.first().unwrap().span.lo;
        let hi = path.last().unwrap().span.hi;
        Ok(SpannedTypeAnnotation::new(
            TypeAnnotation::Path { from_root: false, path: path.into_boxed_slice() },
            Span::new(lo, hi, self.source_id),
        ))
    }

    fn parse_type_secondary(
        &mut self,
        mut ty: SpannedTypeAnnotation<'src>,
        parse_path: bool,
    ) -> InnerParserResult<'diag, SpannedTypeAnnotation<'src>> {
        loop {
            match self.tokens.peek().map(|t| &t.node) {
                Some(Token::OpenBracket) => ty = self.parse_array_type_postfix(ty)?,
                Some(Token::Lt) => ty = self.parse_generic_type_annotation(ty)?,
                Some(Token::DColon) if !parse_path => ty = self.parse_path_type_annotation(ty)?,
                _ => break,
            }
        }

        Ok(ty)
    }

    fn parse_stmt_block(&mut self) -> InnerParserResult<'diag, SpannedStmtBlock<'src>> {
        let lo = expect_token!(self, Token::OpenBrace, Token::OpenBrace.display())?.span.lo;

        let mut stmts = Vec::new();
        let mut terminated = false;
        let mut hi_opt = None;

        while let Some(token) = self.tokens.peek() {
            match token.node {
                Token::CloseBrace => {
                    hi_opt = Some(self.tokens.next().unwrap().span.hi);
                    terminated = true;
                    break;
                }
                _ => stmts.push(self.parse_stmt()?),
            }
        }

        if !terminated {
            return Err(InnerParseErr::without_skip(
                Diagnostic::error(DiagMessage::new(super::messages::UNTERMINATED_CODE_BLOCK, &[]))
                    .add_label(DiagLabel::silent_primary(
                        span!(self.source_id => lo..self.source_hi),
                    )),
            ));
        }

        Ok(SpannedStmtBlock::new(
            stmts.into_boxed_slice(),
            Span::new(lo, hi_opt.unwrap(), self.source_id),
        ))
    }

    fn parse_comma_sep_exprs(
        &mut self,
        closing: Token<'src>,
        unterminated_msg: &'static str,
        lo: BytePos,
        first: Option<SpannedExpr<'src>>,
    ) -> InnerParserResult<'diag, (Vec<SpannedExpr<'src>>, BytePos)> {
        let mut exprs = first.map_or_else(Vec::new, |e| vec![e]);
        loop {
            if self.tokens.peek().is_some_and(|t| t.node == closing) {
                let hi = self.bump()?.span.hi;
                return Ok((exprs, hi));
            }
            if self.tokens.peek().is_none() {
                break;
            }
            exprs.push(self.parse_expr(0)?);
            if self.tokens.peek().is_some_and(|t| t.node == Token::Comma) {
                self.tokens.next();
            }
        }
        Err(InnerParseErr::without_skip(
            Diagnostic::error(DiagMessage::new(unterminated_msg, &[])).add_label(
                DiagLabel::silent_primary(Span::new(lo, self.source_hi, self.source_id)),
            ),
        ))
    }

    fn parse_if_expr(&mut self) -> InnerParserResult<'diag, SpannedExpr<'src>> {
        let lo = expect_token!(self, Token::If, Token::If.display())?.span.lo;
        let cond = self.parse_expr_until(0, Some(&Token::OpenBrace))?;
        let then = self.parse_stmt_block()?;
        let mut hi = then.span.hi;

        let else_ = if self.tokens.peek().is_some_and(|token| token.node == Token::Else) {
            self.tokens.next();
            match self.tokens.peek().map(|token| &token.node) {
                Some(Token::OpenBrace) => {
                    let block = self.parse_stmt_block()?;
                    hi = block.span.hi;
                    Some(ElseBranch::Block(block.node))
                }
                Some(Token::If) => {
                    let nested = self.parse_if_expr()?;
                    hi = nested.span.hi;
                    let Expr::If(nested) = nested.node else { unreachable!() };
                    Some(ElseBranch::If(Box::new(nested)))
                }
                Some(token) => {
                    return Err(unexpected_token!(
                        token,
                        [Token::If.display(), Token::OpenBrace.display()],
                        *
                    ));
                }
                None => return Err(self.unexpected_eof()),
            }
        } else {
            None
        };

        Ok(SpannedExpr::new(
            Expr::If(IfExpr { cond: Box::new(cond), then: then.node, else_ }),
            Span::new(lo, hi, self.source_id),
        ))
    }

    fn parse_expr(&mut self, min_bp: u8) -> InnerParserResult<'diag, SpannedExpr<'src>> {
        self.parse_expr_until(min_bp, None)
    }

    pub(super) fn parse_expr_until(
        &mut self,
        min_bp: u8,
        terminator: Option<&Token<'src>>,
    ) -> InnerParserResult<'diag, SpannedExpr<'src>> {
        let lhs = {
            let token = self.peek()?;
            match token.node {
                Token::If => self.parse_if_expr()?,
                Token::Ident(ident) => {
                    let token = self.bump()?;
                    SpannedExpr::new(Expr::Ident(ident), token.span)
                }
                Token::True
                | Token::False
                | Token::CharLiteral(..)
                | Token::IntLiteral { .. }
                | Token::FloatLiteral { .. }
                | Token::StringLiteral(..)
                | Token::RawStringLiteral(..) => {
                    let token = self.bump()?;
                    let span = token.span;
                    // SAFETY: all Option variants are handled by match
                    let primitive_value =
                        unsafe { Self::parse_primitive(token)?.unwrap_unchecked() };
                    SpannedExpr::new(Expr::Primitive(primitive_value), span)
                }
                Token::Bang
                | Token::Tilde
                | Token::Plus
                | Token::Minus
                | Token::PlusPlus
                | Token::MinusMinus => {
                    let token = self.bump()?;
                    let op = match token.node {
                        Token::Minus => UnaryOp::Neg,
                        Token::Plus => UnaryOp::Pos,
                        Token::Bang => UnaryOp::Not,
                        Token::Tilde => UnaryOp::BitNot,
                        Token::PlusPlus => UnaryOp::PrefInc,
                        Token::MinusMinus => UnaryOp::PrefDec,
                        _ => unreachable!(),
                    };
                    let operand = self.parse_expr_until(pratt::rbp(&token.node), terminator)?;
                    let hi = operand.span.hi;

                    SpannedExpr::new(
                        Expr::Unary { op, operand: Box::new(operand) },
                        Span::new(token.span.lo, hi, self.source_id),
                    )
                }
                Token::OpenParen => {
                    let lo = self.bump()?.span.lo;
                    let expr = self.parse_expr(0)?;
                    if self.tokens.peek().is_some_and(|t| t.node == Token::Comma) {
                        self.tokens.next();
                        let (exprs, hi) = self.parse_comma_sep_exprs(
                            Token::CloseParen,
                            super::messages::UNTERMINATED_TUPLE,
                            lo,
                            Some(expr),
                        )?;
                        SpannedExpr::new(
                            Expr::Tuple(exprs.into_boxed_slice()),
                            Span::new(lo, hi, self.source_id),
                        )
                    } else {
                        expect_token!(self, Token::CloseParen, Token::CloseParen.display())?;
                        expr
                    }
                }
                Token::OpenBrace => {
                    let stmt_block = self.parse_stmt_block()?;
                    let span = stmt_block.span;
                    SpannedExpr::new(Expr::Block(stmt_block), span)
                }
                Token::OpenBracket => {
                    let lo = self.bump()?.span.lo;
                    let expr = self.parse_expr(0)?;
                    match self.tokens.peek() {
                        Some(spanned_token) => match spanned_token.node {
                            Token::Comma => {
                                self.tokens.next();
                                let (exprs, hi) = self.parse_comma_sep_exprs(
                                    Token::CloseBracket,
                                    super::messages::UNTERMINATED_ARRAY,
                                    lo,
                                    Some(expr),
                                )?;
                                SpannedExpr::new(
                                    Expr::FullyDefinedArray(exprs.into_boxed_slice()),
                                    Span::new(lo, hi, self.source_id),
                                )
                            }
                            Token::Semicolon => {
                                self.tokens.next();
                                let count = self.parse_expr(0)?;
                                let hi = expect_token!(
                                    self,
                                    Token::CloseBracket,
                                    Token::CloseBracket.display()
                                )?
                                .span
                                .hi;
                                SpannedExpr::new(
                                    Expr::RepeatingArray {
                                        value: Box::new(expr),
                                        count: Box::new(count),
                                    },
                                    Span::new(lo, hi, self.source_id),
                                )
                            }
                            _ => {
                                return Err(
                                    unexpected_token!(spanned_token.node, [Token::Comma.display(), Token::Semicolon.display()], *),
                                );
                            }
                        },
                        None => {
                            return Err(InnerParseErr::without_skip(
                                Diagnostic::error(DiagMessage::new(
                                    super::messages::UNTERMINATED_ARRAY,
                                    &[],
                                ))
                                .add_label(
                                    DiagLabel::silent_primary(
                                        span!(self.source_id => lo..self.source_hi),
                                    ),
                                ),
                            ));
                        }
                    }
                }
                _ => {
                    return Err(InnerParseErr::with_skip(Self::unexpected_token(
                        token.node.display(),
                    )));
                }
            }
        };

        self.parse_expr_from_lhs(lhs, min_bp, terminator)
    }

    fn parse_expr_from_lhs(
        &mut self,
        mut lhs: SpannedExpr<'src>,
        min_bp: u8,
        terminator: Option<&Token<'src>>,
    ) -> InnerParserResult<'diag, SpannedExpr<'src>> {
        while let Some(op_token) = self.tokens.peek() {
            if terminator.is_some_and(|terminator| terminator == &op_token.node) {
                break;
            }

            let op_lbp = pratt::lbp(&op_token.node);
            if op_lbp < min_bp {
                break;
            }

            match op_token.node {
                Token::Plus
                | Token::Minus
                | Token::Star
                | Token::Slash
                | Token::Percent
                | Token::Shl
                | Token::Shr
                | Token::EqEq
                | Token::Ne
                | Token::Lt
                | Token::Le
                | Token::Gt
                | Token::Ge
                | Token::AndAnd
                | Token::OrOr
                | Token::And
                | Token::Or
                | Token::Caret => {
                    let op = match op_token.node {
                        Token::Plus => BinaryOp::Add,
                        Token::Minus => BinaryOp::Sub,
                        Token::Star => BinaryOp::Mul,
                        Token::Slash => BinaryOp::Div,
                        Token::Percent => BinaryOp::Rem,
                        Token::Shl => BinaryOp::Shl,
                        Token::Shr => BinaryOp::Shr,
                        Token::EqEq => BinaryOp::Eq,
                        Token::Ne => BinaryOp::Ne,
                        Token::Lt => BinaryOp::Lt,
                        Token::Le => BinaryOp::Le,
                        Token::Gt => BinaryOp::Gt,
                        Token::Ge => BinaryOp::Ge,
                        Token::AndAnd => BinaryOp::And,
                        Token::OrOr => BinaryOp::Or,
                        Token::And => BinaryOp::BitAnd,
                        Token::Or => BinaryOp::BitOr,
                        Token::Caret => BinaryOp::BitXor,
                        _ => unreachable!(),
                    };
                    self.tokens.next();
                    let rhs = self.parse_expr_until(op_lbp + 1, terminator)?;
                    let lo = lhs.span.lo;
                    let hi = rhs.span.hi;
                    lhs = SpannedExpr::new(
                        Expr::Binary { lhs: Box::new(lhs), op, rhs: Box::new(rhs) },
                        Span::new(lo, hi, self.source_id),
                    );
                }
                Token::PlusPlus | Token::MinusMinus => {
                    let op = match op_token.node {
                        Token::PlusPlus => UnaryOp::PostInc,
                        Token::MinusMinus => UnaryOp::PostDec,
                        _ => unreachable!(),
                    };
                    let lo = lhs.span.lo;
                    let hi = op_token.span.hi;
                    self.tokens.next();
                    lhs = SpannedExpr::new(
                        Expr::Unary { operand: Box::new(lhs), op },
                        Span::new(lo, hi, self.source_id),
                    );
                }
                Token::OpenParen => {
                    self.tokens.next();
                    let lo = lhs.span.lo;
                    let (args, hi) = self.parse_comma_sep_exprs(
                        Token::CloseParen,
                        super::messages::UNTERMINATED_ARGS_BLOCK,
                        lo,
                        None,
                    )?;
                    lhs = SpannedExpr::new(
                        Expr::Call { callee: Box::new(lhs), args: args.into_boxed_slice() },
                        Span::new(lo, hi, self.source_id),
                    );
                }
                Token::Dot => {
                    self.tokens.next();
                    let ident_token =
                        expect_token!(self, Token::Ident(..), token_display::IDENTIFIER)?;
                    let span = ident_token.span;
                    let lo = lhs.span.lo;
                    let hi = ident_token.span.hi;
                    let Token::Ident(ident) = ident_token.node else { unreachable!() };
                    lhs = SpannedExpr::new(
                        Expr::AttributeAccess {
                            value: Box::new(lhs),
                            name: SpannedStr::new(ident, span),
                        },
                        Span::new(lo, hi, self.source_id),
                    )
                }
                Token::DColon => {
                    self.tokens.next();
                    let segment = expect_token!(self, Token::Ident(..), token_display::IDENTIFIER)?;
                    let segment_span = segment.span;
                    let Token::Ident(name) = segment.node else { unreachable!() };
                    let lo = lhs.span.lo;
                    let mut segments = match lhs.node {
                        Expr::Ident(name) => vec![SpannedStr::new(name, lhs.span)],
                        Expr::Path(segments) => segments.into_vec(),
                        _ => {
                            return Err(Self::unsupported_syntax("path expression base", lhs.span));
                        }
                    };
                    segments.push(SpannedStr::new(name, segment_span));
                    lhs = SpannedExpr::new(
                        Expr::Path(segments.into_boxed_slice()),
                        Span::new(lo, segment_span.hi, self.source_id),
                    );
                }
                Token::OpenBracket => {
                    // TODO: Replace this diagnostic with index expression parsing support.
                    return Err(Self::unsupported_syntax("index expression", op_token.span));
                }
                Token::OpenBrace => {
                    // TODO: Replace this diagnostic with struct expression parsing support.
                    return Err(Self::unsupported_syntax("struct expression", op_token.span));
                }
                Token::As => {
                    self.tokens.next();
                    let ty = self.parse_type_annotation()?;
                    let span = Span::new(lhs.span.lo, ty.span.hi, self.source_id);
                    lhs = SpannedExpr::new(
                        Expr::TypeCast { from: Box::new(lhs), ty: Box::new(ty) },
                        span,
                    )
                }
                _ => break,
            }
        }

        Ok(lhs)
    }

    fn parse_int(
        digits: &'src str,
        radix: Radix,
        suffix_opt: Option<&'src str>,
        span: Span,
    ) -> InnerParserResult<'diag, PrimitiveValue<'src>> {
        match u128::from_str_radix(digits, radix as u32) {
            Ok(value) => {
                let suffix = match suffix_opt {
                    Some(suffix) => Some(IntSuffix::from_str(suffix).ok_or_else(|| {
                        InnerParseErr::with_skip(
                            Diagnostic::error(DiagMessage::new(
                                super::messages::UNSUPPORTED_SUFFIX,
                                &[],
                            ))
                            .add_label(DiagLabel::silent_primary(span)),
                        )
                    })?),
                    None => None,
                };
                Ok(PrimitiveValue::Int { value, suffix })
            }

            Err(err) => match err.kind() {
                IntErrorKind::PosOverflow => Err(InnerParseErr::with_skip(
                    Diagnostic::error(DiagMessage::new(
                        super::messages::INTEGER_LITERAL_IS_TOO_LARGE,
                        &[],
                    ))
                    .add_label(DiagLabel::silent_primary(span))
                    .set_note(DiagNote::new(
                        super::messages::INTEGER_LITERAL_VALUE_EXCEEDS_LIMIT,
                        &[],
                    )),
                )),
                IntErrorKind::Empty => unreachable!(),
                IntErrorKind::NegOverflow => unreachable!(),
                IntErrorKind::InvalidDigit => unreachable!(),
                IntErrorKind::Zero => unreachable!(),
                _ => unreachable!(),
            },
        }
    }

    fn parse_float(
        literal: &'src str,
        suffix_opt: Option<&'src str>,
        span: Span,
    ) -> InnerParserResult<'diag, PrimitiveValue<'src>> {
        match literal.parse::<f64>() {
            Ok(value) => {
                let suffix = match suffix_opt {
                    Some(suffix) => Some(FloatSuffix::from_str(suffix).ok_or_else(|| {
                        InnerParseErr::with_skip(
                            Diagnostic::error(DiagMessage::new(
                                super::messages::UNSUPPORTED_SUFFIX,
                                &[],
                            ))
                            .add_label(DiagLabel::silent_primary(span))
                            .set_note(DiagNote::new(
                                super::messages::SUPPORTED_SUFFIXES_FLOAT,
                                &[],
                            )),
                        )
                    })?),
                    None => None,
                };
                Ok(PrimitiveValue::Float { value, suffix })
            }
            Err(_) => Err(InnerParseErr::with_skip(
                Diagnostic::error(DiagMessage::new(
                    super::messages::UNABLE_TO_PARSE_FLOAT_NUMBER,
                    &[],
                ))
                .add_label(DiagLabel::silent_primary(span)),
            )),
        }
    }

    fn parse_primitive(
        token: SpannedToken<'src>,
    ) -> InnerParserResult<'diag, Option<PrimitiveValue<'src>>> {
        Ok(Some(match token.node {
            Token::IntLiteral { digits, radix, suffix } => {
                Self::parse_int(digits, radix, suffix, token.span)?
            }
            Token::FloatLiteral { literal, suffix } => {
                Self::parse_float(literal, suffix, token.span)?
            }
            Token::True => PrimitiveValue::True,
            Token::False => PrimitiveValue::False,
            Token::CharLiteral(char) => PrimitiveValue::Char(char),
            Token::StringLiteral(string) => PrimitiveValue::String(Cow::Owned(string)),
            Token::RawStringLiteral(string_ref) => {
                PrimitiveValue::String(Cow::Borrowed(string_ref))
            }
            _ => return Ok(None),
        }))
    }

    pub fn parse_full(mut self) -> ParseResult<'src, 'diag> {
        while self.tokens.peek().is_some() {
            let stmt_res = self.parse_stmt();
            match stmt_res {
                Ok(stmt) => self.res.stmts.push(stmt),
                Err(err) => {
                    self.res.diags.push(*err.diag);
                    if err.should_skip_until_new_stmt {
                        for token in self.tokens.by_ref() {
                            match token.node {
                                Token::Semicolon | Token::CloseBrace => break,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        self.res
    }
}
