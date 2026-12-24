mod data;
mod read;
mod schema;
mod slow;
mod text;
mod view;

#[cfg(test)]
mod tests;

pub use text::tr;
pub use view::{OpenScript, ProKind, ProTab, about, menu_button};
