//! Saving a web page as a note: the content Defuddle extracts in the page
//! (`markdown`, its cleaned HTML to the vault's Markdown) and the note made
//! from it (`note`). docs/research/web-clipper/README.md has the research
//! behind the split; native/README.md, Saving web pages, the feature.

pub mod markdown;
pub mod note;
pub mod reading;

pub use markdown::{Converted, convert};
pub use note::{Extracted, Note, embed_images, make_note};
