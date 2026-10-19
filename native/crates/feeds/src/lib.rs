//! The Feeds applet's model, without gpui: parsing, the Subscriptions note,
//! the directory, articles as Markdown, and the feed service. See
//! native/README.md, Feeds applet, and docs/feeds.md.

pub mod article;
pub mod directory;
pub mod dom;
pub mod js;
pub mod net;
pub mod parse;
pub mod sanitize;
pub mod service;
pub mod subscriptions;
pub mod testing;
pub mod turndown;
mod xml;
