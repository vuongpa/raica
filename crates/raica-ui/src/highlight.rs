use std::{ops::Range, rc::Rc};

use gpui::{Context, FontWeight, HighlightStyle, SharedString, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};

use crate::theme::SyntaxColors;

pub(crate) const LANGUAGE: &str = "raica";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenClass {
    Keyword,
    String,
    Number,
    Comment,
    Function,
    Type,
    Parameter,
    Operator,
    Identifier,
}

impl TokenClass {
    fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::String => "string",
            Self::Number => "number",
            Self::Comment => "comment",
            Self::Function => "function",
            Self::Type => "type",
            Self::Parameter => "parameter",
            Self::Operator => "operator",
            Self::Identifier => "identifier",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub class: TokenClass,
}

pub trait Highlighter {
    fn highlight(&self, text: &str) -> Vec<Token>;
}

impl<F: Fn(&str) -> Vec<Token>> Highlighter for F {
    fn highlight(&self, text: &str) -> Vec<Token> {
        self(text)
    }
}

pub(crate) struct SyntaxStyles(pub(crate) SyntaxColors);

impl HighlightStyleResolver for SyntaxStyles {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let colors = &self.0;
        let color = match name {
            "keyword" => colors.keyword,
            "string" => colors.string,
            "number" => colors.number,
            "comment" => colors.comment,
            "function" => colors.function,
            "type" => colors.type_name,
            "parameter" => colors.parameter,
            "operator" => colors.operator,
            "identifier" => colors.identifier,
            _ => return None,
        };
        Some(HighlightStyle {
            color: Some(color),
            font_weight: (name == "keyword").then_some(FontWeight::SEMIBOLD),
            ..Default::default()
        })
    }
}

struct Adapter {
    highlighter: Rc<dyn Highlighter>,
    tokens: Vec<Token>,
    length: usize,
}

impl InputHighlighter for Adapter {
    fn language(&self) -> SharedString {
        LANGUAGE.into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let text = text.to_string();
        self.length = text.len();
        self.tokens = self.highlighter.highlight(&text);
        self.tokens.sort_by_key(|token| token.range.start);
        cx.notify();
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let end = range.end.min(self.length);
        let first = self
            .tokens
            .partition_point(|token| token.range.end <= range.start);
        let mut styles = Vec::new();
        let mut covered = range.start;
        for token in &self.tokens[first..] {
            if token.range.start >= end {
                break;
            }
            let start = token.range.start.max(covered);
            let stop = token.range.end.min(end);
            if stop <= start {
                continue;
            }
            if start > covered {
                styles.push((covered..start, HighlightStyle::default()));
            }
            let style = resolver.style(token.class.name()).unwrap_or_default();
            styles.push((start..stop, style));
            covered = stop;
        }
        if covered < range.end {
            styles.push((covered..range.end, HighlightStyle::default()));
        }
        styles
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

pub(crate) fn factory(highlighter: Rc<dyn Highlighter>) -> InputHighlighterFactory {
    Rc::new(move |_| {
        Some(Box::new(Adapter {
            highlighter: highlighter.clone(),
            tokens: Vec::new(),
            length: 0,
        }))
    })
}
