//! `defineEnvironment.ts` and `environments/*`.

pub mod array;
pub mod cd;

use crate::error::Result;
use crate::functions::ArgType;
use crate::parse_node::{Mode, ParseNode};
use crate::parser::Parser;
use std::collections::HashMap;
use std::sync::LazyLock;

/// `EnvContext`.
pub struct EnvContext {
    pub mode: Mode,
    pub env_name: String,
}

pub type EnvHandler = fn(&mut Parser, &EnvContext, Vec<ParseNode>, Vec<Option<ParseNode>>) -> Result<ParseNode>;

/// `EnvSpec`.
#[derive(Clone, Copy)]
pub struct EnvSpec {
    pub num_args: usize,
    pub arg_types: &'static [ArgType],
    pub num_optional_args: usize,
    pub handler: EnvHandler,
}

static ENVIRONMENTS: LazyLock<HashMap<&'static str, EnvSpec>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    array::define(&mut map);
    map
});

/// `environments[name]`.
pub fn get(name: &str) -> Option<&'static EnvSpec> {
    ENVIRONMENTS.get(name)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    ENVIRONMENTS.keys().copied()
}
