//! `types/nodes.ts` and `parseNode.ts`: the parse tree.

use crate::error::{ParseError, Result};
use crate::lexer::{Loc, Token};
use crate::symbols::Group;
use crate::units::Measurement;
use std::rc::Rc;

/// `Mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Math,
    Text,
}

/// `StyleStr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleStr {
    Display,
    Text,
    Script,
    Scriptscript,
}

/// `AlignSpec`.
#[derive(Clone, Debug, PartialEq)]
pub enum AlignSpec {
    Separator(String),
    Align { align: String, pregap: Option<f64>, postgap: Option<f64> },
}

/// `ColSeparationType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColSeparation {
    Align,
    Alignat,
    Gather,
    Small,
    Cd,
}

/// One row's tag: automatic numbering on/off, or a manual `\tag`.
#[derive(Clone, Debug)]
pub enum Tag {
    Auto(bool),
    Manual(Vec<ParseNode>),
}

/// Fields KaTeX only reads for MathML are kept for fidelity.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ArrayNode {
    pub col_separation_type: Option<ColSeparation>,
    pub hskip_before_and_after: bool,
    pub add_jot: bool,
    pub cols: Option<Vec<AlignSpec>>,
    pub arraystretch: f64,
    pub body: Vec<Vec<ParseNode>>,
    pub row_gaps: Vec<Option<Measurement>>,
    pub h_lines_before_row: Vec<Vec<bool>>,
    pub tags: Option<Vec<Tag>>,
    pub leqno: bool,
}

/// An `op` node's nucleus: a big-operator symbol, a name like `\sin`, or a body.
#[derive(Clone, Debug)]
pub enum OpBase {
    Symbol(String),
    Name(String),
    Body(Vec<ParseNode>),
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct OpNode {
    pub limits: bool,
    pub always_handle_sup_sub: bool,
    pub suppress_base_shift: bool,
    pub parent_is_sup_sub: bool,
    pub base: OpBase,
}

impl OpNode {
    pub fn name(&self) -> Option<&str> {
        match &self.base {
            OpBase::Symbol(n) | OpBase::Name(n) => Some(n),
            OpBase::Body(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GenfracNode {
    pub continued: bool,
    pub numer: Box<ParseNode>,
    pub denom: Box<ParseNode>,
    pub has_bar_line: bool,
    pub left_delim: Option<String>,
    pub right_delim: Option<String>,
    pub bar_size: Option<Measurement>,
}

/// The node types (`AnyParseNode["type"]`), with their fields.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum Kind {
    Array(Box<ArrayNode>),
    CdLabel { side: &'static str, label: Box<ParseNode> },
    CdLabelParent { fragment: Box<ParseNode> },
    Color { color: Rc<str>, body: Vec<ParseNode> },
    ColorToken { color: Rc<str> },
    Op(OpNode),
    OrdGroup { body: Vec<ParseNode>, semisimple: bool },
    Raw { string: String },
    Size { value: Measurement, is_blank: bool },
    Styling { style: StyleStr, reset_font: bool, body: Vec<ParseNode> },
    SupSub { base: Option<Box<ParseNode>>, sup: Option<Box<ParseNode>>, sub: Option<Box<ParseNode>> },
    Tag { body: Vec<ParseNode>, tag: Vec<ParseNode> },
    Text { body: Vec<ParseNode>, font: Option<&'static str> },
    Url { url: String },
    Verb { body: String, star: bool },
    Atom { family: Group, text: String },
    MathOrd { text: String },
    TextOrd { text: String },
    Spacing { text: String },
    AccentToken { text: String },
    OpToken { text: String },
    Accent { label: String, is_stretchy: bool, is_shifty: bool, base: Box<ParseNode> },
    AccentUnder { label: String, base: Box<ParseNode> },
    Cr { new_line: bool, size: Option<Measurement> },
    DelimSizing { size: usize, mclass: &'static str, delim: String },
    Enclose { label: String, body: Box<ParseNode>, background_color: Option<Rc<str>>, border_color: Option<Rc<str>> },
    Environment { name: String, name_group: Box<ParseNode> },
    Font { font: &'static str, body: Box<ParseNode> },
    Genfrac(GenfracNode),
    Hbox { body: Vec<ParseNode> },
    HorizBrace { label: String, is_over: bool, base: Box<ParseNode> },
    Href { href: String, body: Vec<ParseNode> },
    HtmlMathml { html: Vec<ParseNode> },
    Infix { replace_with: &'static str, size: Option<Measurement>, token: Option<Token> },
    Internal,
    Kern { dimension: Measurement },
    Lap { alignment: &'static str, body: Box<ParseNode> },
    LeftRight { body: Vec<ParseNode>, left: String, right: String, right_color: Option<Rc<str>> },
    LeftRightRight { delim: String, color: Option<Rc<str>> },
    MathChoice { display: Vec<ParseNode>, text: Vec<ParseNode>, script: Vec<ParseNode>, scriptscript: Vec<ParseNode> },
    Middle { delim: String },
    MClass { mclass: &'static str, body: Vec<ParseNode>, is_character_box: bool },
    OperatorName { body: Vec<ParseNode>, always_handle_sup_sub: bool, limits: bool, parent_is_sup_sub: bool },
    Overline { body: Box<ParseNode> },
    Underline { body: Box<ParseNode> },
    Phantom { body: Vec<ParseNode> },
    VPhantom { body: Box<ParseNode> },
    Pmb { mclass: &'static str, body: Vec<ParseNode> },
    RaiseBox { dy: Measurement, body: Box<ParseNode> },
    Rule { shift: Option<Measurement>, width: Measurement, height: Measurement },
    Sizing { size: usize, body: Vec<ParseNode> },
    Smash { body: Box<ParseNode>, smash_height: bool, smash_depth: bool },
    Sqrt { body: Box<ParseNode>, index: Option<Box<ParseNode>> },
    VCenter { body: Box<ParseNode> },
    XArrow { label: String, body: Option<Box<ParseNode>>, below: Option<Box<ParseNode>> },
    ReflectBox { body: Box<ParseNode> },
}

/// A parse node: `{type, mode, loc, ...}`.
#[derive(Clone, Debug)]
pub struct ParseNode {
    pub mode: Mode,
    pub loc: Option<Loc>,
    pub kind: Kind,
}

impl ParseNode {
    pub fn new(mode: Mode, kind: Kind) -> Self {
        ParseNode { mode, loc: None, kind }
    }

    pub fn with_loc(mode: Mode, loc: Option<Loc>, kind: Kind) -> Self {
        ParseNode { mode, loc, kind }
    }

    pub fn ordgroup(mode: Mode, body: Vec<ParseNode>) -> Self {
        ParseNode::new(mode, Kind::OrdGroup { body, semisimple: false })
    }

    /// KaTeX's `type` string, for error messages.
    pub fn type_name(&self) -> &'static str {
        match &self.kind {
            Kind::Array(_) => "array",
            Kind::CdLabel { .. } => "cdlabel",
            Kind::CdLabelParent { .. } => "cdlabelparent",
            Kind::Color { .. } => "color",
            Kind::ColorToken { .. } => "color-token",
            Kind::Op(_) => "op",
            Kind::OrdGroup { .. } => "ordgroup",
            Kind::Raw { .. } => "raw",
            Kind::Size { .. } => "size",
            Kind::Styling { .. } => "styling",
            Kind::SupSub { .. } => "supsub",
            Kind::Tag { .. } => "tag",
            Kind::Text { .. } => "text",
            Kind::Url { .. } => "url",
            Kind::Verb { .. } => "verb",
            Kind::Atom { .. } => "atom",
            Kind::MathOrd { .. } => "mathord",
            Kind::TextOrd { .. } => "textord",
            Kind::Spacing { .. } => "spacing",
            Kind::AccentToken { .. } => "accent-token",
            Kind::OpToken { .. } => "op-token",
            Kind::Accent { .. } => "accent",
            Kind::AccentUnder { .. } => "accentUnder",
            Kind::Cr { .. } => "cr",
            Kind::DelimSizing { .. } => "delimsizing",
            Kind::Enclose { .. } => "enclose",
            Kind::Environment { .. } => "environment",
            Kind::Font { .. } => "font",
            Kind::Genfrac(_) => "genfrac",
            Kind::Hbox { .. } => "hbox",
            Kind::HorizBrace { .. } => "horizBrace",
            Kind::Href { .. } => "href",
            Kind::HtmlMathml { .. } => "htmlmathml",
            Kind::Infix { .. } => "infix",
            Kind::Internal => "internal",
            Kind::Kern { .. } => "kern",
            Kind::Lap { .. } => "lap",
            Kind::LeftRight { .. } => "leftright",
            Kind::LeftRightRight { .. } => "leftright-right",
            Kind::MathChoice { .. } => "mathchoice",
            Kind::Middle { .. } => "middle",
            Kind::MClass { .. } => "mclass",
            Kind::OperatorName { .. } => "operatorname",
            Kind::Overline { .. } => "overline",
            Kind::Underline { .. } => "underline",
            Kind::Phantom { .. } => "phantom",
            Kind::VPhantom { .. } => "vphantom",
            Kind::Pmb { .. } => "pmb",
            Kind::RaiseBox { .. } => "raisebox",
            Kind::Rule { .. } => "rule",
            Kind::Sizing { .. } => "sizing",
            Kind::Smash { .. } => "smash",
            Kind::Sqrt { .. } => "sqrt",
            Kind::VCenter { .. } => "vcenter",
            Kind::XArrow { .. } => "xArrow",
            Kind::ReflectBox { .. } => "reflectbox",
        }
    }

    /// The `text` of a symbol node (`SymbolParseNode`).
    pub fn symbol_text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Atom { text, .. }
            | Kind::MathOrd { text }
            | Kind::TextOrd { text }
            | Kind::Spacing { text }
            | Kind::AccentToken { text }
            | Kind::OpToken { text } => Some(text),
            _ => None,
        }
    }

    pub fn is_symbol(&self) -> bool {
        self.symbol_text().is_some()
    }

    /// An `ordgroup`'s body.
    pub fn ordgroup_body(&self) -> Option<&Vec<ParseNode>> {
        match &self.kind {
            Kind::OrdGroup { body, .. } => Some(body),
            _ => None,
        }
    }
}

/// `assertNodeType`'s failure: a plain `Error` in KaTeX, which escapes
/// `throwOnError: false`.
pub fn wrong_type(expected: &str, node: Option<&ParseNode>) -> ParseError {
    ParseError::internal(format!(
        "Expected node of type {expected}, but got {}",
        node.map_or("undefined".to_owned(), |n| format!("node of type {}", n.type_name()))
    ))
}

/// `assertSymbolNodeType`.
pub fn assert_symbol(node: &ParseNode) -> Result<&str> {
    node.symbol_text().ok_or_else(|| {
        ParseError::internal(format!("Expected node of symbol group type, but got node of type {}", node.type_name()))
    })
}

/// `assertCharacterGroup`.
pub fn assert_character_group(group: &ParseNode, message: &str, allow_spaces: bool) -> Result<String> {
    let Some(body) = group.ordgroup_body() else {
        return Err(wrong_type("ordgroup", Some(group)));
    };
    let mut text = String::new();
    for node in body {
        match &node.kind {
            Kind::TextOrd { text: t } => text.push_str(t),
            Kind::Spacing { text: t } if allow_spaces && t == " " => text.push(' '),
            _ => return Err(ParseError::at(message, group.loc)),
        }
    }
    Ok(text)
}

/// `normalizeArgument`.
pub fn normalize_argument(arg: ParseNode) -> ParseNode {
    match arg.kind {
        Kind::OrdGroup { mut body, .. } if body.len() == 1 => body.pop().unwrap(),
        kind => ParseNode { kind, ..arg },
    }
}

/// `ordargument`.
pub fn ordargument(arg: ParseNode) -> Vec<ParseNode> {
    match arg.kind {
        Kind::OrdGroup { body, .. } => body,
        kind => vec![ParseNode { kind, ..arg }],
    }
}

/// `getBaseElem` (`utils.ts`).
pub fn get_base_elem(group: &ParseNode) -> &ParseNode {
    match &group.kind {
        Kind::OrdGroup { body, .. } | Kind::Color { body, .. } if body.len() == 1 => get_base_elem(&body[0]),
        Kind::Font { body, .. } => get_base_elem(body),
        _ => group,
    }
}

/// `isCharacterBox` (`utils.ts`).
pub fn is_character_box(group: &ParseNode) -> bool {
    matches!(get_base_elem(group).kind, Kind::MathOrd { .. } | Kind::TextOrd { .. } | Kind::Atom { .. })
}
