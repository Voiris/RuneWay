use runec_source::span::Spanned;

use crate::SpannedStr;
use crate::expression::SpannedExpr;

#[derive(Debug, PartialEq)]
pub enum TypeAnnotation<'src> {
    Unit,
    Ident(&'src str),
    Tuple(Box<[SpannedTypeAnnotation<'src>]>),
    Path { from_root: bool, path: Box<[SpannedTypeAnnotation<'src>]> },
    Array { item: Box<SpannedTypeAnnotation<'src>>, length: SpannedExpr<'src> },
    Generic { ty: Box<SpannedTypeAnnotation<'src>>, args: Box<[GenericArgument<'src>]> },
}

#[derive(Debug, PartialEq)]
pub enum GenericArgument<'src> {
    Type(SpannedTypeAnnotation<'src>),
    Expr(SpannedExpr<'src>),
    /// A bare name whose type or value namespace is determined during
    /// resolution.
    Unresolved(SpannedStr<'src>),
}

pub type SpannedTypeAnnotation<'src> = Spanned<TypeAnnotation<'src>>;

#[cfg(test)]
mod tests {
    use runec_source::byte_pos::BytePos;
    use runec_source::source_map::SourceId;
    use runec_source::span::Span;

    use super::GenericArgument;
    use crate::SpannedStr;

    #[test]
    fn unresolved_generic_argument_preserves_name_and_span() {
        let span =
            Span::new(BytePos::from_usize(4), BytePos::from_usize(15), SourceId::from_usize(0));
        let argument = GenericArgument::Unresolved(SpannedStr::new("CONST_VALUE", span));

        assert_eq!(argument, GenericArgument::Unresolved(SpannedStr::new("CONST_VALUE", span)));
    }
}
