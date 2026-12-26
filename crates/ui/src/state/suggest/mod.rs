//! What autocomplete offers at the cursor (docs/PROJECT.md 15.4, 15.5). Pure, so that the
//! whole computation can be tested and timed without a window.

mod rows;

// @TODO: drop with the wiring that fills the popup.
#[allow(unused_imports)]
pub use rows::{RowKind, Status, SuggestionRow, Suggestions};
