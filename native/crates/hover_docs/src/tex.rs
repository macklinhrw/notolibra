//! TeX in docstrings: telling math from code (`looks_like_tex`), and inline
//! math as Unicode text (`to_unicode`), for formulas inside a line of prose
//! (display math is drawn by the app's KaTeX port).

/// TeX commands that mark a span or block as math rather than code: a
/// backslash and one of these (a lone `\n` or `\t` in code is an escape).
const MATH_COMMANDS: &[&str] = &[
    "text",
    "textrm",
    "textit",
    "textbf",
    "mathrm",
    "mathit",
    "mathbf",
    "mathcal",
    "mathbb",
    "mathsf",
    "mathtt",
    "boldsymbol",
    "operatorname",
    "frac",
    "dfrac",
    "tfrac",
    "sqrt",
    "sum",
    "prod",
    "int",
    "oint",
    "lim",
    "log",
    "ln",
    "exp",
    "sin",
    "cos",
    "tan",
    "max",
    "min",
    "argmax",
    "argmin",
    "det",
    "sim",
    "approx",
    "cdot",
    "cdots",
    "ldots",
    "dots",
    "times",
    "div",
    "pm",
    "mp",
    "leq",
    "le",
    "geq",
    "ge",
    "neq",
    "ne",
    "equiv",
    "propto",
    "infty",
    "partial",
    "nabla",
    "forall",
    "exists",
    "in",
    "notin",
    "subset",
    "subseteq",
    "cup",
    "cap",
    "to",
    "rightarrow",
    "leftarrow",
    "Rightarrow",
    "Leftrightarrow",
    "mapsto",
    "left",
    "right",
    "big",
    "Big",
    "quad",
    "qquad",
    "hat",
    "bar",
    "tilde",
    "vec",
    "dot",
    "overline",
    "underline",
    "mid",
    "top",
    "perp",
    "langle",
    "rangle",
    "lfloor",
    "rfloor",
    "lceil",
    "rceil",
    "ell",
    "begin",
    "end",
    "alpha",
    "beta",
    "gamma",
    "delta",
    "epsilon",
    "varepsilon",
    "zeta",
    "eta",
    "theta",
    "vartheta",
    "iota",
    "kappa",
    "lambda",
    "mu",
    "nu",
    "xi",
    "pi",
    "rho",
    "sigma",
    "tau",
    "upsilon",
    "phi",
    "varphi",
    "chi",
    "psi",
    "omega",
    "Gamma",
    "Delta",
    "Theta",
    "Lambda",
    "Xi",
    "Pi",
    "Sigma",
    "Upsilon",
    "Phi",
    "Psi",
    "Omega",
];

/// Whether `text` is TeX math, not code: it uses a math command, and has
/// none of Python's tells (quotes, prompts, keywords).
pub(crate) fn looks_like_tex(text: &str) -> bool {
    if text.contains(['"', '\'', '#']) || text.contains(">>>") || text.contains("...:") {
        return false;
    }
    let words = ["def ", "import ", "return ", "class ", "lambda:", "print(", "self."];
    if words.iter().any(|w| text.contains(w)) {
        return false;
    }
    commands(text).any(|c| MATH_COMMANDS.contains(&c))
}

/// The `\name` commands in `text`.
fn commands(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('\\').filter_map(move |(at, _)| {
        let rest = &text[at + 1..];
        let len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        (len > 0).then(|| &rest[..len])
    })
}

/// Inline TeX as Unicode, or `None` when it uses something without a
/// faithful Unicode form.
pub(crate) fn to_unicode(tex: &str) -> Option<String> {
    let chars: Vec<char> = tex.trim().chars().collect();
    let mut at = 0;
    let out = expr(&chars, &mut at, None)?;
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then_some(out)
}

/// Reads until `close` (a group's `}`) or the end.
fn expr(chars: &[char], at: &mut usize, close: Option<char>) -> Option<String> {
    let mut out = String::new();
    while *at < chars.len() {
        let c = chars[*at];
        if Some(c) == close {
            *at += 1;
            return Some(out);
        }
        match c {
            '{' => {
                *at += 1;
                out.push_str(&expr(chars, at, Some('}'))?);
            }
            '}' => return None,
            '^' | '_' => {
                *at += 1;
                let arg = argument(chars, at)?;
                out.push_str(&script(&arg, c == '^'));
            }
            '\\' => {
                *at += 1;
                out.push_str(&command(chars, at)?);
            }
            '~' => {
                *at += 1;
                out.push(' ');
            }
            _ => {
                *at += 1;
                out.push(c);
            }
        }
    }
    if close.is_some() { None } else { Some(out) }
}

/// One argument: a `{group}`, a command, or a single character.
fn argument(chars: &[char], at: &mut usize) -> Option<String> {
    while chars.get(*at) == Some(&' ') {
        *at += 1;
    }
    let c = *chars.get(*at)?;
    *at += 1;
    match c {
        '{' => expr(chars, at, Some('}')),
        '\\' => command(chars, at),
        _ => Some(c.to_string()),
    }
}

/// The raw text of a `{group}` (for `\text{…}`, whose contents aren't math).
fn raw_group(chars: &[char], at: &mut usize) -> Option<String> {
    while chars.get(*at) == Some(&' ') {
        *at += 1;
    }
    if chars.get(*at) != Some(&'{') {
        return argument(chars, at);
    }
    *at += 1;
    let mut depth = 1;
    let mut out = String::new();
    while let Some(&c) = chars.get(*at) {
        *at += 1;
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(out);
                }
            }
            _ => {}
        }
        out.push(c);
    }
    None
}

fn command(chars: &[char], at: &mut usize) -> Option<String> {
    let start = *at;
    while chars.get(*at).is_some_and(|c| c.is_ascii_alphabetic()) {
        *at += 1;
    }
    let name: String = chars[start..*at].iter().collect();
    if name.is_empty() {
        // `\,` `\;` `\!` `\{` `\}` `\|` `\\`
        let c = *chars.get(*at)?;
        *at += 1;
        return Some(match c {
            ',' | ':' | ';' | ' ' => " ".to_string(),
            '!' => String::new(),
            '{' | '}' | '%' | '$' | '#' | '&' | '_' => c.to_string(),
            '|' => "‖".to_string(),
            _ => return None,
        });
    }
    let name = name.as_str();
    if let Some(symbol) = symbol(name) {
        return Some(symbol.to_string());
    }
    Some(match name {
        "text" | "textrm" | "textit" | "textbf" | "mathrm" | "mathit" | "operatorname" | "mathsf" | "mathtt" | "textnormal" => {
            raw_group(chars, at)?
        }
        "mathcal" | "mathscr" => alphabet(&argument(chars, at)?, SCRIPT)?,
        "mathbb" => alphabet(&argument(chars, at)?, DOUBLE)?,
        "mathbf" | "boldsymbol" | "bm" => alphabet(&argument(chars, at)?, BOLD)?,
        "frac" | "dfrac" | "tfrac" => {
            let (top, bottom) = (argument(chars, at)?, argument(chars, at)?);
            fraction(&top, &bottom)
        }
        "sqrt" => {
            let arg = argument(chars, at)?;
            if arg.chars().count() == 1 { format!("√{arg}") } else { format!("√({arg})") }
        }
        "hat" | "widehat" => combine(&argument(chars, at)?, '\u{0302}')?,
        "bar" | "overline" => combine(&argument(chars, at)?, '\u{0304}')?,
        "tilde" | "widetilde" => combine(&argument(chars, at)?, '\u{0303}')?,
        "vec" => combine(&argument(chars, at)?, '\u{20D7}')?,
        "dot" => combine(&argument(chars, at)?, '\u{0307}')?,
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "displaystyle" | "textstyle"
        | "limits" | "nolimits" => String::new(),
        "quad" => "  ".to_string(),
        "qquad" => "    ".to_string(),
        "log" | "ln" | "exp" | "sin" | "cos" | "tan" | "max" | "min" | "lim" | "det" | "arg" | "argmax" | "argmin" | "sup" | "inf"
        | "mod" | "deg" | "dim" | "ker" | "tanh" | "sigmoid" => name.to_string(),
        _ => return None,
    })
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ϵ",
        "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "vartheta" => "ϑ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "ϕ",
        "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "sim" => "∼",
        "approx" => "≈",
        "simeq" => "≃",
        "cong" => "≅",
        "cdot" => "·",
        "times" => "×",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "ll" => "≪",
        "gg" => "≫",
        "equiv" => "≡",
        "propto" => "∝",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "emptyset" | "varnothing" => "∅",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "forall" => "∀",
        "exists" => "∃",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "odot" => "⊙",
        "circ" => "∘",
        "star" => "⋆",
        "ast" => "∗",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "leftrightarrow" => "↔",
        "mapsto" => "↦",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "oint" => "∮",
        "ldots" | "dots" => "…",
        "cdots" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "mid" => "∣",
        "parallel" => "∥",
        "ell" => "ℓ",
        "hbar" => "ℏ",
        "top" => "⊤",
        "perp" | "bot" => "⊥",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lvert" | "rvert" | "vert" => "|",
        "lVert" | "rVert" | "Vert" => "‖",
        "prime" => "′",
        "degree" => "°",
        "angle" => "∠",
        "triangle" => "△",
        _ => return None,
    })
}

const SCRIPT: &str = "𝒜ℬ𝒞𝒟ℰℱ𝒢ℋℐ𝒥𝒦ℒℳ𝒩𝒪𝒫𝒬ℛ𝒮𝒯𝒰𝒱𝒲𝒳𝒴𝒵";
const DOUBLE: &str = "𝔸𝔹ℂ𝔻𝔼𝔽𝔾ℍ𝕀𝕁𝕂𝕃𝕄ℕ𝕆ℙℚℝ𝕊𝕋𝕌𝕍𝕎𝕏𝕐ℤ";
const BOLD: &str = "𝐀𝐁𝐂𝐃𝐄𝐅𝐆𝐇𝐈𝐉𝐊𝐋𝐌𝐍𝐎𝐏𝐐𝐑𝐒𝐓𝐔𝐕𝐖𝐗𝐘𝐙";

/// Capital letters in another alphabet (others as they are; bold also
/// takes lower-case letters as they are).
fn alphabet(text: &str, letters: &str) -> Option<String> {
    let letters: Vec<char> = letters.chars().collect();
    Some(text.chars().map(|c| if c.is_ascii_uppercase() { letters[(c as u8 - b'A') as usize] } else { c }).collect())
}

/// `\hat{x}` → x̂: a single character with a combining mark.
fn combine(text: &str, mark: char) -> Option<String> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(format!("{first}{mark}"))
}

/// `\frac{1}{2}` → ½; otherwise `a/b`, bracketed where needed.
fn fraction(top: &str, bottom: &str) -> String {
    let vulgar = match (top, bottom) {
        ("1", "2") => Some("½"),
        ("1", "3") => Some("⅓"),
        ("2", "3") => Some("⅔"),
        ("1", "4") => Some("¼"),
        ("3", "4") => Some("¾"),
        ("1", "5") => Some("⅕"),
        ("1", "6") => Some("⅙"),
        ("1", "8") => Some("⅛"),
        _ => None,
    };
    if let Some(v) = vulgar {
        return v.to_string();
    }
    let wrap =
        |s: &str| if s.chars().count() > 1 && s.contains([' ', '+', '-', '·', '×', '/']) { format!("({s})") } else { s.to_string() };
    format!("{}/{}", wrap(top), wrap(bottom))
}

/// A script as superscript or subscript characters where every character
/// has one; otherwise `^(…)` / `_(…)` (`_i` stays readable as `ᵢ`).
fn script(arg: &str, sup: bool) -> String {
    let map = |c: char| -> Option<char> {
        let (from, to) = if sup {
            ("0123456789+-=()niTt", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱᵀᵗ")
        } else {
            ("0123456789+-=()aeoxhklmnpstijruv", "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₒₓₕₖₗₘₙₚₛₜᵢⱼᵣᵤᵥ")
        };
        from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i))
    };
    let mapped: Option<String> = arg.chars().map(|c| if c == ' ' { Some(' ') } else { map(c) }).collect();
    match mapped {
        Some(m) if !m.trim().is_empty() => m,
        _ if arg.chars().count() == 1 => format!("{}{arg}", if sup { '^' } else { '_' }),
        _ => format!("{}({arg})", if sup { '^' } else { '_' }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode() {
        assert_eq!(to_unicode(r"(\operatorname{Re})").as_deref(), Some("(Re)"));
        assert_eq!(to_unicode(r"\text{out}_i").as_deref(), Some("outᵢ"));
        assert_eq!(to_unicode(r"\text{out}_{i} \sim \mathcal{N}(0, \frac{1}{2})").as_deref(), Some("outᵢ ∼ 𝒩(0, ½)"));
        assert_eq!(to_unicode(r"\mathcal{CN}(0, 1)").as_deref(), Some("𝒞𝒩(0, 1)"));
        assert_eq!(to_unicode(r"x^2 + y^{n+1}").as_deref(), Some("x² + yⁿ⁺¹"));
        assert_eq!(to_unicode(r"\mathbb{R}^{n \times m}").as_deref(), Some("ℝ^(n × m)"));
        assert_eq!(to_unicode(r"\frac{a+b}{c}").as_deref(), Some("(a+b)/c"));
        assert_eq!(to_unicode(r"\hat{y}").as_deref(), Some("y\u{302}"));
        assert_eq!(to_unicode(r"\begin{pmatrix}1\end{pmatrix}"), None);
        assert_eq!(to_unicode(r"\unknowncommand"), None);
    }

    #[test]
    fn math_or_code() {
        assert!(looks_like_tex(r"\text{out}_{i} \sim \mathcal{N}(0, 1)"));
        assert!(looks_like_tex(r"(\operatorname{Re})"));
        assert!(!looks_like_tex(r#"print("\n")"#));
        assert!(!looks_like_tex(r">>> torch.randn(4)"));
        assert!(!looks_like_tex("x = a\\nb"));
    }
}
