use runec_ast::ast_type::*;
use runec_ast::expression::*;
use runec_ast::operators::*;
use runec_ast::statement::*;
use runec_ast::*;
use runec_source::byte_pos::BytePos;
use runec_source::source_map::{SourceId, SourceMap};
use runec_source::span::Span;

use super::parser_struct::Parser;
use crate::generate_source;
use crate::lexer::lexer_struct::Lexer;
use crate::lexer::token::{SpannedToken, Token};

fn lex_source(source_map: &SourceMap, source_id: SourceId) -> Vec<SpannedToken<'_>> {
    let lexer = Lexer::new(source_id, source_map);
    lexer.lex_full().unwrap()
}

fn attribute_access_expr<'src>(source_id: SourceId) -> SpannedExpr<'src> {
    SpannedExpr::new(
        Expr::AttributeAccess {
            value: Box::new(SpannedExpr::new(
                Expr::AttributeAccess {
                    value: Box::new(SpannedExpr::new(
                        Expr::Ident("a"),
                        Span::new(BytePos::from_usize(0), BytePos::from_usize(1), source_id),
                    )),
                    name: SpannedStr::new(
                        "b",
                        Span::new(BytePos::from_usize(2), BytePos::from_usize(3), source_id),
                    ),
                },
                Span::new(BytePos::from_usize(0), BytePos::from_usize(3), source_id),
            )),
            name: SpannedStr::new(
                "c",
                Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id),
            ),
        },
        Span::new(BytePos::from_usize(0), BytePos::from_usize(5), source_id),
    )
}

#[test]
fn unfinished_syntax_reports_diagnostics() {
    let cases = ["act main(value: true) {}", "value[0];", "Value {};"];

    for source in cases {
        let (source_map, source_id) = generate_source(source);
        let tokens = lex_source(&source_map, source_id);
        let result = Parser::new(tokens, source_id, &source_map).parse_full();

        assert!(!result.diags.is_empty(), "expected a diagnostic for `{source}`");
        assert!(result.diags[0].message.message.contains("not supported yet"));
    }
}

#[test]
fn expression_terminator_stops_before_a_block() {
    let (source_map, source_id) = generate_source("!ready || left <= right {}");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    let expr = parser.parse_expr_until(0, Some(&Token::OpenBrace)).unwrap();
    assert_eq!(expr.span.range(), 0..23);
    assert!(matches!(expr.node, Expr::Binary { op: BinaryOp::Or, .. }));

    let result = parser.parse_full();
    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    assert!(matches!(
        &result.stmts[0].node,
        Stmt::TailExpr(expr) if matches!(&expr.node, Expr::Block(_))
    ));
}

#[test]
fn parses_if_block_actions_and_tail_variable() {
    let source = "if condition { do_something(); ret }";
    let (source_map, source_id) = generate_source(source);
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    let Stmt::TailExpr(expr) = &result.stmts[0].node else {
        panic!("expected tail expression");
    };
    let Expr::If(if_expr) = &expr.node else { panic!("expected if expression") };

    assert_eq!(expr.span.range(), 0..source.len());
    assert_eq!(if_expr.cond.span.range(), 3..12);
    assert!(matches!(&if_expr.cond.node, Expr::Ident("condition")));
    assert_eq!(if_expr.then.span.range(), 13..source.len());
    assert_eq!(if_expr.then.node.len(), 2);
    assert!(matches!(
        &if_expr.then.node[0].node,
        Stmt::SemiExpr(expr) if matches!(&expr.node, Expr::Call { .. })
    ));
    assert!(matches!(
        &if_expr.then.node[1].node,
        Stmt::TailExpr(expr) if matches!(&expr.node, Expr::Ident("ret"))
    ));
    assert!(if_expr.else_.is_none());
}

#[test]
fn parses_else_if_chain_and_else_block() {
    let source = "if first { a } else if second { b } else { c }";
    let (source_map, source_id) = generate_source(source);
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    let Stmt::TailExpr(expr) = &result.stmts[0].node else {
        panic!("expected tail expression");
    };
    let Expr::If(if_expr) = &expr.node else { panic!("expected if expression") };
    let Some(ElseBranch::If(nested)) = &if_expr.else_ else {
        panic!("expected else-if branch");
    };
    let Some(ElseBranch::Block(final_else)) = &nested.else_ else {
        panic!("expected final else block");
    };

    assert_eq!(expr.span.range(), 0..source.len());
    assert!(matches!(&if_expr.cond.node, Expr::Ident("first")));
    assert!(matches!(&nested.cond.node, Expr::Ident("second")));
    assert_eq!(final_else.span.range(), 41..source.len());
    assert!(matches!(
        &final_else.node[0].node,
        Stmt::TailExpr(expr) if matches!(&expr.node, Expr::Ident("c"))
    ));
}

#[test]
fn parses_path_expression_and_call() {
    let (source_map, source_id) = generate_source("module::nested::function()");
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    let Stmt::TailExpr(expr) = &result.stmts[0].node else {
        panic!("expected tail expression");
    };
    let Expr::Call { callee, args } = &expr.node else {
        panic!("expected call expression");
    };
    let Expr::Path(segments) = &callee.node else {
        panic!("expected path callee");
    };

    assert!(args.is_empty());
    assert_eq!(
        segments.iter().map(|segment| segment.node).collect::<Vec<_>>(),
        ["module", "nested", "function"]
    );
    assert_eq!(segments[0].span.range(), 0..6);
    assert_eq!(segments[2].span.range(), 16..24);
    assert_eq!(callee.span.range(), 0..24);
}

#[test]
fn parses_type_value_and_unresolved_generic_arguments() {
    let (source_map, source_id) =
        generate_source("act main(value: Wrapper<Option<int>, CONST_VALUE, ROWS * COLS, 8>) {}");
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    let Stmt::DefineFunction { args, .. } = &result.stmts[0].node else {
        panic!("expected function");
    };
    let TypeAnnotation::Generic { args: generic_args, .. } = &args[0].ty.node else {
        panic!("expected generic type");
    };

    assert!(matches!(generic_args[0], GenericArgument::Type(_)));
    assert!(matches!(
        &generic_args[1],
        GenericArgument::Unresolved(name) if name.node == "CONST_VALUE"
    ));
    assert!(matches!(generic_args[2], GenericArgument::Expr(_)));
    assert!(matches!(generic_args[3], GenericArgument::Expr(_)));
}

#[test]
fn parses_adjacent_nested_generic_closers() {
    let (source_map, source_id) = generate_source("act main(value: Wrapper<Option<int>>) {}");
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
}

#[test]
fn act_parse_test() {
    let (source_map, source_id) = generate_source("act main() {}");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    let expected_stmts = [SpannedStmt::new(
        Stmt::DefineFunction {
            ident: SpannedStr::new(
                "main",
                Span::new(BytePos::from_usize(4), BytePos::from_usize(8), source_id),
            ),
            args: Box::new([]),
            ret_ty: SpannedTypeAnnotation::new(
                TypeAnnotation::Unit,
                Span::new(BytePos::from_usize(10), BytePos::from_usize(10), source_id),
            ),
            body: SpannedStmtBlock::new(
                Box::new([]),
                Span::new(BytePos::from_usize(11), BytePos::from_usize(13), source_id),
            ),
        },
        Span::new(BytePos::from_usize(0), BytePos::from_usize(13), source_id),
    )];

    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn act_with_args_parse_test() {
    let (source_map, source_id) = generate_source("act main(a: b, c: d) -> e {}");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    let expected_stmts = [SpannedStmt::new(
        Stmt::DefineFunction {
            ident: SpannedStr::new(
                "main",
                Span::new(BytePos::from_usize(4), BytePos::from_usize(8), source_id),
            ),
            args: Box::new([
                FunctionArg {
                    ident: SpannedStr::new(
                        "a",
                        Span::new(BytePos::from_usize(9), BytePos::from_usize(10), source_id),
                    ),
                    ty: SpannedTypeAnnotation::new(
                        TypeAnnotation::Ident("b"),
                        Span::new(BytePos::from_usize(12), BytePos::from_usize(13), source_id),
                    ),
                },
                FunctionArg {
                    ident: SpannedStr::new(
                        "c",
                        Span::new(BytePos::from_usize(15), BytePos::from_usize(16), source_id),
                    ),
                    ty: SpannedTypeAnnotation::new(
                        TypeAnnotation::Ident("d"),
                        Span::new(BytePos::from_usize(18), BytePos::from_usize(19), source_id),
                    ),
                },
            ]),
            ret_ty: SpannedTypeAnnotation::new(
                TypeAnnotation::Ident("e"),
                Span::new(BytePos::from_usize(24), BytePos::from_usize(25), source_id),
            ),
            body: SpannedStmtBlock::new(
                Box::new([]),
                Span::new(BytePos::from_usize(26), BytePos::from_usize(28), source_id),
            ),
        },
        Span::new(BytePos::from_usize(0), BytePos::from_usize(28), source_id),
    )];

    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn expr_parsing_test() {
    let (source_map, source_id) = generate_source("a * b + c / (d - e)");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    let expected_stmts = [SpannedStmt::new(
        Stmt::TailExpr(SpannedExpr::new(
            Expr::Binary {
                lhs: Box::new(SpannedExpr::new(
                    Expr::Binary {
                        lhs: Box::new(SpannedExpr::new(
                            Expr::Ident("a"),
                            Span::new(BytePos::from_usize(0), BytePos::from_usize(1), source_id),
                        )),
                        rhs: Box::new(SpannedExpr::new(
                            Expr::Ident("b"),
                            Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id),
                        )),
                        op: BinaryOp::Mul,
                    },
                    Span::new(BytePos::from_usize(0), BytePos::from_usize(5), source_id),
                )),
                rhs: Box::new(SpannedExpr::new(
                    Expr::Binary {
                        lhs: Box::new(SpannedExpr::new(
                            Expr::Ident("c"),
                            Span::new(BytePos::from_usize(8), BytePos::from_usize(9), source_id),
                        )),
                        rhs: Box::new(SpannedExpr::new(
                            Expr::Binary {
                                lhs: Box::new(SpannedExpr::new(
                                    Expr::Ident("d"),
                                    Span::new(
                                        BytePos::from_usize(13),
                                        BytePos::from_usize(14),
                                        source_id,
                                    ),
                                )),
                                rhs: Box::new(SpannedExpr::new(
                                    Expr::Ident("e"),
                                    Span::new(
                                        BytePos::from_usize(17),
                                        BytePos::from_usize(18),
                                        source_id,
                                    ),
                                )),
                                op: BinaryOp::Sub,
                            },
                            Span::new(BytePos::from_usize(13), BytePos::from_usize(18), source_id),
                        )),
                        op: BinaryOp::Div,
                    },
                    Span::new(BytePos::from_usize(8), BytePos::from_usize(18), source_id),
                )),
                op: BinaryOp::Add,
            },
            Span::new(BytePos::from_usize(0), BytePos::from_usize(18), source_id),
        )),
        Span::new(BytePos::from_usize(0), BytePos::from_usize(18), source_id),
    )];

    assert_eq!(parse_result.diags.len(), 0);
    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn parses_remainder_with_multiplicative_precedence() {
    let (source_map, source_id) = generate_source("1 + 17 % 5 * 2");
    let tokens = lex_source(&source_map, source_id);
    let result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert!(result.diags.is_empty(), "unexpected diagnostics: {:?}", result.diags);
    let Stmt::TailExpr(expression) = &result.stmts[0].node else {
        panic!("expected tail expression");
    };
    let Expr::Binary { lhs, rhs, op: BinaryOp::Add } = &expression.node else {
        panic!("expected addition at the root");
    };
    assert!(matches!(lhs.node, Expr::Primitive(PrimitiveValue::Int { value: 1, .. })));
    let Expr::Binary { lhs, rhs: product_rhs, op: BinaryOp::Mul } = &rhs.node else {
        panic!("expected multiplication on the right");
    };
    let Expr::Binary { op: BinaryOp::Rem, .. } = &lhs.node else {
        panic!("expected remainder before multiplication");
    };
    assert!(matches!(product_rhs.node, Expr::Primitive(PrimitiveValue::Int { value: 2, .. })));
}

#[test]
fn stmt_block_expr_test() {
    let (source_map, source_id) = generate_source("{ a; b; c; d }");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    let expected_stmts = [SpannedStmt::new(
        Stmt::TailExpr(SpannedExpr::new(
            Expr::Block(SpannedStmtBlock::new(
                Box::new([
                    SpannedStmt::new(
                        Stmt::SemiExpr(SpannedExpr::new(
                            Expr::Ident("a"),
                            Span::new(BytePos::from_usize(2), BytePos::from_usize(3), source_id),
                        )),
                        Span::new(BytePos::from_usize(2), BytePos::from_usize(4), source_id),
                    ),
                    SpannedStmt::new(
                        Stmt::SemiExpr(SpannedExpr::new(
                            Expr::Ident("b"),
                            Span::new(BytePos::from_usize(5), BytePos::from_usize(6), source_id),
                        )),
                        Span::new(BytePos::from_usize(5), BytePos::from_usize(7), source_id),
                    ),
                    SpannedStmt::new(
                        Stmt::SemiExpr(SpannedExpr::new(
                            Expr::Ident("c"),
                            Span::new(BytePos::from_usize(8), BytePos::from_usize(9), source_id),
                        )),
                        Span::new(BytePos::from_usize(8), BytePos::from_usize(10), source_id),
                    ),
                    SpannedStmt::new(
                        Stmt::TailExpr(SpannedExpr::new(
                            Expr::Ident("d"),
                            Span::new(BytePos::from_usize(11), BytePos::from_usize(12), source_id),
                        )),
                        Span::new(BytePos::from_usize(11), BytePos::from_usize(12), source_id),
                    ),
                ]) as StmtBlock,
                Span::new(BytePos::from_usize(0), BytePos::from_usize(14), source_id),
            )),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(14), source_id),
        )),
        Span::new(BytePos::from_usize(0), BytePos::from_usize(14), source_id),
    )];

    assert_eq!(parse_result.diags.len(), 0);
    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn function_call_parse_test() {
    let (source_map, source_id) = generate_source("print(a, b)");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    let expected_stmts = [SpannedStmt::new(
        Stmt::TailExpr(SpannedExpr::new(
            Expr::Call {
                callee: Box::new(SpannedExpr::new(
                    Expr::Ident("print"),
                    Span::new(BytePos::from_usize(0), BytePos::from_usize(5), source_id),
                )),
                args: Box::new([
                    SpannedExpr::new(
                        Expr::Ident("a"),
                        Span::new(BytePos::from_usize(6), BytePos::from_usize(7), source_id),
                    ),
                    SpannedExpr::new(
                        Expr::Ident("b"),
                        Span::new(BytePos::from_usize(9), BytePos::from_usize(10), source_id),
                    ),
                ]),
            },
            Span::new(BytePos::from_usize(0), BytePos::from_usize(11), source_id),
        )),
        Span::new(BytePos::from_usize(0), BytePos::from_usize(11), source_id),
    )];

    assert_eq!(parse_result.diags.len(), 0);
    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn let_parse_test() {
    let (source_map, source_id) =
        generate_source("let a = a;let b: u8 = b;let c;let e: i8;let mut f;let mut g: f32;");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    let expected_stmts = [
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("a"),
                    Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id),
                ),
                is_mutable: false,
                ty: None,
                init_expr: Some(SpannedExpr::new(
                    Expr::Ident("a"),
                    Span::new(BytePos::from_usize(8), BytePos::from_usize(9), source_id),
                )),
            },
            Span::new(BytePos::from_usize(0), BytePos::from_usize(10), source_id),
        ),
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("b"),
                    Span::new(BytePos::from_usize(14), BytePos::from_usize(15), source_id),
                ),
                is_mutable: false,
                ty: Some(SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("u8"),
                    Span::new(BytePos::from_usize(17), BytePos::from_usize(19), source_id),
                )),
                init_expr: Some(SpannedExpr::new(
                    Expr::Ident("b"),
                    Span::new(BytePos::from_usize(22), BytePos::from_usize(23), source_id),
                )),
            },
            Span::new(BytePos::from_usize(10), BytePos::from_usize(24), source_id),
        ),
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("c"),
                    Span::new(BytePos::from_usize(28), BytePos::from_usize(29), source_id),
                ),
                is_mutable: false,
                ty: None,
                init_expr: None,
            },
            Span::new(BytePos::from_usize(24), BytePos::from_usize(30), source_id),
        ),
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("e"),
                    Span::new(BytePos::from_usize(34), BytePos::from_usize(35), source_id),
                ),
                is_mutable: false,
                ty: Some(SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("i8"),
                    Span::new(BytePos::from_usize(37), BytePos::from_usize(39), source_id),
                )),
                init_expr: None,
            },
            Span::new(BytePos::from_usize(30), BytePos::from_usize(40), source_id),
        ),
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("f"),
                    Span::new(BytePos::from_usize(48), BytePos::from_usize(49), source_id),
                ),
                is_mutable: true,
                ty: None,
                init_expr: None,
            },
            Span::new(BytePos::from_usize(40), BytePos::from_usize(50), source_id),
        ),
        SpannedStmt::new(
            Stmt::DefineLet {
                pattern: SpannedDestructPattern::new(
                    DestructPattern::Ident("g"),
                    Span::new(BytePos::from_usize(58), BytePos::from_usize(59), source_id),
                ),
                is_mutable: true,
                ty: Some(SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("f32"),
                    Span::new(BytePos::from_usize(61), BytePos::from_usize(64), source_id),
                )),
                init_expr: None,
            },
            Span::new(BytePos::from_usize(50), BytePos::from_usize(65), source_id),
        ),
    ];

    assert_eq!(parse_result.diags.len(), 0);
    assert_eq!(parse_result.stmts, expected_stmts);
}

#[test]
fn ident_destruct_pattern_parse_test() {
    let (source_map, source_id) = generate_source("ident");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_destruct_pattern().unwrap(),
        SpannedDestructPattern::new(
            DestructPattern::Ident("ident"),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(5), source_id),
        )
    );
}

#[test]
fn tuple_destruct_pattern_parse_test() {
    let (source_map, source_id) = generate_source("(a, b)");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_destruct_pattern().unwrap(),
        SpannedDestructPattern::new(
            DestructPattern::Tuple(Box::new([
                SpannedDestructPattern::new(
                    DestructPattern::Ident("a"),
                    Span::new(BytePos::from_usize(1), BytePos::from_usize(2), source_id),
                ),
                SpannedDestructPattern::new(
                    DestructPattern::Ident("b"),
                    Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id),
                )
            ])),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(6), source_id),
        )
    );
}

#[test]
fn multilevel_tuple_destruct_pattern_parse_test() {
    let (source_map, source_id) = generate_source("((a, b), c)");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_destruct_pattern().unwrap(),
        SpannedDestructPattern::new(
            DestructPattern::Tuple(Box::new([
                SpannedDestructPattern::new(
                    DestructPattern::Tuple(Box::new([
                        SpannedDestructPattern::new(
                            DestructPattern::Ident("a"),
                            Span::new(BytePos::from_usize(2), BytePos::from_usize(3), source_id),
                        ),
                        SpannedDestructPattern::new(
                            DestructPattern::Ident("b"),
                            Span::new(BytePos::from_usize(5), BytePos::from_usize(6), source_id),
                        ),
                    ])),
                    Span::new(BytePos::from_usize(1), BytePos::from_usize(7), source_id),
                ),
                SpannedDestructPattern::new(
                    DestructPattern::Ident("c"),
                    Span::new(BytePos::from_usize(9), BytePos::from_usize(10), source_id),
                )
            ])),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(11), source_id),
        )
    );
}

#[test]
fn unit_type_annotation_parse_test() {
    let (source_map, source_id) = generate_source("()");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_type_annotation().unwrap(),
        SpannedTypeAnnotation::new(
            TypeAnnotation::Unit,
            Span::new(BytePos::from_usize(0), BytePos::from_usize(2), source_id),
        )
    );
}

#[test]
fn tuple_type_annotation_parse_test() {
    let (source_map, source_id) = generate_source("(a, b)");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_type_annotation().unwrap(),
        SpannedTypeAnnotation::new(
            TypeAnnotation::Tuple(Box::new([
                SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("a"),
                    Span::new(BytePos::from_usize(1), BytePos::from_usize(2), source_id),
                ),
                SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("b"),
                    Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id),
                )
            ])),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(6), source_id),
        )
    );
}

#[test]
fn multilevel_tuple_type_annotation_parse_test() {
    let (source_map, source_id) = generate_source("(a, (b, c))");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_type_annotation().unwrap(),
        SpannedTypeAnnotation::new(
            TypeAnnotation::Tuple(Box::new([
                SpannedTypeAnnotation::new(
                    TypeAnnotation::Ident("a"),
                    Span::new(BytePos::from_usize(1), BytePos::from_usize(2), source_id),
                ),
                SpannedTypeAnnotation::new(
                    TypeAnnotation::Tuple(Box::new([
                        SpannedTypeAnnotation::new(
                            TypeAnnotation::Ident("b"),
                            Span::new(BytePos::from_usize(5), BytePos::from_usize(6), source_id),
                        ),
                        SpannedTypeAnnotation::new(
                            TypeAnnotation::Ident("c"),
                            Span::new(BytePos::from_usize(8), BytePos::from_usize(9), source_id),
                        )
                    ])),
                    Span::new(BytePos::from_usize(4), BytePos::from_usize(10), source_id),
                )
            ])),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(11), source_id),
        )
    );
}

#[test]
fn fully_defined_array_parse_test() {
    let (source_map, source_id) = generate_source("[a, b, c]");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    assert_eq!(
        parse_result.stmts,
        [SpannedStmt::new(
            Stmt::TailExpr(SpannedExpr::new(
                Expr::FullyDefinedArray(Box::new([
                    SpannedExpr::new(
                        Expr::Ident("a"),
                        Span::new(BytePos::from_usize(1), BytePos::from_usize(2), source_id)
                    ),
                    SpannedExpr::new(
                        Expr::Ident("b"),
                        Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id)
                    ),
                    SpannedExpr::new(
                        Expr::Ident("c"),
                        Span::new(BytePos::from_usize(7), BytePos::from_usize(8), source_id)
                    ),
                ])),
                Span::new(BytePos::from_usize(0), BytePos::from_usize(9), source_id)
            )),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(9), source_id)
        )]
    );
}

#[test]
fn repeating_array_parse_test() {
    let (source_map, source_id) = generate_source("[a; b]");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    assert_eq!(
        parse_result.stmts,
        [SpannedStmt::new(
            Stmt::TailExpr(SpannedExpr::new(
                Expr::RepeatingArray {
                    value: Box::new(SpannedExpr::new(
                        Expr::Ident("a"),
                        Span::new(BytePos::from_usize(1), BytePos::from_usize(2), source_id)
                    )),
                    count: Box::new(SpannedExpr::new(
                        Expr::Ident("b"),
                        Span::new(BytePos::from_usize(4), BytePos::from_usize(5), source_id)
                    ))
                },
                Span::new(BytePos::from_usize(0), BytePos::from_usize(6), source_id)
            )),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(6), source_id)
        )]
    );
}

#[test]
fn array_type_annotation_parse_test() {
    let (source_map, source_id) = generate_source("a[b][c]");
    let tokens = lex_source(&source_map, source_id);
    let mut parser = Parser::new(tokens, source_id, &source_map);

    assert_eq!(
        parser.parse_type_annotation().unwrap(),
        SpannedTypeAnnotation::new(
            TypeAnnotation::Array {
                item: Box::new(SpannedTypeAnnotation::new(
                    TypeAnnotation::Array {
                        item: Box::new(SpannedTypeAnnotation::new(
                            TypeAnnotation::Ident("a"),
                            Span::new(BytePos::from_usize(0), BytePos::from_usize(1), source_id)
                        )),
                        length: SpannedExpr::new(
                            Expr::Ident("b"),
                            Span::new(BytePos::from_usize(2), BytePos::from_usize(3), source_id)
                        )
                    },
                    Span::new(BytePos::from_usize(0), BytePos::from_usize(4), source_id),
                )),
                length: SpannedExpr::new(
                    Expr::Ident("c"),
                    Span::new(BytePos::from_usize(5), BytePos::from_usize(6), source_id)
                )
            },
            Span::new(BytePos::from_usize(0), BytePos::from_usize(7), source_id),
        )
    );
}

#[test]
fn attribute_access_parse_test() {
    let (source_map, source_id) = generate_source("a.b.c");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    assert_eq!(
        parse_result.stmts,
        [SpannedStmt::new(
            Stmt::TailExpr(attribute_access_expr(source_id)),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(5), source_id)
        )]
    );
}

#[test]
fn attribute_access_call_parse_test() {
    let (source_map, source_id) = generate_source("a.b.c()");
    let tokens = lex_source(&source_map, source_id);
    let parse_result = Parser::new(tokens, source_id, &source_map).parse_full();

    assert_eq!(parse_result.diags.len(), 0);

    assert_eq!(
        parse_result.stmts,
        [SpannedStmt::new(
            Stmt::TailExpr(SpannedExpr::new(
                Expr::Call {
                    callee: Box::new(attribute_access_expr(source_id)),
                    args: Box::new([]),
                },
                Span::new(BytePos::from_usize(0), BytePos::from_usize(7), source_id)
            ),),
            Span::new(BytePos::from_usize(0), BytePos::from_usize(7), source_id)
        )]
    );
}
