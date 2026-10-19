//! `defineFunction.ts` and `functions/*`: every command's parse handler and
//! HTML builder, registered by name.

pub mod accent;
pub mod arrow;
pub mod color;
pub mod delimsizing;
pub mod enclose;
pub mod font;
pub mod genfrac;
pub mod horiz_brace;
pub mod misc;
pub mod op;
pub mod ordgroup;
pub mod sqrt;
pub mod supsub;
pub mod symbols;
pub mod text;

use crate::error::Result;
use crate::lexer::Token;
use crate::parse_node::ParseNode;
use crate::parser::Parser;
use std::collections::HashMap;
use std::sync::LazyLock;

/// `ArgType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgType {
    Color,
    Size,
    Url,
    Raw,
    Original,
    Hbox,
    Primitive,
    Math,
    Text,
}

/// `FunctionContext`.
pub struct Context {
    pub func_name: String,
    pub token: Option<Token>,
    pub break_on_token_text: Option<&'static str>,
}

pub type Handler = fn(&mut Parser, &Context, Vec<ParseNode>, Vec<Option<ParseNode>>) -> Result<ParseNode>;

/// `FunctionSpec`.
#[derive(Clone, Copy)]
pub struct FunctionSpec {
    pub num_args: usize,
    pub arg_types: &'static [ArgType],
    pub allowed_in_argument: bool,
    pub allowed_in_text: bool,
    pub allowed_in_math: bool,
    pub num_optional_args: usize,
    pub infix: bool,
    pub primitive: bool,
    /// `funcData.type === "sqrt"`.
    pub is_sqrt: bool,
    pub handler: Handler,
}

impl FunctionSpec {
    pub const fn new(num_args: usize, handler: Handler) -> Self {
        FunctionSpec {
            num_args,
            arg_types: &[],
            allowed_in_argument: false,
            allowed_in_text: false,
            allowed_in_math: true,
            num_optional_args: 0,
            infix: false,
            primitive: false,
            is_sqrt: false,
            handler,
        }
    }
    pub const fn args(mut self, types: &'static [ArgType]) -> Self {
        self.arg_types = types;
        self
    }
    pub const fn opt(mut self, n: usize) -> Self {
        self.num_optional_args = n;
        self
    }
    pub const fn in_text(mut self) -> Self {
        self.allowed_in_text = true;
        self
    }
    pub const fn not_in_math(mut self) -> Self {
        self.allowed_in_math = false;
        self
    }
    pub const fn in_argument(mut self) -> Self {
        self.allowed_in_argument = true;
        self
    }
    pub const fn infix(mut self) -> Self {
        self.infix = true;
        self
    }
    pub const fn primitive(mut self) -> Self {
        self.primitive = true;
        self
    }
}

pub struct Registry(HashMap<&'static str, FunctionSpec>);

impl Registry {
    pub fn def(&mut self, names: &[&'static str], spec: FunctionSpec) {
        for name in names {
            self.0.insert(name, spec);
        }
    }
}

static FUNCTIONS: LazyLock<HashMap<&'static str, FunctionSpec>> = LazyLock::new(|| {
    let mut r = Registry(HashMap::new());
    accent::define(&mut r);
    arrow::define(&mut r);
    color::define(&mut r);
    delimsizing::define(&mut r);
    enclose::define(&mut r);
    font::define(&mut r);
    genfrac::define(&mut r);
    horiz_brace::define(&mut r);
    misc::define(&mut r);
    op::define(&mut r);
    sqrt::define(&mut r);
    text::define(&mut r);
    crate::environments::array::define_functions(&mut r);
    crate::environments::cd::define(&mut r);
    r.0
});

/// `functions[name]`.
pub fn get(name: &str) -> Option<&'static FunctionSpec> {
    FUNCTIONS.get(name)
}

/// All registered names (for coverage tests).
pub fn names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS.keys().copied()
}
