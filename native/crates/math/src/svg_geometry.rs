//! `svgGeometry.ts`: SVG path data for stretchy elements. Static paths are
//! generated into `tables.rs`; the parametric ones are ported here with the
//! same text (the browser parses these strings, and markup parity checks them).

#![allow(non_snake_case)]

use crate::tables::SVG_PATHS;
use crate::units::js_number;
use std::collections::HashMap;
use std::sync::LazyLock;

fn js(n: f64) -> String {
    js_number(n)
}

static PATHS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| SVG_PATHS.iter().copied().collect());

/// `path[name]`.
pub fn path(name: &str) -> &'static str {
    PATHS.get(name).copied().unwrap_or("")
}

/// `doubleBrushStroke`.
fn double_brush_stroke(p: String) -> String {
    format!("{p} {p}")
}

fn sqrtMain(extraVinculum: f64, hLinePad: f64) -> String {
    format!(
        "M95,{}
c-2.7,0,-7.17,-2.7,-13.5,-8c-5.8,-5.3,-9.5,-10,-9.5,-14
c0,-2,0.3,-3.3,1,-4c1.3,-2.7,23.83,-20.7,67.5,-54
c44.2,-33.3,65.8,-50.3,66.5,-51c1.3,-1.3,3,-2,5,-2c4.7,0,8.7,3.3,12,10
s173,378,173,378c0.7,0,35.3,-71,104,-213c68.7,-142,137.5,-285,206.5,-429
c69,-144,104.5,-217.7,106.5,-221
l{} -{}
c5.3,-9.3,12,-14,20,-14
H400000v{}H845.2724
s-225.272,467,-225.272,467s-235,486,-235,486c-2.7,4.7,-9,7,-19,7
c-6,0,-10,-1,-12,-3s-194,-422,-194,-422s-65,47,-65,47z
M{} {}h400000v{}h-400000z",
        js(622.0 + extraVinculum + hLinePad),
        js(extraVinculum / 2.075),
        js(extraVinculum),
        js(40.0 + extraVinculum),
        js(834.0 + extraVinculum),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

fn sqrtSize1(extraVinculum: f64, hLinePad: f64) -> String {
    format!(
        "M263,{}c0.7,0,18,39.7,52,119
c34,79.3,68.167,158.7,102.5,238c34.3,79.3,51.8,119.3,52.5,120
c340,-704.7,510.7,-1060.3,512,-1067
l{} -{}
c4.7,-7.3,11,-11,19,-11
H40000v{}H1012.3
s-271.3,567,-271.3,567c-38.7,80.7,-84,175,-136,283c-52,108,-89.167,185.3,-111.5,232
c-22.3,46.7,-33.8,70.3,-34.5,71c-4.7,4.7,-12.3,7,-23,7s-12,-1,-12,-1
s-109,-253,-109,-253c-72.7,-168,-109.3,-252,-110,-252c-10.7,8,-22,16.7,-34,26
c-22,17.3,-33.3,26,-34,26s-26,-26,-26,-26s76,-59,76,-59s76,-60,76,-60z
M{} {}h400000v{}h-400000z",
        js(601.0 + extraVinculum + hLinePad),
        js(extraVinculum / 2.084),
        js(extraVinculum),
        js(40.0 + extraVinculum),
        js(1001.0 + extraVinculum),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

fn sqrtSize2(extraVinculum: f64, hLinePad: f64) -> String {
    format!(
        "M983 {}
l{} -{}
c4,-6.7,10,-10,18,-10 H400000v{}
H1013.1s-83.4,268,-264.1,840c-180.7,572,-277,876.3,-289,913c-4.7,4.7,-12.7,7,-24,7
s-12,0,-12,0c-1.3,-3.3,-3.7,-11.7,-7,-25c-35.3,-125.3,-106.7,-373.3,-214,-744
c-10,12,-21,25,-33,39s-32,39,-32,39c-6,-5.3,-15,-14,-27,-26s25,-30,25,-30
c26.7,-32.7,52,-63,76,-91s52,-60,52,-60s208,722,208,722
c56,-175.3,126.3,-397.3,211,-666c84.7,-268.7,153.8,-488.2,207.5,-658.5
c53.7,-170.3,84.5,-266.8,92.5,-289.5z
M{} {}h400000v{}h-400000z",
        js(10.0 + extraVinculum + hLinePad),
        js(extraVinculum / 3.13),
        js(extraVinculum),
        js(40.0 + extraVinculum),
        js(1001.0 + extraVinculum),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

fn sqrtSize3(extraVinculum: f64, hLinePad: f64) -> String {
    format!(
        "M424,{}
c-1.3,-0.7,-38.5,-172,-111.5,-514c-73,-342,-109.8,-513.3,-110.5,-514
c0,-2,-10.7,14.3,-32,49c-4.7,7.3,-9.8,15.7,-15.5,25c-5.7,9.3,-9.8,16,-12.5,20
s-5,7,-5,7c-4,-3.3,-8.3,-7.7,-13,-13s-13,-13,-13,-13s76,-122,76,-122s77,-121,77,-121
s209,968,209,968c0,-2,84.7,-361.7,254,-1079c169.3,-717.3,254.7,-1077.7,256,-1081
l{} -{}c4,-6.7,10,-10,18,-10 H400000
v{}H1014.6
s-87.3,378.7,-272.6,1166c-185.3,787.3,-279.3,1182.3,-282,1185
c-2,6,-10,9,-24,9
c-8,0,-12,-0.7,-12,-2z M{} {}
h400000v{}h-400000z",
        js(2398.0 + extraVinculum + hLinePad),
        js(extraVinculum / 4.223),
        js(extraVinculum),
        js(40.0 + extraVinculum),
        js(1001.0 + extraVinculum),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

fn sqrtSize4(extraVinculum: f64, hLinePad: f64) -> String {
    format!(
        "M473,{}
c339.3,-1799.3,509.3,-2700,510,-2702 l{} -{}
c3.3,-7.3,9.3,-11,18,-11 H400000v{}H1017.7
s-90.5,478,-276.2,1466c-185.7,988,-279.5,1483,-281.5,1485c-2,6,-10,9,-24,9
c-8,0,-12,-0.7,-12,-2c0,-1.3,-5.3,-32,-16,-92c-50.7,-293.3,-119.7,-693.3,-207,-1200
c0,-1.3,-5.3,8.7,-16,30c-10.7,21.3,-21.3,42.7,-32,64s-16,33,-16,33s-26,-26,-26,-26
s76,-153,76,-153s77,-151,77,-151c0.7,0.7,35.7,202,105,604c67.3,400.7,102,602.7,104,
606zM{} {}h400000v{}H1017.7z",
        js(2713.0 + extraVinculum + hLinePad),
        js(extraVinculum / 5.298),
        js(extraVinculum),
        js(40.0 + extraVinculum),
        js(1001.0 + extraVinculum),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

fn sqrtTall(extraVinculum: f64, hLinePad: f64, viewBoxHeight: f64) -> String {
    let vertSegment = viewBoxHeight - 54.0 - hLinePad - extraVinculum;
    format!(
        "M702 {}H400000{}
H742v{}l-4 4-4 4c-.667.7 -2 1.5-4 2.5s-4.167 1.833-6.5 2.5-5.5 1-9.5 1
h-12l-28-84c-16.667-52-96.667 -294.333-240-727l-212 -643 -85 170
c-4-3.333-8.333-7.667-13 -13l-13-13l77-155 77-156c66 199.333 139 419.667
219 661 l218 661zM702 {}H400000v{}H742z",
        js(extraVinculum + hLinePad),
        js(40.0 + extraVinculum),
        js(vertSegment),
        js(hLinePad),
        js(40.0 + extraVinculum)
    )
}

/// `phasePath`.
pub fn phase_path(y: f64) -> String {
    let x = y / 2.0;
    format!("M400000 {} H0 L{} 0 l65 45 L145 {} H400000z", js(y), js(x), js(y - 80.0))
}

/// `sqrtPath`; `extra_vinculum` in ems.
pub fn sqrt_path(size: &str, extra_vinculum: f64, view_box_height: f64) -> String {
    let extra = 1000.0 * extra_vinculum;
    let pad = 80.0;
    match size {
        "sqrtMain" => sqrtMain(extra, pad),
        "sqrtSize1" => sqrtSize1(extra, pad),
        "sqrtSize2" => sqrtSize2(extra, pad),
        "sqrtSize3" => sqrtSize3(extra, pad),
        "sqrtSize4" => sqrtSize4(extra, pad),
        "sqrtTall" => sqrtTall(extra, pad, view_box_height),
        _ => String::new(),
    }
}

/// `innerPath`: the repeated middle of tall delimiters.
pub fn inner_path(name: &str, height: f64) -> String {
    match name {
        "\u{239c}" => double_brush_stroke(format!("M291 0 H417 V{} H291z", js(height))),
        "\u{2223}" => double_brush_stroke(format!("M145 0 H188 V{} H145z", js(height))),
        "\u{2225}" => {
            double_brush_stroke(format!("M145 0 H188 V{} H145z", js(height)))
                + &double_brush_stroke(format!("M367 0 H410 V{} H367z", js(height)))
        }
        "\u{239f}" => double_brush_stroke(format!("M457 0 H583 V{} H457z", js(height))),
        "\u{23a2}" => double_brush_stroke(format!("M319 0 H403 V{} H319z", js(height))),
        "\u{23a5}" => double_brush_stroke(format!("M263 0 H347 V{} H263z", js(height))),
        "\u{23aa}" => double_brush_stroke(format!("M384 0 H504 V{} H384z", js(height))),
        "\u{23d0}" => double_brush_stroke(format!("M312 0 H355 V{} H312z", js(height))),
        "\u{2016}" => {
            double_brush_stroke(format!("M257 0 H300 V{} H257z", js(height)))
                + &double_brush_stroke(format!("M478 0 H521 V{} H478z", js(height)))
        }
        _ => String::new(),
    }
}

/// `tallDelim`: SVG for tall brackets, bars, floors, ceilings and parentheses.
pub fn tall_delim(label: &str, midHeight: f64) -> String {
    match label {
        "lbrack" => format!(
            "M403 1759 V84 H666 V0 H319 V1759 v{} v1759 v84 h347 v-84
H403z M403 1759 V0 H319 V1759 v{} v1759 v84 h84z",
            js(midHeight),
            js(midHeight)
        ),
        "rbrack" => format!(
            "M347 1759 V0 H0 V84 H263 V1759 v{} v1759 H0 v84 H347z
M347 1759 V0 H263 V1759 v{} v1759 h84z",
            js(midHeight),
            js(midHeight)
        ),
        "vert" => format!(
            "M145 15 v585 v{} v585 c2.667,10,9.667,15,21,15
c10,0,16.667,-5,20,-15 v-585 v{} v-585 c-2.667,-10,-9.667,-15,-21,-15
c-10,0,-16.667,5,-20,15z M188 15 H145 v585 v{} v585 h43z",
            js(midHeight),
            js(-midHeight),
            js(midHeight)
        ),
        "doublevert" => format!(
            "M145 15 v585 v{} v585 c2.667,10,9.667,15,21,15
c10,0,16.667,-5,20,-15 v-585 v{} v-585 c-2.667,-10,-9.667,-15,-21,-15
c-10,0,-16.667,5,-20,15z M188 15 H145 v585 v{} v585 h43z
M367 15 v585 v{} v585 c2.667,10,9.667,15,21,15
c10,0,16.667,-5,20,-15 v-585 v{} v-585 c-2.667,-10,-9.667,-15,-21,-15
c-10,0,-16.667,5,-20,15z M410 15 H367 v585 v{} v585 h43z",
            js(midHeight),
            js(-midHeight),
            js(midHeight),
            js(midHeight),
            js(-midHeight),
            js(midHeight)
        ),
        "lfloor" => format!(
            "M319 602 V0 H403 V602 v{} v1715 h263 v84 H319z
MM319 602 V0 H403 V602 v{} v1715 H319z",
            js(midHeight),
            js(midHeight)
        ),
        "rfloor" => format!(
            "M319 602 V0 H403 V602 v{} v1799 H0 v-84 H319z
MM319 602 V0 H403 V602 v{} v1715 H319z",
            js(midHeight),
            js(midHeight)
        ),
        "lceil" => format!(
            "M403 1759 V84 H666 V0 H319 V1759 v{} v602 h84z
M403 1759 V0 H319 V1759 v{} v602 h84z",
            js(midHeight),
            js(midHeight)
        ),
        "rceil" => format!(
            "M347 1759 V0 H0 V84 H263 V1759 v{} v602 h84z
M347 1759 V0 h-84 V1759 v{} v602 h84z",
            js(midHeight),
            js(midHeight)
        ),
        "lparen" => format!(
            "M863,9c0,-2,-2,-5,-6,-9c0,0,-17,0,-17,0c-12.7,0,-19.3,0.3,-20,1
c-5.3,5.3,-10.3,11,-15,17c-242.7,294.7,-395.3,682,-458,1162c-21.3,163.3,-33.3,349,
-36,557 l0,{}c0.2,6,0,26,0,60c2,159.3,10,310.7,24,454c53.3,528,210,
949.7,470,1265c4.7,6,9.7,11.7,15,17c0.7,0.7,7,1,19,1c0,0,18,0,18,0c4,-4,6,-7,6,-9
c0,-2.7,-3.3,-8.7,-10,-18c-135.3,-192.7,-235.5,-414.3,-300.5,-665c-65,-250.7,-102.5,
-544.7,-112.5,-882c-2,-104,-3,-167,-3,-189
l0,-{}c0,-162.7,5.7,-314,17,-454c20.7,-272,63.7,-513,129,-723c65.3,
-210,155.3,-396.3,270,-559c6.7,-9.3,10,-15.3,10,-18z",
            js(midHeight + 84.0),
            js(midHeight + 92.0)
        ),
        "rparen" => format!(
            "M76,0c-16.7,0,-25,3,-25,9c0,2,2,6.3,6,13c21.3,28.7,42.3,60.3,
63,95c96.7,156.7,172.8,332.5,228.5,527.5c55.7,195,92.8,416.5,111.5,664.5
c11.3,139.3,17,290.7,17,454c0,28,1.7,43,3.3,45l0,{}
c-3,4,-3.3,16.7,-3.3,38c0,162,-5.7,313.7,-17,455c-18.7,248,-55.8,469.3,-111.5,664
c-55.7,194.7,-131.8,370.3,-228.5,527c-20.7,34.7,-41.7,66.3,-63,95c-2,3.3,-4,7,-6,11
c0,7.3,5.7,11,17,11c0,0,11,0,11,0c9.3,0,14.3,-0.3,15,-1c5.3,-5.3,10.3,-11,15,-17
c242.7,-294.7,395.3,-681.7,458,-1161c21.3,-164.7,33.3,-350.7,36,-558
l0,-{}c-2,-159.3,-10,-310.7,-24,-454c-53.3,-528,-210,-949.7,
-470,-1265c-4.7,-6,-9.7,-11.7,-15,-17c-0.7,-0.7,-6.7,-1,-18,-1z",
            js(midHeight + 9.0),
            js(midHeight + 144.0)
        ),
        _ => String::new(),
    }
}
