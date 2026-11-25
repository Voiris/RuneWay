use std::borrow::Cow;

use runec_ast::expression::{FloatSuffix, IntSuffix};
use runec_source::span::Spanned;

use crate::path::HirPath;
use crate::resolution::Res;
use crate::statement::HirBlock;

#[derive(Debug, PartialEq)]
pub enum HirExpr<'src> {
    Error,
    Literal(HirLiteral<'src>),

    /// A path that has not been processed by name resolution yet.
    Path(HirPath<'src>),

    /// A value namespace path filled in by name resolution.
    Resolved(Res),

    Call {
        callee: Box<SpannedHirExpr<'src>>,
        args: Box<[SpannedHirExpr<'src>]>,
    },

    Binary {
        lhs: Box<SpannedHirExpr<'src>>,
        rhs: Box<SpannedHirExpr<'src>>,
        op: HirBinaryOp,
    },

    If(HirIfExpr<'src>),

    Block(HirBlock<'src>),
}

pub type SpannedHirExpr<'src> = Spanned<HirExpr<'src>>;

#[derive(Debug, PartialEq)]
pub struct HirIfExpr<'src> {
    pub cond: Box<SpannedHirExpr<'src>>,
    pub then: HirBlock<'src>,
    pub else_: Option<HirElseBranch<'src>>,
}

#[derive(Debug, PartialEq)]
pub enum HirElseBranch<'src> {
    Block(HirBlock<'src>),
    If(Box<HirIfExpr<'src>>),
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum HirBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitOr,
    BitAnd,
    BitXor,
    Shl,
    Shr,
}

#[derive(Debug, PartialEq)]
pub enum HirLiteral<'src> {
    Int { value: u128, suffix: Option<IntSuffix> },
    Float { value: f64, suffix: Option<FloatSuffix> },
    Bool(bool),
    Char(char),
    Str(Cow<'src, str>),
}

#[cfg(test)]
mod tests {
    use runec_source::byte_pos::BytePos;
    use runec_source::source_map::SourceId;
    use runec_source::span::{Span, Spanned};

    use super::{HirElseBranch, HirExpr, HirIfExpr, HirLiteral};
    use crate::statement::HirBlock;

    fn span(lo: usize, hi: usize) -> Span {
        Span::new(BytePos::from_usize(lo), BytePos::from_usize(hi), SourceId::from_usize(0))
    }

    fn block(lo: usize, hi: usize, value: u128) -> HirBlock<'static> {
        HirBlock {
            stmts: Box::new([]),
            tail: Some(Box::new(Spanned::new(
                HirExpr::Literal(HirLiteral::Int { value, suffix: None }),
                span(lo + 2, hi - 2),
            ))),
            span: span(lo, hi),
        }
    }

    #[test]
    fn represents_nested_conditional_branches() {
        let nested = HirIfExpr {
            cond: Box::new(Spanned::new(HirExpr::Literal(HirLiteral::Bool(false)), span(20, 25))),
            then: block(26, 31, 2),
            else_: Some(HirElseBranch::Block(block(37, 42, 3))),
        };
        let conditional = HirIfExpr {
            cond: Box::new(Spanned::new(HirExpr::Literal(HirLiteral::Bool(true)), span(3, 7))),
            then: block(8, 13, 1),
            else_: Some(HirElseBranch::If(Box::new(nested))),
        };

        assert_eq!(conditional.then.span, span(8, 13));
        assert!(matches!(conditional.else_, Some(HirElseBranch::If(_))));
    }
}
