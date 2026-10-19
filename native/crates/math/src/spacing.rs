//! `spacingData.ts`: TeX's inter-atom spacing, in mu (3 thin, 4 medium, 5 thick).

/// The math classes KaTeX's spacing tables index by.
pub fn class_index(class: &str) -> Option<usize> {
    Some(match class {
        "mord" => 0,
        "mop" => 1,
        "mbin" => 2,
        "mrel" => 3,
        "mopen" => 4,
        "mclose" => 5,
        "mpunct" => 6,
        "minner" => 7,
        _ => return None,
    })
}

// Rows: left class; columns: right class (ord op bin rel open close punct inner).
const SPACINGS: [[u8; 8]; 8] = [
    [0, 3, 4, 5, 0, 0, 0, 3], // mord
    [3, 3, 0, 5, 0, 0, 0, 3], // mop
    [4, 4, 0, 0, 4, 0, 0, 4], // mbin
    [5, 5, 0, 0, 5, 0, 0, 5], // mrel
    [0, 0, 0, 0, 0, 0, 0, 0], // mopen
    [0, 3, 4, 5, 0, 0, 0, 3], // mclose
    [3, 3, 0, 5, 3, 3, 3, 3], // mpunct
    [3, 3, 4, 5, 3, 0, 3, 3], // minner
];

const TIGHT_SPACINGS: [[u8; 8]; 8] = [
    [0, 3, 0, 0, 0, 0, 0, 0],
    [3, 3, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 3, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 3, 0, 0, 0, 0, 0, 0],
];

/// The glue in mu between a left and right atom class, if any.
pub fn spacing(left: &str, right: &str, tight: bool) -> Option<f64> {
    let (l, r) = (class_index(left)?, class_index(right)?);
    let mu = if tight { TIGHT_SPACINGS[l][r] } else { SPACINGS[l][r] };
    (mu != 0).then_some(mu as f64)
}
