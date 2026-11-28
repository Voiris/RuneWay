use runec_source::span::Span;

use crate::function::MirCallee;
use crate::ids::MirBlockId;
use crate::operand::{MirOperand, MirPlace};

#[derive(Debug, Clone, PartialEq)]
pub struct MirBlock {
    pub stmts: Vec<MirStmt>,
    pub terminator: MirTerminator,
}

impl MirBlock {
    pub fn new(terminator: MirTerminator) -> Self {
        Self { stmts: Vec::new(), terminator }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirStmt {
    Assign { dst: MirPlace, rhs: MirRvalue, span: Span },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirRvalue {
    Use(MirOperand),
    Call { callee: MirCallee, args: Box<[MirOperand]> },
    Binary { op: MirBinaryOp, lhs: MirOperand, rhs: MirOperand },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum MirBinaryOp {
    Add,
    Sub,
    Mul,
    Div { signed: bool },
    Rem { signed: bool },
    BitOr,
    BitAnd,
    BitXor,
    Shl,
    Shr { signed: bool },
    Eq,
    Ne,
    Lt { signed: bool },
    Le { signed: bool },
    Gt { signed: bool },
    Ge { signed: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirTerminator {
    Return(Option<MirOperand>),
    Goto(MirBlockId),
    Branch { condition: MirOperand, then_block: MirBlockId, else_block: MirBlockId },
}

#[cfg(test)]
mod tests {
    use super::{MirBlock, MirTerminator};
    use crate::ids::{MirBlockId, MirLocalId};
    use crate::operand::{MirOperand, MirPlace};

    #[test]
    fn constructs_empty_block_with_terminator() {
        let block = MirBlock::new(MirTerminator::Return(None));

        assert!(block.stmts.is_empty());
        assert_eq!(block.terminator, MirTerminator::Return(None));
    }

    #[test]
    fn represents_conditional_block_destinations() {
        let condition = MirOperand::Copy(MirPlace::new(MirLocalId::from_usize(0)));
        let terminator = MirTerminator::Branch {
            condition: condition.clone(),
            then_block: MirBlockId::from_usize(1),
            else_block: MirBlockId::from_usize(2),
        };

        assert_eq!(
            terminator,
            MirTerminator::Branch {
                condition,
                then_block: MirBlockId::from_usize(1),
                else_block: MirBlockId::from_usize(2),
            }
        );
        assert_eq!(
            MirTerminator::Goto(MirBlockId::from_usize(3)),
            MirTerminator::Goto(MirBlockId::from_usize(3))
        );
    }
}
