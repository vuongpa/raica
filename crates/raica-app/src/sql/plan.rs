use std::ops::Range;

use raica_domain::{
    Engine,
    sql::{continuation_after, script_statements, statement_at},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunScope {
    Current,
    Script,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: usize,
    pub text: String,
    pub cut_before: Option<String>,
    pub template: Option<String>,
}

fn segment(script: &str, engine: Engine, range: Range<usize>) -> Option<Segment> {
    let raw = script.get(range.clone())?;
    let text = raw.trim();
    (!text.is_empty()).then(|| Segment {
        start: range.start + raw.len() - raw.trim_start().len(),
        text: text.to_string(),
        cut_before: continuation_after(script, engine.dialect(), range.end),
        template: None,
    })
}

fn split(script: &str, engine: Engine, within: Range<usize>) -> Vec<Segment> {
    let Some(text) = script.get(within.clone()) else {
        return Vec::new();
    };
    script_statements(text, engine.dialect())
        .into_iter()
        .filter_map(|range| {
            let range = within.start + range.start..within.start + range.end;
            segment(script, engine, range)
        })
        .collect()
}

pub fn plan(
    script: &str,
    engine: Engine,
    selection: Range<usize>,
    cursor: usize,
    scope: RunScope,
) -> Vec<Segment> {
    let selected = script
        .get(selection.clone())
        .is_some_and(|text| !text.trim().is_empty());
    match scope {
        RunScope::Script => split(script, engine, 0..script.len()),
        RunScope::Current if selected => split(script, engine, selection),
        RunScope::Current => statement_at(script, engine.dialect(), cursor)
            .and_then(|range| segment(script, engine, range))
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Engine;

    use super::{RunScope, plan};

    #[test]
    fn a_blank_line_separates_statements_and_keeps_their_offsets() {
        let script = "select 1\n\n  select 2";
        let all = plan(script, Engine::Postgres, 0..0, 0, RunScope::Script);
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].text, "select 2");
        assert_eq!(all[1].start, 12);
        let current = plan(script, Engine::Postgres, 0..0, 14, RunScope::Current);
        assert_eq!(current, vec![all[1].clone()]);
    }
}
