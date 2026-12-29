mod data;
mod read;
mod schema;
mod slow;
mod text;
mod view;

#[cfg(test)]
mod tests;

pub use text::tr;
pub use view::{AnalyzeKind, AnalyzeTab, OpenScript, menu_button};
