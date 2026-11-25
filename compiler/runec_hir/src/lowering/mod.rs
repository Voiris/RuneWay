use runec_ast::SpannedStr;
use runec_ast::ast_type::{SpannedTypeAnnotation, TypeAnnotation};
use runec_ast::expression::{ElseBranch, Expr, IfExpr, PrimitiveValue, SpannedExpr};
use runec_ast::operators::BinaryOp;
use runec_ast::statement::{DestructPattern, SpannedStmt, SpannedStmtBlock, Stmt};
use runec_errors::diagnostics::Diagnostic;
use runec_errors::labels::DiagLabel;
use runec_errors::message::DiagMessage;
use runec_source::span::{Span, Spanned};

use crate::expression::{
    HirBinaryOp, HirElseBranch, HirExpr, HirIfExpr, HirLiteral, SpannedHirExpr,
};
use crate::item::{HirFunction, HirFunctionParam, HirItem};
use crate::map::HirMap;
use crate::path::{HirPath, HirPathSegment};
use crate::statement::{HirBlock, HirStmt};
use crate::ty::{HirType, SpannedHirType};

pub struct HirLowerResult<'src, 'diag> {
    pub map: HirMap<'src>,
    pub diags: Vec<Diagnostic<'diag>>,
}

impl<'src, 'diag> HirLowerResult<'src, 'diag> {
    pub fn new() -> Self {
        Self { map: HirMap::new(), diags: Vec::new() }
    }
}

pub struct HirLowerer<'src, 'diag> {
    res: HirLowerResult<'src, 'diag>,
}

impl<'src, 'diag> HirLowerer<'src, 'diag> {
    pub fn new() -> Self {
        Self { res: HirLowerResult::new() }
    }

    pub fn lower(mut self, stmts: &[SpannedStmt<'src>]) -> HirLowerResult<'src, 'diag> {
        for stmt in stmts {
            self.lower_top_stmt(stmt);
        }
        self.res
    }

    // ---- top-level items ----

    fn lower_top_stmt(&mut self, stmt: &SpannedStmt<'src>) {
        match &stmt.node {
            Stmt::DefineFunction { ident, args, ret_ty, body } => {
                let id = self.res.map.reserve_id();
                let params: Box<[_]> = args
                    .iter()
                    .map(|a| {
                        let ty = self.lower_type(&a.ty);
                        HirFunctionParam {
                            name: SpannedStr::new(a.ident.node, a.ident.span),
                            ty,
                            span: a.ident.span,
                        }
                    })
                    .collect();
                let ret_ty = self.lower_type(ret_ty);
                let body = self.lower_block(body);
                self.res.map.push(HirItem::Function(HirFunction {
                    id,
                    name: SpannedStr::new(ident.node, ident.span),
                    params,
                    ret_ty,
                    body,
                    span: stmt.span,
                }));
            }
            Stmt::DefineLet { .. }
            | Stmt::DefineConst { .. }
            | Stmt::Assign { .. }
            | Stmt::SemiExpr(_)
            | Stmt::TailExpr(_) => self.push_unsupported("top-level statement", stmt.span),
        }
    }

    // ---- blocks & statements ----

    fn lower_block(&mut self, block: &SpannedStmtBlock<'src>) -> HirBlock<'src> {
        let mut stmts = Vec::with_capacity(block.node.len());
        let mut tail: Option<Box<SpannedHirExpr<'src>>> = None;

        for (i, s) in block.node.iter().enumerate() {
            let is_last = i + 1 == block.node.len();
            match &s.node {
                Stmt::TailExpr(e) if is_last => {
                    tail = Some(Box::new(self.lower_expr(e)));
                }
                Stmt::SemiExpr(e) | Stmt::TailExpr(e) => {
                    stmts.push(HirStmt::Expr(self.lower_expr(e)));
                }
                Stmt::DefineLet { pattern, is_mutable, ty, init_expr } => {
                    let name = match &pattern.node {
                        DestructPattern::Ident(n) => SpannedStr::new(n, pattern.span),
                        DestructPattern::Tuple(_) | DestructPattern::AttributeAccess { .. } => {
                            self.push_unsupported("let destructuring", pattern.span);
                            continue;
                        }
                    };
                    let ty = ty.as_ref().map(|t| self.lower_type(t));
                    let init = init_expr.as_ref().map(|e| self.lower_expr(e));
                    stmts.push(HirStmt::Let {
                        local: None,
                        name,
                        is_mutable: *is_mutable,
                        ty,
                        init,
                        span: s.span,
                    });
                }
                Stmt::DefineFunction { .. } | Stmt::DefineConst { .. } | Stmt::Assign { .. } => {
                    self.push_unsupported("nested definition or assignment", s.span);
                }
            }
        }

        HirBlock { stmts: stmts.into_boxed_slice(), tail, span: block.span }
    }

    // ---- expressions ----

    fn lower_expr(&mut self, expr: &SpannedExpr<'src>) -> SpannedHirExpr<'src> {
        let hir = match &expr.node {
            Expr::Primitive(p) => HirExpr::Literal(Self::lower_literal(p)),

            Expr::Ident(name) => HirExpr::Path(HirPath {
                from_root: false,
                segments: Box::new([HirPathSegment {
                    name: SpannedStr::new(name, expr.span),
                    generics: None,
                    span: expr.span,
                }]),
                span: expr.span,
            }),

            Expr::Path(segments) => {
                let segments: Box<[_]> = segments
                    .iter()
                    .map(|s| HirPathSegment {
                        name: SpannedStr::new(s.node, s.span),
                        generics: None,
                        span: s.span,
                    })
                    .collect();
                HirExpr::Path(HirPath { from_root: false, segments, span: expr.span })
            }

            Expr::Call { callee, args } => HirExpr::Call {
                callee: Box::new(self.lower_expr(callee)),
                args: args.iter().map(|a| self.lower_expr(a)).collect(),
            },

            Expr::Binary { lhs, rhs, op } => HirExpr::Binary {
                lhs: Box::new(self.lower_expr(lhs)),
                rhs: Box::new(self.lower_expr(rhs)),
                op: Self::lower_binary_op(op),
            },

            Expr::If(if_expr) => HirExpr::If(self.lower_if_expr(if_expr)),

            Expr::Block(b) => HirExpr::Block(self.lower_block(b)),

            Expr::TypeCast { .. }
            | Expr::Unary { .. }
            | Expr::Tuple(_)
            | Expr::FullyDefinedArray(_)
            | Expr::RepeatingArray { .. }
            | Expr::Deref(_)
            | Expr::AttributeAccess { .. } => {
                self.push_unsupported("expression", expr.span);
                HirExpr::Error
            }
        };
        Spanned::new(hir, expr.span)
    }

    fn lower_if_expr(&mut self, if_expr: &IfExpr<'src>) -> HirIfExpr<'src> {
        let else_ = if_expr.else_.as_ref().map(|branch| match branch {
            ElseBranch::Block(block) => HirElseBranch::Block(self.lower_block(block)),
            ElseBranch::If(if_expr) => HirElseBranch::If(Box::new(self.lower_if_expr(if_expr))),
        });

        HirIfExpr {
            cond: Box::new(self.lower_expr(&if_expr.cond)),
            then: self.lower_block(&if_expr.then),
            else_,
        }
    }

    fn lower_binary_op(op: &BinaryOp) -> HirBinaryOp {
        match op {
            BinaryOp::Add => HirBinaryOp::Add,
            BinaryOp::Sub => HirBinaryOp::Sub,
            BinaryOp::Mul => HirBinaryOp::Mul,
            BinaryOp::Div => HirBinaryOp::Div,
            BinaryOp::Rem => HirBinaryOp::Rem,
            BinaryOp::Or => HirBinaryOp::Or,
            BinaryOp::And => HirBinaryOp::And,
            BinaryOp::Eq => HirBinaryOp::Eq,
            BinaryOp::Ne => HirBinaryOp::Ne,
            BinaryOp::Lt => HirBinaryOp::Lt,
            BinaryOp::Le => HirBinaryOp::Le,
            BinaryOp::Gt => HirBinaryOp::Gt,
            BinaryOp::Ge => HirBinaryOp::Ge,
            BinaryOp::BitOr => HirBinaryOp::BitOr,
            BinaryOp::BitAnd => HirBinaryOp::BitAnd,
            BinaryOp::BitXor => HirBinaryOp::BitXor,
            BinaryOp::Shl => HirBinaryOp::Shl,
            BinaryOp::Shr => HirBinaryOp::Shr,
        }
    }

    fn lower_literal(p: &PrimitiveValue<'src>) -> HirLiteral<'src> {
        match p {
            PrimitiveValue::Int { value, suffix } => {
                HirLiteral::Int { value: *value, suffix: *suffix }
            }
            PrimitiveValue::Float { value, suffix } => {
                HirLiteral::Float { value: *value, suffix: *suffix }
            }
            PrimitiveValue::True => HirLiteral::Bool(true),
            PrimitiveValue::False => HirLiteral::Bool(false),
            PrimitiveValue::Char(c) => HirLiteral::Char(*c),
            PrimitiveValue::String(s) => HirLiteral::Str(s.clone()),
        }
    }

    // ---- types ----

    fn lower_type(&mut self, ty: &SpannedTypeAnnotation<'src>) -> SpannedHirType<'src> {
        let hir = match &ty.node {
            TypeAnnotation::Unit => HirType::Unit,

            TypeAnnotation::Ident(name) => HirType::Unresolved(HirPath {
                from_root: false,
                segments: Box::new([HirPathSegment {
                    name: SpannedStr::new(name, ty.span),
                    generics: None,
                    span: ty.span,
                }]),
                span: ty.span,
            }),

            TypeAnnotation::Tuple(items) => {
                HirType::Tuple(items.iter().map(|t| self.lower_type(t)).collect())
            }

            TypeAnnotation::Array { item, length } => HirType::Array {
                elem: Box::new(self.lower_type(item)),
                len: Box::new(self.lower_expr(length)),
            },

            TypeAnnotation::Path { .. } | TypeAnnotation::Generic { .. } => {
                self.push_unsupported("type", ty.span);
                HirType::Error
            }
        };
        Spanned::new(hir, ty.span)
    }

    fn push_unsupported(&mut self, construct: &'static str, span: Span) {
        self.res.diags.push(
            *Diagnostic::error(DiagMessage::new(
                messages::UNSUPPORTED_CONSTRUCT,
                &[("construct", construct)],
            ))
            .add_label(DiagLabel::silent_primary(span)),
        );
    }
}

impl<'src, 'diag> Default for HirLowerer<'src, 'diag> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'src, 'diag> Default for HirLowerResult<'src, 'diag> {
    fn default() -> Self {
        Self::new()
    }
}

mod messages;
#[cfg(test)]
mod tests;
