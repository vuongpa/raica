use raica_domain::{Engine, sql};
use raica_ui::{Token, TokenClass};

pub fn highlighter(engine: Engine) -> impl Fn(&str) -> Vec<Token> {
    move |text| {
        sql::highlight(text, engine.dialect())
            .into_iter()
            .map(|span| Token {
                range: span.range,
                class: match span.class {
                    sql::TokenClass::Keyword => TokenClass::Keyword,
                    sql::TokenClass::String => TokenClass::String,
                    sql::TokenClass::Number => TokenClass::Number,
                    sql::TokenClass::Comment => TokenClass::Comment,
                    sql::TokenClass::Identifier => TokenClass::Identifier,
                    sql::TokenClass::Operator => TokenClass::Operator,
                },
            })
            .collect()
    }
}
