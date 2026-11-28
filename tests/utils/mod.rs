use r4::{nodes::Block, Parser, ParserError};

pub fn try_parse_input(input: &str) -> Result<Block, ParserError> {
    // The generators produce Luau syntax, so parse it as Luau.
    Parser::default().luau().parse(input)
}
